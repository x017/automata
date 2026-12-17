//! The Replay bar along the bottom of the scene view while Play shows a
//! replay: start over, play / pause, step a frame, a timeline to scrub
//! (drop the knob anywhere: Play starts over and runs ahead to that frame,
//! exactly as recorded), and Take Over to carry on playing from there.
//! While a run is being recorded, a small marker says where it is saved.

use std::path::PathBuf;

use super::{ButtonStyle, CursorHint, Intent, Rect, Ui};
use crate::bridge::ReplayStatus;
use crate::canvas::Canvas;
use crate::theme::{color, layout};

/// The bar's height.
const BAR_H: f32 = 40.0;

/// What the Replay bar shows (set by the app from the runner's replies).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReplayBar {
    /// Where the runner's replays stand (`None` while Play runs without
    /// the script runner in step).
    pub status: Option<ReplayStatus>,
    /// The frame Play is running ahead to (a seek), if any.
    pub seeking: Option<u64>,
    /// The frame the knob is being dragged to.
    scrub: Option<u64>,
}

impl ReplayBar {
    /// The replay playing: its path and length.
    #[must_use]
    pub fn playing(&self) -> Option<(&str, u64)> {
        self.status
            .as_ref()
            .and_then(|s| s.playing.as_ref())
            .map(|(p, n)| (p.as_str(), *n))
    }

    /// Whether the run is recorded when Play stops.
    #[must_use]
    pub fn recording(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.recording.is_some())
    }
}

/// The frame under `x` on a timeline `track` of `length` frames.
#[must_use]
pub fn frame_at(track: Rect, x: f32, length: u64) -> u64 {
    let t = ((x - track.x) / track.w.max(1.0)).clamp(0.0, 1.0);
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    let frame = (t * length as f32).round() as u64;
    frame.min(length)
}

/// The replays in a project, newest first: `replays/*.replay` in the
/// project folder and next to the scene.
#[must_use]
pub fn replay_files(project: &std::path::Path, scene_dir: &std::path::Path) -> Vec<PathBuf> {
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    let mut dirs = vec![project.join("replays")];
    if scene_dir != project {
        dirs.push(scene_dir.join("replays"));
    }
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "replay") {
                let when = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::UNIX_EPOCH);
                found.push((when, path));
            }
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    found.into_iter().map(|(_, p)| p).collect()
}

impl Ui {
    /// Where the bar sits in the scene view `rect` (when a replay plays).
    pub(super) fn replay_bar_rect(&self, rect: Rect) -> Option<Rect> {
        self.replay.playing()?;
        let w = (rect.w - 20.0).min(760.0);
        (w > 200.0).then(|| {
            Rect::new(
                rect.x + (rect.w - w) / 2.0,
                rect.y + rect.h - BAR_H - 10.0,
                w,
                BAR_H,
            )
        })
    }

