//! Effects by name: a preset, or a `.particles` file (an emitter written
//! in RON, as scene files hold it).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use super::ParticleEmitter;

/// The extension of particle effect files: `effects/boom.particles`.
pub const EFFECT_EXTENSION: &str = "particles";

/// Effect files read so far, by resolved path, with when they changed.
type Cache = HashMap<PathBuf, (Option<SystemTime>, Result<ParticleEmitter, String>)>;
static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

impl ParticleEmitter {
    /// Reads an emitter from a `.particles` file's text: RON, as a scene
    /// file's `particle_emitter` holds it (missing fields take their
    /// defaults).
    ///
    /// # Errors
    ///
    /// Text that isn't an emitter, with where it went wrong.
    pub fn from_ron(text: &str) -> Result<Self, String> {
        ron::from_str(text).map_err(|e| e.to_string())
    }

    /// The emitter as `.particles` file text.
    #[must_use]
    pub fn to_ron(&self) -> String {
        ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default()).unwrap_or_default()
    }

    /// Whether `name` names an effect file rather than a preset.
    #[must_use]
    pub fn is_effect_file(name: &str) -> bool {
        std::path::Path::new(name.trim())
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(EFFECT_EXTENSION))
    }

    /// An effect by name: a preset (any case; see [`super::PRESETS`]) or a
    /// `.particles` file, found relative to the asset root (the scene's
    /// folder) and then the working directory. Files are read once, and
    /// again when they change.
    ///
    /// # Errors
    ///
    /// An unknown preset, or a file that's missing or doesn't read as an
    /// emitter.
    pub fn effect(name: &str) -> Result<Self, String> {
        let name = name.trim();
        if !Self::is_effect_file(name) {
            return Self::preset(name).ok_or_else(|| {
                format!(
                    "no particle effect {name:?}: name a preset ({}) or a .{EFFECT_EXTENSION} file",
                    super::PRESETS.join(", ").to_lowercase()
                )
            });
        }
        let path = automata_assets::resolve(name);
        let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
        let cache = cache.get_or_insert_with(HashMap::new);
        if let Some((when, loaded)) = cache.get(&path) {
            if *when == modified && modified.is_some() {
                return loaded.clone();
            }
        }
        let loaded = std::fs::read_to_string(&path)
            .map_err(|e| format!("{name}: {e}"))
            .and_then(|text| Self::from_ron(&text).map_err(|e| format!("{name}: {e}")));
        cache.insert(path, (modified, loaded.clone()));
        loaded
    }

    /// This effect set up as a one-off burst of `count` particles (or its
    /// own `burst`; a second's worth for continuous effects like fire)
    /// that ends when they're gone.
    #[must_use]
    pub fn as_burst(mut self, count: Option<u32>) -> Self {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a rate
        let second = self.rate.ceil().clamp(1.0, 10_000.0) as u32;
        self.burst =
            count
                .filter(|&n| n > 0)
                .unwrap_or(if self.burst == 0 { second } else { self.burst });
        self.one_shot = true;
        self.rate = 0.0;
        self.emitting = true;
        self.max_particles = self.max_particles.max(self.burst);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effects_come_from_presets_and_files() {
        assert_eq!(
            ParticleEmitter::effect("Smoke"),
            Ok(ParticleEmitter::preset("smoke").unwrap())
        );
        let err = ParticleEmitter::effect("smok").unwrap_err();
        assert!(err.contains("smoke") && err.contains(".particles"), "{err}");

        let dir = std::env::temp_dir().join(format!("automata-effects-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("boom.particles");
        let boom = ParticleEmitter {
            rate: 3.0,
            ..ParticleEmitter::preset("starburst").unwrap()
        };
        std::fs::write(&file, boom.to_ron()).unwrap();
        let path = file.to_str().unwrap();
        assert!(ParticleEmitter::is_effect_file(path));
        assert_eq!(ParticleEmitter::effect(path), Ok(boom));
        std::fs::write(dir.join("bad.particles"), "(rate: \"fast\")").unwrap();
        let err = ParticleEmitter::effect(dir.join("bad.particles").to_str().unwrap()).unwrap_err();
        assert!(err.contains("bad.particles"), "{err}");
        assert!(ParticleEmitter::effect(dir.join("gone.particles").to_str().unwrap()).is_err());
        // Partial files take the defaults.
        assert_eq!(
            ParticleEmitter::from_ron("(rate: 2.0)").map(|e| (e.rate, e.burst)),
            Ok((2.0, 0))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bursts_take_a_count_or_their_own() {
        let fire = ParticleEmitter::preset("fire").unwrap().as_burst(None);
        assert!(fire.one_shot && fire.rate == 0.0 && fire.burst == 45);
        let sparks = ParticleEmitter::preset("sparks").unwrap();
        assert_eq!(sparks.clone().as_burst(None).burst, 24);
        assert_eq!(sparks.clone().as_burst(Some(0)).burst, 24);
        let big = sparks.as_burst(Some(500));
        assert_eq!((big.burst, big.max_particles), (500, 500));
    }

    #[test]
    fn the_guides_effect_file_reads() {
        // docs/wiki/guides/rendering-and-lights.md, "Sub-emitters and effect files".
        let glint = ParticleEmitter::from_ron(
            "// effects/glint.particles\n\
             (burst: 6, rate: 0.0, one_shot: true, sprite: Star, blend: Additive,\n \
             size: (0.15, 0.0), color: (2.0, 1.8, 1.0, 1.0), lifetime: (0.2, 0.4))",
        )
        .unwrap();
        assert_eq!(glint.burst, 6);
        assert_eq!(glint.sprite, crate::ParticleSprite::Star);
        assert_eq!(
            glint.max_particles,
            ParticleEmitter::default().max_particles
        );
    }
}
