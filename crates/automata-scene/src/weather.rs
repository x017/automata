//! Weather at run time: blending from one weather to another over time,
//! gusts, lightning strikes, and fog volumes.
//!
//! The scene's [`Environment`] holds a [`Weather`] block (rain, snow,
//! wetness, haze, wind, lightning, ...). [`set_weather`] starts a fade
//! toward another; [`step_weather`], called once a frame by the engine's
//! frame loops, moves the fade on, works out the gust and any lightning
//! flash, and writes the result into the Environment, where the renderer
//! draws it and the wind's other users (grass, trees, water, springs,
//! particles) feel it. What it returns tells the engine which weather
//! sounds to play.

use automata_renderer::{Environment, Weather};
use glam::Vec3;

use crate::{GlobalTransform, Name, SceneWorld};

/// A box of fog placed in the scene (a misty hollow, steam over a pool, a
/// smoky room): `size` metres across, centred on the entity (scaled by
/// its transform; turning it doesn't turn the box).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct FogVolume {
    /// Width, height and depth (m).
    pub size: [f32; 3],
    /// Fog per metre inside it (`0.2` hides things about 15 m in).
    pub density: f32,
    /// Its colour (linear RGB), lit by the scene's ambient light.
    pub color: [f32; 3],
    /// How much it thins toward its top: `0` even, `1` gone at the top.
    pub falloff: f32,
    /// Whether it's shown.
    pub enabled: bool,
}

impl Default for FogVolume {
    fn default() -> Self {
        Self {
            size: [10.0, 3.0, 10.0],
            density: 0.15,
            color: [0.75, 0.78, 0.82],
            falloff: 0.5,
            enabled: true,
        }
    }
}

impl FogVolume {
    /// The renderer's box for this volume at `global` (its world bounds).
    #[must_use]
    pub fn world_box(&self, global: &GlobalTransform) -> automata_renderer::FogVolume {
        let (scale, _, center) = global.matrix().to_scale_rotation_translation();
        let half = Vec3::from(self.size).abs() * scale.abs() * 0.5;
        automata_renderer::FogVolume {
            min: (center - half).to_array(),
            max: (center + half).to_array(),
            density: self.density.max(0.0),
            color: self.color,
            falloff: self.falloff.clamp(0.0, 1.0),
        }
    }
}

/// The fog volumes' boxes, for the renderer.
pub fn record_fog_volumes(world: &SceneWorld, draw: &mut automata_renderer::DrawList) {
    for (volume, global) in &mut world.query::<(&FogVolume, &GlobalTransform)>() {
        if volume.enabled && volume.density > 0.0 {
            draw.fog_volume(volume.world_box(global));
        }
    }
}

/// The weather fading in and the lightning's clock, kept next to the
/// scene's [`Environment`] while it runs (not saved).
#[derive(Debug, Clone, PartialEq)]
pub struct WeatherState {
    /// The weather the fade started from.
    from: Weather,
    /// The weather it's heading to.
    to: Weather,
    /// How long the fade takes (s; 0 = already there).
    fade: f32,
    /// How far into it (s).
    elapsed: f32,
    /// What was last written into the Environment (to notice others
    /// changing it).
    written: Weather,
    /// Seconds it has run (for gusts).
    time: f32,
    /// Seconds until the next strike.
    next_strike: f32,
    /// The strike flashing: its age (s) and brightness.
    flash: Option<(f32, f32)>,
    /// Where it came down and its shape's seed.
    strike: [f32; 3],
    /// Strikes so far.
    strikes: u64,
    /// The last strike's bearing (radians), distance (m) and bolt seed.
    last_strike: [f32; 3],
    /// The random generator's state.
    rng: u64,
    /// Whether another machine decides the weather (a client in a network
    /// game): changes made here are ignored, and lightning strikes only
    /// when told ([`strike_remote`]).
    remote: bool,
    /// A strike told by the other machine, for the next step.
    pending_strike: Option<[f32; 3]>,
}

impl WeatherState {
    fn new(current: Weather) -> Self {
        Self {
            from: current,
            to: current,
            fade: 0.0,
            elapsed: 0.0,
            written: current,
            time: 0.0,
            // Not scheduled until there's lightning.
            next_strike: -1.0,
            flash: None,
            strike: [0.0; 3],
            strikes: 0,
            last_strike: [0.0; 3],
            rng: 0x2545_f491_4f6c_dd1d,
            remote: false,
            pending_strike: None,
        }
    }

