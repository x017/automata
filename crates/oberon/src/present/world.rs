//! The World tab's requests (see [`crate::doc::WorldAction`]): carried out
//! on the document, with a line in the Console for each.

use super::EditorApp;
use crate::doc::WorldAction;
use crate::ui::LogLevel;

impl EditorApp {
    /// Carries out a World tab request.
    pub(super) fn apply_world(&mut self, action: WorldAction) {
        let doc = &mut self.doc;
        let (level, message): (LogLevel, String) = match action {
            WorldAction::Make => match doc.make_world() {
                Ok(name) => (
                    LogLevel::Info,
                    format!("Made {name}: click an empty square in the World tab to add a cell"),
                ),
                Err(e) => (LogLevel::Error, e),
            },
            WorldAction::CreateFile => match doc.create_world_file() {
                Ok(name) => (LogLevel::Info, format!("Wrote {name}")),
                Err(e) => (LogLevel::Error, e),
            },
            WorldAction::Open(cell) => match doc.open_cell(cell) {
                Ok(n) => (
                    LogLevel::Info,
                    format!("Opened cell ({}, {}): {n} entities", cell.0, cell.1),
                ),
                Err(e) => (LogLevel::Error, e),
            },
            WorldAction::Close(cell) => {
                doc.close_cell(cell);
                let kept = doc
                    .world()
                    .is_some_and(|w| w.pending_cells().contains(&cell));
                (
                    LogLevel::Info,
                    if kept {
                        format!(
                            "Closed cell ({}, {}); its changes are saved with the scene",
                            cell.0, cell.1
                        )
                    } else {
                        format!("Closed cell ({}, {})", cell.0, cell.1)
                    },
                )
            }
            WorldAction::OpenAround(cell, n) => {
                let opened = doc.open_around(cell, n);
                (LogLevel::Info, format!("Opened {opened} cell(s)"))
            }
            WorldAction::CloseAll => {
                let n = doc.close_all_cells();
                (LogLevel::Info, format!("Closed {n} cell(s)"))
            }
            WorldAction::Add { cell, terrain } => match doc.add_cell(cell, terrain) {
                Ok(()) => (
                    LogLevel::Info,
                    format!("Added cell ({}, {})", cell.0, cell.1),
                ),
                Err(e) => (LogLevel::Error, e),
            },
            WorldAction::Remove(cell) => {
                doc.remove_cell(cell);
                (
                    LogLevel::Info,
                    format!(
                        "Took cell ({}, {}) off the grid (its file stays on disk)",
                        cell.0, cell.1
                    ),
                )
            }
            WorldAction::Settings(s) => {
                doc.set_world_settings(s);
                return;
            }
            WorldAction::ToMain(ids) => {
                let n = doc.move_to_main(&ids);
                (
                    LogLevel::Info,
                    format!("Moved {n} entity(s) to the main scene"),
                )
            }
            WorldAction::ToWorld(ids) => {
                let n = doc.move_to_world(&ids);
                (
                    LogLevel::Info,
                    format!("Moved {n} entity(s) into the world"),
                )
            }
            WorldAction::Bake(force) => {
                self.bake_world(force);
                return;
            }
        };
        self.ui.log(level, message);
    }

    /// Saves (baking reads the files), then bakes the far stand-ins.
    fn bake_world(&mut self, force: bool) {
        let Some(path) = self.doc.world().map(|w| w.path.clone()) else {
            return;
        };
        if self.doc.path.is_none() {
            self.ui
                .log(LogLevel::Error, "Save the scene first (Ctrl+S)");
            return;
        }
        if self.doc.dirty() {
            self.save();
            if self.doc.dirty() {
                return;
            }
        }
        automata_assets::set_root(Some(&self.doc.base_dir()));
        match automata_core::world_stream::bake::bake_world(&path, force) {
            Ok(report) => {
                for problem in &report.problems {
                    self.ui.log(LogLevel::Error, problem.clone());
                }
                self.ui.log(
                    LogLevel::Info,
                    format!(
                        "Baked {} stand-in(s); {} already up to date",
                        report.written.len(),
                        report.up_to_date
                    ),
                );
            }
            Err(e) => self.ui.log(LogLevel::Error, e),
        }
    }
}
