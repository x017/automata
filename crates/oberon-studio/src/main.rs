//! Oberon Studio — a design tool for AUTOMATA game UI.
//!
//! Laid out like Figma (a toolbar, Layers and Assets on the left, Design
//! and Game on the right, an infinite canvas with pages and frames), in
//! Oberon's colours, drawing every screen with the game's own UI painter.
//! Each frame is a screen file in the project's `ui/` folder, so what's
//! drawn here is what the game shows, and a running game picks up changes
//! as they're made.
//!
//! ```sh
//! oberon-studio [project-folder]                 # the app
//! oberon-studio --screenshot out.png [folder]    # draw one frame, no window
//! ```

#![forbid(unsafe_code)]
// Pixel maths: casts between f32 and integer sizes are all small and
// positive, and the panels' code reads better without pedantic noise
// (the same allowances as Oberon's library).
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::cast_lossless,
    clippy::similar_names,
    clippy::too_many_lines,
    clippy::module_name_repetitions,
    clippy::missing_panics_doc,
    clippy::missing_errors_doc,
    clippy::many_single_char_names,
    clippy::float_cmp,
    clippy::struct_excessive_bools,
    clippy::fn_params_excessive_bools,
    clippy::too_many_arguments,
    clippy::needless_pass_by_value,
    clippy::items_after_statements,
    clippy::match_same_arms,
    clippy::doc_markdown,
    clippy::single_match_else,
    clippy::option_option,
    clippy::collapsible_match
)]

mod app;
mod canvas;
mod file;
mod input;
mod inspector;
mod menu;
mod model;
mod ops;
mod panels;
mod prefs;
mod shell;
#[cfg(test)]
mod tests;
mod theme;
mod toolbar;
mod widgets;

use std::path::PathBuf;
use std::process::ExitCode;

const HELP: &str = "\
Oberon Studio: design game UI like in Figma, with the game's own renderer.

Usage:
  oberon-studio [FOLDER]                    open a project (default: the one
                                            you're in, or its parent)
  oberon-studio --screenshot FILE [FOLDER]  draw one frame to a PNG, no window
  oberon-studio --version | --help

Each frame on the canvas is a screen file in the project's ui/ folder
(ui/<name>.ui.json); pages are its subfolders. Changes save by themselves,
and Oberon and a running game pick them up within a second.
";

fn main() -> ExitCode {
    automata_core::logging::init("oberon_studio=info,oberon=warn,automata=warn");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut folder: Option<PathBuf> = None;
    let mut shot: Option<PathBuf> = None;
    let mut size = (1440u32, 900u32);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" | "help" => {
                print!("{HELP}");
                return ExitCode::SUCCESS;
            }
            "-V" | "--version" | "version" => {
                println!("oberon-studio {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "--screenshot" => match it.next() {
                Some(f) => shot = Some(PathBuf::from(f)),
                None => {
                    eprintln!("oberon-studio: --screenshot needs a FILE");
                    return ExitCode::from(2);
                }
            },
            "--size" => {
                let parsed = it.next().and_then(|s| {
                    let (w, h) = s.split_once('x')?;
                    Some((w.parse().ok()?, h.parse().ok()?))
                });
                match parsed {
                    Some(s) => size = s,
                    None => {
                        eprintln!("oberon-studio: --size takes WIDTHxHEIGHT (1440x900)");
                        return ExitCode::from(2);
                    }
                }
            }
            other if other.starts_with('-') => {
                eprintln!("oberon-studio: unknown option {other} (try --help)");
                return ExitCode::from(2);
            }
            other => {
                if folder.is_some() {
                    eprintln!("oberon-studio: one project folder at a time");
                    return ExitCode::from(2);
                }
                folder = Some(PathBuf::from(other));
            }
        }
    }
    let start = folder.unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
    let start = if start.is_file() {
        start
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_default()
    } else {
        start
    };
    if !start.is_dir() {
        eprintln!("oberon-studio: {} isn't a folder", start.display());
        return ExitCode::from(2);
    }
    let root = file::find_root(&start);
    if let Some(out) = shot {
        return match shell::screenshot(&root, &out, size) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("oberon-studio: {e}");
                ExitCode::FAILURE
            }
        };
    }
    match shell::run(&root) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("oberon-studio: {e}");
            ExitCode::FAILURE
        }
    }
}
