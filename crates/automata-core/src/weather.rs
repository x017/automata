//! The weather's sounds: rain and wind loops whose volume follows the
//! weather, and thunder rolling in after each lightning strike (later the
//! farther it struck). All synthesized at start-up, so no sound files are
//! needed.

use automata_audio::{AudioEngine, Samples};
use automata_scene::WeatherFrame;

/// The sample rate the weather's sounds are made at.
const RATE: u32 = 22_050;

/// A small deterministic noise source.
struct Noise(u64);

impl Noise {
    /// White noise in `-1..1`.
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        #[allow(clippy::cast_precision_loss)]
        let x = (self.0 >> 40) as f32 / (1u64 << 23) as f32;
        x - 1.0
    }
}

/// `frames` scaled so their loudest sample is `peak`.
fn normalized(mut frames: Vec<[f32; 2]>, peak: f32) -> Vec<[f32; 2]> {
    let loudest = frames
        .iter()
        .flat_map(|f| f.iter())
        .fold(0.0f32, |m, v| m.max(v.abs()));
    if loudest > 0.0 {
        let k = peak / loudest;
        for f in &mut frames {
            f[0] *= k;
            f[1] *= k;
        }
    }
    frames
}

/// `seconds` of stereo frames from `sample(channel, i)`, made to loop:
/// the last half second is cross-faded into the start.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn looping(seconds: f32, mut sample: impl FnMut(usize) -> [f32; 2]) -> Vec<[f32; 2]> {
    let n = (seconds * RATE as f32) as usize;
    let fade = (RATE / 2) as usize;
    let all: Vec<[f32; 2]> = (0..n + fade).map(&mut sample).collect();
    let mut out = all[..n].to_vec();
    for i in 0..fade {
        let t = i as f32 / fade as f32;
        for c in 0..2 {
            out[i][c] = all[n + i][c] * (1.0 - t) + out[i][c] * t;
        }
    }
    out
}

/// Rain: hiss with the patter of nearby drops.
fn rain_sound() -> Vec<[f32; 2]> {
    let mut noise = [Noise(0x9e37_79b9), Noise(0x7f4a_7c15)];
    let mut low = [0.0f32; 2];
    let mut drop = [0.0f32; 2];
    looping(4.0, move |_| {
        let mut out = [0.0; 2];
        for c in 0..2 {
            let white = noise[c].next();
            // A gentle low-pass: the hiss of distant rain.
            low[c] += (white - low[c]) * 0.35;
            if noise[c].next() > 0.9985 {
                drop[c] = 0.9 * noise[c].next().abs() + 0.3;
            }
            drop[c] *= 0.993;
            out[c] = low[c] * 0.45 + white * drop[c] * 0.35;
        }
        out
    })
}

/// Wind: deep rushing noise that swells.
#[allow(clippy::cast_precision_loss)]
fn wind_sound() -> Vec<[f32; 2]> {
    let mut noise = [Noise(0x2545_f491), Noise(0x4f6c_dd1d)];
    let mut brown = [0.0f32; 2];
    let mut band = [0.0f32; 2];
    looping(6.0, move |i| {
        let t = i as f32 / RATE as f32;
        let swell = 0.65 + 0.35 * (t * 1.047).sin() * (t * 0.37 + 1.0).sin();
        let mut out = [0.0; 2];
        for c in 0..2 {
            brown[c] = (brown[c] + noise[c].next() * 0.04) * 0.996;
            band[c] += (brown[c] - band[c]) * 0.08;
            out[c] = (brown[c] - band[c] * 0.5) * 2.4 * swell;
        }
        out
    })
}

/// Thunder: a crack, then a long rumble rolling in waves.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn thunder_sound() -> Vec<[f32; 2]> {
    let mut noise = [Noise(0x51_7cc1), Noise(0x1b87_3593)];
    let mut brown = [0.0f32; 2];
    let mut low = [0.0f32; 2];
    let n = (6.0 * RATE as f32) as usize;
    (0..n)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            let crack = (-t * 9.0).exp() * 0.9;
            let rolls =
                (-t * 0.7).exp() * (0.6 + 0.4 * (t * 2.3).sin().abs()) * (t * 30.0).min(1.0);
            let mut out = [0.0; 2];
            for c in 0..2 {
                let white = noise[c].next();
                brown[c] = (brown[c] + white * 0.06) * 0.997;
                low[c] += (brown[c] - low[c]) * 0.05;
                out[c] = white * crack * 0.5 + low[c] * rolls * 5.0;
            }
            out
        })
        .collect()
}

/// The weather's sounds: made on first need, then looped or played.
#[derive(Default)]
pub struct WeatherAudio {
    sounds: Option<[Samples; 3]>,
    /// The rain and wind loops playing: their ids.
    rain: Option<u64>,
    wind: Option<u64>,
    /// Thunder on its way: seconds until it arrives, and how loud.
    thunder: Vec<(f32, f32)>,
}

impl std::fmt::Debug for WeatherAudio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WeatherAudio")
            .field("rain", &self.rain)
            .field("wind", &self.wind)
            .field("thunder", &self.thunder)
            .finish_non_exhaustive()
    }
}

/// How loud the loops play at full rain or wind.
const RAIN_VOLUME: f32 = 0.55;
const WIND_VOLUME: f32 = 0.45;

