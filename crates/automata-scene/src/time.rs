//! Game time: a world time scale, short freezes, and entities that keep
//! their own pace.
//!
//! A [`GameClock`] turns each frame's real seconds into game seconds: the
//! world's **scale** (0.2 is slow motion, 0 stops the game, 2 runs it
//! twice as fast) times what's left after any **freeze**
//! ([`GameClock::freeze`]: a hit-stop, a photo mode, a dramatic pause).
//! Freezes count down in real seconds, so a 0.05 s freeze is 0.05 s on
//! the wall whatever the scale. Game loops tick the clock once a frame and
//! hand the game seconds to animation, particles, cutscenes, weather and
//! physics.
//!
//! A [`TimeScale`] on an entity leaves it out: its animation, sprite and
//! particles run at its own scale of real time (`1.0`: full speed while
//! the world is in slow motion or frozen). [`begin_entity_time`] gives
//! each one its step for the frame, and [`local_dt`] picks it.

use crate::SceneWorld;

/// The largest world (or entity) time scale: fast-forward up to 20×.
pub const MAX_TIME_SCALE: f32 = 20.0;

/// The longest freeze, in real seconds.
pub const MAX_FREEZE: f32 = 60.0;

/// The world's game clock over real time: a scale and a freeze. Each
/// frame's real seconds go to a running freeze first; the rest run at the
/// scale.
///
/// ```
/// use automata_scene::GameClock;
///
/// let mut clock = GameClock::default();
/// clock.set_scale(0.5);
/// assert_eq!(clock.tick(0.1), 0.05);
/// clock.freeze(0.15);
/// assert_eq!(clock.tick(0.1), 0.0); // frozen all frame
/// assert!((clock.tick(0.1) - 0.025).abs() < 1e-6); // the last 0.05 s at half speed
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GameClock {
    scale: f32,
    freeze: f32,
    last: ClockTick,
}

impl Default for GameClock {
    fn default() -> Self {
        Self {
            scale: 1.0,
            freeze: 0.0,
            last: ClockTick::default(),
        }
    }
}

/// One frame of a [`GameClock`]: the real seconds that passed and the game
/// seconds they made.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ClockTick {
    /// Real seconds.
    pub real: f32,
    /// Game seconds (scaled, minus any freeze).
    pub game: f32,
}

impl ClockTick {
    /// Game seconds per real second this frame (1 before any frame).
    #[must_use]
    pub fn ratio(&self) -> f32 {
        if self.real > 0.0 {
            self.game / self.real
        } else if self.game == 0.0 && self.real == 0.0 {
            1.0
        } else {
            0.0
        }
    }
}

/// A finite, clamped time scale; None for NaN or infinities.
fn clean_scale(scale: f32) -> Option<f32> {
    scale.is_finite().then(|| scale.clamp(0.0, MAX_TIME_SCALE))
}

impl GameClock {
    /// The world's time scale (1 is normal speed).
    #[must_use]
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Sets the world's time scale: 0 stops the game, 0.2 is slow motion,
    /// 2 is twice as fast (clamped to 0 to [`MAX_TIME_SCALE`]; NaN is
    /// ignored).
    pub fn set_scale(&mut self, scale: f32) {
        if let Some(scale) = clean_scale(scale) {
            self.scale = scale;
        }
    }

    /// Stops game time for `seconds` of real time (at most
    /// [`MAX_FREEZE`]). A freeze already running keeps the longer of the
    /// two, so impacts that land together don't add up. 0 does nothing;
    /// see [`Self::unfreeze`] to end one early.
    pub fn freeze(&mut self, seconds: f32) {
        if seconds.is_finite() && seconds > 0.0 {
            self.freeze = self.freeze.max(seconds.min(MAX_FREEZE));
        }
    }

    /// Ends a freeze now.
    pub fn unfreeze(&mut self) {
        self.freeze = 0.0;
    }

    /// Real seconds of freeze left (0 when not frozen).
    #[must_use]
    pub fn frozen_for(&self) -> f32 {
        self.freeze
    }

    /// Whether a freeze is running.
    #[must_use]
    pub fn is_frozen(&self) -> bool {
        self.freeze > 0.0
    }

    /// The game seconds `real` seconds would make now, without ticking.
    #[must_use]
    pub fn peek(&self, real: f32) -> f32 {
        let real = if real.is_finite() { real.max(0.0) } else { 0.0 };
        (real - real.min(self.freeze)) * self.scale
    }

