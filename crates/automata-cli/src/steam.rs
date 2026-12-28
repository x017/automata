//! Steam in desktop builds (`build.ron`'s `steam`): the game's app id
//! goes into `game.json`, and Valve's `steam_api` library from the
//! Steamworks SDK goes next to the game, where `automata.steam` loads it
//! when the game starts.
//!
//! The SDK isn't part of AUTOMATA (Valve's license covers shipping the
//! library with a game, not with an engine): download it from the
//! Steamworks partner site and point `steam.sdk` (or
//! `$AUTOMATA_STEAMWORKS_SDK`) at its folder.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{Message, Target};

/// The environment variable that names the Steamworks SDK folder, over
/// `build.ron`'s `steam.sdk`.
pub const SDK_ENV: &str = "AUTOMATA_STEAMWORKS_SDK";

/// Steam settings (`build.ron`'s `steam`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SteamConfig {
    /// The game's Steam app id. 0: no Steam.
    pub app_id: u32,
    /// The Steamworks SDK folder (the one holding `redistributable_bin`,
    /// or that folder itself): absolute, under `~/`, or relative to the
    /// project. Keep it outside the project. `$AUTOMATA_STEAMWORKS_SDK`
    /// takes precedence.
    pub sdk: String,
    /// Whether a copy started outside Steam asks Steam to start it (and
    /// quits). On for release builds; off while testing, so the build
    /// runs on its own (Steam must still be running).
    pub restart: bool,
    /// The SteamPipe depot the game's files go into, from the app's
    /// Steamworks page (*SteamPipe ▸ Depots*). 0: not set, so
    /// `export steampipe` says so instead of writing an upload script
    /// that would fail.
    pub depot_id: u32,
    /// The branch an upload sets live (`"beta"`, `"internal"`). Empty: the
    /// default branch.
    pub branch: String,
}

impl SteamConfig {
    /// Whether the game uses Steam.
    #[must_use]
    pub fn enabled(&self) -> bool {
        self.app_id != 0
    }

    /// The settings as `game.json` holds them, or `None` without Steam.
    #[must_use]
    pub fn to_json(&self) -> Option<String> {
        self.enabled().then(|| {
            format!(
                "{{\"app_id\": {}, \"restart\": {}}}",
                self.app_id, self.restart
            )
        })
    }

    /// The SDK's `redistributable_bin` folder, when one is set and found.
    ///
    /// # Errors
    ///
    /// When none is set, or the folder has no `redistributable_bin`.
    pub fn redistributables(&self, project: &Path) -> Result<PathBuf, String> {
        let env = std::env::var(SDK_ENV).ok();
        let set = env
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| Some(self.sdk.trim()).filter(|s| !s.is_empty()))
            .ok_or_else(|| {
                format!(
                    "steam: no Steamworks SDK. Download it from partner.steamgames.com and set steam.sdk (build.ron, or Build Settings → Steamworks SDK) or ${SDK_ENV} to its folder."
                )
            })?;
        let root = expand(project, set);
        for dir in [root.join("redistributable_bin"), root.clone()] {
            if dir.join("linux64").is_dir()
                || dir.join("win64").is_dir()
                || dir.join("osx").is_dir()
            {
                return Ok(dir);
            }
        }
        Err(format!(
            "steam: {} isn't the Steamworks SDK (it has no redistributable_bin with linux64, win64 or osx in it)",
            root.display()
        ))
    }

    /// The `steam_api` library a `target` build ships, from the SDK, or
    /// `None` for builds without Steam (Android, the web) or a game
    /// without it.
    ///
    /// # Errors
    ///
    /// When the game uses Steam and the SDK or its library for `target`
    /// is missing.
    pub fn library(&self, project: &Path, target: Target) -> Result<Option<PathBuf>, String> {
        let Some(rel) = library_in_sdk(target) else {
            return Ok(None);
        };
        if !self.enabled() {
            return Ok(None);
        }
        let path = self.redistributables(project)?.join(rel);
        if path.is_file() {
            Ok(Some(path))
        } else {
            Err(format!(
                "steam: the Steamworks SDK has no {} for {} builds ({})",
                file_name(rel),
                target.label(),
                path.display()
            ))
        }
    }

    /// What `validate` says about these settings.
    pub(crate) fn check(&self, project: &Path, targets: &[Target], out: &mut Vec<Message>) {
        if !self.enabled() {
            return;
        }
        if targets.iter().any(|t| library_in_sdk(*t).is_some()) {
            if let Err(e) = self.redistributables(project) {
                out.push(Message::error(e));
            }
        }
        let without: Vec<&str> = targets
            .iter()
            .filter(|t| library_in_sdk(**t).is_none())
            .map(|t| t.label())
            .collect();
        if !without.is_empty() {
            out.push(Message::info(format!(
                "steam: {} builds run without Steam (ctx.steam works offline there).",
                without.join(" and ")
            )));
        }
        if self.depot_id == 0 {
            out.push(Message::warn(format!(
                "steam: app {} has no depot id, so `export steampipe` can't write the upload \
                 scripts (build.ron: steam.depot_id)",
                self.app_id
            )));
        }
    }
}