impl WeatherAudio {
    fn samples(&mut self) -> &[Samples; 3] {
        self.sounds.get_or_insert_with(|| {
            [
                Samples::new(RATE, &normalized(rain_sound(), 0.7)).looped(),
                Samples::new(RATE, &normalized(wind_sound(), 0.8)).looped(),
                Samples::new(RATE, &normalized(thunder_sound(), 1.0)),
            ]
        })
    }

    /// Follows a frame of weather `dt` seconds on: the loops' volumes,
    /// new strikes' thunder queued, and thunder that's arrived played.
    pub fn apply(&mut self, audio: &mut AudioEngine, frame: &WeatherFrame, dt: f32) {
        self.thunder
            .extend(frame.strikes.iter().map(|s| (s.delay, s.loudness)));
        let rain = frame.rain * RAIN_VOLUME;
        let wind = frame.wind * WIND_VOLUME;
        let needed = rain > 0.0 || wind > 0.0 || !self.thunder.is_empty();
        if !needed && self.rain.is_none() && self.wind.is_none() {
            return;
        }
        let [rain_samples, wind_samples, thunder] = self.samples().clone();
        let mut rain_id = self.rain.take();
        let mut wind_id = self.wind.take();
        Self::follow(audio, &mut rain_id, &rain_samples, rain);
        Self::follow(audio, &mut wind_id, &wind_samples, wind);
        self.rain = rain_id;
        self.wind = wind_id;
        let mut arrived = Vec::new();
        self.thunder.retain_mut(|(delay, loudness)| {
            *delay -= dt;
            if *delay <= 0.0 {
                arrived.push(*loudness);
                false
            } else {
                true
            }
        });
        for loudness in arrived {
            let _ = audio.play_samples(&thunder, f64::from(loudness * 0.9), 0.0);
        }
    }

    /// Stops the weather's sounds (play stopped) and forgets thunder on
    /// its way.
    pub fn stop_all(&mut self, audio: &mut AudioEngine) {
        for id in [self.rain.take(), self.wind.take()].into_iter().flatten() {
            audio.stop(id, 0.2);
        }
        self.thunder.clear();
    }

    /// Pauses or resumes the rain and wind loops (play paused).
    pub fn pause_all(&self, audio: &mut AudioEngine, paused: bool) {
        for id in [self.rain, self.wind].into_iter().flatten() {
            if let Ok(mut sound) = audio.sound(id) {
                if paused {
                    sound.pause(0.0);
                } else {
                    sound.resume(0.0);
                }
            }
        }
    }

    /// Keeps the loop `id` playing at `volume` (starting or stopping it).
    fn follow(audio: &mut AudioEngine, id: &mut Option<u64>, samples: &Samples, volume: f32) {
        match *id {
            Some(playing) if volume <= 0.001 => {
                audio.stop(playing, 1.5);
                *id = None;
            }
            Some(playing) => {
                if let Ok(mut sound) = audio.sound(playing) {
                    sound.set_volume(f64::from(volume), 0.25);
                } else {
                    *id = None;
                }
            }
            None if volume > 0.001 => {
                if let Ok(started) = audio.play_samples(samples, 0.0, 0.0) {
                    if let Ok(mut sound) = audio.sound(started) {
                        sound.set_volume(f64::from(volume), 1.5);
                    }
                    *id = Some(started);
                }
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sounds_are_made_quiet_enough_and_loop_seamlessly() {
        for (name, frames) in [
            ("rain", rain_sound()),
            ("wind", wind_sound()),
            ("thunder", thunder_sound()),
        ] {
            assert!(
                frames.iter().all(|f| f[0].is_finite() && f[1].is_finite()),
                "{name}"
            );
            let frames = normalized(frames, 0.8);
            let peak = frames
                .iter()
                .flat_map(|f| f.iter())
                .fold(0.0f32, |m, v| m.max(v.abs()));
            assert!((peak - 0.8).abs() < 1e-4, "{name} peaks at {peak}");
            // Not one loud click with silence around it.
            let rms =
                (frames.iter().map(|f| f[0] * f[0]).sum::<f32>() / frames.len() as f32).sqrt();
            assert!(rms > 0.03, "{name} is too quiet: rms {rms}");
        }
        // The loop's end runs into its start without a jump.
        let rain = wind_sound();
        let (last, first) = (rain[rain.len() - 1], rain[0]);
        assert!((last[0] - first[0]).abs() < 0.1, "{last:?} -> {first:?}");
    }

    #[test]
    fn loops_follow_the_weather_and_thunder_arrives_late() {
        let mut audio = AudioEngine::new();
        let mut weather = WeatherAudio::default();
        weather.apply(&mut audio, &WeatherFrame::default(), 0.1);
        assert!(weather.sounds.is_none(), "clear weather makes no sounds");
        let storm = WeatherFrame {
            rain: 1.0,
            wind: 0.5,
            strikes: vec![automata_scene::Strike {
                distance: 343.0,
                delay: 1.0,
                loudness: 0.5,
            }],
        };
        weather.apply(&mut audio, &storm, 0.1);
        assert!(weather.rain.is_some() && weather.wind.is_some());
        assert_eq!(weather.thunder.len(), 1);
        let calm = WeatherFrame {
            rain: 1.0,
            wind: 0.5,
            strikes: Vec::new(),
        };
        for _ in 0..12 {
            weather.apply(&mut audio, &calm, 0.1);
        }
        assert!(weather.thunder.is_empty(), "it rolled in after a second");
        weather.apply(&mut audio, &WeatherFrame::default(), 0.1);
        assert!(weather.rain.is_none() && weather.wind.is_none());
    }
}
