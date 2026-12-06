//! Weather: rain, snow, dust, wet and snowy surfaces, haze, gusts and
//! lightning, as one [`Weather`] block on the [`crate::Environment`].
//!
//! The renderer draws what the block says: precipitation falls in a box
//! around the camera (positions worked out in the vertex shader from a
//! seed and the time, so nothing is simulated), the standard material gets
//! wet or snowy where the sky reaches it, and the haze, dimming and
//! lightning flash fold into the frame's look ([`Environment::weathered`]).
//! Blending between weathers over time, gusts and when lightning strikes
//! are the scene's job (`automata_scene::step_weather`), which writes the
//! result into the block each frame.

use crate::Environment;

/// Every weather preset's name, in UI order.
pub const WEATHER_PRESETS: [&str; 7] = [
    "Clear",
    "Rain",
    "Storm",
    "Snow",
    "Sandstorm",
    "Fog",
    "Windy",
];

/// The settings scripts and scene files can set, by name.
pub const WEATHER_FIELDS: [&str; 13] = [
    "rain",
    "snow",
    "dust",
    "wetness",
    "snow_cover",
    "wind",
    "gusts",
    "clouds",
    "haze",
    "haze_color",
    "fog_noise",
    "dim",
    "lightning",
];

/// The most fog volumes a frame shades (the nearest win).
pub const MAX_FOG_VOLUMES: usize = 8;

/// The weather: how much of each thing is happening, `0` (none) to `1`
/// (as much as there is). The default is clear and changes nothing.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Weather {
    /// Rain falling around the camera.
    pub rain: f32,
    /// Snow falling around the camera.
    pub snow: f32,
    /// Dust and sand blowing past along the wind.
    pub dust: f32,
    /// How wet surfaces open to the sky are: darker, glossier, with
    /// puddles on flat ground (and ripples in them while it rains).
    pub wetness: f32,
    /// How much snow covers what faces up and is open to the sky.
    pub snow_cover: f32,
    /// The wind it brings: the scene's wind is at least this strong.
    pub wind: f32,
    /// How gusty the wind is: it rises and falls around its strength.
    pub gusts: f32,
    /// The cloud cover it brings: the sky is at least this overcast.
    pub clouds: f32,
    /// Haze: fog it brings, thickening toward `1` (a whiteout).
    pub haze: f32,
    /// The haze's colour (linear RGB); its brightness follows the scene's
    /// light, so night haze stays dark.
    pub haze_color: [f32; 3],
    /// Banks of fog drifting through the fog on the wind instead of an
    /// even veil.
    pub fog_noise: f32,
    /// How much it darkens the sun and sky (heavy cloud).
    pub dim: f32,
    /// How often lightning strikes (`1` = every few seconds).
    pub lightning: f32,
    /// The lightning flash lighting the scene right now (set each frame by
    /// the scene; not saved).
    #[serde(skip)]
    pub flash: f32,
    /// The gust multiplying the wind right now (set each frame by the
    /// scene; not saved).
    #[serde(skip, default = "one")]
    pub gust: f32,
    /// Where the current lightning bolt comes down: world X and Z, and a
    /// seed for its shape (set by the scene with `flash`; not saved).
    #[serde(skip)]
    pub strike: [f32; 3],
}

fn one() -> f32 {
    1.0
}

impl Default for Weather {
    fn default() -> Self {
        Self {
            rain: 0.0,
            snow: 0.0,
            dust: 0.0,
            wetness: 0.0,
            snow_cover: 0.0,
            wind: 0.0,
            gusts: 0.0,
            clouds: 0.0,
            haze: 0.0,
            haze_color: [0.6, 0.63, 0.67],
            fog_noise: 0.0,
            dim: 0.0,
            lightning: 0.0,
            flash: 0.0,
            gust: 1.0,
            strike: [0.0; 3],
        }
    }
}