    /// Draws the Replay bar (or the recording marker) over the scene view.
    pub(super) fn replay_bar(&mut self, canvas: &mut Canvas, rect: Rect) {
        let rec = self
            .replay
            .status
            .as_ref()
            .and_then(|s| s.recording.clone());
        if let Some(path) = rec {
            let label = format!("REC  {path}");
            let w = canvas.measure_text(layout::SMALL_SIZE, &label) + 28.0;
            let (x, y) = (rect.x + 10.0, rect.y + 10.0);
            canvas.fill_rounded(x, y, w, 22.0, 11.0, color::surface());
            canvas.fill_circle(x + 12.0, y + 11.0, 4.0, color::danger());
            canvas.text(
                x + 21.0,
                y + (22.0 - layout::SMALL_SIZE) / 2.0 - 1.0,
                layout::SMALL_SIZE,
                &label,
                color::text(),
            );
        }
        let Some(bar) = self.replay_bar_rect(rect) else {
            self.replay.scrub = None;
            return;
        };
        let Some((path, length)) = self.replay.playing().map(|(p, n)| (p.to_string(), n)) else {
            return;
        };
        let status = self.replay.status.clone().unwrap_or_default();
        canvas.fill_rounded(
            bar.x,
            bar.y,
            bar.w,
            bar.h,
            layout::RADIUS + 2.0,
            color::surface(),
        );
        canvas.stroke_rounded(
            bar.x,
            bar.y,
            bar.w,
            bar.h,
            layout::RADIUS + 2.0,
            color::border(),
            1.0,
        );
        let (bh, by) = (26.0, bar.y + 7.0);
        let mut x = bar.x + 8.0;
        let mut text_button = |ui: &mut Self, canvas: &mut Canvas, label: &str, tip: &str| {
            let w = canvas.measure_text(layout::SMALL_SIZE, label) + 18.0;
            let r = Rect::new(x, by, w, bh);
            x += w + 4.0;
            let clicked = ui.button(canvas, r, label, ButtonStyle::Ghost);
            ui.tip(r, tip);
            clicked
        };
        if text_button(self, canvas, "Restart", "Play the replay from the start") {
            self.out.push(Intent::ReplaySeek {
                frame: 0,
                resume: true,
            });
        }
        let paused = self.play == super::PlayState::Paused;
        if text_button(
            self,
            canvas,
            if paused { "Play" } else { "Pause" },
            "Play / pause the replay",
        ) {
            self.out.push(Intent::Pause);
        }
        if text_button(self, canvas, "Step", "One frame on (pauses)") {
            self.out.push(Intent::ReplaySeek {
                frame: status.frame + 1,
                resume: false,
            });
        }

        // Right: Take Over.
        let take = "Take Over";
        let tw = canvas.measure_text(layout::SMALL_SIZE, take) + 18.0;
        let take_r = Rect::new(bar.x + bar.w - tw - 8.0, by, tw, bh);
        if self.button(canvas, take_r, take, ButtonStyle::Normal) {
            self.out.push(Intent::ReplayTakeOver);
        }
        self.tip(
            take_r,
            "Stop the replay here and play on yourself (the run keeps recording)",
        );

        // The frame readout, then the timeline between.
        let shown = self
            .replay
            .scrub
            .or(self.replay.seeking)
            .unwrap_or(status.frame);
        let readout = format!("{shown} / {length}");
        let rw = canvas.measure_text(layout::SMALL_SIZE, &format!("{length} / {length}")) + 12.0;
        let rx = take_r.x - rw - 6.0;
        canvas.text(
            rx + 6.0,
            bar.y + (bar.h - layout::SMALL_SIZE) / 2.0 - 1.0,
            layout::SMALL_SIZE,
            &readout,
            color::text_dim(),
        );
        let track = Rect::new(
            x + 8.0,
            bar.y + 8.0,
            (rx - x - 16.0).max(20.0),
            bar.h - 16.0,
        );
        let cy = track.y + track.h / 2.0;
        let along = |frame: u64| {
            #[allow(clippy::cast_precision_loss)]
            let t = if length == 0 {
                0.0
            } else {
                (frame.min(length) as f32) / (length as f32)
            };
            track.x + track.w * t
        };
        canvas.fill_rounded(track.x, cy - 2.0, track.w, 4.0, 2.0, color::field());
        canvas.fill_rounded(
            track.x,
            cy - 2.0,
            along(status.frame) - track.x,
            4.0,
            2.0,
            color::accent_soft(),
        );
        if let Some(drift) = status.drift {
            let dx = along(drift);
            canvas.fill_rect(dx - 1.0, cy - 8.0, 2.0, 16.0, color::warn());
        }
        let hot = self.hot(track);
        if hot {
            self.cursor = CursorHint::Pointer;
            if self.p.pressed {
                self.replay.scrub = Some(frame_at(track, self.raw.x, length));
            }
            if let Some(drift) = status.drift {
                self.tip(
                    track,
                    &format!(
                        "The replay drifted from its recording at frame {drift}: the game \
                         isn't deterministic there"
                    ),
                );
            } else {
                self.tip(track, "Drag to any frame: Play runs the replay up to it");
            }
        }
        if self.replay.scrub.is_some() {
            if self.raw.down {
                self.replay.scrub = Some(frame_at(track, self.raw.x, length));
            } else if let Some(frame) = self.replay.scrub.take() {
                self.out.push(Intent::ReplaySeek {
                    frame,
                    resume: false,
                });
            }
        }
        let knob = if hot || self.replay.scrub.is_some() {
            7.0
        } else {
            6.0
        };
        canvas.fill_circle(along(shown), cy, knob, color::text());
        let name = std::path::Path::new(&path)
            .file_name()
            .map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned());
        let nw = canvas.measure_text(layout::SMALL_SIZE, &name) + 16.0;
        canvas.fill_rounded(bar.x + 8.0, bar.y - 24.0, nw, 20.0, 4.0, color::surface());
        canvas.text(
            bar.x + 16.0,
            bar.y - 24.0 + (20.0 - layout::SMALL_SIZE) / 2.0 - 1.0,
            layout::SMALL_SIZE,
            &name,
            color::text_dim(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_timeline_maps_positions_to_frames() {
        let track = Rect::new(100.0, 0.0, 200.0, 10.0);
        assert_eq!(frame_at(track, 100.0, 600), 0);
        assert_eq!(frame_at(track, 200.0, 600), 300);
        assert_eq!(frame_at(track, 300.0, 600), 600);
        assert_eq!(frame_at(track, 50.0, 600), 0, "clamped on the left");
        assert_eq!(frame_at(track, 900.0, 600), 600, "and on the right");
        assert_eq!(frame_at(track, 180.0, 0), 0);
    }

    #[test]
    fn replays_are_listed_newest_first() {
        let dir = std::env::temp_dir().join(format!("oberon_replays_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("replays")).unwrap();
        std::fs::create_dir_all(dir.join("levels/replays")).unwrap();
        std::fs::write(dir.join("replays/a.replay"), b"x").unwrap();
        std::fs::write(dir.join("replays/notes.txt"), b"x").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(dir.join("levels/replays/b.replay"), b"x").unwrap();
        let found = replay_files(&dir, &dir.join("levels"));
        let names: Vec<_> = found
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["b.replay", "a.replay"]);
        assert_eq!(replay_files(&dir, &dir).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_bar_reads_the_runner_status() {
        let mut bar = ReplayBar::default();
        assert!(bar.playing().is_none() && !bar.recording());
        bar.status = Some(ReplayStatus {
            frame: 12,
            recording: Some("replays/x.replay".into()),
            playing: Some(("/p/replays/y.replay".into(), 300)),
            drift: None,
        });
        assert_eq!(bar.playing(), Some(("/p/replays/y.replay", 300)));
        assert!(bar.recording());
    }
}
