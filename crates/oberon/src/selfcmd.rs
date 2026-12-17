//! `oberon self`: this Oberon's install, updating it and removing it.
//!
//! The installers (`install.sh`, `install.ps1`) leave a receipt,
//! `install.json`, in the install folder (`ROOT/install.json`, with the
//! program in `ROOT/versions/<version>/`). `oberon self` reads it and runs
//! the installer again with the same choices, so updating and removing
//! work exactly as the one-line install does.
//!
//! ```text
//! oberon self [--json]                         version, install folder, command
//! oberon self update [--version V] [--check] [--force]
//! oberon self uninstall [--purge] [-y]
//! ```

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::json::Json;
use crate::pyenv::ENGINE_VERSION;

/// The release folder downloads come from when the receipt doesn't say.
pub const DEFAULT_BASE: &str = "https://github.com/x017/automata/releases/download";
/// The release tag that always holds the newest Oberon.
pub const CHANNEL_TAG: &str = "oberon";

/// What an installer recorded in `install.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Receipt {
    /// The installed version.
    pub version: String,
    /// The install folder (`versions/`, `current`, `install.json`).
    pub root: PathBuf,
    /// The `oberon` command the installer put on PATH.
    pub bin: PathBuf,
    /// Where it was downloaded from: `<base>/<channel tag>`.
    pub source: String,
    /// Shell files (Linux) the installer added PATH to; on Windows the
    /// user PATH entry, as `PATH`.
    pub path_files: Vec<String>,
    /// Menu entries / shortcuts it made.
    pub shortcuts: Vec<String>,
    /// When (UTC, RFC 3339).
    pub installed: String,
}