    /// The blended weather now (flash and gust not applied).
    fn current(&self) -> Weather {
        if self.fade <= 0.0 || self.elapsed >= self.fade {
            return self.to;
        }
        let t = (self.elapsed / self.fade).clamp(0.0, 1.0);
        self.from.lerp(&self.to, t * t * (3.0 - 2.0 * t))
    }

    /// A random number in `0..1`.
    fn random(&mut self) -> f32 {
        // xorshift64*
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        let bits = self.rng.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 40;
        #[allow(clippy::cast_precision_loss)]
        let x = bits as f32 / (1u64 << 24) as f32;
        x
    }

    /// Seconds until the next strike, at `lightning` (0..1): about every
    /// 25 s at a trace, every 4 s at full, never exactly regular.
    fn strike_interval(&mut self, lightning: f32) -> f32 {
        let mean = 25.0 - 21.0 * lightning.clamp(0.0, 1.0);
        mean * (0.35 + 1.3 * self.random())
    }
}

/// How the weather stands: the blend now, where it's heading and how much
/// of the fade is left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeatherStatus {
    /// The weather right now (with the flash and gust).
    pub current: Weather,
    /// The weather it's fading to (or is, once there).
    pub target: Weather,
    /// Seconds of fade left (0 once there).
    pub fade_left: f32,
    /// Lightning strikes so far.
    pub strikes: u64,
}

impl WeatherStatus {
    /// The target's preset name, when it's one exactly.
    #[must_use]
    pub fn preset(&self) -> Option<&'static str> {
        self.target.preset_name()
    }
}

/// A lightning strike this frame, for its thunder.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strike {
    /// How far away it came down (m).
    pub distance: f32,
    /// Seconds until its thunder arrives (sound travels 343 m/s).
    pub delay: f32,
    /// How loud its thunder is (0..1; nearer is louder).
    pub loudness: f32,
}

/// What a frame's weather sounds like: rain and wind levels (0..1) and
/// any new strikes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WeatherFrame {
    /// How loud the rain is.
    pub rain: f32,
    /// How loud the wind is (gusts included; dust storms howl).
    pub wind: f32,
    /// Strikes that happened this frame.
    pub strikes: Vec<Strike>,
}

/// The first entity with an Environment.
fn environment_entity(world: &SceneWorld) -> Option<hecs::Entity> {
    world
        .query::<(hecs::Entity, &Environment)>()
        .iter()
        .next()
        .map(|(e, _)| e)
}

/// Fades the scene's weather to `target` over `fade` seconds (0 at once).
/// A scene without an [`Environment`] gets a default one. Returns `false`,
/// changing nothing, when another machine decides the weather (see
/// [`set_weather_remote`]).
pub fn set_weather(world: &mut SceneWorld, target: Weather, fade: f32) -> bool {
    let (entity, state) = weather_state(world);
    if state.remote {
        return false;
    }
    let from = state.current();
    let fade = if fade.is_finite() { fade.max(0.0) } else { 0.0 };
    let state = WeatherState {
        from,
        to: target.saved(),
        fade,
        elapsed: 0.0,
        ..state
    };
    let at_once = fade <= 0.0;
    let _ = world.insert_one(entity, state);
    if at_once {
        // Shown this very frame, even before the next step.
        if let Ok(mut env) = world.get::<&mut Environment>(entity) {
            let keep = env.weather;
            env.weather = Weather {
                flash: keep.flash,
                gust: keep.gust,
                strike: keep.strike,
                ..target.saved()
            };
        }
        if let Ok(mut s) = world.get::<&mut WeatherState>(entity) {
            s.written = target.saved();
        }
    }
    true
}

/// The Environment entity (made when there's none) and its weather state
/// (a new one when it has none yet).
fn weather_state(world: &mut SceneWorld) -> (hecs::Entity, WeatherState) {
    let entity = environment_entity(world)
        .unwrap_or_else(|| world.spawn((Name::new("Environment"), Environment::default())));
    let current = world
        .get::<&Environment>(entity)
        .map(|e| e.weather.saved())
        .unwrap_or_default();
    let state = world
        .get::<&WeatherState>(entity)
        .ok()
        .map_or_else(|| WeatherState::new(current), |s| (*s).clone());
    (entity, state)
}

