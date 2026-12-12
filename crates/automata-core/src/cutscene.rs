//! What a running game does for cutscenes besides the scene's part
//! ([`automata_scene::cutscene`]): playing their sounds, turning their
//! video requests into [`VideoCommand`]s, and the keys that skip them.
//!
//! The frame loops run cutscenes in [`crate::WorldState::animate`], before
//! animation: a skip key pressed this frame skips a skippable cutscene,
//! sounds go to the audio engine, and video requests wait for whoever
//! plays the videos ([`crate::WorldState::take_cutscene_videos`]).

use std::collections::{HashMap, HashSet};
use std::path::Path;

use automata_assets::cutscene::VideoOp;
use automata_audio::{AudioEngine, PlayOptions};
use automata_input::{GamepadButton, GamepadEvent, InputState, KeyCode};
use automata_scene::CutsceneCue;

use crate::video::VideoCommand;

/// The keys that skip a skippable cutscene: Enter or Space.
pub const SKIP_KEYS: [KeyCode; 2] = [KeyCode::Enter, KeyCode::Space];

/// The gamepad buttons that skip a skippable cutscene: Start or A
/// (south).
pub const SKIP_BUTTONS: [GamepadButton; 2] = [GamepadButton::Start, GamepadButton::South];

/// Whether a skip key or button went down this frame (`pad_events`: the
/// frame's gamepad events).
#[must_use]
pub fn skip_pressed<'a>(
    input: &InputState,
    pad_events: impl IntoIterator<Item = &'a GamepadEvent>,
) -> bool {
    SKIP_KEYS.iter().any(|k| input.just_pressed(*k))
        || pad_events.into_iter().any(|e| {
            matches!(e, GamepadEvent::Button { button, pressed: true, .. }
                if SKIP_BUTTONS.contains(button))
        })
}

/// A cutscene's video request as a [`VideoCommand`].
#[must_use]
pub fn video_command(cue: &CutsceneCue) -> Option<VideoCommand> {
    let CutsceneCue::Video { entity, op } = cue else {
        return None;
    };
    Some(match op {
        VideoOp::Play => VideoCommand::Play(*entity),
        VideoOp::Pause => VideoCommand::Pause(*entity),
        VideoOp::Resume => VideoCommand::Resume(*entity),
        VideoOp::Stop => VideoCommand::Stop(*entity),
    })
}

/// Plays cutscenes' sounds on an audio engine.
#[derive(Debug, Default)]
pub struct CutsceneAudio {
    /// The engine's sound id for each cue key.
    voices: HashMap<u64, u64>,
    /// Files that failed to play, reported once each.
    failed: HashSet<String>,
}

impl CutsceneAudio {
    /// Nothing playing yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts and stops the sounds `cues` ask for (relative paths resolve
    /// against `root`). Returns problems for the log (a file that won't
    /// play, once each).
    pub fn apply<'a>(
        &mut self,
        audio: &mut AudioEngine,
        root: Option<&Path>,
        cues: impl IntoIterator<Item = &'a CutsceneCue>,
    ) -> Vec<String> {
        let mut problems = Vec::new();
        for cue in cues {
            match cue {
                CutsceneCue::PlaySound {
                    key,
                    path,
                    volume,
                    pitch,
                    fade_in,
                    looping,
                } => {
                    let file = crate::audio_source::resolve_clip(root, path);
                    let file = file.to_string_lossy();
                    let fading = *fade_in > 0.0;
                    let played = audio.play(PlayOptions {
                        path: &file,
                        volume: if fading { 0.0 } else { f64::from(*volume) },
                        looped: *looping,
                        playback_rate: f64::from(pitch.max(0.01)),
                        panning: 0.0,
                    });
                    match played {
                        Ok(id) => {
                            if fading {
                                if let Ok(mut sound) = audio.sound(id) {
                                    sound.set_volume(f64::from(*volume), f64::from(*fade_in));
                                }
                            }
                            self.voices.insert(*key, id);
                        }
                        Err(e) => {
                            if self.failed.insert(path.clone()) {
                                problems.push(format!("Cutscene sound {path}: {e}"));
                            }
                        }
                    }
                }
                CutsceneCue::StopSound { key, fade_out } => {
                    if let Some(id) = self.voices.remove(key) {
                        audio.stop(id, f64::from(fade_out.max(0.0)));
                    }
                }
                CutsceneCue::Video { .. } => {}
            }
        }
        problems
    }

    /// Stops every cutscene sound (the game stopped).
    pub fn stop_all(&mut self, audio: &mut AudioEngine) {
        for (_, id) in self.voices.drain() {
            audio.stop(id, 0.0);
        }
    }

    /// Pauses (`true`) or resumes every cutscene sound.
    pub fn pause_all(&self, audio: &mut AudioEngine, paused: bool) {
        for id in self.voices.values() {
            if let Ok(mut sound) = audio.sound(*id) {
                if paused {
                    sound.pause(0.0);
                } else {
                    sound.resume(0.0);
                }
            }
        }
    }

    /// How many cutscene sounds are playing (or were, until they ended).
    #[must_use]
    pub fn voice_count(&self) -> usize {
        self.voices.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skip_keys_skip() {
        let mut input = InputState::new();
        assert!(!skip_pressed(&input, &[]));
        input.handle_event(&automata_input::InputEvent::Key {
            key: KeyCode::KeyW,
            state: automata_input::ElementState::Pressed,
        });
        assert!(!skip_pressed(&input, &[]), "other keys don't skip");
        input.handle_event(&automata_input::InputEvent::Key {
            key: KeyCode::Enter,
            state: automata_input::ElementState::Pressed,
        });
        assert!(skip_pressed(&input, &[]));
    }

    #[test]
    fn cutscene_sounds_start_fade_and_stop() {
        let mut audio = AudioEngine::new();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/oberon/fps");
        let mut player = CutsceneAudio::new();
        let problems = player.apply(
            &mut audio,
            Some(&dir),
            &[
                CutsceneCue::PlaySound {
                    key: 7,
                    path: "sounds/blaster.ogg".into(),
                    volume: 0.5,
                    pitch: 1.0,
                    fade_in: 0.5,
                    looping: true,
                },
                CutsceneCue::PlaySound {
                    key: 8,
                    path: "missing.wav".into(),
                    volume: 1.0,
                    pitch: 1.0,
                    fade_in: 0.0,
                    looping: false,
                },
            ],
        );
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(player.voice_count(), 1);
        assert_eq!(audio.sound_count(), 1);
        player.apply(
            &mut audio,
            None,
            &[CutsceneCue::StopSound {
                key: 7,
                fade_out: 0.0,
            }],
        );
        assert_eq!(player.voice_count(), 0);
    }
}