/// Where a target's `steam_api` library sits in `redistributable_bin`.
#[must_use]
pub fn library_in_sdk(target: Target) -> Option<&'static str> {
    match target {
        Target::Linux => Some("linux64/libsteam_api.so"),
        Target::Windows => Some("win64/steam_api64.dll"),
        Target::MacOS => Some("osx/libsteam_api.dylib"),
        Target::Android | Target::Web | Target::Server => None,
    }
}

/// Copies the `steam_api` library for `target` into a build's game folder
/// (when the game uses Steam). Returns what was copied.
///
/// # Errors
///
/// When the library is missing or can't be copied.
pub fn copy_library(
    cfg: &SteamConfig,
    project: &Path,
    target: Target,
    game: &Path,
) -> Result<Option<PathBuf>, String> {
    let Some(lib) = cfg.library(project, target)? else {
        return Ok(None);
    };
    let dest = game.join(lib.file_name().unwrap_or_default());
    std::fs::copy(&lib, &dest).map_err(|e| format!("{}: {e}", lib.display()))?;
    Ok(Some(dest))
}

/// `steam.sdk` as a slash path under the project, when it's a relative
/// path there (an export leaves it out).
#[must_use]
pub fn sdk_in_project(cfg: &SteamConfig) -> Option<String> {
    let set = cfg.sdk.trim().replace('\\', "/");
    let set = set.trim_start_matches("./").trim_end_matches('/');
    let relative = !set.is_empty()
        && !set.starts_with('~')
        && !Path::new(set).is_absolute()
        && !set.split('/').any(|p| p == "..");
    relative.then(|| set.to_string())
}

/// [`copy_library`], saying what was copied through `progress`.
///
/// # Errors
///
/// As [`copy_library`].
pub fn ship(
    cfg: &SteamConfig,
    project: &Path,
    target: Target,
    game: &Path,
    progress: &mut dyn FnMut(Message),
) -> Result<(), String> {
    if let Some(lib) = copy_library(cfg, project, target, game)? {
        progress(Message::info(format!(
            "{}: Steam (app {}, {})",
            target.label(),
            cfg.app_id,
            lib.file_name().unwrap_or_default().to_string_lossy()
        )));
    }
    Ok(())
}

/// The two SteamPipe build scripts for a staged build, written into `out`:
/// `(app_build_<app>.vdf, depot_build_<depot>.vdf)`.
///
/// `content` is the folder to upload (a `stage`d build), `version` and the
/// target name the upload, and `preview` makes steamcmd report what it
/// would do without uploading.
///
/// # Errors
///
/// When the app or depot id is 0 (there's nothing to upload to), or the
/// content folder isn't one.
pub fn steampipe(
    cfg: &SteamConfig,
    name: &str,
    version: &str,
    content: &Path,
    out: &Path,
    preview: bool,
) -> Result<(PathBuf, PathBuf), String> {
    if cfg.app_id == 0 {
        return Err(
            "Steam: no app id, so there's nothing to upload to (build.ron: steam.app_id)".into(),
        );
    }
    if cfg.depot_id == 0 {
        return Err(format!(
            "Steam: the app {} has no depot id, so the upload scripts would point nowhere \
             (build.ron: steam.depot_id, from the app's Steamworks page)",
            cfg.app_id
        ));
    }
    if !content.is_dir() {
        return Err(format!(
            "{} isn't a folder: stage a build first (`oberon export stage`) or pass --content",
            content.display()
        ));
    }
    let root = absolute(content);
    let output = std::path::absolute(out).unwrap_or_else(|_| out.to_path_buf());
    std::fs::create_dir_all(&output).map_err(|e| format!("{}: {e}", output.display()))?;
    let output_text = crate::archive::slash_path(&output);
    let depot_file = format!("depot_build_{}.vdf", cfg.depot_id);
    let description = format!("{name} {version}").trim().to_string();
    let mut app = String::from("\"AppBuild\"\n{\n");
    for (key, value) in [
        ("AppID", cfg.app_id.to_string()),
        ("Desc", description),
        ("ContentRoot", root.clone()),
        ("BuildOutput", format!("{output_text}/output")),
        (
            "Preview",
            if preview {
                "1".to_string()
            } else {
                "0".to_string()
            },
        ),
    ] {
        app.push_str(&format!("\t\"{key}\"\t\t{}\n", vdf(&value)));
    }
    if !cfg.branch.is_empty() {
        app.push_str(&format!("\t\"SetLive\"\t\t{}\"\n", vdf(&cfg.branch)));
    }
    app.push_str(&format!(
        "\t\"Depots\"\n\t{{\n\t\t\"{}\"\t\t\"{depot_file}\"\n\t}}\n}}\n",
        cfg.depot_id
    ));
    let mut depot = String::from("\"DepotBuildConfig\"\n{\n");
    depot.push_str(&format!("\t\"DepotID\"\t\t{}\n", cfg.depot_id));
    depot.push_str(&format!("\t\"ContentRoot\"\t\t{}\n", vdf(&root)));
    depot.push_str(
        "\t\"FileMapping\"\n\t{\n\t\t\"LocalPath\"\t\t\"*\"\n\t\t\"DepotPath\"\t\t\".\"\n\t\t\"recursive\"\t\t\"1\"\n\t}\n",
    );
    // Saves, logs and pictures stay the player's, not the depot's.
    for exclusion in ["saves/*", "*.log", "crash-*.png"] {
        depot.push_str(&format!("\t\"FileExclusion\"\t\"{exclusion}\"\n"));
    }
    depot.push_str("}\n");
    let app_file = output.join(format!("app_build_{}.vdf", cfg.app_id));
    let depot_path = output.join(&depot_file);
    std::fs::write(&app_file, app).map_err(|e| format!("{}: {e}", app_file.display()))?;
    std::fs::write(&depot_path, depot).map_err(|e| format!("{}: {e}", depot_path.display()))?;
    Ok((app_file, depot_path))
}