/// The weather's fade, to copy to another machine: see [`weather_sync`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeatherSync {
    /// The weather the fade started from.
    pub from: Weather,
    /// The weather it's heading to.
    pub to: Weather,
    /// How long the fade takes (s).
    pub fade: f32,
    /// How far into it (s).
    pub elapsed: f32,
    /// Seconds the weather has run (its gusts follow this clock).
    pub time: f32,
}

impl WeatherSync {
    /// Whether `other` is the same fade (where in it aside).
    #[must_use]
    pub fn same_fade(&self, other: &Self) -> bool {
        self.from == other.from
            && self.to == other.to
            && self.fade.to_bits() == other.fade.to_bits()
    }
}

/// The scene's weather fade now, to send to the players in a network game,
/// or `None` without an Environment.
#[must_use]
pub fn weather_sync(world: &SceneWorld) -> Option<WeatherSync> {
    let entity = environment_entity(world)?;
    let env = *world.get::<&Environment>(entity).ok()?;
    Some(match world.get::<&WeatherState>(entity).ok() {
        Some(s) => WeatherSync {
            from: s.from,
            to: s.to,
            fade: s.fade,
            elapsed: s.elapsed,
            time: s.time,
        },
        None => WeatherSync {
            from: env.weather.saved(),
            to: env.weather.saved(),
            fade: 0.0,
            elapsed: 0.0,
            time: 0.0,
        },
    })
}

/// Takes the server's weather fade (see [`weather_sync`]): the scene's
/// weather is that fade from now on, shown at once.
pub fn apply_weather_sync(world: &mut SceneWorld, sync: &WeatherSync) {
    let (entity, mut state) = weather_state(world);
    state.from = sync.from.saved();
    state.to = sync.to.saved();
    state.fade = if sync.fade.is_finite() {
        sync.fade.max(0.0)
    } else {
        0.0
    };
    state.elapsed = if sync.elapsed.is_finite() {
        sync.elapsed.clamp(0.0, state.fade)
    } else {
        0.0
    };
    if sync.time.is_finite() {
        state.time = sync.time.max(0.0);
    }
    let now = state.current();
    state.written = now;
    if let Ok(mut env) = world.get::<&mut Environment>(entity) {
        let keep = env.weather;
        env.weather = Weather {
            flash: keep.flash,
            gust: keep.gust,
            strike: keep.strike,
            ..now
        };
        state.written = env.weather;
    }
    let _ = world.insert_one(entity, state);
}

/// Hands the scene's weather to another machine (`true`, a client in a
/// network game) or takes it back (`false`). While it's remote,
/// [`set_weather`], cutscene cues and other changes to the Environment's
/// weather are ignored, and lightning strikes only when
/// [`strike_remote`] says so.
pub fn set_weather_remote(world: &mut SceneWorld, remote: bool) {
    if !remote && environment_entity(world).is_none() {
        return;
    }
    let (entity, mut state) = weather_state(world);
    state.remote = remote;
    state.pending_strike = None;
    let _ = world.insert_one(entity, state);
}

/// Whether another machine decides the scene's weather.
#[must_use]
pub fn weather_is_remote(world: &SceneWorld) -> bool {
    environment_entity(world)
        .and_then(|e| world.get::<&WeatherState>(e).ok().map(|s| s.remote))
        .unwrap_or(false)
}

/// The strikes so far and the last one's bearing (radians), distance (m)
/// and bolt seed, to tell the players in a network game.
#[must_use]
pub fn last_strike(world: &SceneWorld) -> Option<(u64, [f32; 3])> {
    let entity = environment_entity(world)?;
    let state = world.get::<&WeatherState>(entity).ok()?;
    Some((state.strikes, state.last_strike))
}

/// Lightning strikes on the next step, `distance` metres from the camera
/// at bearing `angle`, told by the machine that decides the weather.
pub fn strike_remote(world: &mut SceneWorld, angle: f32, distance: f32, seed: f32) {
    if ![angle, distance, seed].iter().all(|v| v.is_finite()) {
        return;
    }
    let (entity, mut state) = weather_state(world);
    state.pending_strike = Some([angle, distance.clamp(1.0, 2_000.0), seed]);
    let _ = world.insert_one(entity, state);
}