    /// Ticks the clock by a frame of `real` seconds and returns its game
    /// seconds: a freeze uses up its share of the frame first, and the
    /// rest runs at the scale.
    pub fn tick(&mut self, real: f32) -> f32 {
        let real = if real.is_finite() { real.max(0.0) } else { 0.0 };
        let game = self.peek(real);
        self.freeze = (self.freeze - real).max(0.0);
        self.last = ClockTick { real, game };
        game
    }

    /// The last [`Self::tick`].
    #[must_use]
    pub fn last(&self) -> ClockTick {
        self.last
    }

    /// Back to normal speed, unfrozen (a run starting over).
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// An entity that keeps its own pace of real time, left out of the
/// world's time scale and freezes: `TimeScale::new(1.0)` runs it at full
/// speed while the world is in slow motion. Its animation, sprite and
/// particles follow it, and its scripts' `ctx.time.delta`. Physics bodies
/// stay on the world's clock. Not saved with the scene (scripts and games
/// set it while running).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeScale {
    /// Its own scale of real time (clamped like the world's).
    pub scale: f32,
    step: f32,
}

impl TimeScale {
    /// An entity running at `scale` × real time (1: full speed).
    #[must_use]
    pub fn new(scale: f32) -> Self {
        Self {
            scale: clean_scale(scale).unwrap_or(1.0),
            step: f32::NAN,
        }
    }

    /// Its step this frame (from [`begin_entity_time`]), or `world_dt`
    /// before the first.
    #[must_use]
    pub fn step(&self, world_dt: f32) -> f32 {
        if self.step.is_finite() {
            self.step
        } else {
            world_dt
        }
    }
}

/// Gives every [`TimeScale`] its step for a frame of `real` seconds. Game
/// loops call it once a frame, before animating.
pub fn begin_entity_time(world: &mut SceneWorld, real: f32) {
    let real = if real.is_finite() { real.max(0.0) } else { 0.0 };
    for ts in world.query_mut::<&mut TimeScale>() {
        ts.step = real * clean_scale(ts.scale).unwrap_or(1.0);
    }
}

/// An entity's seconds this frame: its [`TimeScale`]'s step, else the
/// world's game seconds `dt`.
#[must_use]
pub fn local_dt(ts: Option<&TimeScale>, dt: f32) -> f32 {
    ts.map_or(dt, |t| t.step(dt))
}

/// Whether any entity keeps its own pace.
#[must_use]
pub fn has_time_scales(world: &SceneWorld) -> bool {
    world.query::<&TimeScale>().iter().next().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_freeze_takes_its_share_of_a_frame_then_the_scale_runs() {
        let mut clock = GameClock::default();
        assert_eq!(clock.last().ratio(), 1.0);
        assert_eq!(clock.tick(0.1), 0.1);
        clock.freeze(0.25);
        clock.freeze(0.05); // the longer one stays
        assert_eq!(clock.tick(0.1), 0.0);
        assert_eq!(clock.tick(0.1), 0.0);
        assert!(clock.is_frozen());
        assert!((clock.tick(0.1) - 0.05).abs() < 1e-6);
        assert!(!clock.is_frozen());
        clock.set_scale(f32::NAN);
        clock.set_scale(-3.0);
        assert_eq!(clock.scale(), 0.0);
        assert_eq!(clock.tick(0.1), 0.0);
        assert_eq!(clock.last().ratio(), 0.0);
        clock.set_scale(1000.0);
        assert_eq!(clock.scale(), MAX_TIME_SCALE);
        clock.freeze(1e9);
        assert_eq!(clock.frozen_for(), MAX_FREEZE);
        clock.reset();
        assert_eq!(clock, GameClock::default());
    }

    #[test]
    fn entities_left_out_step_on_real_time() {
        let mut world = SceneWorld::new();
        let fast = world.spawn((TimeScale::new(1.0),));
        let slow = world.spawn((TimeScale::new(0.5),));
        let plain = world.spawn(());
        assert!(has_time_scales(&world));
        let get = |w: &SceneWorld, e| local_dt(w.get::<&TimeScale>(e).ok().as_deref(), 0.0);
        assert_eq!(get(&world, fast), 0.0); // no frame yet: the world's
        begin_entity_time(&mut world, 0.2);
        assert_eq!(get(&world, fast), 0.2);
        assert_eq!(get(&world, slow), 0.1);
        assert_eq!(get(&world, plain), 0.0);
    }
}
