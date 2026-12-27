//! Oberon: the visual editor for the AUTOMATA game engine.
//!
//! A native Rust application: a winit window, a tiny-skia-rendered editor
//! UI, and the AUTOMATA engine's own wgpu renderer producing the live
//! viewport frame (composited into the UI each frame).
//!
//! The crate is a library plus a binary. The library holds the testable
//! pieces (scene document model, inspector property tables, scene-view math,
//! UI, viewport compositing) so they can be exercised headless; the binary
//! adds the winit shell.
//!
//! # Safety
//!
//! Every module declares `#![forbid(unsafe_code)]`; the workspace forbids
//! `unsafe` too. Presentation goes through winit and the engine's wgpu
//! surface, which need no `unsafe` in this crate.

// The editor UI is coordinate- and projection-heavy: it deals in f32 pixel
// positions, per-channel RGBA bytes, and draw helpers that take a rect plus a
// color. The pedantic lints that would only add noise here are relaxed
// crate-wide (the workspace `unsafe_code = "forbid"` and correctness lints
// still apply in full).
#![allow(
    clippy::many_single_char_names,
    clippy::too_many_arguments,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_lossless,
    clippy::cast_possible_wrap,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc,
    clippy::unused_self,
    clippy::too_many_lines,
    clippy::struct_excessive_bools,
    clippy::single_match_else
)]

pub mod bench;
pub mod bone_pose;
pub mod bridge;
pub mod build;
pub mod canvas;
pub mod cli;
pub mod code;
pub mod crash;
pub mod doc;
pub mod editor_link;
pub mod fields;
pub mod fields2d;
pub mod fields_block;
pub mod fields_hit;
pub mod fields_motor;
pub mod fields_prefab_brush;
pub mod fields_projectile;
pub mod fields_vehicle;
pub mod fields_weather;
pub mod fields_zone;
pub mod files;
pub mod fonts;
pub mod json;
pub mod keyed_props;
pub mod layers;
pub mod level_layers;
pub mod lsp;
pub mod models;
pub mod net;
pub mod newproject;
pub mod particle_preview;
pub mod play;
pub mod players;
pub mod present;
pub mod project;
pub mod projects;
pub mod pyenv;
pub mod pythons;
pub mod render;
pub mod replay;
pub mod script_search;
pub mod selfcmd;
pub mod sounds;
pub mod strings_doc;
pub mod text;
pub mod theme;
pub mod thumbs;
pub mod tiles;
pub mod ui;
pub mod ui_format;
pub mod uidoc;
pub mod videos;
pub mod view;
