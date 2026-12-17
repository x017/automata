//! Video files in the editor: importing them into the project and
//! summarizing one (size, length, codecs) for the Inspector.
//!
//! Videos work like sounds: importing copies the file into the project's
//! `videos/` folder so scenes keep a short relative path and exports carry
//! it along; files already inside the project are used where they are.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use automata_core::video::{is_video_path, probe_video, VideoInfo};

use crate::models::{free_name, is_inside};

/// The project folder videos are imported into.
pub const VIDEOS_DIR: &str = "videos";

/// Copies a video into `project/videos/` and returns where it landed (a
/// file already inside the project is returned unchanged).
///
/// # Errors
///
/// Fails when `src` isn't a video file or copying fails.
pub fn import_video(src: &Path, project: &Path) -> Result<PathBuf, String> {
    if !is_video_path(src) {
        return Err(format!(
            "{} isn't a video (use an AV1 .webm, .mkv or .ivf)",
            src.display()
        ));
    }
    if !src.is_file() {
        return Err(format!("{} doesn't exist", src.display()));
    }
    if is_inside(src, project) {
        return Ok(src.to_path_buf());
    }
    let name = src
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or("the video has no file name")?;
    let dir = project.join(VIDEOS_DIR);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let dest = free_name(&dir, &name);
    std::fs::copy(src, &dest).map_err(|e| format!("copying {}: {e}", src.display()))?;
    Ok(dest)
}

/// An entity name for a video file (`intro_cutscene.webm` → `Intro
/// cutscene`).
#[must_use]
pub fn entity_name(path: &Path) -> String {
    crate::models::entity_name(path)
}

/// One line for the Inspector: `1280×720 · 12.4 s · 30 fps · AV1 + Vorbis`.
#[must_use]
pub fn describe(info: &VideoInfo) -> String {
    let sound = info
        .sound
        .map_or_else(|| " · silent".to_string(), |s| format!(" + {}", s.name()));
    format!(
        "{}×{} · {:.1} s · {:.0} fps · {}{sound}",
        info.width,
        info.height,
        info.duration,
        info.frame_rate,
        info.codec.name()
    )
}

/// What the Inspector shows about a video: its summary and a problem that
/// still lets it play (a sound track the engine can't play), or why it
/// can't play at all.
pub type VideoSummary = Result<(String, Option<String>), String>;

/// Video summaries, refreshed when a file changes on disk (the Inspector
/// asks every frame; the file is read once per version).
#[derive(Debug, Default)]
pub struct VideoCache {
    entries: HashMap<PathBuf, (Option<SystemTime>, VideoSummary)>,
}

impl VideoCache {
    /// The summary of the video file at `path`.
    pub fn get(&mut self, path: &Path) -> &VideoSummary {
        let stamp = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        let stale = self.entries.get(path).is_none_or(|(s, _)| *s != stamp);
        if stale {
            let summary = if stamp.is_none() {
                Err("File not found".to_string())
            } else {
                summarize(path)
            };
            self.entries.insert(path.to_path_buf(), (stamp, summary));
        }
        &self.entries[path].1
    }
}

fn summarize(path: &Path) -> VideoSummary {
    let info = probe_video(path).map_err(|e| e.to_string())?;
    info.playable().map_err(|e| e.to_string())?;
    Ok((describe(&info), info.sound_problem()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../automata-video/tests/data")
            .join(name)
    }

    #[test]
    fn videos_are_summarized_and_cached() {
        let mut cache = VideoCache::default();
        let (line, problem) = cache.get(&clip("tiny.webm")).clone().unwrap();
        assert!(
            line.starts_with("64×64 · 1.0 s · 10 fps · AV1 + Vorbis"),
            "{line}"
        );
        assert_eq!(problem, None);
        let (line, _) = cache.get(&clip("tiny.ivf")).clone().unwrap();
        assert!(line.ends_with("silent"), "{line}");
        assert_eq!(
            cache.get(Path::new("/nowhere/x.webm")),
            &Err("File not found".to_string())
        );
    }

    #[test]
    fn importing_copies_outside_videos_into_the_project() {
        let project = std::env::temp_dir().join(format!("oberon-videos-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&project);
        std::fs::create_dir_all(&project).unwrap();
        let dest = import_video(&clip("tiny.webm"), &project).unwrap();
        assert_eq!(dest, project.join("videos/tiny.webm"));
        assert_eq!(import_video(&dest, &project).unwrap(), dest);
        assert!(import_video(Path::new("song.ogg"), &project).is_err());
        let _ = std::fs::remove_dir_all(&project);
        assert_eq!(
            entity_name(Path::new("intro_cutscene.webm")),
            "Intro cutscene"
        );
    }
}