impl Weather {
    /// A preset by name (any case): `"clear"`, `"rain"`, `"storm"`,
    /// `"snow"`, `"sandstorm"`, `"fog"` or `"windy"`.
    #[must_use]
    pub fn preset(name: &str) -> Option<Self> {
        let clear = Self::default();
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "clear" => clear,
            "rain" => Self {
                rain: 0.6,
                wetness: 0.8,
                wind: 0.25,
                gusts: 0.3,
                clouds: 0.75,
                haze: 0.25,
                haze_color: [0.5, 0.53, 0.58],
                dim: 0.35,
                ..clear
            },
            "storm" => Self {
                rain: 1.0,
                wetness: 1.0,
                wind: 0.75,
                gusts: 0.8,
                clouds: 1.0,
                haze: 0.45,
                haze_color: [0.32, 0.34, 0.38],
                fog_noise: 0.3,
                dim: 0.6,
                lightning: 0.6,
                ..clear
            },
            "snow" => Self {
                snow: 0.7,
                snow_cover: 0.8,
                wind: 0.15,
                gusts: 0.2,
                clouds: 0.8,
                haze: 0.35,
                haze_color: [0.78, 0.8, 0.84],
                dim: 0.3,
                ..clear
            },
            "sandstorm" => Self {
                dust: 0.9,
                wind: 0.9,
                gusts: 0.7,
                clouds: 0.3,
                haze: 0.7,
                haze_color: [0.74, 0.52, 0.3],
                fog_noise: 0.8,
                dim: 0.4,
                ..clear
            },
            "fog" => Self {
                wetness: 0.15,
                clouds: 0.5,
                haze: 0.8,
                haze_color: [0.62, 0.65, 0.68],
                fog_noise: 0.6,
                dim: 0.2,
                ..clear
            },
            "windy" => Self {
                wind: 0.7,
                gusts: 0.9,
                clouds: 0.4,
                fog_noise: 0.2,
                ..clear
            },
            _ => return None,
        })
    }

    /// The preset this weather is exactly (lowercase), if any.
    #[must_use]
    pub fn preset_name(&self) -> Option<&'static str> {
        let me = self.saved();
        WEATHER_PRESETS
            .iter()
            .find(|n| Self::preset(n).is_some_and(|p| p == me))
            .map(|n| match *n {
                "Clear" => "clear",
                "Rain" => "rain",
                "Storm" => "storm",
                "Snow" => "snow",
                "Sandstorm" => "sandstorm",
                "Fog" => "fog",
                _ => "windy",
            })
    }

    /// Whether it's clear: nothing saved differs from the default (the
    /// flash and gust aside).
    #[must_use]
    pub fn is_clear(&self) -> bool {
        self.saved() == Self::default()
    }

    /// The saved settings only: no flash, no gust.
    #[must_use]
    pub fn saved(&self) -> Self {
        Self {
            flash: 0.0,
            gust: 1.0,
            strike: [0.0; 3],
            ..*self
        }
    }

    /// The weather `t` (0..1) of the way from this to `to`. The flash and
    /// gust come from whichever is nearer.
    #[must_use]
    pub fn lerp(&self, to: &Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let m = |a: f32, b: f32| a + (b - a) * t;
        // A haze colour fades in from nothing rather than from the other
        // weather's colour when that one had no haze.
        let hc = if self.haze <= 0.0 {
            to.haze_color
        } else if to.haze <= 0.0 {
            self.haze_color
        } else {
            [
                m(self.haze_color[0], to.haze_color[0]),
                m(self.haze_color[1], to.haze_color[1]),
                m(self.haze_color[2], to.haze_color[2]),
            ]
        };
        let near = if t < 0.5 { self } else { to };
        Self {
            rain: m(self.rain, to.rain),
            snow: m(self.snow, to.snow),
            dust: m(self.dust, to.dust),
            wetness: m(self.wetness, to.wetness),
            snow_cover: m(self.snow_cover, to.snow_cover),
            wind: m(self.wind, to.wind),
            gusts: m(self.gusts, to.gusts),
            clouds: m(self.clouds, to.clouds),
            haze: m(self.haze, to.haze),
            haze_color: hc,
            fog_noise: m(self.fog_noise, to.fog_noise),
            dim: m(self.dim, to.dim),
            lightning: m(self.lightning, to.lightning),
            flash: near.flash,
            gust: near.gust,
            strike: near.strike,
        }
    }

    /// Sets a field by name (see [`WEATHER_FIELDS`]): one number, or three
    /// for `haze_color`. Values are clamped to their ranges.
    ///
    /// # Errors
    ///
    /// An unknown name or the wrong number of values.
    pub fn set_field(&mut self, name: &str, values: &[f32]) -> Result<(), String> {
        let one = || match values {
            [v] if v.is_finite() => Ok(v.clamp(0.0, 1.0)),
            _ => Err(format!("weather {name} wants one number")),
        };
        match name {
            "rain" => self.rain = one()?,
            "snow" => self.snow = one()?,
            "dust" => self.dust = one()?,
            "wetness" => self.wetness = one()?,
            "snow_cover" => self.snow_cover = one()?,
            "wind" => self.wind = one()?,
            "gusts" => self.gusts = one()?,
            "clouds" => self.clouds = one()?,
            "haze" => self.haze = one()?,
            "fog_noise" => self.fog_noise = one()?,
            "dim" => self.dim = one()?,
            "lightning" => self.lightning = one()?,
            "haze_color" => match values {
                [r, g, b] if [r, g, b].iter().all(|c| c.is_finite()) => {
                    self.haze_color = [r.clamp(0.0, 4.0), g.clamp(0.0, 4.0), b.clamp(0.0, 4.0)];
                }
                _ => return Err("weather haze_color wants three numbers (r, g, b)".into()),
            },
            _ => {
                return Err(format!(
                    "weather has no field {name:?}; it has {}",
                    WEATHER_FIELDS.join(", ")
                ))
            }
        }
        Ok(())
    }

    /// A field by name (see [`WEATHER_FIELDS`]): one number, or three for
    /// `haze_color`; `None` for an unknown name.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<Vec<f32>> {
        Some(match name {
            "rain" => vec![self.rain],
            "snow" => vec![self.snow],
            "dust" => vec![self.dust],
            "wetness" => vec![self.wetness],
            "snow_cover" => vec![self.snow_cover],
            "wind" => vec![self.wind],
            "gusts" => vec![self.gusts],
            "clouds" => vec![self.clouds],
            "haze" => vec![self.haze],
            "haze_color" => self.haze_color.to_vec(),
            "fog_noise" => vec![self.fog_noise],
            "dim" => vec![self.dim],
            "lightning" => vec![self.lightning],
            _ => return None,
        })
    }

    /// Whether anything falls from the sky.
    #[must_use]
    pub fn precipitates(&self) -> bool {
        self.rain > 0.0 || self.snow > 0.0 || self.dust > 0.0
    }

    /// Whether surfaces need to know what the sky reaches (wet, snowy or
    /// something falling).
    #[must_use]
    pub fn needs_sky_map(&self) -> bool {
        self.rain > 0.0 || self.snow > 0.0 || self.wetness > 0.0 || self.snow_cover > 0.0
    }
}