/// How the scene's weather stands, or `None` without an Environment.
#[must_use]
pub fn weather_status(world: &SceneWorld) -> Option<WeatherStatus> {
    let entity = environment_entity(world)?;
    let env = *world.get::<&Environment>(entity).ok()?;
    let state = world.get::<&WeatherState>(entity).ok();
    Some(match state {
        Some(s) => WeatherStatus {
            current: env.weather,
            target: s.to,
            fade_left: (s.fade - s.elapsed).max(0.0),
            strikes: s.strikes,
        },
        None => WeatherStatus {
            current: env.weather,
            target: env.weather.saved(),
            fade_left: 0.0,
            strikes: 0,
        },
    })
}

/// A weather built from `base`: the preset `preset` when one is named
/// (else `base` itself), with each of `fields` (a name from
/// [`automata_renderer::WEATHER_FIELDS`] and its values) set over it.
///
/// # Errors
///
/// An unknown preset or field, or a field with the wrong values.
pub fn weather_with(
    base: Weather,
    preset: Option<&str>,
    fields: &[(String, Vec<f32>)],
) -> Result<Weather, String> {
    let mut weather = match preset {
        Some(name) => Weather::preset(name).ok_or_else(|| {
            format!(
                "no weather preset {name:?}; the presets are {}",
                automata_renderer::WEATHER_PRESETS
                    .map(str::to_lowercase)
                    .join(", ")
            )
        })?,
        None => base.saved(),
    };
    for (name, values) in fields {
        weather.set_field(name, values)?;
    }
    Ok(weather)
}

/// Every field of `weather` with its values, in
/// [`automata_renderer::WEATHER_FIELDS`] order (for scripts and editors).
#[must_use]
pub fn weather_fields(weather: &Weather) -> Vec<(&'static str, Vec<f32>)> {
    automata_renderer::WEATHER_FIELDS
        .iter()
        .filter_map(|name| Some((*name, weather.field(name)?)))
        .collect()
}

/// A smooth random wave in `0..1` along `x` (one bump per unit).
fn wave(x: f32, seed: f32) -> f32 {
    let hash = |i: f32| {
        ((i * 127.1 + seed * 311.7).sin() * 43_758.547)
            .fract()
            .abs()
    };
    let i = x.floor();
    let f = x - i;
    let u = f * f * (3.0 - 2.0 * f);
    hash(i) + (hash(i + 1.0) - hash(i)) * u
}

/// The gust multiplying the wind at `time` for gustiness `gusts` (0..1):
/// slow swells and quicker flurries, about 0.4..1.6 at full.
#[must_use]
pub fn gust_at(time: f32, gusts: f32) -> f32 {
    let g = gusts.clamp(0.0, 1.0);
    let swell = (wave(time * 0.22, 1.0) - 0.45) * 1.1;
    let flurry = (wave(time * 1.3, 2.0) - 0.5) * 0.5;
    (1.0 + g * (swell + flurry)).clamp(0.2, 1.8)
}

/// The flash `age` seconds after a strike: a bright stroke and a couple
/// of flickers as it re-strikes, gone in about a second.
#[must_use]
pub fn flash_at(age: f32) -> f32 {
    if age < 0.0 {
        return 0.0;
    }
    let pulse = |start: f32, height: f32, decay: f32| {
        if age < start {
            0.0
        } else {
            height * (-(age - start) * decay).exp()
        }
    };
    pulse(0.0, 1.0, 14.0) + pulse(0.12, 0.8, 11.0) + pulse(0.33, 0.55, 8.0)
}

/// Moves the scene's weather `dt` seconds on: the fade toward the target,
/// the gust, lightning (with `eye` where strikes are seen from, the
/// camera), and writes it into the Environment. Notices the Environment's
/// weather being changed by others (a script, the editor) and takes that
/// as the new weather at once.
pub fn step_weather(world: &mut SceneWorld, dt: f32) -> WeatherFrame {
    let eye = crate::particles::camera_position(world).unwrap_or(Vec3::ZERO);
    step_weather_around(world, dt, eye)
}