/// A VDF value: quoted, with backslashes and quotes escaped.
fn vdf(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

/// `path` as SteamPipe wants it: absolute, with forward slashes.
fn absolute(path: &Path) -> String {
    let full = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    crate::archive::slash_path(&full)
}

fn file_name(rel: &str) -> &str {
    rel.rsplit('/').next().unwrap_or(rel)
}

fn expand(project: &Path, set: &str) -> PathBuf {
    if let Some(rest) = set.strip_prefix("~/").or_else(|| set.strip_prefix("~\\")) {
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            return PathBuf::from(home).join(rest);
        }
    }
    let path = PathBuf::from(set);
    if path.is_absolute() {
        path
    } else {
        project.join(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("automata-steam-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sdk(dir: &Path) -> PathBuf {
        let bin = dir.join("sdk/redistributable_bin");
        for rel in [
            "linux64/libsteam_api.so",
            "win64/steam_api64.dll",
            "osx/libsteam_api.dylib",
        ] {
            let p = bin.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, rel).unwrap();
        }
        dir.join("sdk")
    }

    #[test]
    fn steampipe_writes_both_scripts() {
        let dir = scratch("pipe");
        let content = dir.join("build/game");
        std::fs::create_dir_all(&content).unwrap();
        let out = dir.join("steam");
        let cfg = SteamConfig {
            app_id: 480,
            depot_id: 481,
            branch: "beta".into(),
            ..SteamConfig::default()
        };
        let (app, depot) = steampipe(&cfg, "Coin Run", "1.0", &content, &out, false).unwrap();
        assert_eq!(app, out.join("app_build_480.vdf"));
        assert_eq!(depot, out.join("depot_build_481.vdf"));
        let text = std::fs::read_to_string(&app).unwrap();
        assert!(text.starts_with("\"AppBuild\"\n{\n"), "{text}");
        assert!(text.contains("\"AppID\"\t\t\"480\""), "{text}");
        assert!(text.contains("\"Desc\"\t\t\"Coin Run 1.0\""), "{text}");
        assert!(text.contains("\"SetLive\"\t\t\"beta\""), "{text}");
        assert!(text.contains("\"Preview\"\t\t\"0\""), "{text}");
        assert!(
            text.contains("\"481\"\t\t\"depot_build_481.vdf\""),
            "{text}"
        );
        // Absolute, with forward slashes, so steamcmd reads it anywhere.
        let root = absolute(&content);
        assert!(!root.contains('\\'), "{root}");
        assert!(
            text.contains(&format!("\"ContentRoot\"\t\t\"{root}\"")),
            "{text}"
        );
        let output = format!("\"BuildOutput\"\t\t\"{}/output\"", absolute(&out));
        assert!(text.contains(&output), "{text}");
        let text = std::fs::read_to_string(&depot).unwrap();
        assert!(text.starts_with("\"DepotBuildConfig\"\n{\n"), "{text}");
        assert!(text.contains("\"DepotID\"\t\t481"), "{text}");
        assert!(text.contains("\"LocalPath\"\t\t\"*\""), "{text}");
        assert!(text.contains("\"recursive\"\t\t\"1\""), "{text}");
        assert!(text.contains("\"FileExclusion\"\t\"saves/*\""), "{text}");
        assert!(text.contains("\"FileExclusion\"\t\"*.log\""), "{text}");
        // A quote in a name can't break the file.
        let (app, _) = steampipe(&cfg, "Say \"hi\"", "1", &content, &out, false).unwrap();
        let text = std::fs::read_to_string(app).unwrap();
        assert!(text.contains("\"Desc\"\t\t\"Say \\\"hi\\\" 1\""), "{text}");
    }

    #[test]
    fn steampipe_says_what_is_missing() {
        let dir = scratch("pipe-missing");
        let content = dir.join("game");
        let out = dir.join("steam");
        let cfg = SteamConfig {
            app_id: 480,
            depot_id: 481,
            ..SteamConfig::default()
        };
        let err = steampipe(&cfg, "G", "1", &content, &out, false).unwrap_err();
        assert!(err.contains("isn't a folder"), "{err}");
        std::fs::create_dir_all(&content).unwrap();
        let no_app = SteamConfig {
            depot_id: 481,
            ..SteamConfig::default()
        };
        let err = steampipe(&no_app, "G", "1", &content, &out, false).unwrap_err();
        assert!(err.contains("no app id"), "{err}");
        let no_depot = SteamConfig {
            app_id: 480,
            ..SteamConfig::default()
        };
        let err = steampipe(&no_depot, "G", "1", &content, &out, false).unwrap_err();
        assert!(err.contains("no depot id"), "{err}");
        // The default branch sets nothing live; --preview says so in the file.
        let (app, _) = steampipe(&cfg, "G", "1", &content, &out, true).unwrap();
        let text = std::fs::read_to_string(app).unwrap();
        assert!(!text.contains("SetLive"), "{text}");
        assert!(text.contains("\"Preview\"\t\t\"1\""), "{text}");
    }

    #[test]
    fn off_by_default_and_in_game_json_when_on() {
        let cfg = SteamConfig::default();
        assert!(!cfg.enabled());
        assert_eq!(cfg.to_json(), None);
        let on = SteamConfig {
            app_id: 480,
            restart: true,
            ..SteamConfig::default()
        };
        assert_eq!(on.to_json().unwrap(), r#"{"app_id": 480, "restart": true}"#);
    }

    #[test]
    fn finds_each_platforms_library() {
        let dir = scratch("find");
        let root = sdk(&dir);
        let mut cfg = SteamConfig {
            app_id: 480,
            sdk: "sdk".into(),
            restart: false,
            ..SteamConfig::default()
        };
        let lib = |t| cfg.library(&dir, t).unwrap().unwrap();
        assert!(lib(Target::Linux).ends_with("linux64/libsteam_api.so"));
        assert!(lib(Target::Windows).ends_with("win64/steam_api64.dll"));
        assert!(lib(Target::MacOS).ends_with("osx/libsteam_api.dylib"));
        assert_eq!(cfg.library(&dir, Target::Web).unwrap(), None);
        assert_eq!(cfg.library(&dir, Target::Android).unwrap(), None);
        // The redistributable_bin folder itself works too, and absolute paths.
        cfg.sdk = root.join("redistributable_bin").display().to_string();
        assert!(cfg.library(&dir, Target::Linux).unwrap().is_some());
        let game = dir.join("game");
        std::fs::create_dir_all(&game).unwrap();
        let copied = copy_library(&cfg, &dir, Target::Windows, &game).unwrap();
        assert_eq!(copied.unwrap(), game.join("steam_api64.dll"));
        // Without Steam nothing is needed.
        cfg.app_id = 0;
        cfg.sdk.clear();
        assert_eq!(cfg.library(&dir, Target::Linux).unwrap(), None);
    }

    #[test]
    fn says_whats_missing() {
        let dir = scratch("missing");
        let mut cfg = SteamConfig {
            app_id: 480,
            ..SteamConfig::default()
        };
        if std::env::var_os(SDK_ENV).is_none() {
            let e = cfg.library(&dir, Target::Linux).unwrap_err();
            assert!(e.contains("no Steamworks SDK"), "{e}");
            let mut out = Vec::new();
            cfg.check(&dir, &[Target::Linux, Target::Web], &mut out);
            assert!(out[0].text.contains("no Steamworks SDK"), "{out:?}");
            assert!(
                out[1].text.contains("Web builds run without Steam"),
                "{out:?}"
            );
        }
        cfg.sdk = "nope".into();
        let e = cfg.library(&dir, Target::Linux).unwrap_err();
        assert!(e.contains("isn't the Steamworks SDK"), "{e}");
        sdk(&dir);
        std::fs::remove_file(dir.join("sdk/redistributable_bin/win64/steam_api64.dll")).unwrap();
        cfg.sdk = "sdk".into();
        let e = cfg.library(&dir, Target::Windows).unwrap_err();
        assert!(e.contains("no steam_api64.dll for Windows builds"), "{e}");
    }
}