/// A box of fog placed in the scene (a misty hollow, steam over a pool, a
/// smoky room): world-space bounds, how thick it is and its colour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogVolume {
    /// The box's lower corner (world).
    pub min: [f32; 3],
    /// The box's upper corner (world).
    pub max: [f32; 3],
    /// Fog per metre inside it (`0.2` hides things about 15 m in).
    pub density: f32,
    /// Its colour (linear RGB); lit by the scene's ambient light.
    pub color: [f32; 3],
    /// How much it thins toward its top: `0` even, `1` gone at the top.
    pub falloff: f32,
}

impl FogVolume {
    /// The packed form the shaders read: three vec4s.
    #[must_use]
    pub(crate) fn packed(&self) -> [[f32; 4]; 3] {
        let [x0, y0, z0] = self.min;
        let [x1, y1, z1] = self.max;
        let [r, g, b] = self.color;
        [
            [
                x0.min(x1),
                y0.min(y1),
                z0.min(z1),
                self.density.clamp(0.0, 10.0),
            ],
            [
                x0.max(x1),
                y0.max(y1),
                z0.max(z1),
                self.falloff.clamp(0.0, 1.0),
            ],
            [r.max(0.0), g.max(0.0), b.max(0.0), 0.0],
        ]
    }

    /// How far the box's nearest point is from `eye`.
    #[must_use]
    pub(crate) fn distance(&self, eye: glam::Vec3) -> f32 {
        let lo = glam::Vec3::from(self.min).min(glam::Vec3::from(self.max));
        let hi = glam::Vec3::from(self.min).max(glam::Vec3::from(self.max));
        eye.clamp(lo, hi).distance(eye)
    }
}