impl Receipt {
    /// Parses an `install.json`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let doc = Json::parse(text).ok()?;
        let s = |k: &str| doc.get(k).and_then(Json::as_str).unwrap_or("").to_string();
        let list = |k: &str| -> Vec<String> {
            doc.get(k)
                .and_then(Json::as_arr)
                .map(|a| {
                    a.iter()
                        .filter_map(Json::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        };
        let receipt = Self {
            version: s("version"),
            root: PathBuf::from(s("root")),
            bin: PathBuf::from(s("bin")),
            source: s("source"),
            path_files: list("path_files"),
            shortcuts: list("shortcuts"),
            installed: s("installed"),
        };
        (!receipt.version.is_empty() && !receipt.root.as_os_str().is_empty()).then_some(receipt)
    }

    /// The release folder (the part of `source` before the tag).
    #[must_use]
    pub fn base_url(&self) -> String {
        let source = self.source.trim_end_matches('/');
        match source.rsplit_once('/') {
            Some((base, tag)) if tag == CHANNEL_TAG || tag.starts_with("oberon-v") => {
                base.to_string()
            }
            _ if source.is_empty() => DEFAULT_BASE.to_string(),
            _ => source.to_string(),
        }
    }

    fn json(&self) -> Json {
        let list = |v: &[String]| Json::Arr(v.iter().cloned().map(Json::str).collect());
        Json::obj([
            ("version", Json::str(self.version.clone())),
            ("root", Json::str(self.root.display().to_string())),
            ("bin", Json::str(self.bin.display().to_string())),
            ("source", Json::str(self.source.clone())),
            ("path_files", list(&self.path_files)),
            ("shortcuts", list(&self.shortcuts)),
            ("installed", Json::str(self.installed.clone())),
        ])
    }
}

/// The receipt of the install `exe` belongs to: `install.json` in a folder
/// above it (`ROOT/versions/V/oberon` → `ROOT`), or in `$OBERON_HOME`.
#[must_use]
pub fn find_receipt(exe: &Path) -> Option<Receipt> {
    let exe = std::fs::canonicalize(exe).unwrap_or_else(|_| exe.to_path_buf());
    let mut candidates: Vec<PathBuf> = exe
        .ancestors()
        .skip(1)
        .take(3)
        .map(Path::to_path_buf)
        .collect();
    if let Some(home) = std::env::var_os("OBERON_HOME") {
        candidates.push(PathBuf::from(home));
    }
    candidates.into_iter().find_map(|dir| {
        let text = std::fs::read_to_string(dir.join("install.json")).ok()?;
        let mut receipt = Receipt::parse(&text)?;
        // The folder it's in now wins (it may have been moved).
        if !receipt.root.join("install.json").is_file() {
            receipt.root = automata_cli::plain_path(dir);
        }
        Some(receipt)
    })
}

/// `x.y.z` as numbers, for comparing (missing parts are 0).
#[must_use]
pub fn version_key(v: &str) -> (u32, u32, u32) {
    let mut parts = v.trim().trim_start_matches('v').split('.').map(|p| {
        p.chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .parse::<u32>()
            .unwrap_or(0)
    });
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

/// What to ask the installer for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Install the newest version, or `Some(version)`.
    Update(Option<String>),
    /// Remove Oberon; `true` also removes its settings.
    Uninstall(bool),
}

/// The installer script's name on this platform.
#[must_use]
pub fn script_name(windows: bool) -> &'static str {
    if windows {
        "install.ps1"
    } else {
        "install.sh"
    }
}

/// The installer's arguments for `action`, keeping the choices the
/// receipt shows (install folder, command folder, PATH, shortcut, where
/// downloads come from). `windows` picks `install.ps1`'s spelling.
#[must_use]
pub fn installer_args(windows: bool, action: &Action, receipt: &Receipt) -> Vec<String> {
    let flag = |unix: &str, ps: &str| {
        if windows {
            ps.to_string()
        } else {
            unix.to_string()
        }
    };
    let mut args = vec![flag("--dir", "-Dir"), receipt.root.display().to_string()];
    if let Some(bin_dir) = receipt.bin.parent().filter(|p| !p.as_os_str().is_empty()) {
        args.push(flag("--bin-dir", "-BinDir"));
        args.push(bin_dir.display().to_string());
    }
    match action {
        Action::Update(version) => {
            if let Some(v) = version {
                args.push(flag("--version", "-Version"));
                args.push(v.clone());
            }
            args.push(flag("--base-url", "-BaseUrl"));
            args.push(receipt.base_url());
            if receipt.path_files.is_empty() {
                args.push(flag("--no-modify-path", "-NoModifyPath"));
            }
            if receipt.shortcuts.is_empty() {
                args.push(flag("--no-shortcut", "-NoShortcut"));
            }
        }
        Action::Uninstall(purge) => {
            args.push(flag("--uninstall", "-Uninstall"));
            if *purge {
                args.push(flag("--purge", "-Purge"));
            }
        }
    }
    args.push(flag("--yes", "-Yes"));
    args
}

/// Fetches `url` to `file` with curl (on Windows 10+ too); `false` when it
/// can't.
fn fetch(url: &str, file: &Path) -> bool {
    let Some(curl) = crate::lsp::find_executable("curl", &[]) else {
        return false;
    };
    Command::new(curl)
        .args(["-fsSL", "--retry", "2", "-o"])
        .arg(file)
        .arg(url)
        .status()
        .is_ok_and(|s| s.success())
}

/// The newest released version (the `VERSION` file of the channel
/// release).
///
/// # Errors
///
/// When it can't be downloaded.
pub fn latest_version(base: &str) -> Result<String, String> {
    let file = std::env::temp_dir().join(format!("oberon-latest-{}", std::process::id()));
    let url = format!("{base}/{CHANNEL_TAG}/VERSION");
    let ok = fetch(&url, &file);
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let _ = std::fs::remove_file(&file);
    let version = text.trim().to_string();
    if ok && !version.is_empty() {
        Ok(version)
    } else {
        Err(format!("couldn't find out the newest version ({url})"))
    }
}

/// When the newest release's code was committed (the `BUILD` file of the
/// channel release, Unix seconds), if it says. Fixes land under the same
/// version, so this is how a newer build of it is told apart; releases
/// from before the file don't say.
#[must_use]
pub fn latest_build(base: &str) -> Option<u64> {
    let file = std::env::temp_dir().join(format!("oberon-build-{}", std::process::id()));
    let url = format!("{base}/{CHANNEL_TAG}/BUILD");
    let ok = fetch(&url, &file);
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let _ = std::fs::remove_file(&file);
    ok.then(|| text.trim().parse().ok()).flatten()
}

/// Whether the release `latest` (built `latest_built`, when known) is
/// newer than this Oberon (`version`, built `built`): a higher version, or
/// the same version built later. A build that doesn't know when it was
/// built (0) only updates to higher versions.
#[must_use]
pub fn is_newer(latest: &str, latest_built: Option<u64>, version: &str, built: u64) -> bool {
    match version_key(latest).cmp(&version_key(version)) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => built > 0 && latest_built.is_some_and(|b| b > built),
    }
}