/// [`step_weather`] with strikes landing around `eye` instead of the
/// scene's camera (an editor's view of the scene).
pub fn step_weather_around(world: &mut SceneWorld, dt: f32, eye: Vec3) -> WeatherFrame {
    let Some(entity) = environment_entity(world) else {
        return WeatherFrame::default();
    };
    let Ok(env) = world.get::<&Environment>(entity).map(|e| *e) else {
        return WeatherFrame::default();
    };
    let mut state = world
        .get::<&WeatherState>(entity)
        .ok()
        .map_or_else(|| WeatherState::new(env.weather.saved()), |s| (*s).clone());
    if !state.remote && env.weather.saved() != state.written.saved() {
        // Someone else (a script, a keyframe clip, the editor) changed
        // fields since the last frame: those fields are what they set,
        // from now on, and the rest carry on fading.
        for name in automata_renderer::WEATHER_FIELDS {
            let now = env.weather.field(name);
            if now != state.written.field(name) {
                if let Some(values) = now {
                    let _ = state.from.set_field(name, &values);
                    let _ = state.to.set_field(name, &values);
                }
            }
        }
    }
    let dt = if dt.is_finite() {
        dt.clamp(0.0, 1.0)
    } else {
        0.0
    };
    state.time += dt;
    state.elapsed = (state.elapsed + dt).min(state.fade.max(0.0));
    let mut weather = state.current();
    let mut frame = WeatherFrame::default();

    // Lightning: rolled here, or told by the machine deciding the weather.
    let mut strike = None;
    if state.remote {
        strike = state.pending_strike.take();
    } else if weather.lightning > 0.0 {
        if state.next_strike < 0.0 {
            state.next_strike = state.strike_interval(weather.lightning);
        }
        state.next_strike -= dt;
        if state.next_strike <= 0.0 {
            let angle = state.random() * std::f32::consts::TAU;
            let distance = 60.0 + 340.0 * state.random();
            let seed = (state.random() * 1000.0).floor();
            strike = Some([angle, distance, seed]);
            state.next_strike = state.strike_interval(weather.lightning);
        }
    } else {
        state.next_strike = -1.0;
    }
    if let Some([angle, distance, seed]) = strike {
        state.strike = [
            eye.x + angle.cos() * distance,
            eye.z + angle.sin() * distance,
            seed,
        ];
        let brightness = (1.0 - 0.6 * (distance - 60.0) / 340.0).clamp(0.2, 1.0);
        state.flash = Some((0.0, brightness));
        state.strikes += 1;
        state.last_strike = [angle, distance, seed];
        frame.strikes.push(Strike {
            distance,
            delay: distance / 343.0,
            loudness: (90.0 / distance).clamp(0.2, 1.0),
        });
    }
    weather.flash = 0.0;
    if let Some((age, brightness)) = state.flash {
        let age = age + dt;
        weather.flash = flash_at(age) * brightness;
        state.flash = (age < 1.5).then_some((age, brightness));
    }
    weather.strike = state.strike;
    weather.gust = gust_at(state.time, weather.gusts);

    let written = weather;
    state.written = written;
    if let Ok(mut e) = world.get::<&mut Environment>(entity) {
        e.weather = written;
    }
    let wind = Environment {
        weather: written,
        ..env
    }
    .wind_strength();
    frame.rain = weather.rain.clamp(0.0, 1.0);
    frame.wind = (wind * 0.8 + weather.dust * 0.4).clamp(0.0, 1.0);
    let _ = world.insert_one(entity, state);
    frame
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene() -> SceneWorld {
        let mut world = SceneWorld::new();
        world.spawn((Environment::daylight(),));
        world
    }

    fn weather(world: &SceneWorld) -> Weather {
        world
            .query::<&Environment>()
            .iter()
            .next()
            .map(|e| e.weather)
            .unwrap()
    }

    #[test]
    fn the_weather_fades_to_its_target() {
        let mut world = scene();
        let storm = Weather::preset("storm").unwrap();
        set_weather(&mut world, storm, 10.0);
        for _ in 0..5 {
            step_weather(&mut world, 1.0);
        }
        let half = weather(&world);
        assert!((half.rain - 0.5).abs() < 0.05, "{}", half.rain);
        let status = weather_status(&world).unwrap();
        assert_eq!(status.preset(), Some("storm"));
        assert!((status.fade_left - 5.0).abs() < 1e-3);
        for _ in 0..6 {
            step_weather(&mut world, 1.0);
        }
        assert!((weather(&world).rain - 1.0).abs() < 1e-5);
        assert!(weather_status(&world).unwrap().fade_left <= 0.0);
    }

    #[test]
    fn setting_weather_at_once_shows_it_straight_away_and_makes_an_environment() {
        let mut world = SceneWorld::new();
        set_weather(&mut world, Weather::preset("snow").unwrap(), 0.0);
        assert!((weather(&world).snow - 0.7).abs() < 1e-6);
        let frame = step_weather(&mut world, 0.1);
        assert!(frame.rain.abs() < 1e-6);
        assert!((weather(&world).snow_cover - 0.8).abs() < 1e-6);
    }

    #[test]
    fn edits_to_the_environment_win_over_the_fade() {
        let mut world = scene();
        set_weather(&mut world, Weather::preset("rain").unwrap(), 10.0);
        step_weather(&mut world, 1.0);
        for env in &mut world.query::<&mut Environment>() {
            env.weather = Weather::preset("fog").unwrap();
        }
        step_weather(&mut world, 1.0);
        let now = weather(&world);
        assert!(now.rain.abs() < 1e-6 && (now.haze - 0.8).abs() < 1e-6);
    }

    #[test]
    fn a_field_set_from_outside_keeps_the_rest_fading() {
        let mut world = scene();
        set_weather(&mut world, Weather::preset("storm").unwrap(), 10.0);
        for _ in 0..5 {
            step_weather(&mut world, 1.0);
        }
        for env in &mut world.query::<&mut Environment>() {
            env.weather.wetness = 0.1;
        }
        step_weather(&mut world, 1.0);
        let now = weather(&world);
        assert!((now.wetness - 0.1).abs() < 1e-6, "{}", now.wetness);
        assert!(
            now.rain > 0.5 && now.rain < 1.0,
            "still fading: {}",
            now.rain
        );
        for _ in 0..10 {
            step_weather(&mut world, 1.0);
        }
        let there = weather(&world);
        assert!((there.rain - 1.0).abs() < 1e-6 && (there.wetness - 0.1).abs() < 1e-6);
    }

    #[test]
    fn storms_strike_and_flash_and_gusts_vary_the_wind() {
        let mut world = scene();
        set_weather(&mut world, Weather::preset("storm").unwrap(), 0.0);
        let mut strikes = Vec::new();
        let mut brightest: f32 = 0.0;
        let mut gusts = Vec::new();
        for _ in 0..(60 * 60) {
            let frame = step_weather(&mut world, 1.0 / 60.0);
            strikes.extend(frame.strikes);
            let w = weather(&world);
            brightest = brightest.max(w.flash);
            gusts.push(w.gust);
            assert!((0.2..=1.0).contains(&frame.wind) || frame.wind < 0.2);
        }
        assert!(strikes.len() >= 3, "{} strikes in a minute", strikes.len());
        assert!(brightest > 0.3);
        for s in &strikes {
            assert!((60.0..=400.0).contains(&s.distance));
            assert!((s.delay - s.distance / 343.0).abs() < 1e-4);
        }
        let (lo, hi) = gusts
            .iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), g| (lo.min(*g), hi.max(*g)));
        assert!(hi - lo > 0.3, "gusts {lo}..{hi}");
        assert_eq!(
            weather_status(&world).unwrap().strikes,
            strikes.len() as u64
        );
        // Clear skies: no strikes, a steady wind.
        set_weather(&mut world, Weather::default(), 0.0);
        let before = weather_status(&world).unwrap().strikes;
        for _ in 0..600 {
            assert_eq!(step_weather(&mut world, 0.1).strikes, Vec::new());
        }
        assert_eq!(weather_status(&world).unwrap().strikes, before);
        assert!((weather(&world).gust - 1.0).abs() < 1e-6);
    }

    #[test]
    fn an_editors_view_sees_strikes_around_its_own_eye() {
        let mut world = scene();
        set_weather(&mut world, Weather::preset("storm").unwrap(), 0.0);
        let eye = Vec3::new(5_000.0, 10.0, -3_000.0);
        let mut struck = false;
        for _ in 0..(60 * 60) {
            if !step_weather_around(&mut world, 1.0 / 60.0, eye)
                .strikes
                .is_empty()
            {
                let w = weather(&world);
                let d = Vec3::new(w.strike[0] - eye.x, 0.0, w.strike[1] - eye.z).length();
                assert!((59.0..=401.0).contains(&d), "{d} m from the eye");
                struck = true;
            }
        }
        assert!(struck);
    }

    #[test]
    fn remote_weather_follows_what_its_told_and_nothing_else() {
        let mut server = scene();
        let mut client = scene();
        set_weather(&mut server, Weather::preset("storm").unwrap(), 8.0);
        for _ in 0..3 {
            step_weather(&mut server, 1.0);
        }
        set_weather_remote(&mut client, true);
        assert!(weather_is_remote(&client));
        apply_weather_sync(&mut client, &weather_sync(&server).unwrap());
        let (s, c) = (
            weather_status(&server).unwrap(),
            weather_status(&client).unwrap(),
        );
        assert_eq!(c.target, s.target);
        assert!((c.fade_left - s.fade_left).abs() < 1e-5);
        assert!(
            (c.current.rain - s.current.rain).abs() < 1e-5,
            "shown at once"
        );
        // Changes here don't take: set_weather, scripts editing the
        // Environment, and its own lightning.
        assert!(!set_weather(&mut client, Weather::default(), 0.0));
        for env in &mut client.query::<&mut Environment>() {
            env.weather.rain = 0.0;
        }
        for _ in 0..(60 * 30) {
            assert_eq!(step_weather(&mut client, 1.0 / 60.0).strikes, Vec::new());
        }
        let c = weather_status(&client).unwrap();
        assert!((c.current.rain - 1.0).abs() < 1e-5 && c.strikes == 0);
        // A strike it's told about flashes and thunders at that distance.
        strike_remote(&mut client, 0.5, 120.0, 7.0);
        let frame = step_weather(&mut client, 1.0 / 60.0);
        assert_eq!(frame.strikes.len(), 1);
        assert!((frame.strikes[0].delay - 120.0 / 343.0).abs() < 1e-5);
        assert_eq!(last_strike(&client), Some((1, [0.5, 120.0, 7.0])));
        assert!(weather(&client).flash > 0.3);
        // Its own again.
        set_weather_remote(&mut client, false);
        assert!(set_weather(&mut client, Weather::default(), 0.0));
    }

    #[test]
    fn weather_is_built_from_a_preset_and_fields() {
        let w = weather_with(
            Weather::default(),
            Some("Rain"),
            &[
                ("wetness".into(), vec![0.2]),
                ("haze_color".into(), vec![1.0, 0.0, 0.0]),
            ],
        )
        .unwrap();
        assert!((w.rain - 0.6).abs() < 1e-6 && (w.wetness - 0.2).abs() < 1e-6);
        assert_eq!(w.haze_color, [1.0, 0.0, 0.0]);
        let kept = weather_with(w, None, &[("rain".into(), vec![1.0])]).unwrap();
        assert!((kept.rain - 1.0).abs() < 1e-6 && (kept.wetness - 0.2).abs() < 1e-6);
        let err = weather_with(w, Some("hail"), &[]).unwrap_err();
        assert!(err.contains("sandstorm"), "{err}");
        assert!(weather_with(w, None, &[("hail".into(), vec![1.0])]).is_err());
        let fields = weather_fields(&w);
        assert_eq!(fields.len(), automata_renderer::WEATHER_FIELDS.len());
        assert_eq!(fields[0], ("rain", vec![0.6]));
    }

    #[test]
    fn flashes_flicker_and_fade() {
        assert!(flash_at(-1.0).abs() < 1e-6);
        assert!(flash_at(0.0) > 0.9);
        assert!(flash_at(0.13) > flash_at(0.11), "it re-strikes");
        assert!(flash_at(1.5) < 0.02);
    }

    #[test]
    fn fog_volumes_become_world_boxes() {
        let mut world = SceneWorld::new();
        let global = GlobalTransform(glam::Mat4::from_scale_rotation_translation(
            Vec3::splat(2.0),
            glam::Quat::IDENTITY,
            Vec3::new(1.0, 0.0, 0.0),
        ));
        world.spawn((FogVolume::default(), global));
        world.spawn((
            FogVolume {
                enabled: false,
                ..FogVolume::default()
            },
            global,
        ));
        let mut draw = automata_renderer::DrawList::new();
        record_fog_volumes(&world, &mut draw);
        let b = FogVolume::default().world_box(&global);
        assert_eq!(b.min, [-9.0, -3.0, -10.0]);
        assert_eq!(b.max, [11.0, 3.0, 10.0]);
        let text = ron::to_string(&FogVolume::default()).unwrap();
        let back: FogVolume = ron::from_str(&text).unwrap();
        assert_eq!(back, FogVolume::default());
    }
}