/// What the lit shaders know of a frame's weather (`weather`,
/// `weather_sky`, `weather_params` and `fog_volumes` in common.wgsl).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WeatherView {
    pub weather: [f32; 4],
    pub sky: [f32; 16],
    pub params: [f32; 4],
    pub fog_volumes: [[f32; 4]; MAX_FOG_VOLUMES * 3],
}

impl Default for WeatherView {
    fn default() -> Self {
        Self {
            weather: [0.0; 4],
            sky: glam::Mat4::IDENTITY.to_cols_array(),
            params: [-1.0, 0.0, 0.0, 0.0],
            fog_volumes: [[0.0; 4]; MAX_FOG_VOLUMES * 3],
        }
    }
}

impl WeatherView {
    /// `weather`'s surface wetness, snow, rain and fog banks; the sky map
    /// (`(layer, world to map)`) when one is drawn; and the fog volumes
    /// nearest `eye` (the first [`MAX_FOG_VOLUMES`]), farthest first so
    /// nearer ones cover them.
    #[allow(clippy::cast_precision_loss)]
    pub(crate) fn new(
        weather: &Weather,
        sky: Option<(u32, glam::Mat4)>,
        volumes: &[FogVolume],
        eye: glam::Vec3,
    ) -> Self {
        let mut view = Self {
            weather: [
                weather.wetness.clamp(0.0, 1.0),
                weather.snow_cover.clamp(0.0, 1.0),
                weather.rain.clamp(0.0, 1.0),
                weather.fog_noise.clamp(0.0, 1.0),
            ],
            ..Self::default()
        };
        if let Some((layer, map)) = sky {
            view.sky = map.to_cols_array();
            view.params[0] = layer as f32;
            view.params[2] = SKY_MAP_BIAS;
        }
        let mut near: Vec<&FogVolume> = volumes.iter().filter(|v| v.density > 0.0).collect();
        near.sort_by(|a, b| a.distance(eye).total_cmp(&b.distance(eye)));
        near.truncate(MAX_FOG_VOLUMES);
        near.reverse();
        for (i, v) in near.iter().enumerate() {
            view.fog_volumes[i * 3..i * 3 + 3].copy_from_slice(&v.packed());
        }
        view.params[1] = near.len() as f32;
        view
    }
}

/// How far the sky map reaches each way from its centre (m).
pub(crate) const SKY_MAP_REACH: f32 = 40.0;
/// How far above and below its centre the sky map sees (m).
pub(crate) const SKY_MAP_HEIGHT: f32 = 80.0;
/// The sky map's depth bias: about 15 cm, in its depth units.
const SKY_MAP_BIAS: f32 = 0.15 / (SKY_MAP_HEIGHT * 2.0);