/// A copy of the installer script in a temporary folder, so it survives the
/// install folder changing under it: the one in `current/`, else the
/// release's.
fn installer_copy(receipt: &Receipt, windows: bool) -> Result<PathBuf, String> {
    let name = script_name(windows);
    let dir = std::env::temp_dir().join(format!("oberon-self-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let copy = dir.join(name);
    let bundled = receipt.root.join("current").join(name);
    if bundled.is_file() && std::fs::copy(&bundled, &copy).is_ok() {
        return Ok(copy);
    }
    let url = format!("{}/{CHANNEL_TAG}/{name}", receipt.base_url());
    if fetch(&url, &copy) {
        return Ok(copy);
    }
    let _ = std::fs::remove_dir_all(&dir);
    Err(format!(
        "the installer isn't in {} and couldn't be downloaded from {url}",
        bundled.display()
    ))
}

fn installer_command(script: &Path, args: &[String], windows: bool) -> Command {
    let mut cmd = if windows {
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]);
        c.arg(script);
        c
    } else {
        let mut c = Command::new("sh");
        c.arg(script);
        c
    };
    cmd.args(args);
    cmd
}

fn confirm(question: &str, yes: bool) -> Result<(), String> {
    use std::io::{BufRead, IsTerminal, Write};
    if yes {
        return Ok(());
    }
    if !std::io::stdin().is_terminal() {
        return Err(format!("{question} Pass -y to go ahead without asking."));
    }
    print!("{question} [y/N] ");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    let _ = std::io::stdin().lock().read_line(&mut answer);
    if matches!(answer.trim(), "y" | "Y" | "yes" | "YES") {
        Ok(())
    } else {
        Err("cancelled".into())
    }
}

fn not_installed(exe: &Path) -> String {
    format!(
        "this Oberon ({}) wasn't installed by the Oberon installer, so it can't update or remove \
         itself. Install it with\n  curl -fsSL {DEFAULT_BASE}/{CHANNEL_TAG}/install.sh | sh\n\
         (Windows: irm {DEFAULT_BASE}/{CHANNEL_TAG}/install.ps1 | iex), or replace the folder by hand",
        exe.display()
    )
}

