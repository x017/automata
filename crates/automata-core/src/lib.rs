//! Core runtime of the AUTOMATA game engine.
//!
//! `automata-core` hosts the engine's foundation: application configuration,
//! logging, timekeeping, error types, the windowed/headless runtime, and the
//! main-loop lifecycle. All other subsystems (rendering, scenes, physics,
//! audio, assets, and the Python bindings) build on top of this crate and are
//! introduced as separate crates as their boundaries become meaningful.
//!
//! See `docs/architecture.md` for the layered design and `build.md` for the
//! full project specification.

pub mod app;
pub mod audio_source;
pub mod config;
pub mod cutscene;
#[cfg(not(any(target_os = "android", target_os = "emscripten")))]
mod driver;
pub mod error;
pub mod headless;
pub mod jobs;
pub mod keyed;
pub mod logging;
pub mod net;
mod picture;
pub mod platform;
pub mod prefab;
pub mod projectiles;
mod runtime;
pub mod scene_file;
pub mod strings;
pub mod time;
pub mod video;
pub mod weather;
pub mod window;
#[cfg(not(any(target_os = "android", target_os = "emscripten")))]
pub mod winit_input;
pub mod world_stream;

pub use app::{AppContext, AppState, Application, DriveFeed, FrameFeed, SharedAudio, WorldState};
pub use audio_source::{AudioCommand, AudioSource, AudioSourcePlayer};
/// Cutscene components scene files carry (see [`cutscene`]).
pub use automata_scene::{CutsceneOptions, CutscenePlayer, Hidden};
pub use config::EngineConfig;
pub use error::{Error, Result};
pub use keyed::apply_keyed_values;
pub use net::{
    Authority, NetIdentity, NetSpawn, NetworkObject, RepStats, Replicator, REMOTE_WEATHER,
};
pub use prefab::PrefabLink;
pub use scene_file::{
    AttributeValue, Attributes, EntityData, MeshVisualData, PrimitiveData, SceneFile,
    SceneFileError, Script, TransformData, SCENE_FILE_VERSION,
};
pub use strings::StringTable;
pub use time::Time;
pub use video::{
    VideoCommand, VideoEvent, VideoFit, VideoPlayback, VideoPlayer, VideoState, VideoStatus,
    VideoTarget,
};
pub use window::{WindowConfig, WindowMode};
pub use world_stream::{Streaming, WorldFile, WorldStreamer};

pub use automata_input::InputState;