/// The sky map's world-to-map transform: straight down onto a square
/// [`SKY_MAP_REACH`] each way round `center`.
pub(crate) fn sky_map_view_proj(center: glam::Vec3) -> glam::Mat4 {
    let top = center + glam::Vec3::Y * SKY_MAP_HEIGHT;
    let view = glam::camera::rh::view::look_at_mat4(top, center, glam::Vec3::NEG_Z);
    let r = SKY_MAP_REACH;
    glam::camera::rh::proj::directx::orthographic(-r, r, -r, r, 0.0, SKY_MAP_HEIGHT * 2.0) * view
}

/// Whether a sky map drawn round `drawn` (at `drawn_at` seconds) needs
/// drawing again for a camera at `eye` at `now`: the camera has moved a
/// quarter of its reach, or a couple of seconds have passed (things move).
pub(crate) fn sky_map_stale(drawn: glam::Vec3, drawn_at: f32, eye: glam::Vec3, now: f32) -> bool {
    let d = eye - drawn;
    glam::Vec2::new(d.x, d.z).length() > SKY_MAP_REACH * 0.25
        || d.y.abs() > SKY_MAP_HEIGHT * 0.25
        || now < drawn_at
        || now - drawn_at > 2.0
}

/// Rec. 709 luma.
fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

impl Environment {
    /// The wind's strength right now, `0..1`: the scene's own or the
    /// weather's, whichever is stronger, times the current gust.
    #[must_use]
    pub fn wind_strength(&self) -> f32 {
        (self.wind.max(self.weather.wind) * self.weather.gust.max(0.0)).clamp(0.0, 1.0)
    }