/// `oberon self …`.
///
/// # Errors
///
/// The message for a failure.
pub fn command(args: &[String]) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("can't find this program: {e}"))?;
    let receipt = find_receipt(&exe);
    let windows = cfg!(windows);
    let (sub, rest) = match args.split_first() {
        Some((s, rest)) if !s.starts_with('-') => (s.as_str(), rest),
        _ => ("info", args),
    };
    let mut version = None;
    let (mut check, mut force, mut purge, mut yes, mut json) = (false, false, false, false, false);
    let mut i = 0;
    while i < rest.len() {
        match (sub, rest[i].as_str()) {
            ("info", "--json") => json = true,
            ("update", "--check") => check = true,
            ("update", "--force") => force = true,
            ("update", "--version") => {
                i += 1;
                version = Some(rest.get(i).ok_or("--version needs a version")?.clone());
            }
            ("uninstall", "--purge") => purge = true,
            ("uninstall", "-y" | "--yes") => yes = true,
            (_, other) => return Err(format!("oberon self {sub}: unexpected {other:?}")),
        }
        i += 1;
    }
    match sub {
        "info" => {
            if json {
                let doc = Json::obj([
                    ("protocol", Json::Int(1)),
                    ("version", Json::str(ENGINE_VERSION)),
                    (
                        "built",
                        Json::Int(i64::try_from(automata_cli::ENGINE_BUILT).unwrap_or(0)),
                    ),
                    ("source", Json::str(automata_cli::ENGINE_SOURCE)),
                    ("exe", Json::str(exe.display().to_string())),
                    (
                        "install",
                        receipt.as_ref().map_or(Json::Null, Receipt::json),
                    ),
                ]);
                println!("{}", doc.dump());
                return Ok(());
            }
            println!("oberon {ENGINE_VERSION}");
            println!("build:     {}", automata_cli::build_label());
            println!("program:   {}", exe.display());
            match &receipt {
                Some(r) => {
                    println!("installed: {} ({})", r.root.display(), r.installed);
                    println!("command:   {}", r.bin.display());
                    println!("updates:   {}", r.source);
                    println!(
                        "\nupdate with `oberon self update`; remove with `oberon self uninstall`"
                    );
                }
                None => {
                    println!("installed: not by the installer (a build or an unpacked download)");
                }
            }
            Ok(())
        }
        "update" => {
            let receipt = receipt.ok_or_else(|| not_installed(&exe))?;
            let base = receipt.base_url();
            if version.is_none() || check {
                let latest = latest_version(&base);
                let latest_built = latest.as_ref().ok().and_then(|_| latest_build(&base));
                let built = automata_cli::ENGINE_BUILT;
                let newer = |v: &str| is_newer(v, latest_built, ENGINE_VERSION, built);
                // "0.1.0 (built …)" when only the build differs.
                let name = |v: &str, b: Option<u64>| {
                    if version_key(v) == version_key(ENGINE_VERSION) {
                        automata_cli::build_label_of(v, b.unwrap_or(0), "")
                    } else {
                        v.to_string()
                    }
                };
                let this = automata_cli::build_label_of(ENGINE_VERSION, built, "");
                if check {
                    let latest = latest?;
                    if newer(&latest) {
                        println!(
                            "Oberon {} is out (this is {this}): `oberon self update`",
                            name(&latest, latest_built)
                        );
                    } else {
                        println!("Oberon {this} is the newest");
                    }
                    return Ok(());
                }
                match latest {
                    Ok(latest) if !force && !newer(&latest) => {
                        println!("Oberon {this} is the newest (--force reinstalls it)");
                        return Ok(());
                    }
                    Ok(latest) => {
                        println!("updating Oberon {this} → {}", name(&latest, latest_built));
                    }
                    // Let the installer try: it knows the download too.
                    Err(e) => println!("{e}; trying the newest release anyway"),
                }
            }
            let script = installer_copy(&receipt, windows)?;
            let args = installer_args(windows, &Action::Update(version), &receipt);
            let status = installer_command(&script, &args, windows)
                .status()
                .map_err(|e| format!("cannot run the installer: {e}"))?;
            let _ = std::fs::remove_dir_all(script.parent().unwrap_or(&script));
            if status.success() {
                println!(
                    "projects keep the engine they have until `oberon projects upgrade --all` \
                     (see `oberon projects`)"
                );
                Ok(())
            } else {
                Err("the update failed (above); this Oberon is unchanged".into())
            }
        }
        "uninstall" => {
            let receipt = receipt.ok_or_else(|| not_installed(&exe))?;
            confirm(
                &format!(
                    "Remove Oberon from {}{}? Your projects are kept.",
                    receipt.root.display(),
                    if purge { " and its settings" } else { "" }
                ),
                yes,
            )?;
            let script = installer_copy(&receipt, windows)?;
            let args = installer_args(windows, &Action::Uninstall(purge), &receipt);
            let mut cmd = installer_command(&script, &args, windows);
            if windows {
                // A running program can't be deleted on Windows: the
                // installer waits for this one to exit.
                cmd.env("OBERON_WAIT_PID", std::process::id().to_string());
                cmd.spawn()
                    .map_err(|e| format!("cannot run the installer: {e}"))?;
                println!("removing Oberon once this command exits…");
                return Ok(());
            }
            let status = cmd.status();
            let _ = std::fs::remove_dir_all(script.parent().unwrap_or(&script));
            let status = status.map_err(|e| format!("cannot run the installer: {e}"))?;
            if status.success() {
                Ok(())
            } else {
                Err("the uninstall failed (above)".into())
            }
        }
        other => Err(format!(
            "unknown `oberon self` command {other:?} (update, uninstall)"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECEIPT: &str = r#"{
  "protocol": 1,
  "version": "0.1.0",
  "root": "/home/me/.local/share/oberon",
  "bin": "/home/me/.local/bin/oberon",
  "source": "https://github.com/x017/automata/releases/download/oberon",
  "path_files": ["/home/me/.profile", "/home/me/.bashrc"],
  "shortcuts": [],
  "installed": "2026-11-18T10:00:00Z"
}"#;

    #[test]
    fn receipts_parse() {
        let r = Receipt::parse(RECEIPT).unwrap();
        assert_eq!(r.version, "0.1.0");
        assert_eq!(r.root, PathBuf::from("/home/me/.local/share/oberon"));
        assert_eq!(r.path_files.len(), 2);
        assert_eq!(r.base_url(), DEFAULT_BASE);
        assert_eq!(Receipt::parse("{}"), None);
        assert_eq!(Receipt::parse("not json"), None);
        let custom = Receipt {
            source: "file:///tmp/rel/oberon-v0.1.0".into(),
            ..Receipt::default()
        };
        assert_eq!(custom.base_url(), "file:///tmp/rel");
        assert_eq!(Receipt::default().base_url(), DEFAULT_BASE);
    }

    #[test]
    fn the_installer_is_rerun_with_the_same_choices() {
        let r = Receipt::parse(RECEIPT).unwrap();
        let sh = installer_args(false, &Action::Update(Some("0.1.2".into())), &r);
        assert_eq!(
            sh,
            [
                "--dir",
                "/home/me/.local/share/oberon",
                "--bin-dir",
                "/home/me/.local/bin",
                "--version",
                "0.1.2",
                "--base-url",
                DEFAULT_BASE,
                "--no-shortcut",
                "--yes",
            ]
        );
        let ps = installer_args(true, &Action::Uninstall(true), &r);
        assert_eq!(
            ps,
            [
                "-Dir",
                "/home/me/.local/share/oberon",
                "-BinDir",
                "/home/me/.local/bin",
                "-Uninstall",
                "-Purge",
                "-Yes",
            ]
        );
        assert_eq!(script_name(true), "install.ps1");
    }

    #[test]
    fn the_receipt_is_found_above_the_program() {
        // Not `oberon-self-<pid>`: that's where the installer is copied.
        let root = std::env::temp_dir().join(format!("oberon-receipt-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let exe = root.join("versions").join("0.1.0").join("oberon");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, "").unwrap();
        assert_eq!(
            find_receipt(&exe)
                .map(|r| r.version)
                .filter(|_| std::env::var_os("OBERON_HOME").is_none()),
            None
        );
        std::fs::write(root.join("install.json"), RECEIPT).unwrap();
        let r = find_receipt(&exe).unwrap();
        // Recorded elsewhere, found here: here wins.
        assert_eq!(
            std::fs::canonicalize(&r.root).unwrap(),
            std::fs::canonicalize(&root).unwrap()
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_newer_build_of_the_same_version_is_an_update() {
        // Higher versions always are; lower never.
        assert!(is_newer("0.1.1", None, "0.1.0", 100));
        assert!(!is_newer("0.0.9", Some(500), "0.1.0", 100));
        // The same version: only when it was built later.
        assert!(is_newer("0.1.0", Some(200), "0.1.0", 100));
        assert!(!is_newer("0.1.0", Some(100), "0.1.0", 100));
        assert!(!is_newer("0.1.0", Some(50), "0.1.0", 100));
        // Releases from before BUILD, and builds that don't know theirs.
        assert!(!is_newer("0.1.0", None, "0.1.0", 100));
        assert!(!is_newer("0.1.0", Some(200), "0.1.0", 0));
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(version_key("0.1.10") > version_key("0.1.9"));
        assert!(version_key("v0.2.0") > version_key("0.1.9"));
        assert_eq!(version_key("0.1"), (0, 1, 0));
    }
}
