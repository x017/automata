//! Editable numbers of an Environment's weather (rain, snow, wetness,
//! haze ...), and its presets.
//!
//! They hang off [`crate::fields`] as [`Field::Weather`], so the Graphics
//! tab, the Inspector, scrubbing and typed edits treat them like every
//! other number. Each is 0 to 1 (see [`automata_renderer::Weather`]).
//!
//! [`Field::Weather`]: crate::fields::Field::Weather

#![forbid(unsafe_code)]

use automata_core::EntityData;
use automata_renderer::Weather;

/// One number of the weather.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WeatherField {
    /// Rain falling.
    Rain,
    /// Snow falling.
    Snow,
    /// Dust and sand blowing.
    Dust,
    /// Wet ground: darker, glossier, puddles on the flat.
    Wetness,
    /// Snow lying on what faces up.
    SnowCover,
    /// The wind the weather brings (the scene's is at least this).
    Wind,
    /// How much the wind gusts.
    Gusts,
    /// The cloud cover it brings.
    Clouds,
    /// Haze thickening the air.
    Haze,
    /// The haze's colour, channel 0..3.
    HazeColor(u8),
    /// Fog banks drifting on the wind.
    FogBanks,
    /// How much it darkens the sun and sky.
    Dim,
    /// How often lightning strikes.
    Lightning,
}

impl WeatherField {
    /// Every number but the haze colour, in the rows' order, with its
    /// label.
    pub const AMOUNTS: [(WeatherField, &'static str); 12] = [
        (WeatherField::Rain, "Rain"),
        (WeatherField::Snow, "Snow"),
        (WeatherField::Dust, "Dust"),
        (WeatherField::Wetness, "Wetness"),
        (WeatherField::SnowCover, "Snow Cover"),
        (WeatherField::Wind, "Storm Wind"),
        (WeatherField::Gusts, "Gusts"),
        (WeatherField::Clouds, "Clouds"),
        (WeatherField::Haze, "Haze"),
        (WeatherField::FogBanks, "Fog Banks"),
        (WeatherField::Dim, "Dim"),
        (WeatherField::Lightning, "Lightning"),
    ];

    /// The field's name on [`Weather`] (`"snow_cover"`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            WeatherField::Rain => "rain",
            WeatherField::Snow => "snow",
            WeatherField::Dust => "dust",
            WeatherField::Wetness => "wetness",
            WeatherField::SnowCover => "snow_cover",
            WeatherField::Wind => "wind",
            WeatherField::Gusts => "gusts",
            WeatherField::Clouds => "clouds",
            WeatherField::Haze => "haze",
            WeatherField::HazeColor(_) => "haze_color",
            WeatherField::FogBanks => "fog_noise",
            WeatherField::Dim => "dim",
            WeatherField::Lightning => "lightning",
        }
    }
}

/// The field's allowed range (all 0 to 1).
#[must_use]
pub fn range(_field: WeatherField) -> (f32, f32) {
    (0.0, 1.0)
}

/// How much one pixel of scrubbing changes the field.
#[must_use]
pub fn scrub_step(_field: WeatherField) -> f32 {
    0.005
}

/// The field's value, or `None` without an Environment.
#[must_use]
pub fn get(data: &EntityData, field: WeatherField) -> Option<f32> {
    let values = data.environment.as_ref()?.weather.field(field.name())?;
    let i = match field {
        WeatherField::HazeColor(c) => usize::from(c.min(2)),
        _ => 0,
    };
    values.get(i).copied()
}

/// Writes a field (already clamped). Returns false without an
/// Environment.
pub fn set(data: &mut EntityData, field: WeatherField, v: f32) -> bool {
    let Some(env) = data.environment.as_mut() else {
        return false;
    };
    if !v.is_finite() {
        return false;
    }
    let name = field.name();
    let values = match field {
        WeatherField::HazeColor(c) => {
            let mut rgb = env.weather.haze_color;
            rgb[usize::from(c.min(2))] = v;
            rgb.to_vec()
        }
        _ => vec![v],
    };
    env.weather.set_field(name, &values).is_ok()
}

/// The presets the weather row offers: label and lowercase name.
#[must_use]
pub fn presets() -> Vec<(&'static str, String)> {
    automata_renderer::WEATHER_PRESETS
        .iter()
        .map(|p| (*p, p.to_ascii_lowercase()))
        .collect()
}

/// The weather preset `name` (`"storm"`), or clear for an unknown name.
#[must_use]
pub fn preset(name: &str) -> Weather {
    Weather::preset(name).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use automata_renderer::Environment;

    fn env() -> EntityData {
        EntityData {
            environment: Some(Environment::default()),
            ..EntityData::default()
        }
    }

    #[test]
    fn every_amount_reads_and_writes_its_own_weather_field() {
        let mut d = env();
        for (i, (field, _)) in WeatherField::AMOUNTS.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let v = 0.05 + i as f32 * 0.07;
            assert!(set(&mut d, *field, v), "{field:?}");
            assert_eq!(get(&d, *field), Some(v), "{field:?}");
            let w = d.environment.unwrap().weather;
            assert_eq!(w.field(field.name()), Some(vec![v]));
        }
        assert!(set(&mut d, WeatherField::HazeColor(1), 0.25));
        assert_eq!(d.environment.unwrap().weather.haze_color[1], 0.25);
        assert_eq!(get(&d, WeatherField::HazeColor(1)), Some(0.25));
    }

    #[test]
    fn values_stay_in_range_and_need_an_environment() {
        let mut d = env();
        assert!(set(&mut d, WeatherField::Rain, 3.0));
        assert_eq!(get(&d, WeatherField::Rain), Some(1.0));
        assert!(!set(&mut d, WeatherField::Rain, f32::NAN));
        let mut bare = EntityData::default();
        assert!(!set(&mut bare, WeatherField::Rain, 0.5));
        assert_eq!(get(&bare, WeatherField::Rain), None);
    }

    #[test]
    fn the_presets_are_the_renderers() {
        let names: Vec<String> = presets().into_iter().map(|(_, n)| n).collect();
        assert_eq!(names[0], "clear");
        assert!(names.contains(&"storm".to_string()));
        assert_eq!(
            preset("storm").lightning,
            Weather::preset("storm").unwrap().lightning
        );
        assert_eq!(preset("nonsense"), Weather::default());
    }
}