    /// This look with its weather folded in: the weather's clouds and
    /// haze (fog that follows the scene's brightness), its dimming of the
    /// sky and sun glow, and the lightning flash. Clear weather changes
    /// nothing. The weather block itself is kept (the renderer draws the
    /// rain and wet surfaces from it).
    #[must_use]
    pub fn weathered(&self) -> Self {
        let w = &self.weather;
        let mut e = *self;
        e.clouds = e.clouds.max(w.clouds);
        if w.haze > 0.0 {
            let h = w.haze.clamp(0.0, 1.0);
            // Its brightness follows the scene's light; its hue is the haze's.
            let fog_level = if self.fog { luma(self.fog_color) } else { 0.0 };
            let level = luma(self.background).max(fog_level).clamp(0.005, 1.2);
            let hue = luma(w.haze_color).max(0.02);
            let haze = w.haze_color.map(|c| (c / hue * level).min(2.0));
            let base_density = if self.fog { self.fog_density } else { 0.0 };
            let base_color = if self.fog { self.fog_color } else { haze };
            e.fog = true;
            e.fog_density = base_density + 0.01 * h + 0.09 * h * h;
            let k = (h * 1.6).min(1.0);
            e.fog_color = [0, 1, 2].map(|i| base_color[i] + (haze[i] - base_color[i]) * k);
            e.fog_start = if self.fog {
                self.fog_start * (1.0 - h)
            } else {
                0.0
            };
            // Haze lies everywhere, not just low down.
            e.fog_falloff = self.fog_falloff * (1.0 - h);
            e.background =
                [0, 1, 2].map(|i| e.background[i] + (haze[i] - e.background[i]) * k * 0.6);
        }
        if w.dim > 0.0 {
            let d = w.dim.clamp(0.0, 1.0);
            let grey = |c: [f32; 3], keep: f32| {
                let l = luma(c);
                c.map(|v| (l + (v - l) * (1.0 - d * 0.7)) * keep)
            };
            e.sky_color = grey(e.sky_color, 1.0 - 0.45 * d);
            e.ground_color = grey(e.ground_color, 1.0 - 0.45 * d);
            e.zenith_color = grey(e.zenith_color, 1.0 - 0.5 * d);
            e.background = grey(e.background, 1.0 - 0.35 * d);
            e.sun_glow *= 1.0 - d;
            e.lens_flare *= 1.0 - d;
            e.god_rays *= 1.0 - d;
            e.fog_sun *= 1.0 - d;
        }
        if w.flash > 0.0 {
            let f = w.flash.clamp(0.0, 2.0);
            let add =
                |c: [f32; 3], k: [f32; 3]| [c[0] + k[0] * f, c[1] + k[1] * f, c[2] + k[2] * f];
            e.sky_color = add(e.sky_color, [2.2, 2.3, 2.8]);
            e.ground_color = add(e.ground_color, [0.5, 0.52, 0.6]);
            e.background = add(e.background, [0.5, 0.52, 0.65]);
            e.zenith_color = add(e.zenith_color, [0.4, 0.42, 0.55]);
            if e.fog {
                e.fog_color = add(e.fog_color, [0.35, 0.37, 0.45]);
            }
        }
        e
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_named_distinct_and_clear_changes_nothing() {
        assert_eq!(Weather::preset("CLEAR"), Some(Weather::default()));
        assert!(Weather::preset("hail").is_none());
        for name in WEATHER_PRESETS {
            let w = Weather::preset(name).unwrap();
            assert_eq!(
                w.preset_name(),
                Some(name.to_lowercase().as_str()),
                "{name}"
            );
            assert_eq!(w.is_clear(), name == "Clear", "{name}");
        }
        let env = Environment::daylight();
        assert_eq!(env.weathered(), env, "clear weather changes nothing");
    }

    #[test]
    fn weather_blends_and_changes_by_name() {
        let rain = Weather::preset("rain").unwrap();
        let storm = Weather::preset("storm").unwrap();
        let half = rain.lerp(&storm, 0.5);
        assert!((half.rain - 0.8).abs() < 1e-5);
        assert_eq!(rain.lerp(&storm, 0.0), rain);
        assert_eq!(rain.lerp(&storm, 1.0), storm);
        assert!(half.preset_name().is_none());
        // Haze fading in from clear takes the new colour straight away.
        let fog = Weather::preset("fog").unwrap();
        assert_eq!(
            Weather::default().lerp(&fog, 0.1).haze_color,
            fog.haze_color
        );
        let mut w = Weather::default();
        w.set_field("rain", &[2.0]).unwrap();
        assert!((w.rain - 1.0).abs() < 1e-6, "clamped");
        w.set_field("haze_color", &[0.1, 0.2, 0.3]).unwrap();
        assert_eq!(w.field("haze_color"), Some(vec![0.1, 0.2, 0.3]));
        assert!(w.set_field("hail", &[1.0]).is_err());
        assert!(w.set_field("rain", &[1.0, 2.0]).is_err());
        assert!(w.set_field("haze_color", &[1.0]).is_err());
        for name in WEATHER_FIELDS {
            let v = w.field(name).unwrap();
            let mut copy = w;
            copy.set_field(name, &v).unwrap();
            assert_eq!(copy, w, "{name}");
        }
    }

    #[test]
    fn weather_folds_into_the_look() {
        let base = Environment {
            wind: 0.2,
            ..Environment::daylight()
        };
        let storm = Environment {
            weather: Weather::preset("storm").unwrap(),
            ..base
        };
        let e = storm.weathered();
        assert!(
            e.fog && e.fog_density > base.fog_density * 2.0,
            "haze thickens the fog"
        );
        assert!((e.clouds - 1.0).abs() < 1e-6);
        assert!(luma(e.sky_color) < luma(base.sky_color), "darker");
        assert!(e.god_rays < base.god_rays);
        assert!(
            (storm.wind_strength() - 0.75).abs() < 1e-6,
            "the stronger wind"
        );
        // A gust and a flash.
        let mut gusty = storm;
        gusty.weather.gust = 1.2;
        assert!((gusty.wind_strength() - 0.9).abs() < 1e-5);
        gusty.weather.flash = 1.0;
        assert!(luma(gusty.weathered().sky_color) > luma(e.sky_color) + 1.0);
        // Night haze stays dark.
        let night = Environment {
            weather: Weather::preset("fog").unwrap(),
            ..Environment::night()
        };
        assert!(luma(night.weathered().fog_color) < 0.05);
    }

    #[test]
    fn scenes_save_weather_only_when_it_isnt_clear() {
        let text = ron::to_string(&Environment::daylight()).unwrap();
        assert!(!text.contains("weather"), "{text}");
        let rainy = Environment {
            weather: Weather::preset("rain").unwrap(),
            ..Environment::daylight()
        };
        let text = ron::to_string(&rainy).unwrap();
        assert!(text.contains("weather"));
        let back: Environment = ron::from_str(&text).unwrap();
        assert_eq!(back, rainy);
        let partial: Environment = ron::from_str("(weather: (rain: 0.5))").unwrap();
        assert!((partial.weather.rain - 0.5).abs() < 1e-6);
        assert!(
            (partial.weather.gust - 1.0).abs() < 1e-6,
            "gust defaults to 1"
        );
        assert_eq!(partial.weather.haze_color, Weather::default().haze_color);
    }

    #[test]
    fn the_sky_map_looks_straight_down_and_redraws_when_the_camera_moves_far() {
        let c = glam::Vec3::new(10.0, 2.0, -5.0);
        let m = sky_map_view_proj(c);
        let at = |p: glam::Vec3| m.project_point3(p);
        let mid = at(c);
        assert!(mid.x.abs() < 1e-4 && mid.y.abs() < 1e-4, "{mid}");
        assert!(at(c + glam::Vec3::Y).z < mid.z, "higher is nearer the sky");
        assert!((at(c + glam::Vec3::X * SKY_MAP_REACH).x - 1.0).abs() < 1e-4);
        assert!(!sky_map_stale(c, 1.0, c + glam::Vec3::X, 2.0));
        assert!(sky_map_stale(c, 1.0, c + glam::Vec3::X * 20.0, 2.0));
        assert!(sky_map_stale(c, 1.0, c, 3.5));
        assert!(sky_map_stale(c, 5.0, c, 1.0), "the clock went back");
        let view = WeatherView::new(&Weather::preset("storm").unwrap(), Some((2, m)), &[], c);
        assert!((view.params[0] - 2.0).abs() < 1e-6 && view.params[2] > 0.0);
        assert!((view.weather[0] - 1.0).abs() < 1e-6);
        assert!(
            (WeatherView::default().params[0] + 1.0).abs() < 1e-6,
            "no map"
        );
    }

    #[test]
    fn the_nearest_fog_volumes_go_in_farthest_first() {
        let at = |x: f32| FogVolume {
            min: [x, 0.0, 0.0],
            max: [x + 1.0, 1.0, 1.0],
            density: 0.5,
            color: [1.0; 3],
            falloff: 0.0,
        };
        let volumes: Vec<FogVolume> = (0..12).map(|i| at(i as f32 * 10.0)).collect();
        let view = WeatherView::new(&Weather::default(), None, &volumes, glam::Vec3::ZERO);
        assert!((view.params[1] - 8.0).abs() < 1e-6);
        assert!(
            (view.fog_volumes[0][0] - 70.0).abs() < 1e-6,
            "the farthest kept first"
        );
        assert!(view.fog_volumes[21][0].abs() < 1e-6, "the nearest last");
    }

    #[test]
    fn fog_volumes_pack_their_corners_in_order() {
        let v = FogVolume {
            min: [2.0, 0.0, 2.0],
            max: [-2.0, 3.0, -2.0],
            density: 0.3,
            color: [0.5; 3],
            falloff: 2.0,
        };
        let p = v.packed();
        assert_eq!(p[0], [-2.0, 0.0, -2.0, 0.3]);
        assert_eq!(p[1], [2.0, 3.0, 2.0, 1.0]);
        assert!(v.distance(glam::Vec3::ZERO) < 1e-6, "inside");
        assert!((v.distance(glam::Vec3::new(0.0, 5.0, 0.0)) - 2.0).abs() < 1e-5);
    }
}
