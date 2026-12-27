//! Exports AUTOMATA games to standalone builds for Windows, Linux, macOS
//! and Android.
//!
//! An export copies an **export template** (the `automata-player` launcher
//! plus a portable Python with the engine installed) and adds the project:
//!
//! ```text
//! build/linux/Coin Run/
//!     Coin Run            the launcher, renamed
//!     game/               scenes, scripts, assets, game.json
//!     runtime/            Python + the engine
//! build/Coin Run-0.1.0-linux-x86_64.tar.gz
//! ```
//!
//! Templates are built per platform by CI (`.github/workflows/export.yml`)
//! and installed into [`templates_dir`]. Because a template already holds
//! the compiled engine, exporting needs no compiler: any machine can export
//! for any supported platform.
//!
//! Android builds work the same way with a template APK: see [`android`].
//! A dedicated server (`--target server`) is the Linux build run headless
//! as a server: see [`server`].
//!
//! Project settings live in `build.ron` next to the project's scenes
//! ([`BuildConfig`]).

pub mod android;
pub mod archive;
pub mod cli;
pub mod macos;
pub mod schema;
pub mod serve;
pub mod server;
pub mod steam;
pub mod web;

pub use schema::TOOL_PROTOCOL;

use std::fmt;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The engine version templates must match.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The repository that publishes the templates (`owner/name`).
pub const TEMPLATE_REPO: &str = "x017/automata";
/// The release tag holding the templates.
pub const TEMPLATE_TAG: &str = "export-templates";
/// Where CI publishes templates (`<base>/automata-template-<target>.tar.gz`).
pub const TEMPLATE_URL: &str =
    "https://github.com/x017/automata/releases/download/export-templates";

/// The settings file inside a project.
pub const CONFIG_FILE: &str = "build.ron";

/// The file in a template folder (and archive) saying what engine is in it.
pub const TEMPLATE_INFO: &str = "template.ron";

/// What a template says about the engine inside it, in [`TEMPLATE_INFO`].
/// `automata-cli templates pack` writes it, so CI's templates carry the
/// engine they were built from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateInfo {
    /// The engine version (from `Cargo.toml`).
    pub version: String,
    /// The newest scene file version its engine reads
    /// ([`automata_core::scene_file::SCENE_FILE_VERSION`]).
    pub scene_format: u32,
    /// When its engine's code was committed (Unix seconds; 0 unknown, as
    /// in templates from before it was stamped). See [`template_behind`].
    #[serde(default)]
    pub built: u64,
    /// A hash of the engine sources it was built from ("" unknown). Two
    /// builds with the same hash make the same templates.
    #[serde(default)]
    pub source: String,
}

/// When this engine's code was committed (Unix seconds), 0 when unknown
/// (built without git). Versions stay the same between releases while
/// fixes land, so this is how an engine tells an older template.
pub const ENGINE_BUILT: u64 = parse_u64(env!("AUTOMATA_BUILT"));

/// A hash of the engine sources templates are built from ("" when unknown,
/// built without git): see [`TemplateInfo::source`].
pub const ENGINE_SOURCE: &str = env!("AUTOMATA_SOURCE");

/// Whether a build stamped `built` and `source` is older than this engine:
/// committed earlier *and* from different engine sources (a commit that
/// only touched the installer or CI makes a newer engine, not a different
/// one). Unstamped builds (`built` 0) count as older; an engine that
/// doesn't know its own build (built without git) calls nothing older.
#[must_use]
pub fn older_build(built: u64, source: &str) -> bool {
    if ENGINE_BUILT == 0 || ENGINE_SOURCE.is_empty() {
        return false;
    }
    built < ENGINE_BUILT && source != ENGINE_SOURCE
}

/// The build stamp (`built`, `source`) inside an engine extension file
/// (`automata/_core….so`/`.pyd`), from the `AUTOMATA_BUILD_STAMP:` string
/// automata-python carries. `None` for an extension from before the stamp,
/// or a file that can't be read.
#[must_use]
pub fn engine_build_in(file: &Path) -> Option<(u64, String)> {
    let bytes = std::fs::read(file).ok()?;
    engine_build_in_bytes(&bytes)
}

fn engine_build_in_bytes(bytes: &[u8]) -> Option<(u64, String)> {
    const MARK: &[u8] = b"AUTOMATA_BUILD_STAMP:";
    let at = bytes.windows(MARK.len()).position(|w| w == MARK)? + MARK.len();
    let rest = &bytes[at..bytes.len().min(at + 64)];
    let end = rest.iter().position(|&b| b == b';')?;
    let text = std::str::from_utf8(&rest[..end]).ok()?;
    let (built, source) = text.split_once(':')?;
    Some((built.parse().ok()?, source.to_string()))
}

/// This engine's build for people: `"0.1.0 (built 2026-12-12 19:24 UTC,
/// source d2861bdb)"`, as `automata.build_label()` says it.
#[must_use]
pub fn build_label() -> String {
    build_label_of(VERSION, ENGINE_BUILT, ENGINE_SOURCE)
}

/// [`build_label`] for any build: a template's, or a project's engine.
#[must_use]
pub fn build_label_of(version: &str, built: u64, source: &str) -> String {
    automata_stamp::label(version, built, source)
}

const fn parse_u64(text: &str) -> u64 {
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut n: u64 = 0;
    while i < bytes.len() {
        let d = bytes[i];
        if !d.is_ascii_digit() {
            return 0;
        }
        n = n * 10 + (d - b'0') as u64;
        i += 1;
    }
    n
}

impl TemplateInfo {
    /// This engine's.
    #[must_use]
    pub fn current() -> Self {
        Self {
            version: VERSION.to_string(),
            scene_format: automata_core::scene_file::SCENE_FILE_VERSION,
            built: ENGINE_BUILT,
            source: ENGINE_SOURCE.to_string(),
        }
    }

    /// As RON, for [`TEMPLATE_INFO`].
    #[must_use]
    pub fn to_ron(&self) -> String {
        format!(
            "(version: {:?}, scene_format: {}, built: {}, source: {:?})\n",
            self.version, self.scene_format, self.built, self.source
        )
    }
}

/// Templates from before [`TEMPLATE_INFO`] read scene files up to version 1.
const UNSTAMPED_SCENE_FORMAT: u32 = 1;

/// A platform a game can be exported to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Target {
    /// 64-bit Linux (`x86_64`, glibc).
    Linux,
    /// 64-bit Windows 10+ (`x86_64`).
    Windows,
    /// macOS 11+ on Apple Silicon and Intel, as one universal `.app`.
    MacOS,
    /// Android 7+ phones and tablets (`arm64-v8a`, and `x86_64` for
    /// emulators), as a signed APK.
    Android,
    /// Desktop and phone browsers (WebGL2), as a folder for any static web
    /// host plus a zip for itch.io.
    Web,
    /// A dedicated server for 64-bit Linux: the game run headless, hosting
    /// for players who join (see [`server`]). Built from the Linux
    /// template; not part of [`Target::ALL`].
    Server,
}

impl Target {
    /// Every supported target.
    pub const ALL: [Target; 5] = [
        Target::Linux,
        Target::Windows,
        Target::MacOS,
        Target::Android,
        Target::Web,
    ];

    /// The desktop targets (a template with a launcher and Python).
    pub const DESKTOP: [Target; 3] = [Target::Linux, Target::Windows, Target::MacOS];

    /// Short name (`linux`, `windows`, `macos`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Target::Linux => "linux",
            Target::Windows => "windows",
            Target::MacOS => "macos",
            Target::Android => "android",
            Target::Web => "web",
            Target::Server => "server",
        }
    }

    /// Display name.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Target::Linux => "Linux",
            Target::Windows => "Windows",
            Target::MacOS => "macOS",
            Target::Android => "Android",
            Target::Web => "Web",
            Target::Server => "Dedicated server",
        }
    }

    /// Platform with architecture (`linux-x86_64`).
    #[must_use]
    pub fn triple(self) -> &'static str {
        match self {
            Target::Linux => "linux-x86_64",
            Target::Windows => "windows-x86_64",
            Target::MacOS => "macos-universal",
            Target::Android => "android",
            Target::Web => "web",
            Target::Server => "server-linux-x86_64",
        }
    }

    /// The target whose template a build of this one uses (a server uses
    /// Linux's).
    #[must_use]
    pub fn template_target(self) -> Target {
        match self {
            Target::Server => Target::Linux,
            t => t,
        }
    }

    /// The launcher's file name inside a template (the template APK for
    /// Android, the page for the web).
    #[must_use]
    pub fn player_file(self) -> &'static str {
        match self {
            Target::Linux | Target::MacOS | Target::Server => "automata-player",
            Target::Windows => "automata-player.exe",
            Target::Android => android::TEMPLATE_FILE,
            Target::Web => web::PAGE,
        }
    }

    /// The executable suffix.
    #[must_use]
    pub fn exe_suffix(self) -> &'static str {
        match self {
            Target::Linux | Target::MacOS | Target::Server => "",
            Target::Windows => ".exe",
            Target::Android => ".apk",
            Target::Web => ".html",
        }
    }

    /// The archive extension for exported builds (Android builds are an
    /// APK already).
    #[must_use]
    pub fn archive_ext(self) -> &'static str {
        match self {
            Target::Linux | Target::Server => "tar.gz",
            Target::Windows | Target::MacOS | Target::Web => "zip",
            Target::Android => "apk",
        }
    }

    /// The target this program runs on, if supported.
    #[must_use]
    pub fn host() -> Option<Target> {
        if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            Some(Target::Linux)
        } else if cfg!(all(windows, target_arch = "x86_64")) {
            Some(Target::Windows)
        } else if cfg!(target_os = "macos") {
            Some(Target::MacOS)
        } else {
            None
        }
    }

    /// Parses `linux` / `windows` / `macos` / `android` / `web` (`mac` and
    /// `osx` mean macOS too; `browser` and `html5` the web).
    #[must_use]
    pub fn parse(s: &str) -> Option<Target> {
        let is = |names: &[&str]| names.iter().any(|a| a.eq_ignore_ascii_case(s.trim()));
        if is(&["mac", "osx"]) {
            return Some(Target::MacOS);
        }
        if is(&["browser", "html5", "html"]) {
            return Some(Target::Web);
        }
        if is(&["server", "dedicated", "dedicated-server"]) {
            return Some(Target::Server);
        }
        Target::ALL
            .into_iter()
            .find(|t| t.name().eq_ignore_ascii_case(s.trim()))
    }

    /// The template archive name (`automata-template-linux-x86_64.tar.gz`,
    /// `automata-template-android.apk`).
    #[must_use]
    pub fn template_archive(self) -> String {
        match self.template_target() {
            Target::Android => "automata-template-android.apk".into(),
            t => format!("automata-template-{}.tar.gz", t.triple()),
        }
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// A project's export settings (`build.ron`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildConfig {
    /// The game's name: the window title, executable, and folder name.
    pub name: String,
    /// Version, used in archive names.
    pub version: String,
    /// The scene the game starts in (relative to the project), for Oberon
    /// projects.
    pub start_scene: Option<String>,
    /// A Python script to run instead of a scene (code-first games).
    pub main_script: Option<String>,
    /// Window size in pixels.
    pub resolution: (u32, u32),
    /// Platforms to export.
    pub targets: Vec<Target>,
    /// Output folder (relative to the project).
    pub output: String,
    /// Also write a `.tar.gz` / `.zip` of each build.
    pub archive: bool,
    /// Extra paths to leave out (relative to the project; a trailing `/`
    /// means a folder). Build output, `.oberon/`, caches and VCS folders are
    /// always left out.
    pub exclude: Vec<String>,
    /// On-screen thumbsticks and buttons for touch screens (Android), which
    /// hold the game's keys. `None`: no touch controls.
    pub touch_controls: Option<TouchControls>,
    /// Android app settings.
    pub android: AndroidConfig,
    /// macOS app settings.
    pub macos: MacOsConfig,
    /// Steam: the app id and the Steamworks SDK (desktop builds).
    pub steam: steam::SteamConfig,
    /// How a dedicated server build hosts (`--target server`).
    pub server: server::ServerConfig,
    /// The relay that join codes go through (`automata-cli relay`):
    /// `"relay.example.com"` (port 7778 unless given), an IP address, or
    /// a `ws://` URL. `ctx.net.host(relay=True)` hosts through it and
    /// `ctx.net.join("ABCD-12")` joins through it. Empty: none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub relay: String,
}

/// macOS app settings (`build.ron`'s `macos`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MacOsConfig {
    /// The bundle identifier (`com.yourname.game`). Empty: the Android app
    /// ID's default, `com.example.<name>`. macOS keeps a game's settings
    /// and permissions under it, so choose it before release.
    pub bundle_id: String,
    /// The app icon: a square PNG (16 to 1024 pixels, a power of two; 1024
    /// looks sharpest) or an `.icns` file, relative to the project. Empty:
    /// the standard app icon.
    pub icon: String,
}

/// Android app settings (`build.ron`'s `android`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AndroidConfig {
    /// The app ID (`com.yourname.game`). Empty: `com.example.<name>`,
    /// fine for testing; set your own before publishing, since it can't
    /// change once people install the game.
    pub package: String,
    /// The version Android compares for updates: raise it with each
    /// release.
    pub version_code: u32,
    /// Your release signing key: a PEM file (`automata-cli keygen` makes
    /// one), relative to the project folder, absolute, or under `~/`. Keep
    /// it outside the project. Empty: this machine's debug key, for
    /// testing. `$AUTOMATA_ANDROID_RELEASE_KEY` takes precedence.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    /// The processors to include: `arm64-v8a` (phones and tablets) and
    /// `x86_64` (emulators on PCs). Empty: every one in the template.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub abis: Vec<String>,
}

impl Default for AndroidConfig {
    fn default() -> Self {
        Self {
            package: String::new(),
            version_code: 1,
            key: String::new(),
            abis: Vec::new(),
        }
    }
}

/// The Android processor types (ABIs) builds can include.
pub const ANDROID_ABIS: [&str; 4] = ["arm64-v8a", "x86_64", "armeabi-v7a", "x86"];

/// Parses a comma-separated list of Android ABIs (empty: all in the
/// template).
///
/// # Errors
///
/// When a name isn't an Android ABI.
pub fn parse_android_abis(list: &str) -> Result<Vec<String>, String> {
    let mut abis = Vec::new();
    for abi in list.split(',').map(str::trim).filter(|a| !a.is_empty()) {
        if !ANDROID_ABIS.contains(&abi) {
            return Err(format!(
                "`{abi}` is not an Android processor type (use {})",
                ANDROID_ABIS.join(", ")
            ));
        }
        if !abis.iter().any(|a| a == abi) {
            abis.push(abi.to_string());
        }
    }
    Ok(abis)
}

/// Checks an Android app ID: at least two dot-separated parts, each a
/// letter followed by letters, digits or `_`.
///
/// # Errors
///
/// What's wrong with it.
pub fn check_android_package(package: &str) -> Result<(), String> {
    let parts: Vec<&str> = package.split('.').collect();
    if parts.len() < 2 {
        return Err(format!(
            "the Android app ID `{package}` needs at least two parts, like com.yourname.game"
        ));
    }
    for part in parts {
        let ok = part.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !ok {
            return Err(format!(
                "the Android app ID `{package}`: each part must start with a letter and hold only letters, digits and _ (like com.yourname.game)"
            ));
        }
    }
    Ok(())
}

/// Checks a macOS bundle identifier: at least two dot-separated parts of
/// letters, digits, `-` and `.`.
///
/// # Errors
///
/// What's wrong with it.
pub fn check_bundle_id(id: &str) -> Result<(), String> {
    let parts: Vec<&str> = id.split('.').collect();
    let ok = parts.len() >= 2
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "the macOS bundle ID `{id}` must be at least two dot-separated parts of letters, digits and -, like com.yourname.game"
        ))
    }
}

/// On-screen controls for touch screens (`build.ron`'s `touch_controls`),
/// read by `ctx.input.touch_controls` in the game.
///
/// ```ron
/// touch_controls: Some((
///     sticks: [(side: Left, keys: ["forward", "left", "back", "right"])],
///     buttons: [(key: "jump", label: "Jump")],
/// )),
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TouchControls {
    /// Thumbsticks, one per side at most. Each appears where the thumb
    /// lands on its half of the screen and holds its keys as it's pushed.
    pub sticks: Vec<TouchStick>,
    /// Buttons around the bottom-right corner (the first in the corner),
    /// up to six. Each holds its key while a finger is on it.
    pub buttons: Vec<TouchButton>,
    /// Dragging on the free part of this side moves `ctx.input.mouse_delta`
    /// (mouse look). Not a side with a stick.
    pub look: Option<TouchSide>,
    /// When they're on the screen.
    pub show: TouchShow,
}

/// A touch thumbstick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TouchStick {
    /// Which half of the screen it lives on.
    pub side: TouchSide,
    /// The keys or actions it holds: four (up, left, down, right) or two
    /// (left, right).
    pub keys: Vec<String>,
}

/// A touch button.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TouchButton {
    /// The key or action it holds.
    pub key: String,
    /// The text on it (empty: the key).
    #[serde(default)]
    pub label: String,
}

/// A half of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TouchSide {
    /// The left half.
    Left,
    /// The right half.
    Right,
}

impl TouchSide {
    fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// When touch controls are shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TouchShow {
    /// On touch screens (Android).
    #[default]
    Auto,
    /// Everywhere; on a computer the mouse works them.
    Always,
    /// Only when a script turns them on (`touch_controls.visible`).
    Never,
}

impl TouchControls {
    /// What's wrong with these settings, as `build.ron` problems.
    #[must_use]
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (i, stick) in self.sticks.iter().enumerate() {
            let n = stick.keys.len();
            if n != 2 && n != 4 {
                out.push(format!(
                    "touch_controls: the {} stick has {n} keys; it needs four (up, left, down, right) or two (left, right)",
                    stick.side.name()
                ));
            }
            if stick.keys.iter().any(|k| k.trim().is_empty()) {
                out.push(format!(
                    "touch_controls: the {} stick has an empty key",
                    stick.side.name()
                ));
            }
            if self.sticks[..i].iter().any(|s| s.side == stick.side) {
                out.push(format!(
                    "touch_controls: two sticks on the {} side",
                    stick.side.name()
                ));
            }
        }
        if self.buttons.len() > 6 {
            out.push(format!(
                "touch_controls: {} buttons; up to 6 fit",
                self.buttons.len()
            ));
        }
        if self.buttons.iter().any(|b| b.key.trim().is_empty()) {
            out.push("touch_controls: a button has no key".into());
        }
        if let Some(side) = self.look {
            if self.sticks.iter().any(|s| s.side == side) {
                out.push(format!(
                    "touch_controls: look and a stick can't share the {} side",
                    side.name()
                ));
            }
        }
        out
    }

    /// The settings as `game.json` holds them (what
    /// `ctx.input.touch_controls.set` takes).
    #[must_use]
    pub fn to_json(&self) -> String {
        let keys = |keys: &[String]| {
            keys.iter()
                .map(|k| json_string(k))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let sticks = self
            .sticks
            .iter()
            .map(|s| {
                format!(
                    "{{\"side\": \"{}\", \"keys\": [{}]}}",
                    s.side.name(),
                    keys(&s.keys)
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let buttons = self
            .buttons
            .iter()
            .map(|b| {
                format!(
                    "{{\"key\": {}, \"label\": {}}}",
                    json_string(&b.key),
                    json_string(&b.label)
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let look = self
            .look
            .map_or_else(|| "null".to_string(), |s| format!("\"{}\"", s.name()));
        let show = match self.show {
            TouchShow::Auto => "auto",
            TouchShow::Always => "always",
            TouchShow::Never => "never",
        };
        format!(
            "{{\"sticks\": [{sticks}], \"buttons\": [{buttons}], \"look\": {look}, \"show\": \"{show}\"}}"
        )
    }
}

impl Default for BuildConfig {
    fn default() -> Self {
        Self {
            name: "My Game".into(),
            version: "0.1.0".into(),
            start_scene: None,
            main_script: None,
            resolution: (1280, 720),
            targets: vec![Target::Linux, Target::Windows],
            output: "build".into(),
            archive: true,
            exclude: vec!["tests/".into()],
            touch_controls: None,
            android: AndroidConfig::default(),
            macos: MacOsConfig::default(),
            steam: steam::SteamConfig::default(),
            server: server::ServerConfig::default(),
            relay: String::new(),
        }
    }
}

impl BuildConfig {
    /// Settings for a project: `build.ron` if present, otherwise defaults
    /// named after the folder, starting in `scene` (when given).
    #[must_use]
    pub fn for_project(project: &Path, scene: Option<&Path>) -> Self {
        if let Ok(cfg) = Self::load(project) {
            return cfg;
        }
        let mut cfg = Self::default();
        if let Some(name) = project.file_name().and_then(|n| n.to_str()) {
            cfg.name = title_case(name);
        }
        cfg.start_scene = scene
            .and_then(|s| {
                s.strip_prefix(project)
                    .ok()
                    .map(Path::to_path_buf)
                    .or(Some(s.to_path_buf()))
            })
            .map(|p| archive::slash_path(&p));
        cfg
    }

    /// Reads `build.ron` from `project`.
    ///
    /// # Errors
    ///
    /// When the file is missing or invalid.
    pub fn load(project: &Path) -> Result<Self, String> {
        let path = project.join(CONFIG_FILE);
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        ron::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Writes `build.ron` into `project`.
    ///
    /// # Errors
    ///
    /// When the file can't be written.
    pub fn save(&self, project: &Path) -> Result<(), String> {
        let pretty = ron::ser::PrettyConfig::new().struct_names(true);
        let text = ron::ser::to_string_pretty(self, pretty).map_err(|e| e.to_string())?;
        let path = project.join(CONFIG_FILE);
        std::fs::write(&path, format!("// Export settings for automata-cli and Oberon (Build → Build Settings).\n{text}\n"))
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The Android app ID: `android.package`, else `com.example.` and the
    /// game's name in lowercase letters and digits.
    #[must_use]
    pub fn android_package(&self) -> String {
        let set = self.android.package.trim();
        if !set.is_empty() {
            return set.to_string();
        }
        let mut name: String = self
            .name
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_lowercase())
            .collect();
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            name.insert_str(0, "game");
        }
        format!("com.example.{name}")
    }

    /// The macOS bundle identifier: `macos.bundle_id`, else
    /// `com.example.` and the game's name in lowercase letters and digits.
    #[must_use]
    pub fn macos_bundle_id(&self) -> String {
        let set = self.macos.bundle_id.trim();
        if set.is_empty() {
            let mut fallback = self.clone();
            fallback.android.package.clear();
            fallback.android_package()
        } else {
            set.to_string()
        }
    }

    /// The executable / folder name: the game name without characters
    /// file systems reject.
    #[must_use]
    pub fn file_name(&self) -> String {
        let clean: String = self
            .name
            .chars()
            .filter(|c| {
                !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
                    && !c.is_control()
            })
            .collect();
        let clean = clean.trim().trim_end_matches('.').to_string();
        if clean.is_empty() {
            "Game".into()
        } else {
            clean
        }
    }
}

fn title_case(s: &str) -> String {
    s.split(['_', '-', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map_or_else(String::new, |f| {
                f.to_uppercase().collect::<String>() + c.as_str()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// How serious a check result is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Progress.
    Info,
    /// Suspicious but exportable.
    Warning,
    /// The export can't continue.
    Error,
}

/// A progress or problem message from an export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// How serious.
    pub level: Level,
    /// The text.
    pub text: String,
    /// The project file it's about (relative to the project), when known.
    pub file: Option<String>,
    /// The entity it's about (its name), when known.
    pub entity: Option<String>,
}

impl Message {
    fn new(level: Level, text: impl Into<String>) -> Self {
        Self {
            level,
            text: text.into(),
            file: None,
            entity: None,
        }
    }
    fn info(text: impl Into<String>) -> Self {
        Self::new(Level::Info, text)
    }
    fn warn(text: impl Into<String>) -> Self {
        Self::new(Level::Warning, text)
    }
    fn error(text: impl Into<String>) -> Self {
        Self::new(Level::Error, text)
    }
    /// Says which file it's about.
    fn in_file(mut self, file: &str) -> Self {
        self.file = Some(file.to_string());
        self
    }
}

/// Tags `out[from..]` with `file` and `entity` where they say nothing yet.
fn tag(out: &mut [Message], from: usize, file: &str, entity: Option<&str>) {
    for m in out.iter_mut().skip(from) {
        if m.file.is_none() {
            m.file = Some(file.to_string());
        }
        if m.entity.is_none() {
            m.entity = entity.map(str::to_string);
        }
    }
}

/// Checks a project before exporting: the start scene loads, every script,
/// model, material, sound and font it names exists inside the project
/// (only the project folder ships), and a start point is set.
#[must_use]
pub fn validate(project: &Path, cfg: &BuildConfig) -> Vec<Message> {
    validate_language(project, cfg, None)
}

/// [`validate`] for one language (`--lang ja`): only that language's font and
/// missing texts are reported, and a code the tables don't have is an error.
/// `None` checks every language.
#[must_use]
pub fn validate_language(
    project: &Path,
    cfg: &BuildConfig,
    language: Option<&str>,
) -> Vec<Message> {
    let mut out = Vec::new();
    if cfg.name.trim().is_empty() {
        out.push(Message::error("The game has no name (build.ron: name)."));
    }
    match (&cfg.main_script, &cfg.start_scene) {
        (Some(main), _) => {
            let path = project.join(main);
            if !path.is_file() {
                out.push(Message::error(format!("Main script not found: {main}")).in_file(main));
            }
        }
        (None, Some(scene)) => {
            let path = project.join(scene);
            match std::fs::read_to_string(&path) {
                Err(e) => {
                    out.push(Message::error(format!("Start scene {scene}: {e}")).in_file(scene));
                }
                Ok(text) => match automata_core::scene_file::SceneFile::from_ron(&text) {
                    Err(e) => out.push(
                        Message::error(format!("Start scene {scene} doesn't load: {e}"))
                            .in_file(scene),
                    ),
                    Ok(file) => {
                        let base = path.parent().unwrap_or(project);
                        for entity in &file.entities {
                            let from = out.len();
                            check_entity(project, base, &file, entity, &mut out);
                            tag(&mut out, from, scene, entity.name.as_deref());
                        }
                        let from = out.len();
                        check_physics_settings(&file, &mut out);
                        tag(&mut out, from, scene, None);
                        let skip = Skip::new(project, cfg);
                        for entity in &file.entities {
                            if let Some(streamer) = &entity.world_streamer {
                                let from = out.len();
                                check_world(project, base, &skip, &streamer.file, &mut out);
                                tag(&mut out, from, scene, entity.name.as_deref());
                            }
                        }
                    }
                },
            }
        }
        (None, None) => out.push(Message::error(
            "Nothing to start: set a start scene or a main script (Build Settings).",
        )),
    }
    // Scripts name fonts relative to the scene's folder.
    let base = match (&cfg.main_script, &cfg.start_scene) {
        (None, Some(scene)) => project
            .join(scene)
            .parent()
            .map_or_else(|| project.to_path_buf(), Path::to_path_buf),
        _ => project.to_path_buf(),
    };
    check_fonts(project, &base, &Skip::new(project, cfg), &mut out);
    check_strings(project, &base, &Skip::new(project, cfg), language, &mut out);
    check_projectile_prefabs(project, &Skip::new(project, cfg), &mut out);
    if cfg.targets.is_empty() {
        out.push(Message::error("No target platforms selected."));
    }
    if cfg.targets.contains(&Target::MacOS) {
        out.extend(
            macos::problems(project, cfg)
                .into_iter()
                .map(Message::error),
        );
    }
    cfg.steam.check(project, &cfg.targets, &mut out);
    if let Some(touch) = &cfg.touch_controls {
        out.extend(touch.problems().into_iter().map(Message::error));
        if cfg.main_script.is_some() {
            out.push(Message::warn(
                "touch_controls work in scene games; a main script sets up its own (ctx.input.touch_controls).",
            ));
        }
    }
    out
}

/// Checks what one entity of the start scene names: its script, model,
/// material, sound, animation graph, collider and joint.
fn check_entity(
    project: &Path,
    base: &Path,
    file: &automata_core::scene_file::SceneFile,
    entity: &automata_core::scene_file::EntityData,
    out: &mut Vec<Message>,
) {
    if let Some(script) = &entity.script {
        if !base.join(&script.path).is_file() {
            out.push(Message::error(format!(
                "{}: script {} not found",
                entity.name.as_deref().unwrap_or("an entity"),
                script.path
            )));
        }
    }
    if let Some(automata_core::scene_file::PrimitiveData::Model { path }) =
        entity.mesh_visual.as_ref().map(|m| &m.primitive)
    {
        let who = entity.name.as_deref().unwrap_or("an entity");
        check_model(project, base, who, path, out);
    }
    if let Some(material) = entity
        .mesh_visual
        .as_ref()
        .map(|m| m.material.trim())
        .filter(|m| !m.is_empty())
    {
        let who = entity.name.as_deref().unwrap_or("an entity");
        check_material(project, base, who, material, out);
    }
    if let Some(post) = entity
        .post_shader
        .as_ref()
        .map(|p| p.shader.trim())
        .filter(|p| !p.is_empty())
    {
        let who = entity.name.as_deref().unwrap_or("an entity");
        check_post_shader(project, base, who, post, out);
    }
    if let Some(source) = &entity.audio_source {
        let who = entity.name.as_deref().unwrap_or("an entity");
        check_sound(project, base, who, &source.clip, out);
    }
    if let Some(emitter) = &entity.particle_emitter {
        let who = entity.name.as_deref().unwrap_or("an entity");
        check_particles(project, base, who, emitter, 0, out);
    }
    if let Some(video) = &entity.video_player {
        let who = entity.name.as_deref().unwrap_or("an entity");
        check_video(project, base, who, video, entity.mesh_visual.is_some(), out);
    }
    if let Some(player) = &entity.cutscene_player {
        check_cutscene(project, base, file, entity, player, out);
    }
    if let Some(net) = &entity.network_object {
        let who = entity.name.as_deref().unwrap_or("an entity");
        check_network_object(who, net, &entity.attributes, out);
        if net.authority == automata_core::Authority::Predicted
            && entity.character_controller.is_none()
        {
            out.push(Message::warn(format!(
                "{who}: a Predicted Network Object moves with a Character Controller, \
                 which it doesn't have (it'll slide through walls)"
            )));
        }
    }
    if let Some(graph) = entity
        .animation
        .as_ref()
        .map(|a| a.graph.trim())
        .filter(|g| !g.is_empty())
    {
        let who = entity.name.as_deref().unwrap_or("an entity");
        let model = match entity.mesh_visual.as_ref().map(|m| &m.primitive) {
            Some(automata_core::scene_file::PrimitiveData::Model { path }) => Some(path.as_str()),
            _ => None,
        };
        let files = entity
            .animation
            .as_ref()
            .map_or(&[][..], |a| a.clip_files.as_slice());
        check_anim_graph(project, base, who, graph, model, files, out);
    }
    if let Some(animation) = entity.animation.as_ref() {
        if !animation.clip_files.is_empty() {
            check_clip_files(project, base, file, entity, &animation.clip_files, out);
        }
    }
    if let Some(collider) = &entity.collider_3d {
        let who = entity.name.as_deref().unwrap_or("an entity");
        let body = entity.rigid_body.as_ref().map(|b| b.body_type);
        if let Some(problem) = automata_physics::collider_problem(&collider.shape, body) {
            out.push(Message::error(format!("{who}: {problem}")));
        } else if let Some(model) = collider.shape.model().filter(|m| !m.trim().is_empty()) {
            // An empty model is the entity's own mesh.
            check_model(project, base, who, model, out);
        }
    }
    check_physics_parts(file, entity, out);
}

/// Checks an entity's joint, Force Zone, Character Motor, Hit Volume and
/// Vehicle.
fn check_physics_parts(
    file: &automata_core::scene_file::SceneFile,
    entity: &automata_core::scene_file::EntityData,
    out: &mut Vec<Message>,
) {
    if let Some(joint) = &entity.joint {
        check_joint(file, entity, joint, out);
    }
    if entity.force_zone.is_some() {
        check_zone(entity, out);
    }
    if entity.character_motor.is_some() && entity.character_controller.is_none() {
        let who = entity.name.as_deref().unwrap_or("an entity");
        out.push(Message::warn(format!(
            "{who}: its Character Motor needs a Character Controller on the same entity to move it"
        )));
    }
    if let Some(volume) = &entity.hit_volume {
        check_hit_volume(file, entity, volume, out);
    }
    if let Some(projectile) = &entity.projectile {
        check_projectile(entity, projectile, out);
    }
    if let Some(vehicle) = &entity.vehicle {
        check_vehicle(entity, vehicle, out);
    }
}

/// Checks the fonts scripts name: every string literal ending in `.ttf` or
/// `.otf` in a shipped `.py` file must be a font file inside the project
/// that ships. (A game with a missing font still runs, drawing with the
/// built-in one, which is easy to miss.)
fn check_fonts(project: &Path, base: &Path, skip: &Skip, out: &mut Vec<Message>) {
    let mut seen = std::collections::HashSet::new();
    for (script, line, font) in font_literals(project, skip) {
        // A script may belong to a scene in a subfolder (another level, or
        // a demo kept inside the project): its fonts can be named relative
        // to any folder it sits in, as well as the start scene's.
        let mut bases = vec![base.to_path_buf()];
        let script_path = automata_assets::join_relative(project, &script);
        for dir in script_path.ancestors().skip(1) {
            if !dir.starts_with(project) {
                break;
            }
            bases.push(dir.to_path_buf());
        }
        if seen.insert((font.clone(), bases.clone())) {
            check_font(
                project,
                &bases,
                skip,
                &format!("{script}:{line}"),
                &font,
                out,
            );
        }
    }
}

/// Checks one font a game names (`who` says where): it should be a font
/// file inside the project that ships, found relative to one of `bases`
/// (the first is where the message says it looked).
///
/// Problems are warnings, not errors: a font that doesn't load draws its
/// text in the built-in font, so the game still runs.
fn check_font(
    project: &Path,
    bases: &[PathBuf],
    skip: &Skip,
    who: &str,
    font: &str,
    out: &mut Vec<Message>,
) {
    const FALLBACK: &str = "its text will use the built-in font";
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let candidates: Vec<PathBuf> = if Path::new(font).is_absolute() {
        vec![PathBuf::from(font)]
    } else {
        bases
            .iter()
            .map(|b| automata_assets::join_relative(b, font))
            .collect()
    };
    let Some(file) = candidates.iter().find(|f| f.is_file()).cloned() else {
        let looked = candidates
            .first()
            .map_or_else(|| font.to_string(), |p| p.display().to_string());
        out.push(Message::warn(format!(
            "{who}: font {font} not found (looked for {looked}); {FALLBACK}. Copy the \
             font file there, or drop it onto the editor to import it into fonts/"
        )));
        return;
    };
    let shipped = canon(&file)
        .strip_prefix(canon(project))
        .ok()
        .map(archive::slash_path);
    match shipped {
        None => out.push(Message::warn(format!(
            "{who}: font {font} is outside the project folder and won't ship, so \
             {FALLBACK} (drop it into the editor to import it into fonts/)"
        ))),
        Some(rel) if skip.excluded(&rel) => out.push(Message::warn(format!(
            "{who}: font {font} is excluded from the build (build.ron: exclude), so \
             {FALLBACK}"
        ))),
        Some(_) if !is_font_file(&file) => out.push(Message::warn(format!(
            "{who}: {font} isn't a TrueType or OpenType font, so {FALLBACK}"
        ))),
        Some(_) => {}
    }
}

/// Checks the string tables (`lang/*.csv`): they ship, their language
/// fonts are fonts that ship, and mistakes in them are warned about, with
/// the keys a language lacks (those show in the first language).
fn check_strings(
    project: &Path,
    base: &Path,
    skip: &Skip,
    language: Option<&str>,
    out: &mut Vec<Message>,
) {
    let table = automata_core::StringTable::load(base);
    // `--lang ja`: the row of the table that language heads, if it has one.
    let only = language.map(|code| (code, table.language_index(code)));
    let wanted = only.and_then(|(_, at)| at);
    if table.files.is_empty() {
        if let Some((code, _)) = only {
            out.push(Message::error(format!(
                "--lang {code}: the project has no string tables (lang/*.csv)"
            )));
        }
        return;
    }
    if let Some((code, None)) = only {
        out.push(Message::error(format!(
            "--lang {code}: lang/*.csv has no {code} column (it has {})",
            table.languages.join(", ")
        )));
    }
    for file in &table.files {
        let rel = std::fs::canonicalize(base.join(file))
            .ok()
            .and_then(|p| {
                let root = std::fs::canonicalize(project).ok()?;
                p.strip_prefix(root).ok().map(archive::slash_path)
            })
            .unwrap_or_else(|| file.clone());
        if skip.excluded(&rel) {
            out.push(Message::error(format!(
                "{file} is excluded from the build (build.ron: exclude), so ctx.tr would \
                 show keys instead of text"
            )));
        }
    }
    for problem in &table.problems {
        out.push(Message::warn(problem.clone()));
    }
    let mut seen = std::collections::HashSet::new();
    for (i, font) in table.fonts.iter().enumerate() {
        if wanted.is_some_and(|at| at != i) {
            continue;
        }
        if !font.is_empty() && seen.insert(font.clone()) {
            let who = format!("lang/*.csv @font ({})", table.languages[i]);
            check_font(project, &[base.to_path_buf()], skip, &who, font, out);
        }
    }
    for (language, keys) in table.untranslated() {
        if wanted.is_some_and(|at| table.language_index(&language) != Some(at)) {
            continue;
        }
        let shown: Vec<&str> = keys.iter().take(4).map(String::as_str).collect();
        let more = if keys.len() > shown.len() {
            ", …"
        } else {
            ""
        };
        out.push(Message::warn(format!(
            "lang/*.csv: {} key{} without {language} text ({}{more}); they show in {}",
            keys.len(),
            if keys.len() == 1 { "" } else { "s" },
            shown.join(", "),
            table.languages[0]
        )));
    }
}

/// Whether `path` starts like a TrueType / OpenType font (or collection).
fn is_font_file(path: &Path) -> bool {
    let mut head = [0u8; 4];
    std::fs::File::open(path)
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head))
        .is_ok()
        && matches!(&head, [0, 1, 0, 0] | b"OTTO" | b"true" | b"ttcf")
}

/// Every `.ttf` / `.otf` string literal in the project's shipped `.py`
/// files: (script, line, literal), in a stable order.
fn font_literals(project: &Path, skip: &Skip) -> Vec<(String, usize, String)> {
    let mut scripts = Vec::new();
    let mut stack = vec![project.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(items) = std::fs::read_dir(&dir) else {
            continue;
        };
        for item in items.flatten() {
            let path = item.path();
            let rel = archive::slash_path(path.strip_prefix(project).unwrap_or(&path));
            if skip.excluded(&rel) || scripts.len() > 5000 {
                continue;
            }
            match item.file_type() {
                Ok(t) if t.is_dir() => stack.push(path),
                Ok(_)
                    if path
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("py"))
                        && !is_test_script(&rel) =>
                {
                    scripts.push((rel, path));
                }
                _ => {}
            }
        }
    }
    scripts.sort();
    let mut found = Vec::new();
    for (rel, path) in scripts {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let mut docstring = None;
        for (i, line) in text.lines().enumerate() {
            for literal in string_literals(line, &mut docstring) {
                let font = Path::new(&literal).extension().is_some_and(|e| {
                    e.eq_ignore_ascii_case("ttf") || e.eq_ignore_ascii_case("otf")
                });
                // f-strings and format templates can't be checked.
                if font && !literal.contains('{') {
                    found.push((rel.clone(), i + 1, literal.replace('\\', "/")));
                }
            }
        }
    }
    found
}

/// Whether a script (`/`-separated, relative to the project) is a test:
/// in a `tests/` folder or named like pytest's (`test_*.py`, `*_test.py`,
/// `conftest.py`). Tests don't run in the game, and they name fonts that
/// don't exist on purpose.
fn is_test_script(rel: &str) -> bool {
    let mut parts: Vec<&str> = rel.split('/').collect();
    let name = parts.pop().unwrap_or_default().to_ascii_lowercase();
    parts.iter().any(|p| p.eq_ignore_ascii_case("tests"))
        || name.starts_with("test_")
        || name.ends_with("_test.py")
        || name == "conftest.py"
}

/// The single-line string literals of one line of Python (comments
/// skipped; escapes kept as written, which is fine for paths).
///
/// Triple-quoted strings (docstrings, long text) are skipped: they
/// describe fonts rather than name them. `triple` carries an unclosed one
/// (its quote character) from line to line.
fn string_literals(line: &str, triple: &mut Option<char>) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = line.chars();
    if let Some(q) = *triple {
        if !skip_triple(&mut chars, q) {
            return out;
        }
        *triple = None;
    }
    while let Some(c) = chars.next() {
        match c {
            '#' => break,
            '"' | '\'' if twice(&chars, c) => {
                chars.nth(1);
                if !skip_triple(&mut chars, c) {
                    *triple = Some(c);
                    break;
                }
            }
            '"' | '\'' => {
                let mut text = String::new();
                let mut closed = false;
                while let Some(d) = chars.next() {
                    if d == '\\' {
                        text.push(d);
                        if let Some(e) = chars.next() {
                            text.push(e);
                        }
                    } else if d == c {
                        closed = true;
                        break;
                    } else {
                        text.push(d);
                    }
                }
                if closed {
                    out.push(text);
                }
            }
            _ => {}
        }
    }
    out
}

/// Whether the next two characters are both `q`.
fn twice(chars: &std::str::Chars<'_>, q: char) -> bool {
    let mut ahead = chars.clone();
    ahead.next() == Some(q) && ahead.next() == Some(q)
}

/// Moves `chars` past the closing `q` `q` `q` of a triple-quoted string;
/// false when the line ends first.
fn skip_triple(chars: &mut std::str::Chars<'_>, q: char) -> bool {
    while let Some(d) = chars.next() {
        if d == '\\' {
            chars.next();
        } else if d == q && twice(chars, q) {
            chars.nth(1);
            return true;
        }
    }
    false
}

/// Warns about a joint that can't hold anything: no body of its own, or a
/// partner name no entity has (a script might spawn it, so not an error).
fn check_joint(
    file: &automata_core::scene_file::SceneFile,
    entity: &automata_core::scene_file::EntityData,
    joint: &automata_physics::Joint,
    out: &mut Vec<Message>,
) {
    let who = entity.name.as_deref().unwrap_or("an entity");
    if entity.rigid_body.is_none() {
        out.push(Message::warn(format!(
            "{who}: its Joint needs a Rigidbody on the same entity"
        )));
    }
    if let Some(partner) = &joint.connected {
        let found = file
            .entities
            .iter()
            .any(|e| e.name.as_deref() == Some(partner.as_str()) && !std::ptr::eq(e, entity));
        if !found {
            out.push(Message::warn(format!(
                "{who}: its Joint is connected to {partner:?}, but no entity has that name"
            )));
        }
    }
}

/// Warns about a Force Zone that can't push: no collider to give it a
/// shape, or one that isn't a trigger (nothing gets inside).
fn check_zone(entity: &automata_core::scene_file::EntityData, out: &mut Vec<Message>) {
    let who = entity.name.as_deref().unwrap_or("an entity");
    let sensor = entity
        .collider_3d
        .as_ref()
        .map(|c| c.sensor)
        .or_else(|| entity.collider_2d.as_ref().map(|c| c.sensor));
    match sensor {
        None => out.push(Message::warn(format!(
            "{who}: its Force Zone needs a collider on the same entity (its shape is the zone)"
        ))),
        Some(false) => out.push(Message::warn(format!(
            "{who}: its Force Zone's collider isn't a trigger, so nothing gets inside"
        ))),
        Some(true) => {}
    }
}

/// Checks a Hit Volume: a shape with a size, and when animation events
/// switch it, something animated on it or on what it's attached to.
fn check_hit_volume(
    file: &automata_core::scene_file::SceneFile,
    entity: &automata_core::scene_file::EntityData,
    volume: &automata_physics::HitVolume,
    out: &mut Vec<Message>,
) {
    let who = entity.name.as_deref().unwrap_or("an entity");
    if let Some(problem) = volume.shape.problem() {
        out.push(Message::error(format!("{who}: its Hit Volume: {problem}")));
    }
    let events = !volume.on_event.trim().is_empty() || !volume.off_event.trim().is_empty();
    if !events {
        return;
    }
    let animated = entity.animation.is_some()
        || entity.attach.as_ref().is_some_and(|a| {
            file.entities
                .iter()
                .any(|e| e.name.as_deref() == Some(a.to.as_str()) && e.animation.is_some())
        });
    if !animated {
        out.push(Message::warn(format!(
            "{who}: its Hit Volume waits for animation events, but neither it nor what it's \
             attached to plays an animation (attach it to a bone of an animated model)"
        )));
    }
}

/// Checks the Projectiles of the project's prefab files (scripts fire
/// them, so the start scene doesn't name them).
/// A World Streamer's world: the file reads, ships, and each cell's file
/// reads, ships and has its entities' files (checked like the scene's).
/// A cell without a file is empty (a warning), and so is one without a
/// far stand-in when the world shows them.
fn check_world(project: &Path, base: &Path, skip: &Skip, rel: &str, out: &mut Vec<Message>) {
    use automata_core::world_stream::WorldFile;
    let rel = rel.trim();
    if rel.is_empty() {
        out.push(Message::warn(
            "the World Streamer has no world file and streams nothing",
        ));
        return;
    }
    let path = automata_assets::join_relative(base, rel);
    let shipped = |path: &Path| {
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        canon(path)
            .strip_prefix(canon(project))
            .is_ok_and(|r| !skip.excluded(&archive::slash_path(r)))
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        out.push(Message::error(format!("world {rel} not found")).in_file(rel));
        return;
    };
    if !shipped(&path) {
        out.push(Message::error(format!(
            "world {rel} is outside the project folder or left out of the export"
        )));
    }
    let file = match WorldFile::from_ron(&text) {
        Ok(file) => file,
        Err(e) => {
            out.push(Message::error(format!("world {rel} doesn't read: {e}")).in_file(rel));
            return;
        }
    };
    if file.cells.is_empty() {
        out.push(Message::warn(format!("world {rel} has no cells yet")));
    }
    let world_path = archive::slash_path(Path::new(rel));
    let mut empty = Vec::new();
    let mut no_stand_in = Vec::new();
    for &cell in &file.cells {
        let cell_rel = file.cell_scene(&world_path, cell);
        let cell_path = automata_assets::join_relative(base, &cell_rel);
        let Ok(text) = std::fs::read_to_string(&cell_path) else {
            empty.push(format!("({}, {})", cell.0, cell.1));
            continue;
        };
        if !shipped(&cell_path) {
            out.push(Message::error(format!(
                "cell {cell_rel} is left out of the export"
            )));
        }
        match automata_core::scene_file::SceneFile::from_ron(&text) {
            Ok(scene) => {
                for entity in &scene.entities {
                    let from = out.len();
                    check_entity(project, base, &scene, entity, out);
                    for m in &mut out[from..] {
                        m.text = format!("cell ({}, {}): {}", cell.0, cell.1, m.text);
                    }
                }
            }
            Err(e) => out.push(
                Message::error(format!("cell {cell_rel} doesn't read: {e}")).in_file(&cell_rel),
            ),
        }
        let far = automata_assets::join_relative(base, &file.far_mesh(&world_path, cell));
        if file.far_distance > 0.0 && !far.is_file() {
            no_stand_in.push(format!("({}, {})", cell.0, cell.1));
        }
    }
    if !empty.is_empty() {
        out.push(Message::warn(format!(
            "world {rel}: no file for cell(s) {} (they're empty)",
            empty.join(", ")
        )));
    }
    if !no_stand_in.is_empty() {
        out.push(Message::warn(format!(
            "world {rel}: cell(s) {} have no far stand-in (bake the world: \
             World tab → Bake, or automata-cli world bake)",
            no_stand_in.join(", ")
        )));
    }
}

fn check_projectile_prefabs(project: &Path, skip: &Skip, out: &mut Vec<Message>) {
    let mut prefabs = Vec::new();
    let mut stack = vec![project.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(items) = std::fs::read_dir(&dir) else {
            continue;
        };
        for item in items.flatten() {
            let path = item.path();
            let rel = archive::slash_path(path.strip_prefix(project).unwrap_or(&path));
            if skip.excluded(&rel) || prefabs.len() > 5000 {
                continue;
            }
            match item.file_type() {
                Ok(t) if t.is_dir() => stack.push(path),
                Ok(_)
                    if path
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("prefab")) =>
                {
                    prefabs.push((rel, path));
                }
                _ => {}
            }
        }
    }
    prefabs.sort();
    for (rel, path) in prefabs {
        let Some(file) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| automata_core::scene_file::SceneFile::from_ron(&text).ok())
        else {
            continue;
        };
        for entity in &file.entities {
            if let Some(projectile) = &entity.projectile {
                let from = out.len();
                check_projectile(entity, projectile, out);
                tag(out, from, &rel, entity.name.as_deref());
            }
        }
    }
}

/// Checks a Projectile: settings in range, and no body or collider of its
/// own (shots aren't rigid bodies: a collider would get in their way).
fn check_projectile(
    entity: &automata_core::scene_file::EntityData,
    projectile: &automata_physics::Projectile,
    out: &mut Vec<Message>,
) {
    let who = entity.name.as_deref().unwrap_or("an entity");
    if let Some(problem) = projectile.problem() {
        out.push(Message::error(format!("{who}: its Projectile: {problem}")));
    }
    if entity.rigid_body.is_some() || entity.collider_3d.is_some() || entity.collider_2d.is_some() {
        out.push(Message::warn(format!(
            "{who}: a Projectile moves on its own; remove its Rigid Body and Collider (a 2D shot \
             only needs a Sprite)"
        )));
    }
}

/// Warns about a Vehicle that can't drive: no dynamic body to be its
/// chassis, no collider to weigh it, or (3D) no wheels, or none driven.
fn check_vehicle(
    entity: &automata_core::scene_file::EntityData,
    vehicle: &automata_physics::Vehicle,
    out: &mut Vec<Message>,
) {
    let who = entity.name.as_deref().unwrap_or("an entity");
    let dynamic = entity
        .rigid_body
        .as_ref()
        .is_some_and(|b| b.body_type == automata_physics::BodyType::Dynamic);
    let flat = entity.collider_3d.is_none() && entity.collider_2d.is_some();
    let problem = if !dynamic {
        Some("its Vehicle needs a dynamic rigid body: that's the chassis")
    } else if entity.collider_3d.is_none() && entity.collider_2d.is_none() {
        Some("its Vehicle needs a collider to give the chassis its shape and weight")
    } else if flat {
        None
    } else if vehicle.wheels.is_empty() {
        Some("its Vehicle has no wheels, so it can't drive (3D vehicles ride on them)")
    } else if !vehicle.wheels.iter().any(|w| w.drives) {
        Some("none of its Vehicle's wheels drives, so the engine can't move it")
    } else {
        None
    };
    if let Some(problem) = problem {
        out.push(Message::warn(format!("{who}: {problem}")));
    }
}

/// Checks one model reference: the file and the files it uses (buffers,
/// textures, `.mtl`) exist and sit inside the project, so they ship.
fn check_model(project: &Path, base: &Path, who: &str, rel: &str, out: &mut Vec<Message>) {
    let file = if Path::new(rel).is_absolute() {
        PathBuf::from(rel)
    } else {
        automata_assets::join_relative(base, rel)
    };
    if !file.is_file() {
        out.push(Message::error(format!("{who}: model {rel} not found")));
        return;
    }
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let root = canon(project);
    if !canon(&file).starts_with(&root) {
        out.push(Message::error(format!(
            "{who}: model {rel} is outside the project folder and won't ship \
             (drop it into the editor to import it into models/)"
        )));
        return;
    }
    for dep in automata_assets::dependencies(&file) {
        let shown = dep
            .strip_prefix(&root)
            .unwrap_or(&dep)
            .display()
            .to_string();
        if !dep.is_file() {
            out.push(Message::warn(format!(
                "{who}: model {rel} uses {shown}, which is missing"
            )));
        } else if !canon(&dep).starts_with(&root) {
            out.push(Message::warn(format!(
                "{who}: model {rel} uses {shown}, outside the project; it won't ship"
            )));
        }
    }
}

/// Checks a material reference: the file exists inside the project and
/// reads, and the textures it names exist inside the project too.
fn check_material(project: &Path, base: &Path, who: &str, rel: &str, out: &mut Vec<Message>) {
    let file = if Path::new(rel).is_absolute() {
        PathBuf::from(rel)
    } else {
        automata_assets::join_relative(base, rel)
    };
    let Ok(text) = std::fs::read_to_string(&file) else {
        out.push(Message::error(format!("{who}: material {rel} not found")));
        return;
    };
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let root = canon(project);
    if !canon(&file).starts_with(&root) {
        out.push(Message::error(format!(
            "{who}: material {rel} is outside the project folder and won't ship"
        )));
        return;
    }
    if let Err(e) = automata_assets::MaterialFile::parse(&text) {
        out.push(Message::error(format!(
            "{who}: material {rel} doesn't read: {e}"
        )));
        return;
    }
    for dep in automata_assets::material::material_dependencies(&file) {
        let shown = canon(&dep);
        let shown = shown
            .strip_prefix(&root)
            .unwrap_or(&dep)
            .display()
            .to_string()
            .replace('\\', "/");
        if !dep.is_file() {
            out.push(Message::warn(format!(
                "{who}: material {rel} uses {shown}, which is missing"
            )));
        } else if !canon(&dep).starts_with(&root) {
            out.push(Message::warn(format!(
                "{who}: material {rel} uses {shown}, outside the project; it won't ship"
            )));
        } else if automata_assets::shader::is_shader_path(&dep) {
            if let Some(e) =
                shader_problem(&dep, &shown, automata_assets::shader::ShaderKind::Material)
            {
                out.push(Message::error(format!(
                    "{who}: material {rel}: shader {e} (it draws with the standard surface)"
                )));
            }
        }
    }
}

/// What's wrong with a shader file by the engine's rules, if anything.
fn shader_problem(
    file: &Path,
    name: &str,
    kind: automata_assets::shader::ShaderKind,
) -> Option<String> {
    match automata_assets::shader::load_shader_file(file, name, kind) {
        Ok(asset) => asset.error.as_ref().map(ToString::to_string),
        Err(e) => Some(e),
    }
}

/// Checks a Post Shader: the `.wgsl` exists inside the project and passes
/// the engine's checks.
/// A project file `rel` (relative to `base`, the scene's folder): its
/// path, or an error in `out` naming `what` when it's missing or outside
/// the project (where it wouldn't ship).
fn project_file(
    project: &Path,
    base: &Path,
    who: &str,
    what: &str,
    rel: &str,
    out: &mut Vec<Message>,
) -> Option<PathBuf> {
    let file = if Path::new(rel).is_absolute() {
        PathBuf::from(rel)
    } else {
        automata_assets::join_relative(base, rel)
    };
    if !file.is_file() {
        out.push(Message::error(format!("{who}: {what} {rel} not found")));
        return None;
    }
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    if !canon(&file).starts_with(canon(project)) {
        out.push(Message::error(format!(
            "{who}: {what} {rel} is outside the project folder and won't ship"
        )));
        return None;
    }
    Some(file)
}

/// How deep `automata check` follows sub-emitters' effect files.
const MAX_EFFECT_DEPTH: usize = 4;

/// A particle emitter's texture, mesh model, curves and sub-emitters'
/// effects (presets, or `.particles` files that exist and read — and
/// theirs in turn, a few levels down).
fn check_particles(
    project: &Path,
    base: &Path,
    who: &str,
    e: &automata_scene::ParticleEmitter,
    depth: usize,
    out: &mut Vec<Message>,
) {
    let texture = e.texture.trim();
    if !texture.is_empty() {
        if let Some(file) = project_file(project, base, who, "particle texture", texture, out) {
            if !automata_assets::material::is_image_path(&file) {
                out.push(Message::warn(format!(
                    "{who}: particle texture {texture} isn't an image the engine reads (.png, .jpg)"
                )));
            }
        }
    }
    let mesh = e.mesh.trim();
    if !mesh.is_empty()
        && !mesh.eq_ignore_ascii_case("cube")
        && !mesh.eq_ignore_ascii_case("sphere")
    {
        check_model(project, base, who, mesh, out);
    }
    if !mesh.is_empty() && e.ribbon {
        out.push(Message::warn(format!(
            "{who}: a ribbon draws as one strip, so its mesh {mesh} isn't used"
        )));
    }
    for (keys, name) in [
        (&e.size_curve, "size_curve"),
        (&e.opacity_curve, "opacity_curve"),
        (&e.speed_curve, "speed_curve"),
    ] {
        if let Some(problem) = automata_scene::curve_problem(keys) {
            out.push(Message::error(format!(
                "{who}: the particles' {name} {problem}"
            )));
        }
    }
    if let Some(problem) = automata_scene::gradient_problem(&e.gradient) {
        out.push(Message::error(format!(
            "{who}: the particles' gradient {problem}"
        )));
    }
    if e.sub_emitters.len() > automata_scene::MAX_SUB_EMITTERS {
        out.push(Message::error(format!(
            "{who}: an emitter has at most {} sub_emitters",
            automata_scene::MAX_SUB_EMITTERS
        )));
    }
    for sub in &e.sub_emitters {
        let effect = sub.effect.trim();
        if !automata_scene::ParticleEmitter::is_effect_file(effect) {
            if automata_scene::ParticleEmitter::preset(effect).is_none() {
                out.push(Message::error(format!(
                    "{who}: sub-emitter effect {effect:?} is neither a preset ({}) nor a .{} file",
                    automata_scene::PARTICLE_PRESETS.join(", ").to_lowercase(),
                    automata_scene::EFFECT_EXTENSION
                )));
            }
            continue;
        }
        let Some(file) = project_file(project, base, who, "particle effect", effect, out) else {
            continue;
        };
        let read = std::fs::read_to_string(&file)
            .map_err(|err| err.to_string())
            .and_then(|text| automata_scene::ParticleEmitter::from_ron(&text));
        match read {
            Err(err) => out.push(Message::error(format!(
                "{who}: particle effect {effect} doesn't read: {err}"
            ))),
            Ok(inner) if depth < MAX_EFFECT_DEPTH => {
                let inner_who = format!("{who} ({effect})");
                check_particles(project, base, &inner_who, &inner, depth + 1, out);
            }
            Ok(_) => {}
        }
    }
    if e.collision != automata_scene::ParticleCollision::None && e.follow_camera {
        out.push(Message::warn(format!(
            "{who}: particles that follow the camera wrap around it, so they don't collide"
        )));
    }
    if e.simulation == automata_scene::ParticleSimulation::Gpu && !e.can_simulate_on_gpu() {
        out.push(Message::warn(format!(
            "{who}: simulation is \"gpu\", but collisions, sub-emitters, trails, ribbons, \
             meshes, lights and follow_camera need the CPU, so it runs there"
        )));
    }
    if e.cull_distance > 0.0 && e.lod_distance >= e.cull_distance {
        out.push(Message::warn(format!(
            "{who}: lod_distance ({}) is past cull_distance ({}), so it never thins out",
            e.lod_distance, e.cull_distance
        )));
    }
}

fn check_post_shader(project: &Path, base: &Path, who: &str, rel: &str, out: &mut Vec<Message>) {
    let file = if Path::new(rel).is_absolute() {
        PathBuf::from(rel)
    } else {
        automata_assets::join_relative(base, rel)
    };
    if !file.is_file() {
        out.push(Message::error(format!(
            "{who}: post shader {rel} not found"
        )));
        return;
    }
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    if !canon(&file).starts_with(canon(project)) {
        out.push(Message::error(format!(
            "{who}: post shader {rel} is outside the project folder and won't ship"
        )));
        return;
    }
    if let Some(e) = shader_problem(&file, rel, automata_assets::shader::ShaderKind::Post) {
        out.push(Message::error(format!(
            "{who}: post shader {e} (the frame keeps its standard look)"
        )));
    }
}

/// Checks an Animation's graph: the file exists inside the project, reads,
/// and makes sense for the entity's model (its clips and bones).
fn check_anim_graph(
    project: &Path,
    base: &Path,
    who: &str,
    rel: &str,
    model: Option<&str>,
    clip_files: &[String],
    out: &mut Vec<Message>,
) {
    let join = |rel: &str| {
        if Path::new(rel).is_absolute() {
            PathBuf::from(rel)
        } else {
            automata_assets::join_relative(base, rel)
        }
    };
    let file = join(rel);
    let Ok(text) = std::fs::read_to_string(&file) else {
        out.push(Message::error(format!(
            "{who}: animation graph {rel} not found"
        )));
        return;
    };
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    if !canon(&file).starts_with(canon(project)) {
        out.push(Message::error(format!(
            "{who}: animation graph {rel} is outside the project folder and won't ship"
        )));
        return;
    }
    let graph = match automata_assets::AnimGraph::parse(&text) {
        Ok(graph) => graph,
        Err(e) => {
            out.push(Message::error(format!(
                "{who}: animation graph {rel} doesn't read: {e}"
            )));
            return;
        }
    };
    let rig = model
        .map(join)
        .and_then(|m| automata_assets::load(m.to_str()?).ok())
        .and_then(|m| m.rig.clone());
    let file_clips: Vec<String> = clip_files
        .iter()
        .map(|f| automata_assets::key_clip::key_clip_name(f))
        .collect();
    let clips = match (rig.as_ref(), file_clips.is_empty()) {
        (Some(r), _) => {
            let mut names = r.clip_names();
            names.extend(file_clips.iter().map(String::as_str));
            Some(names)
        }
        (None, false) => Some(file_clips.iter().map(String::as_str).collect()),
        (None, true) => None,
    };
    let bones: Option<Vec<&str>> = rig
        .as_ref()
        .map(|r| r.nodes.iter().map(|n| n.name.as_str()).collect());
    for problem in graph.problems(clips.as_deref(), bones.as_deref()) {
        out.push(Message::warn(format!(
            "{who}: animation graph {rel}: {problem}"
        )));
    }
}

/// Why a bone track can't pose `entity`'s model (`None`: it can),
/// following the entity's name.
fn bone_lacks(
    base: &Path,
    entity: &automata_core::scene_file::EntityData,
    bone: &str,
) -> Option<String> {
    match model_rig(base, entity) {
        None => Some(" has no animated model".to_string()),
        Some(rig) if rig.node(bone).is_none() => Some(format!("'s model has no bone {bone:?}")),
        Some(_) => None,
    }
}

/// Checks an Animation's clip files: each exists inside the project and
/// reads, makes sense (see [`automata_assets::KeyClip::problems`]), and
/// animates entities that exist and have what it keys.
fn check_clip_files(
    project: &Path,
    base: &Path,
    file: &automata_core::scene_file::SceneFile,
    entity: &automata_core::scene_file::EntityData,
    clip_files: &[String],
    out: &mut Vec<Message>,
) {
    let who = entity.name.as_deref().unwrap_or("an entity");
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let mut names: Vec<String> = Vec::new();
    for rel in clip_files
        .iter()
        .map(|r| r.trim())
        .filter(|r| !r.is_empty())
    {
        let path = if Path::new(rel).is_absolute() {
            PathBuf::from(rel)
        } else {
            automata_assets::join_relative(base, rel)
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            out.push(Message::error(format!("{who}: clip file {rel} not found")));
            continue;
        };
        if !canon(&path).starts_with(canon(project)) {
            out.push(Message::error(format!(
                "{who}: clip file {rel} is outside the project folder and won't ship"
            )));
            continue;
        }
        let clip = match automata_assets::KeyClip::parse(&text) {
            Ok(clip) => clip,
            Err(e) => {
                out.push(Message::error(format!(
                    "{who}: clip file {rel} doesn't read: {e}"
                )));
                continue;
            }
        };
        names.push(automata_assets::key_clip::key_clip_name(rel));
        for problem in clip.problems() {
            out.push(Message::warn(format!("{who}: clip {rel}: {problem}")));
        }
        for track in &clip.tracks {
            if automata_assets::key_clip::property_kind(&track.property).is_none() {
                continue; // already said
            }
            let target = if track.target.is_empty() {
                Some(entity)
            } else {
                file.entities
                    .iter()
                    .find(|e| e.name.as_deref() == Some(track.target.as_str()))
            };
            let Some(target) = target else {
                out.push(Message::warn(format!(
                    "{who}: clip {rel} animates {:?}, but no entity has that name",
                    track.target
                )));
                continue;
            };
            let name = target.name.as_deref().unwrap_or("the entity");
            if let Some((bone, _)) = automata_assets::key_clip::bone_property(&track.property) {
                // A targeted bone track was already reported.
                if track.target.is_empty() {
                    if let Some(missing) = bone_lacks(base, entity, bone) {
                        out.push(Message::warn(format!(
                            "{who}: clip {rel} keys {} but {name}{missing} (that track does nothing)",
                            track.property
                        )));
                    }
                }
                continue;
            }
            if let Some(missing) = key_target_lacks(target, &track.property, track.keys.first()) {
                out.push(Message::warn(format!(
                    "{who}: clip {rel} keys {} but {name} {missing} (that track does nothing)",
                    track.property
                )));
            }
        }
    }
    let Some(clip) =
        Some(entity.animation.as_ref().map_or("", |a| a.clip.trim())).filter(|c| !c.is_empty())
    else {
        return;
    };
    let model_has = |c: &str| {
        let Some(automata_core::scene_file::PrimitiveData::Model { path }) =
            entity.mesh_visual.as_ref().map(|m| &m.primitive)
        else {
            return false;
        };
        let path = automata_assets::join_relative(base, path);
        path.to_str()
            .and_then(|p| automata_assets::load(p).ok())
            .and_then(|m| m.rig.clone())
            .is_some_and(|r| r.clip(c).is_some())
    };
    if !names.iter().any(|n| n == clip) && !model_has(clip) {
        out.push(Message::warn(format!(
            "{who}: the Animation plays {clip:?}, which isn't one of its clips ({})",
            names.join(", ")
        )));
    }
}

/// What `target` lacks for a track keying `property` (with `first` its
/// first key), as the end of a sentence, or `None` when it has it.
/// The rig of the animated model `entity` shows, if any.
fn model_rig(
    base: &Path,
    entity: &automata_core::scene_file::EntityData,
) -> Option<std::sync::Arc<automata_assets::Rig>> {
    let Some(automata_core::scene_file::PrimitiveData::Model { path }) =
        entity.mesh_visual.as_ref().map(|m| &m.primitive)
    else {
        return None;
    };
    let path = automata_assets::join_relative(base, path);
    automata_assets::load(path.to_str()?).ok()?.rig.clone()
}

fn key_target_lacks(
    target: &automata_core::scene_file::EntityData,
    property: &str,
    first: Option<&automata_assets::key_clip::Key>,
) -> Option<String> {
    use automata_core::scene_file::AttributeValue;
    let has = |yes: bool, what: &str| (!yes).then(|| format!("has no {what}"));
    let component = property.split('.').next().unwrap_or("");
    match component {
        "transform" => has(target.transform.is_some(), "Transform"),
        "mesh_visual" => has(target.mesh_visual.is_some(), "Mesh Renderer"),
        "material" => match &target.mesh_visual {
            None => Some("has no Mesh Renderer".into()),
            Some(m) if m.material.trim().is_empty() => {
                Some("has no material file (shader numbers need a custom shader)".into())
            }
            Some(_) => None,
        },
        "point_light" => has(target.point_light.is_some(), "Point Light"),
        "spot_light" => has(target.spot_light.is_some(), "Spot Light"),
        "directional_light" => has(target.directional_light.is_some(), "Directional Light"),
        "camera" => has(target.camera_3d.is_some(), "Camera"),
        "audio_source" => has(target.audio_source.is_some(), "Audio Source"),
        "weather" => has(target.environment.is_some(), "Environment"),
        "attributes" => {
            let name = property.strip_prefix("attributes.").unwrap_or("");
            match target.attributes.get(name) {
                None => Some(format!("has no attribute {name:?} (the clip adds one)")),
                Some(AttributeValue::Text(_)) => {
                    Some(format!("has {name:?} as text, which can't be animated"))
                }
                Some(AttributeValue::Bool(_))
                    if first.is_some_and(|k| {
                        !matches!(k.value, automata_assets::key_clip::KeyValue::Bool(_))
                    }) =>
                {
                    Some(format!("has {name:?} as a flag, but the keys aren't flags"))
                }
                Some(_) => None,
            }
        }
        _ => None,
    }
}

/// Checks an Audio Source's clip: set, present, a sound file, and inside
/// the project so it ships.
fn check_sound(project: &Path, base: &Path, who: &str, rel: &str, out: &mut Vec<Message>) {
    if rel.trim().is_empty() {
        out.push(Message::warn(format!(
            "{who}: the Audio Source has no clip and will stay silent"
        )));
        return;
    }
    let file = if Path::new(rel).is_absolute() {
        PathBuf::from(rel)
    } else {
        automata_assets::join_relative(base, rel)
    };
    if !file.is_file() {
        out.push(Message::error(format!("{who}: sound {rel} not found")));
        return;
    }
    if !automata_core::audio_source::is_audio_path(&file) {
        out.push(Message::warn(format!(
            "{who}: {rel} isn't a sound file the engine plays (.ogg, .wav, .mp3, .flac)"
        )));
    }
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    if !canon(&file).starts_with(canon(project)) {
        out.push(Message::error(format!(
            "{who}: sound {rel} is outside the project folder and won't ship \
             (drop it into the editor to import it into sounds/)"
        )));
    }
}

/// Checks a Network Object: the attributes it copies are the entity's,
/// and a speed limit only on owner objects (the server's aren't checked).
fn check_network_object(
    who: &str,
    net: &automata_core::NetworkObject,
    attributes: &std::collections::BTreeMap<String, automata_core::AttributeValue>,
    out: &mut Vec<Message>,
) {
    for name in &net.attributes {
        if !attributes.contains_key(name) {
            out.push(Message::warn(format!(
                "{who}: the Network Object syncs attribute \"{name}\", which it doesn't have"
            )));
        }
    }
    if net.max_speed > 0.0 && net.authority == automata_core::Authority::Server {
        out.push(Message::warn(format!(
            "{who}: the Network Object's Max Speed only limits Owner and Predicted objects"
        )));
    }
}

/// Checks the scene's Physics Settings (one per scene, at a rate physics
/// runs at, layers that fit) and that every collision layer named in the
/// scene is one of them.
fn check_physics_settings(file: &automata_core::scene_file::SceneFile, out: &mut Vec<Message>) {
    use automata_physics::{CollisionLayers, DEFAULT_LAYER, MAX_LAYERS};
    let with: Vec<_> = file
        .entities
        .iter()
        .filter_map(|e| {
            Some((
                e.name.as_deref().unwrap_or("an entity"),
                e.physics_settings.as_ref()?,
            ))
        })
        .collect();
    if with.len() > 1 {
        let names: Vec<_> = with.iter().map(|(who, _)| *who).collect();
        out.push(Message::warn(format!(
            "More than one entity has Physics Settings ({}); only {}'s are used",
            names.join(", "),
            names[0]
        )));
    }
    for (who, settings) in &with {
        if settings.clamped_rate() != settings.rate {
            out.push(Message::warn(format!(
                "{who}: a physics rate of {} per second runs as {} (it can be {} to {})",
                settings.rate,
                settings.clamped_rate(),
                automata_physics::smoothing::MIN_RATE,
                automata_physics::smoothing::MAX_RATE
            )));
        }
    }
    let Some((who, settings)) = with.first() else {
        check_layer_names(file, &CollisionLayers::default(), out);
        return;
    };
    let mut seen: Vec<&str> = Vec::new();
    for name in &settings.layers {
        let name = name.trim();
        if name.is_empty() || name.eq_ignore_ascii_case(DEFAULT_LAYER) {
            out.push(Message::warn(format!(
                "{who}: a collision layer can't be called \"{name}\" (Default is always there)"
            )));
        } else if seen.contains(&name) {
            out.push(Message::warn(format!(
                "{who}: two collision layers are called \"{name}\""
            )));
        } else {
            seen.push(name);
        }
    }
    if seen.len() >= MAX_LAYERS {
        out.push(Message::warn(format!(
            "{who}: {} collision layers; a scene can have {} besides Default, so {} are left out",
            seen.len(),
            MAX_LAYERS - 1,
            seen[MAX_LAYERS - 1..].join(", ")
        )));
    }
    let table = settings.collision_layers();
    for (a, b) in &settings.ignore {
        for name in [a, b] {
            if table.index(name).is_none() {
                out.push(Message::warn(format!(
                    "{who}: \"{name}\" passes through another layer but isn't one of the \
                     scene's collision layers"
                )));
            }
        }
    }
    check_layer_names(file, &table, out);
}

/// Warns about collision layers named on colliders, tilemaps and terrain
/// that the scene's Physics Settings don't have (physics puts them on
/// Default).
fn check_layer_names(
    file: &automata_core::scene_file::SceneFile,
    table: &automata_physics::CollisionLayers,
    out: &mut Vec<Message>,
) {
    for e in &file.entities {
        let who = e.name.as_deref().unwrap_or("an entity");
        // (name, whether it's the thing's own layer rather than one it
        // collides with)
        let mut named: Vec<(&str, bool)> = Vec::new();
        let colliders = [
            e.collider_3d
                .as_ref()
                .map(|c| (&c.layer, c.collides_with.as_ref())),
            e.collider_2d
                .as_ref()
                .map(|c| (&c.layer, c.collides_with.as_ref())),
        ];
        for (layer, with) in colliders.into_iter().flatten() {
            named.push((layer.as_str(), true));
            named.extend(with.into_iter().flatten().map(|n| (n.as_str(), false)));
        }
        if let Some(m) = &e.tilemap {
            named.push((m.collision_layer.as_str(), true));
        }
        if let Some(t) = &e.terrain {
            named.push((t.collision_layer.as_str(), true));
        }
        if let Some(p) = &e.projectile {
            named.push((p.layer.as_str(), true));
            named.extend(
                p.collides_with
                    .iter()
                    .flatten()
                    .map(|n| (n.as_str(), false)),
            );
        }
        if let Some(v) = &e.hit_volume {
            named.push((v.layer.as_str(), true));
            named.extend(
                v.collides_with
                    .iter()
                    .flatten()
                    .map(|n| (n.as_str(), false)),
            );
        }
        for (name, own) in named {
            if table.index(name).is_some() {
                continue;
            }
            out.push(Message::warn(if own {
                format!(
                    "{who}: collision layer \"{name}\" isn't in the scene's Physics Settings, \
                     so it's on Default"
                )
            } else {
                format!(
                    "{who}: collides with \"{name}\", which isn't in the scene's Physics \
                     Settings"
                )
            }));
        }
    }
}

/// Checks a Cutscene Player: a file that's set, present inside the project
/// and reads; what's wrong in it (see
/// [`automata_assets::cutscene::Cutscene::problems`]) and in the
/// cutscenes inside it, none containing itself; the entities it
/// names exist (and have a Video Player for its video cues); its sounds
/// are there; and it's the only one playing on start.
fn check_cutscene(
    project: &Path,
    base: &Path,
    file: &automata_core::scene_file::SceneFile,
    entity: &automata_core::scene_file::EntityData,
    player: &automata_core::CutscenePlayer,
    out: &mut Vec<Message>,
) {
    let who = entity.name.as_deref().unwrap_or("an entity");
    if player.play_on_start {
        let first = file
            .entities
            .iter()
            .find(|e| e.cutscene_player.as_ref().is_some_and(|p| p.play_on_start));
        if first.is_some_and(|e| !std::ptr::eq(e, entity)) {
            out.push(Message::warn(format!(
                "{who}: another Cutscene Player plays on start first, so this one waits \
                 for a script"
            )));
        }
    }
    let rel = player.file.trim();
    if rel.is_empty() {
        out.push(Message::warn(format!(
            "{who}: the Cutscene Player has no file and plays nothing"
        )));
        return;
    }
    let path = if Path::new(rel).is_absolute() {
        PathBuf::from(rel)
    } else {
        automata_assets::join_relative(base, rel)
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        out.push(Message::error(format!("{who}: cutscene {rel} not found")));
        return;
    };
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    if !canon(&path).starts_with(canon(project)) {
        out.push(Message::error(format!(
            "{who}: cutscene {rel} is outside the project folder and won't ship"
        )));
        return;
    }
    let cut = match automata_assets::cutscene::Cutscene::parse(&text) {
        Ok(cut) => cut,
        Err(e) => {
            out.push(Message::error(format!(
                "{who}: cutscene {rel} doesn't read: {e}"
            )));
            return;
        }
    };
    for problem in cut.problems() {
        out.push(Message::warn(format!("{who}: cutscene {rel}: {problem}")));
    }
    // Inner cutscenes: read (relative to the scene's folder), checked, and
    // their entities and sounds checked with this one's below. One inside
    // itself (it would play itself again) or missing is an error.
    let (cut, inner) = cut.expanded_from(rel, &mut |p| {
        let path = automata_assets::join_relative(base, p);
        automata_assets::load_cutscene(&path.to_string_lossy()).map_err(|e| e.to_string())
    });
    for problem in inner {
        let text = format!("{who}: cutscene {rel}: {problem}");
        let serious = problem.contains("inside itself") || problem.contains("cutscene not found");
        out.push(if serious {
            Message::error(text)
        } else {
            Message::warn(text)
        });
    }
    let named = |name: &str| {
        file.entities
            .iter()
            .find(|e| e.name.as_deref() == Some(name))
    };
    for name in cut.entities() {
        if named(&name).is_none() {
            out.push(Message::warn(format!(
                "{who}: cutscene {rel} names {name:?}, but no entity has that name"
            )));
        }
    }
    for track in &cut.tracks {
        match track {
            automata_assets::cutscene::CutsceneTrack::Video { entity: name, .. } => {
                if named(name).is_some_and(|e| e.video_player.is_none()) {
                    out.push(Message::warn(format!(
                        "{who}: cutscene {rel} cues {name:?}'s video, but it has no Video Player"
                    )));
                }
            }
            automata_assets::cutscene::CutsceneTrack::Audio { sounds } => {
                let mut seen: Vec<&str> = Vec::new();
                for sound in sounds.iter().map(|s| s.sound.trim()) {
                    if sound.is_empty() || seen.contains(&sound) {
                        continue; // problems() says so; once per file
                    }
                    seen.push(sound);
                    check_sound(project, base, &format!("{who}: cutscene {rel}"), sound, out);
                }
            }
            _ => {}
        }
    }
}

/// Checks a Video Player: a clip that's set, present, inside the project
/// so it ships, and AV1 (with a sound track the engine plays); and a mesh
/// to show it on when it plays on one.
fn check_video(
    project: &Path,
    base: &Path,
    who: &str,
    video: &automata_core::VideoPlayer,
    has_mesh: bool,
    out: &mut Vec<Message>,
) {
    if video.target == automata_core::VideoTarget::Mesh && !has_mesh {
        out.push(Message::warn(format!(
            "{who}: the Video Player shows on the mesh, but there's no Mesh Renderer"
        )));
    }
    let rel = video.clip.trim();
    if rel.is_empty() {
        out.push(Message::warn(format!(
            "{who}: the Video Player has no clip and shows nothing"
        )));
        return;
    }
    let file = if Path::new(rel).is_absolute() {
        PathBuf::from(rel)
    } else {
        automata_assets::join_relative(base, rel)
    };
    if !file.is_file() {
        out.push(Message::error(format!("{who}: video {rel} not found")));
        return;
    }
    match automata_core::video::check_video(&file) {
        Ok(None) => {}
        Ok(Some(warning)) => out.push(Message::warn(format!("{who}: video {rel}: {warning}"))),
        Err(error) => out.push(Message::error(format!("{who}: video {rel}: {error}"))),
    }
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    if !canon(&file).starts_with(canon(project)) {
        out.push(Message::error(format!(
            "{who}: video {rel} is outside the project folder and won't ship \
             (drop it into the editor to import it into videos/)"
        )));
    }
}

/// Where templates are installed: `$AUTOMATA_TEMPLATES`, else
/// `~/.local/share/automata/templates/<version>` (Linux),
/// `~/Library/Application Support/automata/templates/<version>` (macOS) or
/// `%APPDATA%\automata\templates\<version>` (Windows).
#[must_use]
pub fn templates_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("AUTOMATA_TEMPLATES") {
        return PathBuf::from(dir);
    }
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join("Library").join("Application Support"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| {
                std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share"))
            })
    }
    .unwrap_or_else(std::env::temp_dir);
    base.join("automata").join("templates").join(VERSION)
}

/// The installed template folder for `target`, if there is one.
#[must_use]
pub fn find_template(target: Target) -> Option<PathBuf> {
    // (The Android template's "player" is the template APK.)
    let target = target.template_target();
    let dir = templates_dir().join(target.triple());
    dir.join(target.player_file()).is_file().then_some(dir)
}

/// What the template in `dir` says about its engine, if it says anything
/// (templates made before 0.1.1 don't).
#[must_use]
pub fn template_info(dir: &Path) -> Option<TemplateInfo> {
    let text = std::fs::read_to_string(dir.join(TEMPLATE_INFO)).ok()?;
    ron::from_str(&text).ok()
}

/// Why the template in `dir` can't build this engine's games, if it can't:
/// its engine reads older scene files than this one saves, so the game
/// would stop at its first scene. Downloading the templates again fixes it.
#[must_use]
pub fn template_outdated(dir: &Path, target: Target) -> Option<String> {
    let has = template_info(dir).map_or(UNSTAMPED_SCENE_FORMAT, |i| i.scene_format);
    let wants = automata_core::scene_file::SCENE_FILE_VERSION;
    (has < wants).then(|| {
        format!(
            "the {} template is older than this engine: it reads scene files up to version {has}, and this engine saves version {wants}, so the game would stop at its first scene",
            target.label()
        )
    })
}

/// The installed template for `target`, downloading the published one
/// first when the installed one is [outdated](template_outdated). `None`
/// when none is installed. The result can still be outdated (the download
/// failed, or the published template hasn't caught up yet); [`export`]
/// refuses those.
pub fn current_template(target: Target, progress: &mut dyn FnMut(Message)) -> Option<PathBuf> {
    let dir = find_template(target)?;
    let Some(why) = template_outdated(&dir, target) else {
        return Some(refresh_behind_template(dir, target, progress));
    };
    progress(Message::warn(format!(
        "{why}: downloading the current one…"
    )));
    match download_template(target) {
        Ok(new) => {
            if let Some(still) = template_outdated(&new, target) {
                progress(Message::error(format!(
                    "{still}. The published template hasn't caught up with this engine yet (its CI build may still be running)."
                )));
            } else {
                progress(Message::info(format!(
                    "Installed the current {} template: {}",
                    target.label(),
                    new.display()
                )));
            }
            Some(new)
        }
        Err(e) => {
            progress(Message::error(e));
            Some(dir)
        }
    }
}

/// The file beside a template folder whose time says when this engine
/// last looked for a newer one (see [`template_behind`]). Beside it, not
/// in it: exports copy the folder.
fn template_checked_file(dir: &Path) -> PathBuf {
    let mut name = dir.file_name().unwrap_or_default().to_os_string();
    name.push(".checked");
    dir.with_file_name(name)
}

/// How long after looking for a newer template the next look waits: the
/// published one can lag a new engine while its CI build runs, and each
/// look downloads it.
const TEMPLATE_RECHECK: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// Whether the template in `dir` was built from older engine code than
/// this engine (its games work, but miss the fixes since), and this engine
/// hasn't looked for a newer one in the last hour. Older means committed
/// earlier *and* from different engine sources: a commit that only
/// touched the installer or CI makes a newer engine, not newer templates.
/// Templates without the stamps count as older; an engine that doesn't
/// know its own build (built without git) never asks.
#[must_use]
pub fn template_behind(dir: &Path) -> bool {
    if !template_behind_ignoring_checks(dir) {
        return false;
    }
    let checked = std::fs::metadata(template_checked_file(dir))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok());
    checked.is_none_or(|ago| ago >= TEMPLATE_RECHECK)
}

/// [`template_behind`], however recently this engine looked: whether the
/// template in `dir` is an [older build](older_build) than this engine.
#[must_use]
pub fn template_behind_ignoring_checks(dir: &Path) -> bool {
    let info = template_info(dir);
    older_build(
        info.as_ref().map_or(0, |i| i.built),
        info.as_ref().map_or("", |i| i.source.as_str()),
    )
}

/// Which engine build the template in `dir` holds, for people (see
/// [`build_label_of`]); "unknown" for one without a [`TEMPLATE_INFO`].
#[must_use]
pub fn template_build_label(dir: &Path) -> String {
    template_info(dir).map_or_else(
        || "unknown build".to_string(),
        |i| build_label_of(&i.version, i.built, &i.source),
    )
}

/// Notes that this engine just looked for a newer template than the one in
/// `dir` (so [`template_behind`] waits an hour before looking again).
fn mark_template_checked(dir: &Path) {
    let _ = std::fs::write(template_checked_file(dir), b"");
}

/// The template to build with: `dir` (the installed one for `target`), or
/// the published one, downloaded in its place, when `dir` is
/// [behind](template_behind) this engine. Either way the look is noted, so
/// a published template that hasn't caught up yet isn't downloaded again
/// for an hour. A failed download keeps `dir`: an older template still
/// builds working games.
pub fn refresh_behind_template(
    dir: PathBuf,
    target: Target,
    progress: &mut dyn FnMut(Message),
) -> PathBuf {
    if !template_behind(&dir) {
        return dir;
    }
    progress(Message::info(format!(
        "The {} template is from an older build of the engine: downloading the current one…",
        target.label()
    )));
    match download_template(target) {
        Ok(new) => {
            mark_template_checked(&new);
            if template_behind_ignoring_checks(&new) {
                progress(Message::info(format!(
                    "The published {} template hasn't caught up with this engine yet (its CI build may still be running); building with it.",
                    target.label()
                )));
            } else {
                progress(Message::info(format!(
                    "Installed the current {} template: {}",
                    target.label(),
                    new.display()
                )));
            }
            new
        }
        Err(e) => {
            mark_template_checked(&dir);
            progress(Message::warn(format!(
                "Couldn't download the current {} template ({e}); building with the installed one, which misses the engine's newest fixes.",
                target.label()
            )));
            if !template_has_runtime(&dir) {
                progress(Message::warn(
                    "It's a development template: the game runs on the Python on PATH, so that Python's automata package must be rebuilt from this engine too (pip install ./crates/automata-python), or the game keeps the old engine's behaviour.",
                ));
            }
            dir
        }
    }
}

/// Whether a template folder bundles its own Python (a development
/// template doesn't, and needs Python with `automata` installed). The
/// Android template APK always does.
#[must_use]
pub fn template_has_runtime(dir: &Path) -> bool {
    !macos::runtimes(dir).is_empty()
        || android::installed_template(dir).is_some()
        || web::is_template(dir)
}

/// Installs a template archive (`automata-template-<target>.tar.gz`, or
/// the APK for Android) for `target`, replacing any installed one.
///
/// # Errors
///
/// When the archive can't be extracted or holds no player.
pub fn install_template(archive_path: &Path, target: Target) -> Result<PathBuf, String> {
    let target = target.template_target();
    let dest = templates_dir().join(target.triple());
    let staging = dest.with_extension("installing");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    if target == Target::Android {
        // The template is the APK itself.
        let bytes =
            std::fs::read(archive_path).map_err(|e| format!("{}: {e}", archive_path.display()))?;
        if android::zip::read(&bytes).is_err() {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(format!("{} is not an APK", archive_path.display()));
        }
        // The APK carries its TemplateInfo inside; keep a copy beside it,
        // so reading it doesn't mean opening the APK.
        if let Some(info) = android::template_info_text(&bytes) {
            std::fs::write(staging.join(TEMPLATE_INFO), info).map_err(|e| e.to_string())?;
        }
        std::fs::write(staging.join(android::TEMPLATE_FILE), bytes).map_err(|e| e.to_string())?;
    } else {
        archive::extract_tar_gz(archive_path, &staging)
            .map_err(|e| format!("{}: {e}", archive_path.display()))?;
    }
    if !staging.join(target.player_file()).is_file() {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(format!(
            "{} is not a {} template (no {})",
            archive_path.display(),
            target.label(),
            target.player_file()
        ));
    }
    if target == Target::Web {
        if let Err(e) = web::template_wheel(&staging) {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(format!("{}: {e}", archive_path.display()));
        }
    }
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::rename(&staging, &dest).map_err(|e| e.to_string())?;
    Ok(dest)
}

/// Downloads the published template for `target` (with `curl`, which ships
/// with Linux distributions and Windows 10+) and installs it.
///
/// # Errors
///
/// When the download or install fails.
pub fn download_template(target: Target) -> Result<PathBuf, String> {
    let name = target.template_archive();
    let tmp = std::env::temp_dir().join(&name);
    let _ = std::fs::remove_file(&tmp);
    let mut tried = Vec::new();
    // 1. The public release URL.
    let url = format!("{TEMPLATE_URL}/{name}");
    if curl(&["-fsSL", "--retry", "2", "-o"], &tmp, &url) {
        return install_downloaded(&tmp, target);
    }
    tried.push(format!(
        "{url} (not reachable without signing in: the repository may be private)"
    ));
    // 2. The GitHub CLI, signed in (`gh auth login`): works for private repos.
    let gh = std::process::Command::new("gh")
        .args([
            "release",
            "download",
            TEMPLATE_TAG,
            "--repo",
            TEMPLATE_REPO,
            "--clobber",
        ])
        .args(["--pattern", &name, "--output"])
        .arg(&tmp)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output();
    match gh {
        Ok(out) if out.status.success() && tmp.is_file() => {
            return install_downloaded(&tmp, target);
        }
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr);
            let first = err.lines().next().unwrap_or("failed").trim();
            let short: String = first.chars().take(160).collect();
            tried.push(format!("gh release download: {short}"));
        }
        Err(_) => tried.push("gh (GitHub CLI) is not installed".into()),
    }
    // 3. A token in GH_TOKEN / GITHUB_TOKEN, through the GitHub API.
    let token = std::env::var("GH_TOKEN")
        .or_else(|_| std::env::var("GITHUB_TOKEN"))
        .ok()
        .filter(|t| !t.trim().is_empty());
    if let Some(token) = token {
        match download_with_token(&token, &name, &tmp) {
            Ok(()) => return install_downloaded(&tmp, target),
            Err(e) => tried.push(format!("GitHub API with GH_TOKEN: {e}")),
        }
    } else {
        tried.push("no GH_TOKEN / GITHUB_TOKEN set".into());
    }
    Err(format!(
        "could not download {name}. Tried:\n  - {}\nSign in with `gh auth login` (or set GH_TOKEN), or install a template file with `automata-cli templates install <file>`.",
        tried.join("\n  - ")
    ))
}

fn install_downloaded(tmp: &Path, target: Target) -> Result<PathBuf, String> {
    let dir = install_template(tmp, target);
    let _ = std::fs::remove_file(tmp);
    dir
}

/// Runs curl with `args`, `-o <out>` style output and `url`; true on success.
fn curl(args: &[&str], out: &Path, url: &str) -> bool {
    std::process::Command::new("curl")
        .args(args)
        .arg(out)
        .arg(url)
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Fetches a release asset through the API (private repositories).
fn download_with_token(token: &str, name: &str, out: &Path) -> Result<(), String> {
    let api = format!("https://api.github.com/repos/{TEMPLATE_REPO}/releases/tags/{TEMPLATE_TAG}");
    let auth = format!("Authorization: Bearer {token}");
    let json = std::process::Command::new("curl")
        .args([
            "-fsSL",
            "-H",
            &auth,
            "-H",
            "Accept: application/vnd.github+json",
            &api,
        ])
        .output()
        .map_err(|e| format!("could not run curl: {e}"))?;
    if !json.status.success() {
        return Err("the release isn't visible with this token".into());
    }
    let asset = asset_api_url(&String::from_utf8_lossy(&json.stdout), name)
        .ok_or_else(|| format!("the release has no {name}"))?;
    let ok = std::process::Command::new("curl")
        .args([
            "-fsSL",
            "--retry",
            "2",
            "-H",
            &auth,
            "-H",
            "Accept: application/octet-stream",
            "-o",
        ])
        .arg(out)
        .arg(&asset)
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        Ok(())
    } else {
        Err(format!("downloading {asset} failed"))
    }
}

/// The API URL of the asset called `name` in a release's JSON. Each asset
/// object starts with its `"url"`; the uploader's own `"url"` comes after
/// the asset's `"name"`, so splitting on `"url"` keeps them apart.
fn asset_api_url(json: &str, name: &str) -> Option<String> {
    let quoted = format!("\"{name}\"");
    json.split("\"url\"").find_map(|chunk| {
        let rest = chunk.trim_start().strip_prefix(':')?.trim_start();
        let rest = rest.strip_prefix('"')?;
        let url = &rest[..rest.find('"')?];
        (url.contains("/releases/assets/") && chunk.contains(&quoted)).then(|| url.to_string())
    })
}

/// Packs a template folder (player + optional `runtime/`) into an archive,
/// with a [`TEMPLATE_INFO`] for this engine. CI uses this to publish
/// templates. For Android, `dir` is the template APK, and `dest` gets a
/// copy with the [`TemplateInfo`] inside.
///
/// # Errors
///
/// When the folder holds no player or the archive can't be written.
pub fn pack_template(dir: &Path, target: Target, dest: &Path) -> Result<(), String> {
    let info = TemplateInfo::current().to_ron();
    if target == Target::Android {
        let apk = std::fs::read(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let stamped =
            android::stamp_template(&apk, &info).map_err(|e| format!("{}: {e}", dir.display()))?;
        return std::fs::write(dest, stamped).map_err(|e| format!("{}: {e}", dest.display()));
    }
    if !dir.join(target.player_file()).is_file() {
        return Err(format!("{} has no {}", dir.display(), target.player_file()));
    }
    std::fs::write(dir.join(TEMPLATE_INFO), info).map_err(|e| e.to_string())?;
    let entries = archive::entries(dir, "", &|rel| {
        executable_in_build(target, rel, target.player_file())
    })
    .map_err(|e| e.to_string())?;
    archive::write_tar_gz(dest, &entries).map_err(|e| e.to_string())
}

/// Makes a development template from a built `automata-player`: no
/// bundled Python, so the exported game uses the Python on `PATH` (with
/// `automata` installed). Handy for testing exports without downloads.
///
/// # Errors
///
/// When the player can't be copied.
pub fn install_dev_template(player: &Path, target: Target) -> Result<PathBuf, String> {
    let target = target.template_target();
    match target {
        Target::Android => {
            return Err("Android has no development template: install the template APK".into())
        }
        Target::Web => {
            return Err("the web has no development template: install the web template".into())
        }
        Target::Linux | Target::Windows | Target::MacOS | Target::Server => {}
    }
    let dest = templates_dir().join(target.triple());
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    let to = dest.join(target.player_file());
    std::fs::copy(player, &to).map_err(|e| format!("{}: {e}", player.display()))?;
    make_executable(&to);
    // Built from this checkout: the same engine as this one.
    std::fs::write(dest.join(TEMPLATE_INFO), TemplateInfo::current().to_ron())
        .map_err(|e| e.to_string())?;
    Ok(dest)
}

fn executable_in_build(target: Target, rel: &str, exe: &str) -> bool {
    if target == Target::MacOS {
        return macos::executable(rel);
    }
    target == Target::Linux
        && (rel == exe
            || rel.starts_with("runtime/bin/")
            || std::path::Path::new(rel)
                .extension()
                .is_some_and(|e| e == "so"))
}

/// The result of exporting one target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exported {
    /// The platform.
    pub target: Target,
    /// The game folder (run the executable inside it).
    pub folder: PathBuf,
    /// The executable.
    pub executable: PathBuf,
    /// The archive, when one was written.
    pub archive: Option<PathBuf>,
    /// Whether the build bundles Python (false for development templates).
    pub standalone: bool,
}

/// Reports `project`'s problems to `progress`, then errors when one is an
/// error or the template is [outdated](template_outdated).
fn ready_to_export(
    project: &Path,
    cfg: &BuildConfig,
    target: Target,
    template: &Path,
    progress: &mut dyn FnMut(Message),
) -> Result<(), String> {
    let mut failed = false;
    for p in validate(project, cfg) {
        failed |= p.level == Level::Error;
        progress(p);
    }
    if failed {
        return Err("the project has errors; fix them and build again".into());
    }
    refuse_outdated(template, target)
}

/// An error when `template` is installed but [outdated](template_outdated).
/// A missing template gets each exporter's own "no template" error.
fn refuse_outdated(template: &Path, target: Target) -> Result<(), String> {
    let installed = template
        .join(target.template_target().player_file())
        .is_file();
    match template_outdated(template, target) {
        Some(why) if installed => Err(format!(
            "{why}. Download the templates again: Build ▸ Download Export Templates in Oberon, or `automata-cli templates download --target {}`",
            target.template_target().name()
        )),
        _ => Ok(()),
    }
}

/// Exports `project` for `target` using the template in `template`.
/// `progress` receives messages as the export runs.
///
/// # Errors
///
/// When validation fails or a file can't be copied / written.
pub fn export(
    project: &Path,
    cfg: &BuildConfig,
    target: Target,
    template: &Path,
    progress: &mut dyn FnMut(Message),
) -> Result<Exported, String> {
    ready_to_export(project, cfg, target, template, progress)?;
    match target {
        Target::Android => return android::export(project, cfg, template, progress),
        Target::MacOS => return macos::export(project, cfg, template, progress),
        Target::Web => return web::export(project, cfg, template, progress),
        Target::Server => return server::export(project, cfg, template, progress),
        Target::Linux | Target::Windows => {}
    }
    let player = template.join(target.player_file());
    if !player.is_file() {
        return Err(format!(
            "no {} template at {} (Build Settings → Download templates)",
            target.label(),
            template.display()
        ));
    }
    let standalone = template_has_runtime(template);
    if !standalone {
        progress(Message::warn(format!(
            "{} template has no bundled Python: the build runs with the Python on PATH (development template).",
            target.label()
        )));
    }

    let name = cfg.file_name();
    let out_root = project.join(&cfg.output);
    let folder = out_root.join(target.name()).join(&name);
    progress(Message::info(format!(
        "{}: exporting to {}",
        target.label(),
        folder.display()
    )));
    if folder.exists() {
        std::fs::remove_dir_all(&folder)
            .map_err(|e| format!("could not clear {}: {e}", folder.display()))?;
    }
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;

    // The launcher, renamed after the game.
    let exe = folder.join(format!("{name}{}", target.exe_suffix()));
    std::fs::copy(&player, &exe).map_err(|e| format!("{}: {e}", player.display()))?;
    make_executable(&exe);

    // The runtime.
    if standalone {
        let n = copy_tree(&template.join("runtime"), &folder.join("runtime"), &|_| {
            true
        })?;
        progress(Message::info(format!(
            "{}: runtime ({n} files)",
            target.label()
        )));
    }

    // The game files.
    let n = copy_game(project, cfg, &folder.join("game"))?;
    progress(Message::info(format!(
        "{}: game ({n} files)",
        target.label()
    )));
    steam::ship(&cfg.steam, project, target, &folder.join("game"), progress)?;

    let archive_path = if cfg.archive {
        let file = format!(
            "{name}-{}-{}.{}",
            cfg.version.trim(),
            target.triple(),
            target.archive_ext()
        );
        let path = out_root.join(file);
        let entries = archive::entries(&folder, &name, &|rel| {
            executable_in_build(target, rel, &format!("{name}{}", target.exe_suffix()))
        })
        .map_err(|e| e.to_string())?;
        match target {
            Target::Windows => archive::write_zip(&path, &entries),
            _ => archive::write_tar_gz(&path, &entries),
        }
        .map_err(|e| format!("{}: {e}", path.display()))?;
        progress(Message::info(format!(
            "{}: archive {}",
            target.label(),
            path.display()
        )));
        Some(path)
    } else {
        None
    };
    progress(Message::info(format!(
        "{}: done → {}",
        target.label(),
        exe.display()
    )));
    Ok(Exported {
        target,
        folder,
        executable: exe,
        archive: archive_path,
        standalone,
    })
}

/// Writes the game folder an export ships (`game/` in a build) to `dest`:
/// the project's files minus the left-out ones, plus `game.json`. Builds
/// that don't come from a desktop template use this; the Android build
/// packs the folder into its APK. Returns how many project files were
/// copied. A previous staged folder at `dest` is replaced.
///
/// # Errors
///
/// When the project has errors (each reported through `progress`), when
/// `dest` is the project, holds it, or sits inside it without being left
/// out (the copy would include itself), when `dest` is a folder with other
/// things in it, or when files can't be copied.
pub fn stage_game(
    project: &Path,
    cfg: &BuildConfig,
    dest: &Path,
    progress: &mut dyn FnMut(Message),
) -> Result<usize, String> {
    let mut failed = false;
    for p in validate(project, cfg) {
        failed |= p.level == Level::Error;
        progress(p);
    }
    if failed {
        return Err("the project has errors; fix them and build again".into());
    }
    let skip = Skip::new(project, cfg);
    if project.starts_with(dest) {
        return Err(format!(
            "{} holds the project; stage the game somewhere else",
            dest.display()
        ));
    }
    if let Ok(rel) = dest.strip_prefix(project) {
        if !skip.excluded(&archive::slash_path(rel)) {
            return Err(format!(
                "{} is inside the project and would be copied into itself; use the output folder ({}) or somewhere outside",
                dest.display(),
                cfg.output
            ));
        }
    }
    let foreign = std::fs::read_dir(dest).is_ok_and(|mut entries| entries.next().is_some())
        && !dest.join("game.json").is_file();
    if foreign {
        return Err(format!(
            "{} isn't empty and isn't a staged game; choose an empty or new folder",
            dest.display()
        ));
    }
    copy_game(project, cfg, dest)
}

/// Zips a staged game folder (from [`stage_game`]) to `dest`: its files at
/// the top of the archive, `game.json` among them. The web player loads
/// such a `game.zip`. The archive is reproducible: the same files give the
/// same bytes (every file dated 1980-01-01, none executable). Returns how
/// many files it holds.
///
/// # Errors
///
/// When `folder` isn't a staged game or the archive can't be written.
pub fn zip_staged(folder: &Path, dest: &Path) -> Result<usize, String> {
    if !folder.join("game.json").is_file() {
        return Err(format!(
            "{} isn't a staged game (no game.json)",
            folder.display()
        ));
    }
    let mut entries = archive::entries(folder, "", &|_| false)
        .map_err(|e| format!("{}: {e}", folder.display()))?;
    for e in &mut entries {
        e.executable = false;
    }
    if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    archive::write_zip_dated(dest, &entries, archive::ZIP_EPOCH)
        .map_err(|e| format!("{}: {e}", dest.display()))?;
    Ok(entries.len())
}

/// Replaces `dest` with the project's shipped files and `game.json`.
pub(crate) fn copy_game(project: &Path, cfg: &BuildConfig, dest: &Path) -> Result<usize, String> {
    copy_game_as(project, cfg, dest, None)
}

/// [`copy_game`], with `game.json` saying the game runs as a dedicated
/// server with `server`'s settings.
pub(crate) fn copy_game_as(
    project: &Path,
    cfg: &BuildConfig,
    dest: &Path,
    server: Option<&server::ServerConfig>,
) -> Result<usize, String> {
    if dest.exists() {
        std::fs::remove_dir_all(dest)
            .map_err(|e| format!("could not clear {}: {e}", dest.display()))?;
    }
    std::fs::create_dir_all(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    let skip = Skip::new(project, cfg);
    let n = copy_tree(project, dest, &|rel| !skip.excluded(rel))?;
    write_manifest(&dest.join("game.json"), cfg, server).map_err(|e| e.to_string())?;
    Ok(n)
}

/// Paths an export leaves out.
struct Skip {
    project: PathBuf,
    output: String,
    extra: Vec<String>,
}

impl Skip {
    fn new(project: &Path, cfg: &BuildConfig) -> Self {
        let output = archive::slash_path(Path::new(&cfg.output));
        let mut extra: Vec<String> = cfg
            .exclude
            .iter()
            .map(|e| e.trim().trim_start_matches("./").to_string())
            .collect();
        // A Steamworks SDK kept in the project isn't part of the game.
        if let Some(sdk) = steam::sdk_in_project(&cfg.steam) {
            extra.push(format!("{sdk}/"));
        }
        Self {
            project: project.to_path_buf(),
            output,
            extra,
        }
    }

    fn excluded(&self, rel: &str) -> bool {
        let parts: Vec<&str> = rel.split('/').collect();
        let always = parts.iter().any(|p| {
            matches!(
                *p,
                ".oberon"
                    | "__pycache__"
                    | ".git"
                    | ".hg"
                    | ".svn"
                    | ".venv"
                    | "venv"
                    | ".pytest_cache"
                    | ".mypy_cache"
                    | ".ruff_cache"
                    | "node_modules"
                    // Replays made while developing (they play back only
                    // where they were recorded).
                    | "replays"
                    // Installed packages (automata's own source among
                    // them), wherever a Python environment lives.
                    | "site-packages"
                    | "dist-packages"
            )
        }) || Path::new(rel)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pyc"))
            || rel == CONFIG_FILE
            || rel == ".DS_Store"
            // A virtual environment under any name (`env/`, `.env-3.12/`…).
            || self.project.join(rel).join("pyvenv.cfg").is_file();
        let output = !self.output.is_empty()
            && (rel == self.output || rel.starts_with(&format!("{}/", self.output)));
        let extra = self.extra.iter().any(|e| {
            if let Some(dir) = e.strip_suffix('/') {
                rel == dir || rel.starts_with(&format!("{dir}/"))
            } else {
                rel == e
            }
        });
        always || output || extra
    }
}

/// Drops Windows' verbatim prefix (`\\?\C:\…` → `C:\…`,
/// `\\?\UNC\host\…` → `\\host\…`) that `canonicalize` adds. In verbatim
/// form `/` is not a separator, so Python opening `game\scripts/x.py` fails.
/// Other paths are returned unchanged.
#[must_use]
pub fn plain_path(p: PathBuf) -> PathBuf {
    let plain = p.to_str().and_then(|s| {
        if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
            Some(format!(r"\\{rest}"))
        } else {
            s.strip_prefix(r"\\?\")
                .filter(|rest| rest.as_bytes().get(1) == Some(&b':'))
                .map(str::to_string)
        }
    });
    plain.map_or(p, PathBuf::from)
}

pub(crate) fn copy_tree(
    from: &Path,
    to: &Path,
    keep: &dyn Fn(&str) -> bool,
) -> Result<usize, String> {
    let mut count = 0;
    let mut stack = vec![from.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let items = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for item in items {
            let item = item.map_err(|e| e.to_string())?;
            let path = item.path();
            let rel = archive::slash_path(path.strip_prefix(from).unwrap_or(&path));
            if !keep(&rel) {
                continue;
            }
            let kind = item.file_type().map_err(|e| e.to_string())?;
            let dest = to.join(&rel);
            if kind.is_dir() {
                stack.push(path);
            } else if kind.is_file() || archive::is_file_link(&path) {
                // Links are copied as the file they point at.
                if let Some(parent) = dest.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                std::fs::copy(&path, &dest).map_err(|e| format!("{}: {e}", path.display()))?;
                count += 1;
            }
        }
    }
    Ok(count)
}

/// `s` as a JSON string literal (quoted and escaped).
#[must_use]
pub fn json_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn write_manifest(
    path: &Path,
    cfg: &BuildConfig,
    server: Option<&server::ServerConfig>,
) -> std::io::Result<()> {
    let opt = |v: &Option<String>| v.as_deref().map_or_else(|| "null".to_string(), json_string);
    let touch = cfg
        .touch_controls
        .as_ref()
        .map_or_else(|| "null".to_string(), TouchControls::to_json);
    // Only games with Steam say so (the same game.json bytes otherwise).
    let steam = cfg
        .steam
        .to_json()
        .map_or_else(String::new, |s| format!("  \"steam\": {s},\n"));
    // Only games with a relay say so.
    let steam = if cfg.relay.trim().is_empty() {
        steam
    } else {
        format!("{steam}  \"relay\": {},\n", json_string(cfg.relay.trim()))
    };
    // Only server builds say so.
    let steam = match server {
        Some(s) => format!("{steam}  \"server\": {},\n", s.to_json(&cfg.name)),
        None => steam,
    };
    let text = format!(
        "{{\n  \"name\": {},\n  \"version\": {},\n  \"start_scene\": {},\n  \"main\": {},\n  \"resolution\": [{}, {}],\n  \"touch_controls\": {},\n{steam}  \"engine\": {}\n}}\n",
        json_string(&cfg.name),
        json_string(&cfg.version),
        opt(&cfg.start_scene),
        opt(&cfg.main_script),
        cfg.resolution.0,
        cfg.resolution.1,
        touch,
        json_string(VERSION),
    );
    std::fs::write(path, text)
}

#[cfg(unix)]
fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755));
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_asset_api_url_in_release_json() {
        let json = r#"{"url":"https://api.github.com/repos/x/y/releases/1","assets":[
          {"url": "https://api.github.com/repos/x/y/releases/assets/11", "id":11,
           "name": "automata-template-windows-x86_64.tar.gz",
           "uploader": {"url": "https://api.github.com/users/bot"}},
          {"url":"https://api.github.com/repos/x/y/releases/assets/22","id":22,
           "name":"automata-template-linux-x86_64.tar.gz",
           "uploader":{"url":"https://api.github.com/users/bot"}}]}"#;
        assert_eq!(
            asset_api_url(json, "automata-template-linux-x86_64.tar.gz").as_deref(),
            Some("https://api.github.com/repos/x/y/releases/assets/22")
        );
        assert_eq!(
            asset_api_url(json, "automata-template-windows-x86_64.tar.gz").as_deref(),
            Some("https://api.github.com/repos/x/y/releases/assets/11")
        );
        assert_eq!(asset_api_url(json, "missing.tar.gz"), None);
    }

    #[test]
    fn verbatim_windows_paths_are_made_plain() {
        let plain = |s: &str| plain_path(PathBuf::from(s)).to_string_lossy().into_owned();
        assert_eq!(plain(r"\\?\C:\Games\Coin Run"), r"C:\Games\Coin Run");
        assert_eq!(plain(r"\\?\UNC\server\share\game"), r"\\server\share\game");
        // Device paths and ordinary paths are left alone.
        assert_eq!(plain(r"\\?\Volume{1234}\game"), r"\\?\Volume{1234}\game");
        assert_eq!(plain("/home/me/game"), "/home/me/game");
    }

    fn project(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("automata-cli-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::create_dir_all(dir.join(".oberon")).unwrap();
        std::fs::create_dir_all(dir.join("scripts/__pycache__")).unwrap();
        std::fs::write(
            dir.join("scripts/coin.py"),
            "def update(entity, ctx):\n    pass\n",
        )
        .unwrap();
        std::fs::write(dir.join("scripts/__pycache__/coin.pyc"), "x").unwrap();
        std::fs::write(dir.join(".oberon/autosave.ron"), "x").unwrap();
        std::fs::create_dir_all(dir.join("replays")).unwrap();
        std::fs::write(dir.join("replays/level-1.replay"), "x").unwrap();
        let scene = automata_core::scene_file::SceneFile {
            version: 1,
            entities: Vec::new(),
        };
        std::fs::write(dir.join("level.ron"), scene.to_ron().unwrap()).unwrap();
        dir
    }

    fn template(tag: &str, target: Target, runtime: bool) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("automata-template-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(target.player_file()), b"player").unwrap();
        std::fs::write(dir.join(TEMPLATE_INFO), TemplateInfo::current().to_ron()).unwrap();
        if runtime {
            std::fs::create_dir_all(dir.join("runtime/bin")).unwrap();
            std::fs::write(dir.join("runtime/bin/python3"), b"py").unwrap();
        }
        dir
    }

    #[test]
    fn touch_controls_come_from_build_ron_and_go_to_game_json() {
        let cfg: BuildConfig = ron::from_str(
            r#"(name: "Pad", start_scene: Some("level.ron"), touch_controls: Some((
                sticks: [(side: Left, keys: ["forward", "left", "back", "right"])],
                buttons: [(key: "jump", label: "Jump \"high\""), (key: "e")],
                look: Some(Right),
            )))"#,
        )
        .unwrap();
        let touch = cfg.touch_controls.as_ref().unwrap();
        assert_eq!(touch.show, TouchShow::Auto);
        assert_eq!(touch.buttons[1].label, "");
        assert_eq!(touch.problems(), Vec::<String>::new());
        assert_eq!(
            touch.to_json(),
            r#"{"sticks": [{"side": "left", "keys": ["forward", "left", "back", "right"]}], "buttons": [{"key": "jump", "label": "Jump \"high\""}, {"key": "e", "label": ""}], "look": "right", "show": "auto"}"#
        );
        // It survives a save and load, and plain configs leave it out.
        let text = ron::ser::to_string(&cfg).unwrap();
        assert_eq!(ron::from_str::<BuildConfig>(&text).unwrap(), cfg);
        assert_eq!(BuildConfig::default().touch_controls, None);

        let dir = project("touch");
        let out = std::env::temp_dir().join(format!("automata-touch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&out);
        let mut cfg = cfg;
        cfg.start_scene = Some("level.ron".into());
        stage_game(&dir, &cfg, &out, &mut |_| {}).unwrap();
        let manifest = std::fs::read_to_string(out.join("game.json")).unwrap();
        assert!(manifest.contains(r#""touch_controls": {"sticks": [{"side": "left""#));
        cfg.touch_controls = None;
        stage_game(&dir, &cfg, &out, &mut |_| {}).unwrap();
        let manifest = std::fs::read_to_string(out.join("game.json")).unwrap();
        assert!(manifest.contains(r#""touch_controls": null"#));
        let _ = std::fs::remove_dir_all(&out);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_relay_comes_from_build_ron_and_goes_to_game_json() {
        let cfg: BuildConfig =
            ron::from_str(r#"(name: "Relay Game", relay: "relay.example.com")"#).unwrap();
        assert_eq!(cfg.relay, "relay.example.com");
        let text = ron::ser::to_string(&cfg).unwrap();
        assert!(text.contains(r#"relay:"relay.example.com""#), "{text}");
        assert_eq!(ron::from_str::<BuildConfig>(&text).unwrap(), cfg);
        // Saved settings without one don't mention it.
        let plain = ron::ser::to_string(&BuildConfig::default()).unwrap();
        assert!(!plain.contains("relay"), "{plain}");

        let dir = project("relay");
        let out = std::env::temp_dir().join(format!("automata-relay-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&out);
        let mut cfg = cfg;
        cfg.start_scene = Some("level.ron".into());
        stage_game(&dir, &cfg, &out, &mut |_| {}).unwrap();
        let manifest = std::fs::read_to_string(out.join("game.json")).unwrap();
        assert!(
            manifest.contains(r#""relay": "relay.example.com","#),
            "{manifest}"
        );
        cfg.relay = String::new();
        stage_game(&dir, &cfg, &out, &mut |_| {}).unwrap();
        let manifest = std::fs::read_to_string(out.join("game.json")).unwrap();
        assert!(!manifest.contains("relay"), "{manifest}");
        let _ = std::fs::remove_dir_all(&out);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_touch_controls_are_export_errors() {
        let stick = |side, keys: &[&str]| TouchStick {
            side,
            keys: keys.iter().map(|k| (*k).to_string()).collect(),
        };
        let touch = TouchControls {
            sticks: vec![
                stick(TouchSide::Left, &["w", "a", "s"]),
                stick(TouchSide::Left, &["a", ""]),
                stick(TouchSide::Right, &["q", "e"]),
            ],
            buttons: (0..7)
                .map(|i| TouchButton {
                    key: if i == 0 { " ".into() } else { i.to_string() },
                    label: String::new(),
                })
                .collect(),
            look: Some(TouchSide::Right),
            show: TouchShow::Always,
        };
        let problems = touch.problems().join("\n");
        for expected in [
            "the left stick has 3 keys",
            "the left stick has an empty key",
            "two sticks on the left side",
            "7 buttons; up to 6 fit",
            "a button has no key",
            "look and a stick can't share the right side",
        ] {
            assert!(problems.contains(expected), "{expected}\n{problems}");
        }
        let dir = project("touch-bad");
        let mut cfg = BuildConfig::for_project(&dir, Some(&dir.join("level.ron")));
        cfg.touch_controls = Some(touch);
        let errors = validate(&dir, &cfg);
        assert!(errors
            .iter()
            .any(|m| m.level == Level::Error && m.text.contains("up to 6 fit")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn builds_a_dedicated_server_from_the_linux_template() {
        assert_eq!(Target::parse("server"), Some(Target::Server));
        assert_eq!(Target::parse("Dedicated"), Some(Target::Server));
        assert!(
            !Target::ALL.contains(&Target::Server),
            "`all` leaves it out"
        );
        assert_eq!(Target::Server.template_target(), Target::Linux);
        assert_eq!(
            Target::Server.template_archive(),
            "automata-template-linux-x86_64.tar.gz"
        );

        let dir = project("server");
        let mut cfg = BuildConfig::for_project(&dir, Some(&dir.join("level.ron")));
        cfg.name = "Co-op Crates".into();
        cfg.version = "0.2.0".into();
        cfg.server = server::ServerConfig {
            port: 7790,
            max_players: 12,
            name: String::new(),
        };
        // build.ron names it like any target, and keeps its settings.
        let text = ron::ser::to_string(&cfg).unwrap();
        assert!(text.contains("server:(port:7790,max_players:12"), "{text}");
        assert_eq!(ron::from_str::<BuildConfig>(&text).unwrap(), cfg);
        let plain: BuildConfig = ron::from_str("(targets: [Linux, Server])").unwrap();
        assert_eq!(plain.targets, [Target::Linux, Target::Server]);
        assert_eq!(plain.server, server::ServerConfig::default());

        let tpl = template("server", Target::Linux, true);
        let out = export(&dir, &cfg, Target::Server, &tpl, &mut |_| {}).unwrap();
        let folder = dir.join("build/server/Co-op Crates");
        assert_eq!(out.folder, folder);
        assert_eq!(out.executable, folder.join("co-op-crates-server"));
        assert!(out.standalone);
        assert!(folder.join("runtime/bin/python3").is_file());
        assert!(folder.join("game/scripts/coin.py").is_file());
        let manifest = std::fs::read_to_string(folder.join("game/game.json")).unwrap();
        assert!(
            manifest.contains(
                r#""server": {"port": 7790, "max_players": 12, "name": "Co-op Crates server"},"#
            ),
            "{manifest}"
        );
        let docker = std::fs::read_to_string(folder.join("Dockerfile")).unwrap();
        assert!(docker.contains("EXPOSE 7790/udp 7790/tcp"));
        assert!(docker.contains(r#"ENTRYPOINT ["/srv/game/co-op-crates-server"]"#));
        let unit = std::fs::read_to_string(folder.join("co-op-crates-server.service")).unwrap();
        assert!(unit.contains("ExecStart=/opt/co-op-crates-server/co-op-crates-server"));
        let readme = std::fs::read_to_string(folder.join("README.txt")).unwrap();
        assert!(readme.contains("UDP port 7790 for up to 12 players"));
        assert!(readme.contains("WebSocket on TCP port 7790"));
        let archive = out.archive.unwrap();
        assert!(archive.ends_with("Co-op Crates-0.2.0-server-linux-x86_64.tar.gz"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&out.executable)
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o111, 0o111, "the server can be run");
        }

        // Other builds' game.json don't say "server".
        let linux = export(&dir, &cfg, Target::Linux, &tpl, &mut |_| {}).unwrap();
        let manifest = std::fs::read_to_string(linux.folder.join("game/game.json")).unwrap();
        assert!(!manifest.contains("\"server\""));

        // Wrong settings stop the build.
        cfg.server.max_players = 0;
        let mut said = Vec::new();
        let err = export(&dir, &cfg, Target::Server, &tpl, &mut |m| said.push(m.text)).unwrap_err();
        assert!(err.contains("server settings"), "{err}");
        assert!(said.iter().any(|t| t.contains("server.max_players")));
        let _ = std::fs::remove_dir_all(&tpl);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stages_the_game_folder_without_a_template() {
        let dir = project("stage");
        let mut cfg = BuildConfig::for_project(&dir, Some(&dir.join("level.ron")));
        cfg.name = "Coin Run".into();
        let cfg = cfg;
        let out = std::env::temp_dir().join(format!("automata-stage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&out);
        let n = stage_game(&dir, &cfg, &out, &mut |_| {}).unwrap();
        assert_eq!(n, 2, "the scene and the script");
        assert!(out.join("scripts/coin.py").is_file());
        assert!(out.join("level.ron").is_file());
        assert!(!out.join(".oberon").exists());
        assert!(!out.join("scripts/__pycache__").exists());
        assert!(!out.join("replays").exists());
        let manifest = std::fs::read_to_string(out.join("game.json")).unwrap();
        assert!(manifest.contains("\"name\": \"Coin Run\""));
        assert!(manifest.contains("\"start_scene\": \"level.ron\""));

        // Staging again replaces the previous folder.
        std::fs::write(out.join("stale.txt"), "x").unwrap();
        stage_game(&dir, &cfg, &out, &mut |_| {}).unwrap();
        assert!(!out.join("stale.txt").exists());

        // The output folder inside the project is fine; other places inside
        // it, the project itself, and folders with other things in them aren't.
        let inside = dir.join(&cfg.output).join("game");
        stage_game(&dir, &cfg, &inside, &mut |_| {}).unwrap();
        assert!(inside.join("game.json").is_file());
        let no = |dest: &Path| stage_game(&dir, &cfg, dest, &mut |_| {}).unwrap_err();
        assert!(no(&dir.join("scripts/game")).contains("copied into itself"));
        assert!(no(&dir).contains("holds the project"));
        let busy = std::env::temp_dir().join(format!("automata-busy-{}", std::process::id()));
        std::fs::create_dir_all(&busy).unwrap();
        std::fs::write(busy.join("notes.txt"), "mine").unwrap();
        assert!(no(&busy).contains("isn't a staged game"));
        assert!(busy.join("notes.txt").is_file(), "left alone");

        // A project with errors isn't staged.
        let mut broken = cfg.clone();
        broken.start_scene = Some("missing.ron".into());
        let err = stage_game(&dir, &broken, &out, &mut |_| {}).unwrap_err();
        assert!(err.contains("errors"));

        // Zipped for the web: the same files give the same bytes.
        stage_game(&dir, &cfg, &out, &mut |_| {}).unwrap();
        let zip = busy.join("game.zip");
        assert_eq!(
            zip_staged(&out, &zip).unwrap(),
            3,
            "two files and game.json"
        );
        let first = std::fs::read(&zip).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        stage_game(&dir, &cfg, &out, &mut |_| {}).unwrap();
        zip_staged(&out, &zip).unwrap();
        assert_eq!(std::fs::read(&zip).unwrap(), first);
        let text = String::from_utf8_lossy(&first);
        assert!(text.contains("game.json") && text.contains("scripts/coin.py"));
        assert!(zip_staged(&dir.join("scripts"), &zip)
            .unwrap_err()
            .contains("isn't a staged game"));

        for d in [dir, out, busy] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn exports_a_scene_project_for_both_platforms() {
        let dir = project("both");
        let mut cfg = BuildConfig::for_project(&dir, Some(&dir.join("level.ron")));
        cfg.name = "Coin Run".into();
        assert_eq!(cfg.start_scene.as_deref(), Some("level.ron"));
        for target in [Target::Linux, Target::Windows] {
            let tpl = template(target.name(), target, true);
            let mut log = Vec::new();
            let out = export(&dir, &cfg, target, &tpl, &mut |m| log.push(m)).unwrap();
            assert!(out
                .executable
                .ends_with(format!("Coin Run{}", target.exe_suffix())));
            assert!(out.folder.join("runtime/bin/python3").is_file());
            assert!(out.folder.join("game/scripts/coin.py").is_file());
            assert!(
                !out.folder.join("game/.oberon").exists(),
                "editor state stays out"
            );
            assert!(!out.folder.join("game/scripts/__pycache__").exists());
            assert!(
                !out.folder.join("game/build").exists(),
                "no build inside the build"
            );
            let manifest = std::fs::read_to_string(out.folder.join("game/game.json")).unwrap();
            assert!(manifest.contains("\"start_scene\": \"level.ron\""));
            assert!(manifest.contains("\"main\": null"));
            let archive = out.archive.unwrap();
            assert!(archive.to_string_lossy().ends_with(target.archive_ext()));
            assert!(log.iter().all(|m| m.level != Level::Error));
        }
    }

    /// A macOS template with a runtime and an interpreter for `arches`.
    fn mac_template(tag: &str, arches: &[&str]) -> PathBuf {
        let tpl = template(tag, Target::MacOS, false);
        for arch in arches {
            let rt = tpl.join(format!("runtime-{arch}"));
            std::fs::create_dir_all(rt.join("bin")).unwrap();
            std::fs::create_dir_all(rt.join("lib")).unwrap();
            std::fs::write(rt.join("bin/python3"), b"py").unwrap();
            std::fs::write(rt.join("lib/libpython3.12.dylib"), b"lib").unwrap();
            std::fs::write(tpl.join(format!("python3-{arch}")), b"interpreter").unwrap();
        }
        tpl
    }

    fn web_template(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("automata-template-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("pyodide")).unwrap();
        std::fs::write(
            dir.join("index.html"),
            "<html><head><title>AUTOMATA</title></head></html>",
        )
        .unwrap();
        for file in ["player.js", "audio-worklet.js", "pyodide/pyodide.mjs"] {
            std::fs::write(dir.join(file), b"js").unwrap();
        }
        std::fs::write(
            dir.join("automata-0.1.0-cp314-cp314-pyodide_2025_0_wasm32.whl"),
            b"whl",
        )
        .unwrap();
        std::fs::write(dir.join(TEMPLATE_INFO), TemplateInfo::current().to_ron()).unwrap();
        // Left over from a hand-made site: a build writes its own.
        std::fs::write(dir.join("player.json"), b"{}").unwrap();
        std::fs::write(dir.join("game.zip"), b"old").unwrap();
        dir
    }

    #[test]
    fn exports_a_web_build_and_an_itch_zip() {
        let dir = project("web");
        let mut cfg = BuildConfig::for_project(&dir, Some(&dir.join("level.ron")));
        cfg.name = "Coin <Run>".into();
        cfg.version = "1.0".into();
        cfg.targets = vec![Target::Web];
        let tpl = web_template("web");
        assert!(template_has_runtime(&tpl));
        let mut log = Vec::new();
        let out = export(&dir, &cfg, Target::Web, &tpl, &mut |m| log.push(m)).unwrap();
        assert!(log.iter().all(|m| m.level == Level::Info), "{log:?}");
        assert!(out.standalone);
        assert!(
            out.folder.ends_with("build/web/Coin Run"),
            "{:?}",
            out.folder
        );
        assert_eq!(out.executable, out.folder.join("index.html"));
        let html = std::fs::read_to_string(&out.executable).unwrap();
        assert!(html.contains("<title>Coin &lt;Run&gt;</title>"), "{html}");
        let config = std::fs::read_to_string(out.folder.join("player.json")).unwrap();
        assert_eq!(
            config.trim(),
            r#"{"wheel": "automata-0.1.0-cp314-cp314-pyodide_2025_0_wasm32.whl", "game": "game.zip", "name": "Coin <Run>"}"#
        );
        // The game, as `stage --zip` zips it: no editor state or bytecode.
        let game =
            android::zip::read(&std::fs::read(out.folder.join("game.zip")).unwrap()).unwrap();
        let names: Vec<&str> = game.iter().map(|e| e.name.as_str()).collect();
        assert!(
            names.contains(&"game.json") && names.contains(&"scripts/coin.py"),
            "{names:?}"
        );
        assert!(names
            .iter()
            .all(|n| !n.contains(".oberon") && !n.contains("__pycache__")));
        assert!(!out.folder.parent().unwrap().join(".game").exists());
        // itch.io: index.html at the top of the zip.
        let zip = out.archive.clone().unwrap();
        assert!(zip.ends_with("build/web/Coin Run-1.0-web.zip"), "{zip:?}");
        let entries = android::zip::read(&std::fs::read(&zip).unwrap()).unwrap();
        let mut names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "audio-worklet.js",
                "automata-0.1.0-cp314-cp314-pyodide_2025_0_wasm32.whl",
                "game.zip",
                "index.html",
                "player.js",
                "player.json",
                "pyodide/pyodide.mjs"
            ]
        );
        // Building again replaces the folder.
        std::fs::write(out.folder.join("stale.txt"), b"x").unwrap();
        export(&dir, &cfg, Target::Web, &tpl, &mut |_| {}).unwrap();
        assert!(!out.folder.join("stale.txt").exists());
        // An incomplete template says what's missing.
        std::fs::remove_file(tpl.join("player.js")).unwrap();
        let err = export(&dir, &cfg, Target::Web, &tpl, &mut |_| {}).unwrap_err();
        assert!(err.contains("no player.js"), "{err}");
        assert!(!template_has_runtime(&tpl));
    }

    #[test]
    fn exports_a_universal_mac_app() {
        let dir = project("mac");
        let mut cfg = BuildConfig::for_project(&dir, Some(&dir.join("level.ron")));
        cfg.name = "Coin Run".into();
        cfg.version = "1.2.0-beta".into();
        let tpl = mac_template("macos", &macos::ARCHES);
        assert!(template_has_runtime(&tpl));
        let mut log = Vec::new();
        let out = export(&dir, &cfg, Target::MacOS, &tpl, &mut |m| log.push(m)).unwrap();
        assert!(log.iter().all(|m| m.level == Level::Info), "{log:?}");
        assert!(out.standalone);
        assert!(out.folder.ends_with("build/macos/Coin Run.app"));
        assert!(out
            .executable
            .ends_with("Coin Run.app/Contents/MacOS/Coin Run"));
        let contents = out.folder.join("Contents");
        for file in [
            "MacOS/Coin Run",
            "MacOS/python3-arm64",
            "MacOS/python3-x86_64",
            "Resources/runtime-arm64/bin/python3",
            "Resources/runtime-x86_64/lib/libpython3.12.dylib",
            "Resources/game/game.json",
            "Resources/game/scripts/coin.py",
            "PkgInfo",
        ] {
            assert!(contents.join(file).is_file(), "{file}");
        }
        assert!(!contents.join("Resources/game/.oberon").exists());
        assert!(!contents.join("Resources/AppIcon.icns").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for file in ["MacOS/Coin Run", "MacOS/python3-arm64"] {
                let mode = std::fs::metadata(contents.join(file))
                    .unwrap()
                    .permissions()
                    .mode();
                assert_eq!(mode & 0o111, 0o111, "{file}");
            }
        }
        let plist = std::fs::read_to_string(contents.join("Info.plist")).unwrap();
        for pair in [
            ("CFBundleExecutable", "Coin Run"),
            ("CFBundleIdentifier", "com.example.coinrun"),
            ("CFBundleShortVersionString", "1.2.0"),
            ("CFBundlePackageType", "APPL"),
            ("LSMinimumSystemVersion", "11.0"),
        ] {
            let entry = format!("<key>{}</key>\n\t<string>{}</string>", pair.0, pair.1);
            assert!(plist.contains(&entry), "{entry}\n{plist}");
        }
        assert!(!plist.contains("CFBundleIconFile"));

        // One zip holding the app, executables marked as such.
        let archive = out.archive.unwrap();
        assert!(archive.ends_with("Coin Run-1.2.0-beta-macos-universal.zip"));
        let names: Vec<String> = android::zip::read(&std::fs::read(&archive).unwrap())
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert!(names.contains(&"Coin Run.app/Contents/MacOS/Coin Run".to_string()));
        assert!(names.contains(&"Coin Run.app/Contents/Info.plist".to_string()));
        assert!(names.contains(&"Coin Run.app/Contents/Resources/game/level.ron".to_string()));
    }

    #[test]
    fn mac_apps_take_an_icon_and_bundle_id() {
        let dir = project("macicon");
        let mut cfg = BuildConfig::for_project(&dir, Some(&dir.join("level.ron")));
        cfg.name = "Coin Run".into();
        cfg.targets = vec![Target::MacOS];
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&1024u32.to_be_bytes());
        png.extend_from_slice(&1024u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);
        std::fs::write(dir.join("icon.png"), &png).unwrap();
        cfg.macos.icon = "icon.png".into();
        cfg.macos.bundle_id = "com.yourname.coin-run".into();
        assert_eq!(validate(&dir, &cfg), Vec::new());

        // One processor in the template: an app for that one.
        let tpl = mac_template("macicon", &["arm64"]);
        let out = export(&dir, &cfg, Target::MacOS, &tpl, &mut |_| {}).unwrap();
        let contents = out.folder.join("Contents");
        let icns = std::fs::read(contents.join("Resources/AppIcon.icns")).unwrap();
        assert_eq!(&icns[8..12], b"ic10");
        let plist = std::fs::read_to_string(contents.join("Info.plist")).unwrap();
        assert!(plist.contains("<key>CFBundleIconFile</key>\n\t<string>AppIcon</string>"));
        assert!(plist.contains("<string>com.yourname.coin-run</string>"));
        assert!(!contents.join("MacOS/python3-x86_64").exists());
        assert!(out
            .archive
            .unwrap()
            .ends_with("Coin Run-0.1.0-macos-arm64.zip"));

        // Bad settings stop a macOS build (and only matter for one).
        cfg.macos.icon = "missing.png".into();
        cfg.macos.bundle_id = "coin run".into();
        let problems: Vec<String> = validate(&dir, &cfg).into_iter().map(|m| m.text).collect();
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("bundle ID"), "{problems:?}");
        assert!(
            problems[1].contains("macOS icon missing.png"),
            "{problems:?}"
        );
        assert!(export(&dir, &cfg, Target::MacOS, &tpl, &mut |_| {}).is_err());
        cfg.targets = vec![Target::Linux];
        assert_eq!(validate(&dir, &cfg), Vec::new());

        // A development template: just the launcher.
        cfg.macos = MacOsConfig::default();
        let dev = template("macdev", Target::MacOS, false);
        assert!(!template_has_runtime(&dev));
        let mut log = Vec::new();
        let out = export(&dir, &cfg, Target::MacOS, &dev, &mut |m| log.push(m)).unwrap();
        assert!(!out.standalone);
        assert!(log.iter().any(|m| m.level == Level::Warning));
        assert!(out.archive.unwrap().ends_with("Coin Run-0.1.0-macos.zip"));
    }

    #[test]
    fn mac_targets_parse_and_round_trip() {
        assert_eq!(Target::parse("macos"), Some(Target::MacOS));
        assert_eq!(Target::parse(" Mac "), Some(Target::MacOS));
        assert_eq!(Target::parse("osx"), Some(Target::MacOS));
        assert_eq!(
            Target::MacOS.template_archive(),
            "automata-template-macos-universal.tar.gz"
        );
        let cfg: BuildConfig =
            ron::from_str("(name: \"G\", targets: [Linux, MacOS], macos: (bundle_id: \"a.b\"))")
                .unwrap();
        assert_eq!(cfg.targets, vec![Target::Linux, Target::MacOS]);
        assert_eq!(cfg.macos_bundle_id(), "a.b");
        assert!(check_bundle_id("com.you.my-game").is_ok());
        assert!(check_bundle_id("game").is_err());
        assert!(check_bundle_id("com..game").is_err());
        assert!(check_bundle_id("com.my_game").is_err());
    }

    #[test]
    fn template_info_round_trips_and_says_whether_a_template_is_outdated() {
        let info = TemplateInfo::current();
        assert_eq!(info.version, VERSION);
        assert_eq!(
            info.scene_format,
            automata_core::scene_file::SCENE_FILE_VERSION
        );
        assert_eq!(ron::from_str::<TemplateInfo>(&info.to_ron()).unwrap(), info);

        let tpl = template("info", Target::Linux, true);
        assert_eq!(template_info(&tpl), Some(info.clone()));
        assert_eq!(template_outdated(&tpl, Target::Linux), None);
        // A template from before template.ron (0.1.0's) reads version 1
        // scenes only: the one behind "scene file version 2 is newer than
        // supported version 1".
        std::fs::remove_file(tpl.join(TEMPLATE_INFO)).unwrap();
        assert_eq!(template_info(&tpl), None);
        let why = template_outdated(&tpl, Target::Linux).unwrap();
        assert!(why.contains("up to version 1"), "{why}");
        // As does one that says so.
        let old = TemplateInfo {
            version: "0.1.0".into(),
            scene_format: 1,
            built: 0,
            source: String::new(),
        };
        std::fs::write(tpl.join(TEMPLATE_INFO), old.to_ron()).unwrap();
        assert!(template_outdated(&tpl, Target::Linux).is_some());
        // A newer engine's template builds older scenes fine.
        let newer = TemplateInfo {
            version: "9.9.9".into(),
            scene_format: info.scene_format + 1,
            built: 0,
            source: String::new(),
        };
        std::fs::write(tpl.join(TEMPLATE_INFO), newer.to_ron()).unwrap();
        assert_eq!(template_outdated(&tpl, Target::Linux), None);
        let _ = std::fs::remove_dir_all(&tpl);
    }

    #[test]
    fn builds_are_labelled_for_people() {
        assert_eq!(
            build_label_of("0.1.0", 60, ""),
            "0.1.0 (built 1970-01-01 00:01 UTC)"
        );
        assert_eq!(
            build_label_of("0.1.0", 1_797_094_351, "d2861bdb5f27c7a7"),
            "0.1.0 (built 2026-12-12 16:52 UTC, source d2861bdb)"
        );
        assert_eq!(build_label_of("0.1.0", 0, ""), "0.1.0");
        assert!(build_label().starts_with(VERSION));
        // The engine's own build isn't older than itself; unstamped ones are.
        assert!(!older_build(ENGINE_BUILT, ENGINE_SOURCE));
        assert!(older_build(0, ""));
        // Stamps are found in an extension's bytes.
        let so = b"\x7fELF..junk..AUTOMATA_BUILD_STAMP:1797103495:47899f6c76038d30;..more";
        assert_eq!(
            engine_build_in_bytes(so),
            Some((1_797_103_495, "47899f6c76038d30".to_string()))
        );
        assert_eq!(engine_build_in_bytes(b"no stamp here"), None);
        assert!(!older_build(ENGINE_BUILT - 1, ENGINE_SOURCE));
    }

    #[test]
    fn templates_from_older_engine_builds_are_fetched_again_hourly() {
        // Built from this checkout, so the engine knows when its code is from.
        assert_ne!(ENGINE_BUILT, 0, "build.rs stamps AUTOMATA_BUILT from git");
        assert_eq!(ENGINE_SOURCE.len(), 16, "and AUTOMATA_SOURCE");
        let tpl = template("behind", Target::Linux, true);
        // This engine's own: current.
        assert!(!template_behind(&tpl));
        // Same version and scene format, older code (the web template
        // that still walked the old way): behind.
        let older = TemplateInfo {
            built: ENGINE_BUILT - 1,
            source: "0123456789abcdef".into(),
            ..TemplateInfo::current()
        };
        std::fs::write(tpl.join(TEMPLATE_INFO), older.to_ron()).unwrap();
        assert_eq!(template_info(&tpl), Some(older.clone()));
        assert_eq!(template_outdated(&tpl, Target::Linux), None);
        assert!(template_behind(&tpl));
        // But not when only the installer or CI changed since: same sources.
        let same = TemplateInfo {
            built: ENGINE_BUILT - 1,
            ..TemplateInfo::current()
        };
        std::fs::write(tpl.join(TEMPLATE_INFO), same.to_ron()).unwrap();
        assert!(!template_behind(&tpl));
        // As is one from before the stamps.
        std::fs::write(
            tpl.join(TEMPLATE_INFO),
            "(version: \"0.1.0\", scene_format: 2)\n",
        )
        .unwrap();
        assert_eq!(template_info(&tpl).map(|i| i.built), Some(0));
        assert!(template_behind(&tpl));
        // Looked for a newer one just now: not again for an hour.
        mark_template_checked(&tpl);
        assert!(!template_behind(&tpl));
        // A newer build's template is never behind.
        std::fs::remove_file(template_checked_file(&tpl)).unwrap();
        let newer = TemplateInfo {
            built: ENGINE_BUILT + 1,
            source: "fedcba9876543210".into(),
            ..TemplateInfo::current()
        };
        std::fs::write(tpl.join(TEMPLATE_INFO), newer.to_ron()).unwrap();
        assert!(!template_behind(&tpl));
        let _ = std::fs::remove_dir_all(&tpl);
        let _ = std::fs::remove_file(template_checked_file(&tpl));
    }

    #[test]
    fn exports_refuse_an_outdated_template() {
        let dir = project("outdated");
        let cfg = BuildConfig::for_project(&dir, Some(&dir.join("level.ron")));
        for (target, tpl) in [
            (
                Target::Linux,
                template("outdated-linux", Target::Linux, true),
            ),
            (
                Target::Server,
                template("outdated-server", Target::Linux, true),
            ),
            (Target::Web, web_template("outdated-web")),
        ] {
            std::fs::remove_file(tpl.join(TEMPLATE_INFO)).unwrap();
            let err = export(&dir, &cfg, target, &tpl, &mut |_| {}).unwrap_err();
            assert!(err.contains("older than this engine"), "{err}");
            assert!(err.contains("templates download"), "{err}");
            let _ = std::fs::remove_dir_all(&tpl);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn packed_templates_carry_their_template_info() {
        let tpl = template("pack-info", Target::Linux, true);
        std::fs::remove_file(tpl.join(TEMPLATE_INFO)).unwrap();
        let archive = tpl.with_extension("tar.gz");
        pack_template(&tpl, Target::Linux, &archive).unwrap();
        let out = tpl.with_extension("out");
        let _ = std::fs::remove_dir_all(&out);
        archive::extract_tar_gz(&archive, &out).unwrap();
        assert_eq!(template_info(&out), Some(TemplateInfo::current()));

        // Android: the info goes inside the APK, and installing it puts a
        // copy beside it; builds from it leave it out.
        let apk = tpl.with_extension("apk");
        std::fs::write(&apk, android::tests::template()).unwrap();
        let stamped = tpl.with_extension("stamped.apk");
        pack_template(&apk, Target::Android, &stamped).unwrap();
        let bytes = std::fs::read(&stamped).unwrap();
        assert_eq!(
            android::template_info_text(&bytes),
            Some(TemplateInfo::current().to_ron())
        );
        // Stamping again replaces it rather than adding a second one.
        std::fs::write(&apk, &bytes).unwrap();
        pack_template(&apk, Target::Android, &stamped).unwrap();
        let entries = android::zip::read(&std::fs::read(&stamped).unwrap()).unwrap();
        let infos = entries
            .iter()
            .filter(|e| e.name == android::TEMPLATE_INFO_ENTRY)
            .count();
        assert_eq!(infos, 1);
        assert!(pack_template(&archive, Target::Android, &stamped).is_err());
        for p in [archive, apk, stamped] {
            let _ = std::fs::remove_file(p);
        }
        let _ = std::fs::remove_dir_all(&out);
        let _ = std::fs::remove_dir_all(&tpl);
    }

    #[test]
    fn exports_an_android_apk_from_the_template() {
        let dir = project("apk");
        let mut cfg = BuildConfig::for_project(&dir, Some(&dir.join("level.ron")));
        cfg.name = "Coin Run".into();
        let tpl = std::env::temp_dir().join(format!("automata-apk-tpl-{}", std::process::id()));
        std::fs::create_dir_all(&tpl).unwrap();
        let apk_bytes = android::tests::template();
        let installed_from = tpl.join("downloaded.apk");
        std::fs::write(&installed_from, &apk_bytes).unwrap();
        std::fs::write(tpl.join(android::TEMPLATE_FILE), &apk_bytes).unwrap();
        assert!(template_has_runtime(&tpl));
        let key_file = tpl.join("debug.key");
        let mut log = Vec::new();
        let out =
            android::export_with_key(&dir, &cfg, &tpl, &key_file, &mut |m| log.push(m)).unwrap();
        assert!(out.executable.ends_with("android/Coin Run-0.1.0.apk"));
        // The staged copy is gone: only the APK is left.
        assert!(!out.folder.join("game").exists());
        let text: Vec<&str> = log.iter().map(|m| m.text.as_str()).collect();
        assert!(
            text.iter().any(|t| t.contains("com.example.coinrun")),
            "{text:?}"
        );
        assert!(
            text.iter().any(|t| t.contains("debug signing key")),
            "{text:?}"
        );
        let (key, new) = android::key::load_or_create(&key_file).unwrap();
        assert!(!new);
        let apk = std::fs::read(&out.executable).unwrap();
        android::sign::verify(&apk, &key).unwrap();
        let names: Vec<String> = android::zip::read(&apk)
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert!(names.contains(&"assets/automata/game/scripts/coin.py".to_string()));
        assert!(!names.iter().any(|n| n.contains(".oberon")));

        // A bad app ID stops the build.
        cfg.android.package = "Coin Run".into();
        let err = android::export_with_key(&dir, &cfg, &tpl, &key_file, &mut |_| {}).unwrap_err();
        assert!(err.contains("app ID"), "{err}");
        // A broken template is reported.
        std::fs::write(tpl.join(android::TEMPLATE_FILE), b"nope").unwrap();
        cfg.android.package = "com.example.run".into();
        assert!(android::export_with_key(&dir, &cfg, &tpl, &key_file, &mut |_| {}).is_err());
        for d in [dir, tpl] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn android_app_ids() {
        let mut cfg = BuildConfig {
            name: "3D Coin Run!".into(),
            ..BuildConfig::default()
        };
        assert_eq!(cfg.android_package(), "com.example.game3dcoinrun");
        cfg.android.package = " org.me.run ".into();
        assert_eq!(cfg.android_package(), "org.me.run");
        assert!(check_android_package("org.me.run_2").is_ok());
        for bad in ["run", "org..run", "org.2run", "org.me-run", "org.mé"] {
            assert!(check_android_package(bad).is_err(), "{bad}");
        }
        let old: BuildConfig = ron::from_str("(name: \"Old\")").unwrap();
        assert_eq!(old.android, AndroidConfig::default());
        assert_eq!(
            parse_android_abis(" x86_64, arm64-v8a,,x86_64").unwrap(),
            ["x86_64", "arm64-v8a"]
        );
        assert!(parse_android_abis("arm64")
            .unwrap_err()
            .contains("arm64-v8a"));
        assert_eq!(parse_android_abis("").unwrap(), Vec::<String>::new());
        // The key and ABIs round-trip, and stay out of build.ron when unset.
        let text = ron::ser::to_string(&old.android).unwrap();
        assert!(!text.contains("key") && !text.contains("abis"), "{text}");
        let mut set = old.android.clone();
        set.key = "~/keys/game.pem".into();
        set.abis = vec!["arm64-v8a".into()];
        let back: AndroidConfig = ron::from_str(&ron::ser::to_string(&set).unwrap()).unwrap();
        assert_eq!(back, set);
        assert_eq!(old.android.version_code, 1);
        assert_eq!(Target::parse("Android"), Some(Target::Android));
        assert_eq!(
            Target::Android.template_archive(),
            "automata-template-android.apk"
        );
    }

    #[test]
    fn a_linux_archive_extracts_to_a_runnable_folder() {
        let dir = project("tgz");
        let cfg = BuildConfig {
            name: "Run".into(),
            start_scene: Some("level.ron".into()),
            ..BuildConfig::default()
        };
        let tpl = template("tgz", Target::Linux, true);
        let out = export(&dir, &cfg, Target::Linux, &tpl, &mut |_| {}).unwrap();
        let unpacked = dir.join("unpacked");
        archive::extract_tar_gz(out.archive.as_ref().unwrap(), &unpacked).unwrap();
        assert!(unpacked.join("Run/Run").is_file());
        assert!(unpacked.join("Run/game/game.json").is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(unpacked.join("Run/Run"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o111, 0o111, "the launcher stays executable");
        }
    }

    #[test]
    fn steam_builds_ship_the_library_and_the_app_id() {
        let dir = project("steam");
        let bin = dir.join("third_party/steamworks/redistributable_bin/linux64");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("libsteam_api.so"), b"steam").unwrap();
        let cfg: BuildConfig = ron::from_str(
            r#"(name: "Run", start_scene: Some("level.ron"),
                steam: (app_id: 480, sdk: "third_party/steamworks"))"#,
        )
        .unwrap();
        assert!(!cfg.steam.restart);
        let text = ron::ser::to_string(&cfg).unwrap();
        assert_eq!(ron::from_str::<BuildConfig>(&text).unwrap(), cfg);
        let tpl = template("steam", Target::Linux, true);
        let mut log = Vec::new();
        let out = export(&dir, &cfg, Target::Linux, &tpl, &mut |m| log.push(m.text)).unwrap();
        let game = out.folder.join("game");
        assert_eq!(
            std::fs::read(game.join("libsteam_api.so")).unwrap(),
            b"steam"
        );
        let manifest = std::fs::read_to_string(game.join("game.json")).unwrap();
        assert!(
            manifest.contains(r#""steam": {"app_id": 480, "restart": false},"#),
            "{manifest}"
        );
        // The SDK itself stays behind.
        assert!(!game.join("third_party").exists());
        assert!(
            log.iter()
                .any(|l| l == "Linux: Steam (app 480, libsteam_api.so)"),
            "{log:?}"
        );

        // Without Steam: no library, no "steam" in game.json.
        let plain = BuildConfig {
            steam: steam::SteamConfig::default(),
            server: server::ServerConfig::default(),
            relay: String::new(),
            ..cfg.clone()
        };
        let out = export(&dir, &plain, Target::Linux, &tpl, &mut |_| {}).unwrap();
        let game = out.folder.join("game");
        assert!(!game.join("libsteam_api.so").exists());
        let manifest = std::fs::read_to_string(game.join("game.json")).unwrap();
        assert!(!manifest.contains("steam"), "{manifest}");

        // A missing SDK stops the build (unless the environment names one).
        if std::env::var_os(steam::SDK_ENV).is_none() {
            let mut gone = cfg;
            gone.steam.sdk = "nowhere".into();
            let mut log = Vec::new();
            assert!(export(&dir, &gone, Target::Linux, &tpl, &mut |m| log.push(m.text)).is_err());
            assert!(
                log.iter().any(|l| l.contains("isn't the Steamworks SDK")),
                "{log:?}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&tpl);
    }

    #[test]
    fn validation_catches_missing_scenes_and_scripts() {
        let dir = project("bad");
        let none = BuildConfig::default();
        assert!(validate(&dir, &none)
            .iter()
            .any(|m| m.level == Level::Error));
        let missing = BuildConfig {
            start_scene: Some("nope.ron".into()),
            ..BuildConfig::default()
        };
        assert!(validate(&dir, &missing)[0].text.contains("nope.ron"));
        // A scene whose entity points at a script that isn't there.
        let mut scene = automata_core::scene_file::SceneFile {
            version: 1,
            entities: Vec::new(),
        };
        scene.entities.push(automata_core::scene_file::EntityData {
            name: Some("Coin".into()),
            script: Some(automata_core::scene_file::Script {
                path: "scripts/gone.py".into(),
            }),
            ..Default::default()
        });
        std::fs::write(dir.join("broken.ron"), scene.to_ron().unwrap()).unwrap();
        let broken = BuildConfig {
            start_scene: Some("broken.ron".into()),
            ..BuildConfig::default()
        };
        let problems = validate(&dir, &broken);
        assert!(problems
            .iter()
            .any(|m| m.text.contains("Coin: script scripts/gone.py not found")));
    }

    #[test]
    fn validation_checks_particle_textures_meshes_curves_and_effects() {
        use automata_core::scene_file::{EntityData, SceneFile};
        use automata_scene::{ParticleEmitter, SubEmitter};
        let dir = project("particles");
        std::fs::create_dir_all(dir.join("fx")).unwrap();
        std::fs::write(dir.join("fx/puff.png"), b"not checked here").unwrap();
        let boom = ParticleEmitter {
            sub_emitters: vec![SubEmitter {
                effect: "glitter".into(),
                ..SubEmitter::default()
            }],
            ..ParticleEmitter::default()
        };
        std::fs::write(dir.join("fx/boom.particles"), boom.to_ron()).unwrap();
        std::fs::write(dir.join("fx/bad.particles"), "(rate: \"fast\")").unwrap();
        let emitter = |name: &str, e: ParticleEmitter| EntityData {
            name: Some(name.into()),
            particle_emitter: Some(e),
            ..Default::default()
        };
        let sub = |effect: &str| SubEmitter {
            effect: effect.into(),
            ..SubEmitter::default()
        };
        let scene = SceneFile {
            version: 1,
            entities: vec![
                emitter(
                    "Fine",
                    ParticleEmitter {
                        texture: "fx/puff.png".into(),
                        mesh: "cube".into(),
                        sub_emitters: vec![sub("smoke")],
                        ..ParticleEmitter::preset("fireworks").unwrap()
                    },
                ),
                emitter(
                    "Lost",
                    ParticleEmitter {
                        texture: "fx/gone.png".into(),
                        mesh: "models/rock.glb".into(),
                        ..ParticleEmitter::default()
                    },
                ),
                emitter(
                    "Wobbly",
                    ParticleEmitter {
                        size_curve: vec![[0.8, 1.0], [0.2, 0.0]],
                        ..ParticleEmitter::default()
                    },
                ),
                emitter(
                    "Chain",
                    ParticleEmitter {
                        sub_emitters: vec![
                            sub("fx/boom.particles"),
                            sub("fx/bad.particles"),
                            sub("kaboom"),
                        ],
                        ..ParticleEmitter::default()
                    },
                ),
            ],
        };
        std::fs::write(dir.join("fx.ron"), scene.to_ron().unwrap()).unwrap();
        let cfg = BuildConfig {
            name: "Fx".into(),
            start_scene: Some("fx.ron".into()),
            ..BuildConfig::default()
        };
        let texts: Vec<String> = validate(&dir, &cfg)
            .iter()
            .map(|m| format!("{:?} {}", m.level, m.text))
            .collect();
        let has = |s: &str| texts.iter().any(|t| t.contains(s));
        assert!(!has("Fine"), "{texts:#?}");
        assert!(
            has("Error Lost: particle texture fx/gone.png not found"),
            "{texts:#?}"
        );
        assert!(
            has("Error Lost: model models/rock.glb not found"),
            "{texts:#?}"
        );
        assert!(has("Error Wobbly: the particles' size_curve"), "{texts:#?}");
        assert!(
            has("Error Chain (fx/boom.particles): sub-emitter effect \"glitter\" is neither"),
            "{texts:#?}"
        );
        assert!(
            has("Error Chain: particle effect fx/bad.particles doesn't read"),
            "{texts:#?}"
        );
        assert!(
            has("Error Chain: sub-emitter effect \"kaboom\""),
            "{texts:#?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validation_checks_gpu_particles_and_distances() {
        use automata_core::scene_file::{EntityData, SceneFile};
        use automata_scene::{ParticleEmitter, ParticleSimulation};
        let dir = project("gpu_particles");
        let emitter = |name: &str, e: ParticleEmitter| EntityData {
            name: Some(name.into()),
            particle_emitter: Some(e),
            ..Default::default()
        };
        let scene = SceneFile {
            version: 1,
            entities: vec![
                emitter(
                    "Heavy",
                    ParticleEmitter {
                        simulation: ParticleSimulation::Gpu,
                        trail: 0.3,
                        lod_distance: 80.0,
                        cull_distance: 40.0,
                        ..ParticleEmitter::default()
                    },
                ),
                emitter("Falls", ParticleEmitter::preset("waterfall").unwrap()),
            ],
        };
        std::fs::write(dir.join("fx.ron"), scene.to_ron().unwrap()).unwrap();
        let cfg = BuildConfig {
            name: "Fx".into(),
            start_scene: Some("fx.ron".into()),
            ..BuildConfig::default()
        };
        let texts: Vec<String> = validate(&dir, &cfg)
            .iter()
            .map(|m| format!("{:?} {}", m.level, m.text))
            .collect();
        let has = |s: &str| texts.iter().any(|t| t.contains(s));
        assert!(has("Warning Heavy: simulation is \"gpu\""), "{texts:#?}");
        assert!(has("Warning Heavy: lod_distance (80)"), "{texts:#?}");
        assert!(!has("Falls"), "{texts:#?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validation_checks_materials_and_their_textures() {
        use automata_core::scene_file::{EntityData, MeshVisualData, PrimitiveData, SceneFile};
        let dir = project("materials");
        std::fs::create_dir_all(dir.join("materials")).unwrap();
        std::fs::create_dir_all(dir.join("textures")).unwrap();
        std::fs::write(dir.join("textures/brick.png"), b"not checked here").unwrap();
        std::fs::write(
            dir.join("materials/brick.mat.ron"),
            "(base_map: \"../textures/brick.png\", normal_map: \"../textures/gone.png\")",
        )
        .unwrap();
        std::fs::write(dir.join("materials/typo.mat.ron"), "(colour: (1, 1, 1, 1))").unwrap();
        let cube = |name: &str, material: &str| EntityData {
            name: Some(name.into()),
            mesh_visual: Some(MeshVisualData {
                primitive: PrimitiveData::Cube { size: 1.0 },
                color: [1.0; 4],
                surface: automata_core::scene_file::Surface::default(),
                draw_distance: 0.0,
                material: material.into(),
                parts: Vec::new(),
            }),
            ..Default::default()
        };
        let scene = SceneFile {
            version: 1,
            entities: vec![
                cube("Wall", "materials/brick.mat.ron"),
                cube("Odd", "materials/typo.mat.ron"),
                cube("Ghost", "materials/ghost.mat.ron"),
                cube("Plain", ""),
            ],
        };
        std::fs::write(dir.join("mats.ron"), scene.to_ron().unwrap()).unwrap();
        let cfg = BuildConfig {
            name: "Mats".into(),
            start_scene: Some("mats.ron".into()),
            ..BuildConfig::default()
        };
        let log = validate(&dir, &cfg);
        let texts: Vec<String> = log
            .iter()
            .map(|m| format!("{:?} {}", m.level, m.text))
            .collect();
        let has = |s: &str| texts.iter().any(|t| t.contains(s));
        assert!(has("Warning Wall: material materials/brick.mat.ron uses textures/gone.png, which is missing"), "{texts:#?}");
        assert!(!has("brick.png"), "a present texture is fine: {texts:#?}");
        assert!(
            has("Error Odd: material materials/typo.mat.ron doesn't read"),
            "{texts:#?}"
        );
        assert!(
            has("Error Ghost: material materials/ghost.mat.ron not found"),
            "{texts:#?}"
        );
    }

    #[test]
    #[allow(clippy::too_many_lines)] // a whole project's worth of cases
    fn validation_checks_material_and_post_shaders() {
        use automata_core::scene_file::{EntityData, MeshVisualData, PrimitiveData, SceneFile};
        let dir = project("shaders");
        std::fs::create_dir_all(dir.join("materials")).unwrap();
        std::fs::create_dir_all(dir.join("shaders")).unwrap();
        std::fs::write(
            dir.join("shaders/glow.wgsl"),
            "fn material(in: MaterialInput) -> MaterialOutput {\n    return nope;\n}\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("shaders/tint.wgsl"),
            "fn post(in: PostInput) -> vec3<f32> { return in.color; }\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("materials/glow.mat.ron"),
            "(shader: \"../shaders/glow.wgsl\")",
        )
        .unwrap();
        // Shader graphs: one with a node linking nowhere, one that works.
        {
            use automata_assets::shader_graph::{GraphKind, GraphNode, ShaderGraph};
            let mut field = ShaderGraph::template(GraphKind::Material);
            field
                .nodes
                .push(GraphNode::new("lost", "add").with("a", "zz"));
            field.save(&dir.join("shaders/field.shader.ron")).unwrap();
            ShaderGraph::template(GraphKind::Post)
                .save(&dir.join("shaders/dream.shader.ron"))
                .unwrap();
        }
        std::fs::write(
            dir.join("materials/field.mat.ron"),
            "(shader: \"../shaders/field.shader.ron\")",
        )
        .unwrap();
        let graph_entity = |name: &str, material: &str, post: &str| EntityData {
            name: Some(name.into()),
            mesh_visual: (!material.is_empty()).then(|| MeshVisualData {
                primitive: PrimitiveData::Cube { size: 1.0 },
                color: [1.0; 4],
                surface: automata_core::scene_file::Surface::default(),
                draw_distance: 0.0,
                material: material.into(),
                parts: Vec::new(),
            }),
            post_shader: (!post.is_empty())
                .then(|| automata_core::scene_file::PostShader::new(post)),
            ..Default::default()
        };
        let scene = SceneFile {
            version: 1,
            entities: vec![
                EntityData {
                    name: Some("Lamp".into()),
                    mesh_visual: Some(MeshVisualData {
                        primitive: PrimitiveData::Cube { size: 1.0 },
                        color: [1.0; 4],
                        surface: automata_core::scene_file::Surface::default(),
                        draw_distance: 0.0,
                        material: "materials/glow.mat.ron".into(),
                        parts: Vec::new(),
                    }),
                    ..Default::default()
                },
                EntityData {
                    name: Some("Look".into()),
                    post_shader: Some(automata_core::scene_file::PostShader::new(
                        "shaders/tint.wgsl",
                    )),
                    ..Default::default()
                },
                graph_entity("Shield", "materials/field.mat.ron", ""),
                graph_entity("Dream", "", "shaders/dream.shader.ron"),
                graph_entity("Mixup", "", "shaders/field.shader.ron"),
                EntityData {
                    name: Some("Gone".into()),
                    post_shader: Some(automata_core::scene_file::PostShader::new(
                        "shaders/gone.wgsl",
                    )),
                    ..Default::default()
                },
            ],
        };
        std::fs::write(dir.join("fx.ron"), scene.to_ron().unwrap()).unwrap();
        let cfg = BuildConfig {
            name: "Fx".into(),
            start_scene: Some("fx.ron".into()),
            ..BuildConfig::default()
        };
        let texts: Vec<String> = validate(&dir, &cfg)
            .iter()
            .map(|m| format!("{:?} {}", m.level, m.text))
            .collect();
        let has = |s: &str| texts.iter().any(|t| t.contains(s));
        assert!(
            has("Error Lamp: material materials/glow.mat.ron: shader shaders/glow.wgsl:2:"),
            "{texts:#?}"
        );
        assert!(!has("Look"), "a working post shader is fine: {texts:#?}");
        assert!(
            has("Error Gone: post shader shaders/gone.wgsl not found"),
            "{texts:#?}"
        );
        assert!(!has("Plain"), "{texts:#?}");
        assert!(
            has("Error Shield: material materials/field.mat.ron: shader shaders/field.shader.ron:"),
            "{texts:#?}"
        );
        assert!(
            has("node \"lost\": input \"a\": links to \"zz\", which isn't a node"),
            "{texts:#?}"
        );
        assert!(
            !has("Dream"),
            "a working graph post effect is fine: {texts:#?}"
        );
        assert!(
            has("Error Mixup: post shader shaders/field.shader.ron: is a material shader graph"),
            "{texts:#?}"
        );
    }

    #[test]
    fn check_catches_a_cutscene_inside_itself_and_checks_inner_ones() {
        use automata_assets::cutscene::{Cutscene, CutsceneTrack, VisKey};
        use automata_core::scene_file::{EntityData, SceneFile};
        let dir = project("nested-cutscenes");
        std::fs::create_dir_all(dir.join("cutscenes")).unwrap();
        let inner = |file: &str| CutsceneTrack::Cutscene {
            start: 1.0,
            file: file.into(),
            length: 0.0,
        };
        // a → b → a, and b names an entity the scene doesn't have.
        let mut a = Cutscene::new();
        a.tracks.push(inner("cutscenes/b.cutscene.ron"));
        a.save(&dir.join("cutscenes/a.cutscene.ron")).unwrap();
        let mut b = Cutscene::new();
        b.tracks.push(CutsceneTrack::Visibility {
            entity: "Nobody".into(),
            keys: vec![VisKey {
                time: 0.5,
                visible: false,
            }],
        });
        b.tracks.push(inner("cutscenes/a.cutscene.ron"));
        b.save(&dir.join("cutscenes/b.cutscene.ron")).unwrap();
        let mut lost = Cutscene::new();
        lost.tracks.push(inner("cutscenes/gone.cutscene.ron"));
        lost.save(&dir.join("cutscenes/lost.cutscene.ron")).unwrap();
        let player = |name: &str, file: &str| EntityData {
            name: Some(name.into()),
            cutscene_player: Some(automata_core::CutscenePlayer::new(file)),
            ..Default::default()
        };
        let scene = SceneFile {
            version: 1,
            entities: vec![
                player("Loop", "cutscenes/a.cutscene.ron"),
                player("Lost", "cutscenes/lost.cutscene.ron"),
            ],
        };
        std::fs::write(dir.join("level.ron"), scene.to_ron().unwrap()).unwrap();
        let cfg = BuildConfig {
            name: "Nest".into(),
            start_scene: Some("level.ron".into()),
            ..BuildConfig::default()
        };
        let texts: Vec<String> = validate(&dir, &cfg)
            .iter()
            .map(|m| format!("{:?} {}", m.level, m.text))
            .collect();
        let has = |s: &str| texts.iter().any(|t| t.contains(s));
        for expected in [
            "Error Loop: cutscene cutscenes/a.cutscene.ron: cutscenes/a.cutscene.ron is inside \
             itself (cutscenes/a.cutscene.ron → cutscenes/b.cutscene.ron → \
             cutscenes/a.cutscene.ron)",
            "Warning Loop: cutscene cutscenes/a.cutscene.ron names \"Nobody\"",
            "Error Lost: cutscene cutscenes/lost.cutscene.ron: the Cutscene track at 1s: \
             cutscene not found",
        ] {
            assert!(has(expected), "{expected}: {texts:#?}");
        }
    }

    #[test]
    fn validation_checks_cutscene_players() {
        use automata_assets::cutscene::{Cutscene, CutsceneTrack, EventItem, SoundItem, VisKey};
        use automata_core::scene_file::{EntityData, SceneFile};
        let dir = project("cutscenes");
        std::fs::create_dir_all(dir.join("cutscenes")).unwrap();
        let mut good = Cutscene::new();
        good.tracks.push(CutsceneTrack::Visibility {
            entity: "Door".into(),
            keys: vec![VisKey {
                time: 0.5,
                visible: false,
            }],
        });
        good.save(&dir.join("cutscenes/good.cutscene.ron")).unwrap();
        let mut odd = Cutscene::new();
        odd.tracks.push(CutsceneTrack::Visibility {
            entity: "Nobody".into(),
            keys: vec![VisKey {
                time: 0.5,
                visible: true,
            }],
        });
        odd.tracks.push(CutsceneTrack::Video {
            entity: "Door".into(),
            cues: Vec::new(),
        });
        odd.tracks.push(CutsceneTrack::Audio {
            sounds: vec![SoundItem::new(0.0, "sounds/missing.ogg")],
        });
        odd.tracks.push(CutsceneTrack::Events {
            events: vec![EventItem {
                time: 1.0,
                name: "finished".into(),
            }],
        });
        odd.save(&dir.join("cutscenes/odd.cutscene.ron")).unwrap();
        std::fs::write(dir.join("cutscenes/bad.cutscene.ron"), "(tracks: oops)").unwrap();
        let player = |name: &str, file: &str, on_start: bool| EntityData {
            name: Some(name.into()),
            cutscene_player: Some(automata_core::CutscenePlayer {
                play_on_start: on_start,
                ..automata_core::CutscenePlayer::new(file)
            }),
            ..Default::default()
        };
        let scene = SceneFile {
            version: 1,
            entities: vec![
                EntityData {
                    name: Some("Door".into()),
                    ..Default::default()
                },
                player("Intro", "cutscenes/good.cutscene.ron", true),
                player("Odd", "cutscenes/odd.cutscene.ron", true),
                player("Bad", "cutscenes/bad.cutscene.ron", false),
                player("Ghost", "cutscenes/ghost.cutscene.ron", false),
                player("Empty", "", false),
            ],
        };
        std::fs::write(dir.join("level.ron"), scene.to_ron().unwrap()).unwrap();
        let cfg = BuildConfig {
            name: "Cuts".into(),
            start_scene: Some("level.ron".into()),
            ..BuildConfig::default()
        };
        let texts: Vec<String> = validate(&dir, &cfg)
            .iter()
            .map(|m| format!("{:?} {}", m.level, m.text))
            .collect();
        let has = |s: &str| texts.iter().any(|t| t.contains(s));
        assert!(!has("Intro"), "a good cutscene is fine: {texts:#?}");
        for expected in [
            "Warning Odd: another Cutscene Player plays on start first",
            "Warning Odd: cutscene cutscenes/odd.cutscene.ron names \"Nobody\", but no entity has that name",
            "Warning Odd: cutscene cutscenes/odd.cutscene.ron cues \"Door\"'s video, but it has no Video Player",
            "Error Odd: cutscene cutscenes/odd.cutscene.ron: sound sounds/missing.ogg not found",
            "Warning Odd: cutscene cutscenes/odd.cutscene.ron: ",
            "Error Bad: cutscene cutscenes/bad.cutscene.ron doesn't read",
            "Error Ghost: cutscene cutscenes/ghost.cutscene.ron not found",
            "Warning Empty: the Cutscene Player has no file",
        ] {
            assert!(has(expected), "{expected}: {texts:#?}");
        }
        assert!(
            texts
                .iter()
                .any(|t| t.contains("odd.cutscene.ron: ") && t.contains("finished")),
            "reserved event names: {texts:#?}"
        );
    }

    #[test]
    fn validation_checks_a_streamed_worlds_cells() {
        use automata_core::scene_file::{EntityData, SceneFile, Script};
        use automata_core::world_stream::WorldFile;
        let dir = project("world_check");
        std::fs::create_dir_all(dir.join("land")).unwrap();
        let world = WorldFile {
            cells: vec![(0, 0), (1, 0), (2, 0)],
            ..WorldFile::default()
        };
        std::fs::write(dir.join("land.world.ron"), world.to_ron().unwrap()).unwrap();
        let cell = SceneFile {
            version: 1,
            entities: vec![EntityData {
                name: Some("Shrine".into()),
                script: Some(Script {
                    path: "scripts/missing.py".into(),
                }),
                ..EntityData::default()
            }],
        };
        std::fs::write(dir.join("land/0_0.cell.ron"), cell.to_ron().unwrap()).unwrap();
        std::fs::write(dir.join("land/1_0.cell.ron"), "(oops").unwrap();
        let streamer = |name: &str, file: &str| EntityData {
            name: Some(name.into()),
            world_streamer: Some(automata_core::WorldStreamer {
                file: file.into(),
                focus: String::new(),
            }),
            ..EntityData::default()
        };
        let scene = SceneFile {
            version: 1,
            entities: vec![
                streamer("World", "land.world.ron"),
                streamer("Lost", "gone.world.ron"),
            ],
        };
        std::fs::write(dir.join("level.ron"), scene.to_ron().unwrap()).unwrap();
        let cfg = BuildConfig {
            name: "Big".into(),
            start_scene: Some("level.ron".into()),
            ..BuildConfig::default()
        };
        let texts: Vec<String> = validate(&dir, &cfg)
            .iter()
            .map(|m| format!("{:?} {}", m.level, m.text))
            .collect();
        for expected in [
            "Error cell (0, 0): Shrine: script scripts/missing.py not found",
            "Error cell land/1_0.cell.ron doesn't read",
            "Warning world land.world.ron: no file for cell(s) (2, 0)",
            "Warning world land.world.ron: cell(s) (0, 0), (1, 0) have no far stand-in",
            "Error world gone.world.ron not found",
        ] {
            assert!(
                texts.iter().any(|t| t.contains(expected)),
                "{expected}: {texts:#?}"
            );
        }
    }

    #[test]
    fn validation_checks_animation_graphs_against_the_model() {
        use automata_core::scene_file::{EntityData, MeshVisualData, PrimitiveData, SceneFile};
        let dir = project("anim_graphs");
        std::fs::create_dir_all(dir.join("anims")).unwrap();
        std::fs::create_dir_all(dir.join("models")).unwrap();
        let robot = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/oberon/robot_plaza/models/robot.glb");
        std::fs::copy(robot, dir.join("models/robot.glb")).unwrap();
        let good = automata_assets::AnimGraph::starter(&["Idle", "Walking"]);
        good.save(&dir.join("anims/good.anim.ron"), "good.anim.ron")
            .unwrap();
        let typo = automata_assets::AnimGraph::starter(&["Idle", "Moonwalk"]);
        typo.save(&dir.join("anims/typo.anim.ron"), "typo.anim.ron")
            .unwrap();
        std::fs::write(dir.join("anims/bad.anim.ron"), "(layers: oops)").unwrap();
        let bot = |name: &str, graph: &str| EntityData {
            name: Some(name.into()),
            mesh_visual: Some(MeshVisualData {
                primitive: PrimitiveData::Model {
                    path: "models/robot.glb".into(),
                },
                color: [1.0; 4],
                surface: automata_core::scene_file::Surface::default(),
                draw_distance: 0.0,
                material: String::new(),
                parts: Vec::new(),
            }),
            animation: Some(automata_core::scene_file::Animation {
                graph: graph.into(),
                ..automata_core::scene_file::Animation::default()
            }),
            ..Default::default()
        };
        let scene = SceneFile {
            version: 1,
            entities: vec![
                bot("Good", "anims/good.anim.ron"),
                bot("Typo", "anims/typo.anim.ron"),
                bot("Bad", "anims/bad.anim.ron"),
                bot("Ghost", "anims/ghost.anim.ron"),
                bot("Plain", ""),
            ],
        };
        std::fs::write(dir.join("bots.ron"), scene.to_ron().unwrap()).unwrap();
        let cfg = BuildConfig {
            name: "Bots".into(),
            start_scene: Some("bots.ron".into()),
            ..BuildConfig::default()
        };
        let texts: Vec<String> = validate(&dir, &cfg)
            .iter()
            .map(|m| format!("{:?} {}", m.level, m.text))
            .collect();
        let has = |s: &str| texts.iter().any(|t| t.contains(s));
        assert!(!has("Good") && !has("Plain"), "{texts:#?}");
        assert!(
            has("Warning Typo: animation graph anims/typo.anim.ron:") && has("Moonwalk"),
            "{texts:#?}"
        );
        assert!(
            has("Error Bad: animation graph anims/bad.anim.ron doesn't read"),
            "{texts:#?}"
        );
        assert!(
            has("Error Ghost: animation graph anims/ghost.anim.ron not found"),
            "{texts:#?}"
        );
    }

    /// The clip files `validation_checks_clip_files_and_what_they_key`
    /// checks: one keying what's there and what isn't, one broken.
    fn write_checked_clips(dir: &Path) {
        use automata_assets::key_clip::{Ease, KeyValue};
        let mut lift = automata_assets::KeyClip::new();
        lift.key(
            "",
            "transform.position",
            0.0,
            KeyValue::Vec3([0.0; 3]),
            Ease::Linear,
        );
        lift.key(
            "",
            "point_light.intensity",
            0.0,
            KeyValue::Float(2.0),
            Ease::Linear,
        );
        lift.key(
            "Lamp",
            "transform.position",
            0.0,
            KeyValue::Vec3([0.0; 3]),
            Ease::Linear,
        );
        lift.key(
            "Lamp",
            "weather.rain",
            0.0,
            KeyValue::Float(1.0),
            Ease::Linear,
        );
        lift.key(
            "Nobody",
            "transform.scale",
            0.0,
            KeyValue::Vec3([1.0; 3]),
            Ease::Linear,
        );
        lift.key(
            "",
            "attributes.floor",
            0.0,
            KeyValue::Float(1.0),
            Ease::Linear,
        );
        lift.key(
            "",
            "bone.Arm.rotation",
            0.0,
            KeyValue::Vec3([0.0; 3]),
            Ease::Linear,
        );
        lift.key(
            "",
            "transform.wobble",
            0.0,
            KeyValue::Float(1.0),
            Ease::Linear,
        );
        lift.save(&dir.join("anims/lift.clip.ron")).unwrap();
        std::fs::write(dir.join("anims/bad.clip.ron"), "(tracks: oops)").unwrap();
    }

    #[test]
    fn validation_checks_clip_files_and_what_they_key() {
        use automata_core::scene_file::{EntityData, SceneFile, TransformData};
        let dir = project("clip_files");
        write_checked_clips(&dir);
        let animation = |clip: &str, files: &[&str]| automata_core::scene_file::Animation {
            clip: clip.into(),
            clip_files: files.iter().map(|f| (*f).to_string()).collect(),
            ..automata_core::scene_file::Animation::default()
        };
        let scene = SceneFile {
            version: 1,
            entities: vec![
                EntityData {
                    name: Some("Lift".into()),
                    transform: Some(TransformData::default()),
                    animation: Some(animation("lift", &["anims/lift.clip.ron"])),
                    ..Default::default()
                },
                EntityData {
                    name: Some("Lamp".into()),
                    ..Default::default()
                },
                EntityData {
                    name: Some("Broken".into()),
                    animation: Some(animation(
                        "spin",
                        &["anims/bad.clip.ron", "anims/ghost.clip.ron"],
                    )),
                    ..Default::default()
                },
            ],
        };
        std::fs::write(dir.join("lift.ron"), scene.to_ron().unwrap()).unwrap();
        let cfg = BuildConfig {
            name: "Lift".into(),
            start_scene: Some("lift.ron".into()),
            ..BuildConfig::default()
        };
        let texts: Vec<String> = validate(&dir, &cfg)
            .iter()
            .map(|m| format!("{:?} {}", m.level, m.text))
            .collect();
        let has = |s: &str| texts.iter().any(|t| t.contains(s));
        for want in [
            "Warning Lift: clip anims/lift.clip.ron keys point_light.intensity but Lift has no Point Light",
            "Warning Lift: clip anims/lift.clip.ron keys transform.position but Lamp has no Transform",
            "Warning Lift: clip anims/lift.clip.ron keys weather.rain but Lamp has no Environment",
            "Warning Lift: clip anims/lift.clip.ron animates \"Nobody\", but no entity has that name",
            "Lift has no attribute \"floor\" (the clip adds one)",
            "keys bone.Arm.rotation but Lift has no animated model (that track does nothing)",
            "Warning Lift: clip anims/lift.clip.ron: transform.wobble",
            "Error Broken: clip file anims/bad.clip.ron doesn't read",
            "Error Broken: clip file anims/ghost.clip.ron not found",
            "Warning Broken: the Animation plays \"spin\", which isn't one of its clips",
        ] {
            assert!(has(want), "{want}\n{texts:#?}");
        }
        assert!(
            !has("Lift: clip anims/lift.clip.ron keys transform.position but Lift"),
            "{texts:#?}"
        );
        assert!(!has("the Animation plays \"lift\""), "{texts:#?}");
    }

    #[test]
    fn validation_checks_models_ship_with_the_game() {
        use automata_core::scene_file::{EntityData, MeshVisualData, PrimitiveData, SceneFile};
        let dir = project("models");
        let outside = std::env::temp_dir().join(format!("export-outside-{}", std::process::id()));
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(dir.join("models")).unwrap();
        let tri = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
        std::fs::write(dir.join("models/rock.obj"), tri).unwrap();
        std::fs::write(
            dir.join("models/crate.obj"),
            format!("mtllib crate.mtl\n{tri}"),
        )
        .unwrap();
        std::fs::write(outside.join("far.obj"), tri).unwrap();
        let model = |name: &str, path: String| EntityData {
            name: Some(name.into()),
            mesh_visual: Some(MeshVisualData {
                primitive: PrimitiveData::Model { path },
                color: [1.0; 4],
                surface: automata_core::scene_file::Surface::default(),
                draw_distance: 0.0,
                material: String::new(),
                parts: Vec::new(),
            }),
            ..Default::default()
        };
        let scene = SceneFile {
            version: 1,
            entities: vec![
                model("Rock", "models/rock.obj".into()),
                model("Crate", "models/crate.obj".into()),
                model("Ghost", "models/ghost.glb".into()),
                model("Far", outside.join("far.obj").display().to_string()),
            ],
        };
        std::fs::write(dir.join("models.ron"), scene.to_ron().unwrap()).unwrap();
        let cfg = BuildConfig {
            start_scene: Some("models.ron".into()),
            ..BuildConfig::default()
        };
        let problems = validate(&dir, &cfg);
        let has = |level: Level, text: &str| {
            problems
                .iter()
                .any(|m| m.level == level && m.text.contains(text))
        };
        assert!(
            !problems.iter().any(|m| m.text.starts_with("Rock")),
            "{problems:?}"
        );
        assert!(
            has(Level::Warning, "Crate: model models/crate.obj uses"),
            "{problems:?}"
        );
        assert!(has(Level::Error, "Ghost: model models/ghost.glb not found"));
        assert!(has(Level::Error, "is outside the project folder"));
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn validation_warns_about_vehicles_that_cant_drive() {
        use automata_core::scene_file::{EntityData, SceneFile};
        let dir = project("vehicles");
        let car = |name: &str, body: bool, vehicle: automata_physics::Vehicle| EntityData {
            name: Some(name.into()),
            rigid_body: body.then(automata_physics::RigidBody::dynamic),
            collider_3d: Some(automata_physics::Collider3D::cuboid(1.0, 0.5, 2.0)),
            vehicle: Some(vehicle),
            ..Default::default()
        };
        let mut idle = automata_physics::Vehicle::four_wheels(1.6, 2.6, 0.3, 0.35);
        for w in &mut idle.wheels {
            w.drives = false;
        }
        let cars = SceneFile {
            version: 1,
            entities: vec![
                car(
                    "Kart",
                    true,
                    automata_physics::Vehicle::four_wheels(1.6, 2.6, 0.3, 0.35),
                ),
                car(
                    "Statue",
                    false,
                    automata_physics::Vehicle::four_wheels(1.6, 2.6, 0.3, 0.35),
                ),
                car("Sled", true, automata_physics::Vehicle::new()),
                car("Glider", true, idle),
                EntityData {
                    name: Some("TopDown".into()),
                    rigid_body: Some(automata_physics::RigidBody::dynamic()),
                    collider_2d: Some(automata_physics::Collider2D::cuboid(1.0, 2.0)),
                    vehicle: Some(automata_physics::Vehicle::new()),
                    ..Default::default()
                },
            ],
        };
        std::fs::write(dir.join("v.ron"), cars.to_ron().unwrap()).unwrap();
        let car_cfg = BuildConfig {
            start_scene: Some("v.ron".into()),
            ..BuildConfig::default()
        };
        let car_texts: Vec<String> = validate(&dir, &car_cfg)
            .into_iter()
            .filter(|m| m.level == Level::Warning)
            .map(|m| m.text)
            .collect();
        assert_eq!(car_texts.len(), 3, "{car_texts:?}");
        assert!(car_texts[0].starts_with("Statue:") && car_texts[0].contains("dynamic"));
        assert!(car_texts[1].starts_with("Sled:") && car_texts[1].contains("no wheels"));
        assert!(car_texts[2].starts_with("Glider:") && car_texts[2].contains("drives"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validation_warns_about_joints_that_cant_hold() {
        use automata_core::scene_file::{EntityData, SceneFile};
        use automata_physics::{Joint, RigidBody};
        let dir = project("joints");
        let scene = SceneFile {
            version: 1,
            entities: vec![
                EntityData {
                    name: Some("Frame".into()),
                    rigid_body: Some(RigidBody::fixed()),
                    ..Default::default()
                },
                EntityData {
                    name: Some("Door".into()),
                    rigid_body: Some(RigidBody::dynamic()),
                    joint: Some(Joint::default().connected_to("Frame")),
                    ..Default::default()
                },
                EntityData {
                    name: Some("Ghost".into()),
                    joint: Some(Joint::ball().connected_to("Nobody")),
                    ..Default::default()
                },
            ],
        };
        std::fs::write(dir.join("j.ron"), scene.to_ron().unwrap()).unwrap();
        let zones = SceneFile {
            version: 1,
            entities: vec![
                EntityData {
                    name: Some("Fan".into()),
                    collider_3d: Some(
                        automata_physics::Collider3D::cuboid(1.0, 1.0, 1.0).sensor(true),
                    ),
                    force_zone: Some(automata_physics::ForceZone::default()),
                    ..Default::default()
                },
                EntityData {
                    name: Some("Wall".into()),
                    collider_2d: Some(automata_physics::Collider2D::cuboid(1.0, 1.0)),
                    force_zone: Some(automata_physics::ForceZone::default()),
                    ..Default::default()
                },
                EntityData {
                    name: Some("Air".into()),
                    force_zone: Some(automata_physics::ForceZone::radial(5.0)),
                    ..Default::default()
                },
            ],
        };
        std::fs::write(dir.join("z.ron"), zones.to_ron().unwrap()).unwrap();
        let zone_cfg = BuildConfig {
            start_scene: Some("z.ron".into()),
            ..BuildConfig::default()
        };
        let zone_texts: Vec<String> = validate(&dir, &zone_cfg)
            .into_iter()
            .filter(|m| m.level == Level::Warning)
            .map(|m| m.text)
            .collect();
        assert_eq!(zone_texts.len(), 2, "{zone_texts:?}");
        assert!(zone_texts[0].starts_with("Wall:") && zone_texts[0].contains("trigger"));
        assert!(zone_texts[1].starts_with("Air:") && zone_texts[1].contains("needs a collider"));
        let cfg = BuildConfig {
            start_scene: Some("j.ron".into()),
            ..BuildConfig::default()
        };
        let texts: Vec<String> = validate(&dir, &cfg)
            .into_iter()
            .filter(|m| m.level == Level::Warning)
            .map(|m| m.text)
            .collect();
        assert_eq!(texts.len(), 2, "{texts:?}");
        assert!(texts.iter().all(|t| t.starts_with("Ghost:")), "{texts:?}");
        assert!(texts.iter().any(|t| t.contains("Rigidbody")), "{texts:?}");
        assert!(texts.iter().any(|t| t.contains("\"Nobody\"")), "{texts:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validation_warns_about_a_motor_without_a_controller() {
        use automata_core::scene_file::{EntityData, SceneFile};
        use automata_physics::{CharacterController, CharacterMotor, Collider3D, RigidBody};
        let dir = project("motor-alone");
        let scene = SceneFile {
            version: 1,
            entities: vec![
                // Walks: the motor drives its controller.
                EntityData {
                    name: Some("Hero".into()),
                    rigid_body: Some(RigidBody::kinematic_position()),
                    collider_3d: Some(Collider3D::capsule(0.4, 0.3)),
                    character_controller: Some(CharacterController::new()),
                    character_motor: Some(CharacterMotor::default()),
                    ..Default::default()
                },
                // Can't: nothing for the motor to move.
                EntityData {
                    name: Some("Statue".into()),
                    character_motor: Some(CharacterMotor::platformer()),
                    ..Default::default()
                },
            ],
        };
        std::fs::write(dir.join("m.ron"), scene.to_ron().unwrap()).unwrap();
        let cfg = BuildConfig {
            start_scene: Some("m.ron".into()),
            ..BuildConfig::default()
        };
        let messages = validate(&dir, &cfg);
        let motor: Vec<&Message> = messages
            .iter()
            .filter(|m| m.text.contains("Character Motor"))
            .collect();
        assert_eq!(motor.len(), 1, "{messages:?}");
        assert_eq!(motor[0].level, Level::Warning);
        assert_eq!(
            motor[0].text,
            "Statue: its Character Motor needs a Character Controller on the same entity to move it"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validation_checks_hit_volumes() {
        use automata_core::scene_file::{AttachData, EntityData, SceneFile};
        use automata_physics::HitVolume;
        let dir = project("hit-volumes");
        let scene = SceneFile {
            version: 1,
            entities: vec![
                EntityData {
                    name: Some("Hero".into()),
                    animation: Some(automata_core::scene_file::Animation::default()),
                    ..Default::default()
                },
                EntityData {
                    name: Some("Fist".into()),
                    hit_volume: Some(HitVolume::sphere(0.1).events("swing", "")),
                    attach: Some(AttachData {
                        to: "Hero".into(),
                        bone: "hand".into(),
                    }),
                    ..Default::default()
                },
                EntityData {
                    name: Some("Kick".into()),
                    hit_volume: Some(HitVolume::sphere(0.1).events("kick", "").on_layer("Feet")),
                    ..Default::default()
                },
                EntityData {
                    name: Some("Spikes".into()),
                    hit_volume: Some(HitVolume::sphere(0.0)),
                    ..Default::default()
                },
            ],
        };
        std::fs::write(dir.join("h.ron"), scene.to_ron().unwrap()).unwrap();
        let cfg = BuildConfig {
            start_scene: Some("h.ron".into()),
            ..BuildConfig::default()
        };
        let all = validate(&dir, &cfg);
        let texts = |level: Level| -> Vec<String> {
            all.iter()
                .filter(|m| m.level == level)
                .map(|m| m.text.clone())
                .collect()
        };
        let warnings = texts(Level::Warning);
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(
            warnings.iter().all(|t| t.starts_with("Kick:")),
            "{warnings:?}"
        );
        assert!(warnings.iter().any(|t| t.contains("animation events")));
        assert!(warnings.iter().any(|t| t.contains("\"Feet\"")));
        let errors = texts(Level::Error);
        assert!(
            errors
                .iter()
                .any(|t| t.starts_with("Spikes:") && t.contains("radius")),
            "{errors:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validation_checks_projectile_prefabs() {
        use automata_core::scene_file::{EntityData, SceneFile};
        use automata_physics::Projectile;
        let dir = project("projectiles");
        std::fs::create_dir_all(dir.join("prefabs")).unwrap();
        let level = SceneFile {
            version: 1,
            entities: vec![EntityData {
                name: Some("Hero".into()),
                ..Default::default()
            }],
        };
        std::fs::write(dir.join("p.ron"), level.to_ron().unwrap()).unwrap();
        let prefab = |name: &str, p: Projectile, collider: bool| SceneFile {
            version: 1,
            entities: vec![EntityData {
                name: Some(name.into()),
                projectile: Some(p),
                collider_3d: collider.then(|| automata_physics::Collider3D::ball(0.1)),
                ..Default::default()
            }],
        };
        let write = |file: &str, scene: SceneFile| {
            std::fs::write(dir.join("prefabs").join(file), scene.to_ron().unwrap()).unwrap();
        };
        write(
            "arrow.prefab",
            prefab("Arrow", Projectile::arrow(40.0), false),
        );
        write("rock.prefab", prefab("Rock", Projectile::default(), true));
        write(
            "bad.prefab",
            prefab(
                "Bad",
                Projectile {
                    lifetime: 0.0,
                    ..Projectile::default()
                },
                false,
            ),
        );
        let cfg = BuildConfig {
            start_scene: Some("p.ron".into()),
            ..BuildConfig::default()
        };
        let all = validate(&dir, &cfg);
        let shots: Vec<&Message> = all
            .iter()
            .filter(|m| m.file.as_deref().is_some_and(|f| f.starts_with("prefabs/")))
            .collect();
        assert_eq!(shots.len(), 2, "{shots:?}");
        let bad = shots.iter().find(|m| m.level == Level::Error).unwrap();
        assert!(bad.text.starts_with("Bad:") && bad.text.contains("lifetime"));
        assert_eq!(bad.file.as_deref(), Some("prefabs/bad.prefab"));
        let rock = shots.iter().find(|m| m.level == Level::Warning).unwrap();
        assert!(rock.text.starts_with("Rock:") && rock.text.contains("Collider"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validation_checks_collider_models_and_body_types() {
        use automata_core::scene_file::{EntityData, SceneFile};
        use automata_physics::{Collider3D, RigidBody};
        let dir = project("colliders");
        std::fs::create_dir_all(dir.join("models")).unwrap();
        std::fs::write(
            dir.join("models/rock.obj"),
            "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        )
        .unwrap();
        let entity = |name: &str, collider: Collider3D, body: Option<RigidBody>| EntityData {
            name: Some(name.into()),
            collider_3d: Some(collider),
            rigid_body: body,
            ..Default::default()
        };
        let scene = SceneFile {
            version: 1,
            entities: vec![
                entity("Ground", Collider3D::mesh("models/rock.obj"), None),
                entity(
                    "Boulder",
                    Collider3D::convex_hull("models/rock.obj"),
                    Some(RigidBody::dynamic()),
                ),
                entity(
                    "Heavy",
                    Collider3D::mesh("models/rock.obj"),
                    Some(RigidBody::dynamic()),
                ),
                entity("Lost", Collider3D::mesh("models/lost.glb"), None),
            ],
        };
        std::fs::write(dir.join("c.ron"), scene.to_ron().unwrap()).unwrap();
        let cfg = BuildConfig {
            start_scene: Some("c.ron".into()),
            ..BuildConfig::default()
        };
        let problems = validate(&dir, &cfg);
        let named = |who: &str| problems.iter().filter(|m| m.text.starts_with(who)).count();
        assert_eq!(named("Ground"), 0, "{problems:?}");
        assert_eq!(named("Boulder"), 0, "{problems:?}");
        assert!(problems
            .iter()
            .any(|m| m.level == Level::Error && m.text.starts_with("Heavy: A Mesh collider")));
        assert!(problems
            .iter()
            .any(|m| m.level == Level::Error && m.text == "Lost: model models/lost.glb not found"));
    }

    /// The FPS example exports cleanly: its scripts, models (with import
    /// settings) and sounds are all where they belong.
    #[test]
    fn the_fps_example_validates() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/oberon/fps");
        let cfg = BuildConfig::load(&dir).unwrap();
        assert_eq!(cfg.start_scene.as_deref(), Some("level.ron"));
        let problems: Vec<_> = validate(&dir, &cfg)
            .into_iter()
            .filter(|m| m.level != Level::Info)
            .collect();
        assert!(problems.is_empty(), "{problems:?}");
    }

    #[test]
    fn the_picture_house_example_validates_cleanly() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/oberon/picture_house");
        let cfg = BuildConfig::load(&dir).unwrap();
        let problems: Vec<_> = validate(&dir, &cfg)
            .into_iter()
            .filter(|m| m.level != Level::Info)
            .collect();
        assert!(problems.is_empty(), "{problems:?}");
    }

    #[test]
    fn validation_checks_audio_clips() {
        use automata_core::scene_file::{EntityData, SceneFile};
        use automata_core::AudioSource;
        let dir = project("sounds");
        std::fs::create_dir_all(dir.join("sounds")).unwrap();
        std::fs::write(dir.join("sounds/bell.ogg"), b"ogg").unwrap();
        let source = |name: &str, clip: &str| EntityData {
            name: Some(name.into()),
            audio_source: Some(AudioSource::new(clip)),
            ..Default::default()
        };
        let scene = SceneFile {
            version: 1,
            entities: vec![
                source("Bell", "sounds/bell.ogg"),
                source("Gone", "sounds/gone.wav"),
                source("Mute", ""),
            ],
        };
        std::fs::write(dir.join("s.ron"), scene.to_ron().unwrap()).unwrap();
        let cfg = BuildConfig {
            start_scene: Some("s.ron".into()),
            ..BuildConfig::default()
        };
        let problems = validate(&dir, &cfg);
        let has = |level: Level, text: &str| {
            problems
                .iter()
                .any(|m| m.level == level && m.text.contains(text))
        };
        assert!(
            !problems.iter().any(|m| m.text.starts_with("Bell")),
            "{problems:?}"
        );
        assert!(
            has(Level::Error, "Gone: sound sounds/gone.wav not found"),
            "{problems:?}"
        );
        assert!(
            has(Level::Warning, "Mute: the Audio Source has no clip"),
            "{problems:?}"
        );
    }

    #[test]
    fn validation_checks_physics_settings() {
        use automata_core::scene_file::{EntityData, SceneFile};
        use automata_physics::PhysicsSettings;
        let dir = project("physics_settings");
        let entity = |name: &str, rate: u32| EntityData {
            name: Some(name.into()),
            physics_settings: Some(PhysicsSettings {
                rate,
                ..PhysicsSettings::default()
            }),
            ..Default::default()
        };
        let check = |entities: Vec<EntityData>| {
            let scene = SceneFile {
                version: 1,
                entities,
            };
            std::fs::write(dir.join("s.ron"), scene.to_ron().unwrap()).unwrap();
            let cfg = BuildConfig {
                start_scene: Some("s.ron".into()),
                ..BuildConfig::default()
            };
            validate(&dir, &cfg)
                .into_iter()
                .filter(|m| m.level == Level::Warning)
                .map(|m| m.text)
                .collect::<Vec<_>>()
        };
        assert_eq!(check(vec![entity("Physics", 120)]), Vec::<String>::new());
        let warnings = check(vec![entity("Physics", 1000), entity("World", 60)]);
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("Physics Settings (Physics, World)")),
            "{warnings:?}"
        );
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("Physics: a physics rate of 1000 per second runs as 240")),
            "{warnings:?}"
        );

        // Layers: known names pass; unknown, repeated and Default don't.
        let mut layered = entity("Physics", 60);
        let settings = layered.physics_settings.as_mut().unwrap();
        settings.layers = vec![
            "Player".into(),
            "Coins".into(),
            "Player".into(),
            "Default".into(),
        ];
        settings.ignore = vec![("Coins".into(), "Ghosts".into())];
        let coin = EntityData {
            name: Some("Coin".into()),
            collider_2d: Some(
                automata_physics::Collider2D::ball(0.5)
                    .on_layer("Coins")
                    .colliding_with(&["Player", "Enemies"]),
            ),
            ..Default::default()
        };
        let wall = EntityData {
            name: Some("Wall".into()),
            collider_3d: Some(
                automata_physics::Collider3D::cuboid(1.0, 1.0, 1.0).on_layer("Walls"),
            ),
            ..Default::default()
        };
        let hero = EntityData {
            name: Some("Hero".into()),
            collider_2d: Some(automata_physics::Collider2D::ball(0.5).on_layer("Player")),
            ..Default::default()
        };
        let warnings = check(vec![layered, coin, wall, hero]);
        for expected in [
            "two collision layers are called \"Player\"",
            "can't be called \"Default\"",
            "\"Ghosts\" passes through another layer",
            "Coin: collides with \"Enemies\"",
            "Wall: collision layer \"Walls\" isn't in the scene's Physics Settings",
        ] {
            assert!(
                warnings.iter().any(|w| w.contains(expected)),
                "{expected}: {warnings:?}"
            );
        }
        assert!(!warnings.iter().any(|w| w.contains("Hero")), "{warnings:?}");
        assert_eq!(warnings.len(), 5, "{warnings:?}");
    }

    #[test]
    fn validation_checks_network_objects() {
        use automata_core::scene_file::{EntityData, SceneFile};
        use automata_core::{AttributeValue, NetworkObject};
        let dir = project("network");
        let mut door = EntityData {
            name: Some("Door".into()),
            network_object: Some(NetworkObject::server().with_attributes(["open", "locked"])),
            ..Default::default()
        };
        door.attributes
            .insert("open".into(), AttributeValue::Bool(false));
        let fast = EntityData {
            name: Some("Crate".into()),
            network_object: Some(NetworkObject {
                max_speed: 5.0,
                ..NetworkObject::server()
            }),
            ..Default::default()
        };
        let fine = EntityData {
            name: Some("Player".into()),
            network_object: Some(NetworkObject {
                max_speed: 5.0,
                ..NetworkObject::owned()
            }),
            ..Default::default()
        };
        let ghost = EntityData {
            name: Some("Ghost".into()),
            network_object: Some(NetworkObject::predicted()),
            ..Default::default()
        };
        let scene = SceneFile {
            version: 1,
            entities: vec![door, fast, fine, ghost],
        };
        std::fs::write(dir.join("s.ron"), scene.to_ron().unwrap()).unwrap();
        let cfg = BuildConfig {
            start_scene: Some("s.ron".into()),
            ..BuildConfig::default()
        };
        let problems = validate(&dir, &cfg);
        let has = |text: &str| {
            problems
                .iter()
                .any(|m| m.level == Level::Warning && m.text.contains(text))
        };
        assert!(
            has("Door: the Network Object syncs attribute \"locked\""),
            "{problems:?}"
        );
        assert!(!has("syncs attribute \"open\""), "{problems:?}");
        assert!(has("Crate: the Network Object's Max Speed"), "{problems:?}");
        assert!(
            has("Ghost: a Predicted Network Object moves with a Character Controller"),
            "{problems:?}"
        );
        assert!(
            !problems.iter().any(|m| m.text.starts_with("Player")),
            "{problems:?}"
        );
    }

    #[test]
    fn validation_checks_videos() {
        use automata_core::scene_file::{EntityData, SceneFile};
        use automata_core::{VideoPlayer, VideoTarget};
        let dir = project("videos");
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../automata-video/tests/data");
        std::fs::create_dir_all(dir.join("videos")).unwrap();
        std::fs::copy(data.join("tiny.webm"), dir.join("videos/intro.webm")).unwrap();
        std::fs::write(dir.join("videos/old.webm"), b"not a video").unwrap();
        let player = |name: &str, clip: &str| EntityData {
            name: Some(name.into()),
            video_player: Some(VideoPlayer::new(clip)),
            ..Default::default()
        };
        let mut tv = player("TV", "videos/intro.webm");
        if let Some(v) = &mut tv.video_player {
            v.target = VideoTarget::Mesh;
        }
        let scene = SceneFile {
            version: 1,
            entities: vec![
                player("Intro", "videos/intro.webm"),
                player("Gone", "videos/gone.webm"),
                player("Broken", "videos/old.webm"),
                player("Blank", ""),
                tv,
            ],
        };
        std::fs::write(dir.join("s.ron"), scene.to_ron().unwrap()).unwrap();
        let cfg = BuildConfig {
            start_scene: Some("s.ron".into()),
            ..BuildConfig::default()
        };
        let problems = validate(&dir, &cfg);
        let has = |level: Level, text: &str| {
            problems
                .iter()
                .any(|m| m.level == level && m.text.contains(text))
        };
        assert!(
            !problems.iter().any(|m| m.text.starts_with("Intro")),
            "{problems:?}"
        );
        assert!(
            has(Level::Error, "Gone: video videos/gone.webm not found"),
            "{problems:?}"
        );
        assert!(
            has(Level::Error, "Broken: video videos/old.webm:"),
            "{problems:?}"
        );
        assert!(
            has(Level::Warning, "Blank: the Video Player has no clip"),
            "{problems:?}"
        );
        assert!(
            has(Level::Warning, "TV: the Video Player shows on the mesh"),
            "{problems:?}"
        );
    }

    #[test]
    fn python_string_literals_are_found_and_comments_skipped() {
        let one = |line: &str| string_literals(line, &mut None);
        assert_eq!(
            one(r#"ctx.hud.text("Hi", 1, 2, font='fonts/A.ttf')  # "b.otf""#),
            vec!["Hi".to_string(), "fonts/A.ttf".to_string()]
        );
        assert_eq!(
            one(r#"x = "it's" + 'say "hi"'"#),
            vec!["it's".to_string(), "say \"hi\"".to_string()]
        );
        assert_eq!(one("x = 'open"), Vec::<String>::new());
        assert_eq!(one(r#"x = "" + ''"#), vec![String::new(), String::new()]);
    }

    #[test]
    fn test_scripts_are_known() {
        for rel in [
            "tests/test_x.py",
            "game/tests/helpers.py",
            "test_hud.py",
            "a/hud_test.py",
            "conftest.py",
        ] {
            assert!(is_test_script(rel), "{rel}");
        }
        for rel in [
            "scripts/hud.py",
            "scripts/latest.py",
            "contest.py",
            "testing/x.py",
        ] {
            assert!(!is_test_script(rel), "{rel}");
        }
    }

    #[test]
    fn docstrings_are_skipped_when_looking_for_fonts() {
        let text = r#"def f():
    """Draws text, like "fonts/Pixel.ttf" or
    'fonts/Round.otf'."""
    a = '''one line: "fonts/X.ttf"''' + "fonts/A.ttf"
    b = """ \""" fonts/Y.ttf """
    return "fonts/B.ttf"
"#;
        let mut triple = None;
        let found: Vec<String> = text
            .lines()
            .flat_map(|line| string_literals(line, &mut triple))
            .collect();
        assert_eq!(
            found,
            vec!["fonts/A.ttf".to_string(), "fonts/B.ttf".to_string()]
        );
        assert_eq!(triple, None);
    }

    #[test]
    fn python_environments_neither_ship_nor_are_checked() {
        let dir = project("pyenv");
        // automata's own source names fonts in its docstrings and messages:
        // a venv under any name, or installed packages anywhere, must not
        // make the project look broken, nor ship with the game.
        for (folder, venv) in [("env", true), ("python/Lib", false)] {
            let pkg = dir.join(folder).join("site-packages/automata");
            std::fs::create_dir_all(&pkg).unwrap();
            std::fs::write(pkg.join("api.py"), "F = 'fonts/Pixel.ttf'\n").unwrap();
            if venv {
                std::fs::write(dir.join(folder).join("pyvenv.cfg"), "home = /usr\n").unwrap();
                std::fs::write(dir.join(folder).join("tool.py"), "F = 'fonts/T.ttf'\n").unwrap();
            }
        }
        std::fs::create_dir_all(dir.join("scripts/tests")).unwrap();
        std::fs::write(
            dir.join("scripts/tests/helpers.py"),
            "F = 'fonts/Fake.ttf'\n",
        )
        .unwrap();
        let cfg = BuildConfig {
            start_scene: Some("level.ron".into()),
            ..BuildConfig::default()
        };
        let errors: Vec<Message> = validate(&dir, &cfg)
            .into_iter()
            .filter(|m| m.level == Level::Error)
            .collect();
        assert_eq!(errors, Vec::<Message>::new());
        let dest = dir.join(&cfg.output).join("game");
        stage_game(&dir, &cfg, &dest, &mut |_| {}).unwrap();
        assert!(dest.join("scripts/coin.py").is_file());
        assert!(!dest.join("env").exists());
        assert!(!dest.join("python/Lib/site-packages").exists());
    }

    #[test]
    fn validation_checks_fonts_scripts_name() {
        let dir = project("fonts");
        let ttf = |p: &Path, head: &[u8]| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, [head, &[0u8; 60]].concat()).unwrap();
        };
        ttf(&dir.join("fonts/Pixel.ttf"), &[0, 1, 0, 0]);
        ttf(&dir.join("fonts/Round.OTF"), b"OTTO");
        ttf(&dir.join("fonts/fake.ttf"), b"PK\x03\x04");
        ttf(&dir.join("tests/Only.ttf"), &[0, 1, 0, 0]);
        let outside =
            std::env::temp_dir().join(format!("automata-cli-font-{}", std::process::id()));
        ttf(&outside.join("Far.ttf"), &[0, 1, 0, 0]);
        let far = outside
            .join("Far.ttf")
            .display()
            .to_string()
            .replace('\\', "/");
        let scene = automata_core::scene_file::SceneFile {
            version: 1,
            entities: vec![],
        };
        std::fs::write(dir.join("s.ron"), scene.to_ron().unwrap()).unwrap();
        std::fs::write(
            dir.join("scripts/hud.py"),
            format!(
                "def update(ctx, dt):\n\
                 \x20   ctx.hud.text('Hi', 0, 0, font=\"fonts/Pixel.ttf\")\n\
                 \x20   ctx.ui.theme.font = 'fonts/Round.OTF'\n\
                 \x20   ctx.hud.text('x', 0, 0, font='fonts\\\\Pixel.ttf')  # 'fonts/Gone.ttf'\n\
                 \x20   ctx.hud.text('x', 0, 0, font='fonts/Gone.ttf')\n\
                 \x20   ctx.hud.text('x', 0, 0, font='fonts/fake.ttf')\n\
                 \x20   ctx.hud.text('x', 0, 0, font='tests/Only.ttf')\n\
                 \x20   ctx.hud.text('x', 0, 0, font='{far}')\n\
                 \x20   ctx.hud.text('x', 0, 0, font=f'fonts/{{name}}.ttf')\n"
            ),
        )
        .unwrap();
        // Test scripts don't ship, so their fonts aren't checked.
        std::fs::create_dir_all(dir.join("tests")).unwrap();
        std::fs::write(dir.join("tests/test_x.py"), "F = 'fonts/Nope.ttf'\n").unwrap();
        let cfg = BuildConfig {
            start_scene: Some("s.ron".into()),
            ..BuildConfig::default()
        };
        let problems = validate(&dir, &cfg);
        let fonts: Vec<&str> = problems
            .iter()
            .filter(|m| m.text.contains("font") || m.text.contains("TrueType"))
            .map(|m| {
                // A font that doesn't load falls back to the built-in one,
                // so these never stop a build.
                assert_eq!(m.level, Level::Warning, "{m:?}");
                m.text.as_str()
            })
            .collect();
        assert_eq!(fonts.len(), 4, "{fonts:#?}");
        assert!(fonts[0].contains("built-in font"), "{}", fonts[0]);
        assert!(fonts[0].starts_with("scripts/hud.py:5: font fonts/Gone.ttf not found"));
        assert!(fonts[1].starts_with("scripts/hud.py:6: fonts/fake.ttf isn't a TrueType"));
        assert!(fonts[2].contains("tests/Only.ttf is excluded from the build"));
        assert!(
            fonts[3].contains("is outside the project folder"),
            "{}",
            fonts[3]
        );
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn fonts_resolve_from_the_scripts_own_scene_folder() {
        // A demo (or second level) kept in a subfolder names its fonts
        // relative to its own scene, like examples/oberon/pause_menu.
        let dir = project("font-nested");
        let ttf = |path: &Path| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, [&[0u8, 1, 0, 0][..], &[0u8; 60]].concat()).unwrap();
        };
        ttf(&dir.join("pause_menu/fonts/PressStart2P-Regular.ttf"));
        let scene = automata_core::scene_file::SceneFile {
            version: 1,
            entities: vec![],
        };
        std::fs::write(dir.join("s.ron"), scene.to_ron().unwrap()).unwrap();
        std::fs::create_dir_all(dir.join("pause_menu/scripts")).unwrap();
        std::fs::write(
            dir.join("pause_menu/scripts/menu.py"),
            "PIXEL = \"fonts/PressStart2P-Regular.ttf\"\nOTHER = 'fonts/Missing.ttf'\n",
        )
        .unwrap();
        let cfg = BuildConfig {
            start_scene: Some("s.ron".into()),
            ..BuildConfig::default()
        };
        let problems = validate(&dir, &cfg);
        let fonts: Vec<&Message> = problems
            .iter()
            .filter(|m| m.text.contains("font"))
            .collect();
        assert_eq!(fonts.len(), 1, "{fonts:#?}");
        assert!(fonts[0].text.contains("fonts/Missing.ttf not found"));
        assert_eq!(fonts[0].level, Level::Warning);
        assert!(
            !problems
                .iter()
                .any(|m| m.level == Level::Error && m.text.contains("font")),
            "{problems:#?}"
        );
    }

    #[test]
    fn validation_checks_string_tables() {
        let dir = project("strings");
        std::fs::create_dir_all(dir.join("fonts")).unwrap();
        std::fs::write(
            dir.join("fonts/JP.otf"),
            [&b"OTTO"[..], &[0u8; 60]].concat(),
        )
        .unwrap();
        let scene = automata_core::scene_file::SceneFile {
            version: 1,
            entities: vec![],
        };
        std::fs::write(dir.join("s.ron"), scene.to_ron().unwrap()).unwrap();
        std::fs::create_dir_all(dir.join("lang")).unwrap();
        std::fs::write(
            dir.join("lang/strings.csv"),
            "key,en,ja,ko\n@font,,fonts/JP.otf,fonts/KO.otf\n\
             menu.play,Play,プレイ,\nmenu.quit,Quit,,\nmenu.play,Again,,\n",
        )
        .unwrap();
        let cfg = BuildConfig {
            start_scene: Some("s.ron".into()),
            ..BuildConfig::default()
        };
        let texts = |cfg: &BuildConfig| -> Vec<(Level, String)> {
            validate(&dir, cfg)
                .into_iter()
                .filter(|m| m.text.contains("lang/"))
                .map(|m| (m.level, m.text))
                .collect()
        };
        let found = texts(&cfg);
        assert_eq!(found.len(), 4, "{found:#?}");
        assert_eq!(
            found[0],
            (
                Level::Warning,
                "lang/strings.csv:5: menu.play is already in lang/strings.csv:3; keeping that one"
                    .into()
            )
        );
        assert_eq!(found[1].0, Level::Warning);
        assert!(
            found[1]
                .1
                .starts_with("lang/*.csv @font (ko): font fonts/KO.otf not found"),
            "{}",
            found[1].1
        );
        assert_eq!(
            found[2],
            (
                Level::Warning,
                "lang/*.csv: 1 key without ja text (menu.quit); they show in en".into()
            )
        );
        assert!(found[3].1.starts_with("lang/*.csv: 2 keys without ko text"));
        // One language at a time: its font and its missing texts, nothing of
        // the others'.
        let one = |code: &str| -> Vec<(Level, String)> {
            validate_language(&dir, &cfg, Some(code))
                .into_iter()
                .filter(|m| m.text.contains("lang/"))
                .map(|m| (m.level, m.text))
                .collect()
        };
        let has = |messages: &[(Level, String)], level: Level, text: &str| -> bool {
            messages
                .iter()
                .any(|(l, t)| *l == level && t.contains(text))
        };
        let ja = one("ja");
        assert!(has(&ja, Level::Warning, "1 key without ja text"), "{ja:#?}");
        assert!(!ja.iter().any(|(_, text)| text.contains("ko")), "{ja:#?}");
        // A code the tables don't have is an error, not silence.
        let fr = one("fr");
        let missing = "--lang fr: lang/*.csv has no fr column";
        assert!(has(&fr, Level::Error, missing), "{fr:#?}");
        // Excluding the tables is an error: the game would show keys.
        let excluded = BuildConfig {
            exclude: vec!["lang/".into()],
            ..cfg
        };
        assert!(texts(&excluded)
            .iter()
            .any(|(l, t)| *l == Level::Error && t.contains("lang/strings.csv is excluded")));
    }

    #[test]
    fn config_round_trips_and_names_are_file_safe() {
        let dir = project("cfg");
        let cfg = BuildConfig {
            name: "Coin: Run?".into(),
            main_script: Some("main.py".into()),
            targets: vec![Target::Windows],
            ..BuildConfig::default()
        };
        cfg.save(&dir).unwrap();
        assert_eq!(BuildConfig::load(&dir).unwrap(), cfg);
        assert_eq!(cfg.file_name(), "Coin Run");
        assert_eq!(BuildConfig::for_project(&dir, None), cfg, "build.ron wins");
        assert_eq!(title_case("coin_run"), "Coin Run");
        assert_eq!(Target::parse("Windows"), Some(Target::Windows));
        assert_eq!(Target::parse("web"), Some(Target::Web));
        assert_eq!(Target::parse("HTML5"), Some(Target::Web));
        assert_eq!(
            Target::Web.template_archive(),
            "automata-template-web.tar.gz"
        );
        assert_ne!(Target::host(), Some(Target::Web));
    }

    #[test]
    fn templates_pack_and_install() {
        let tpl = template("pack", Target::Linux, true);
        let archive = tpl.with_extension("tar.gz");
        pack_template(&tpl, Target::Linux, &archive).unwrap();
        let home = std::env::temp_dir().join(format!("automata-tpl-home-{}", std::process::id()));
        // This is the only test that touches AUTOMATA_TEMPLATES.
        std::env::set_var("AUTOMATA_TEMPLATES", &home);
        let dir = install_template(&archive, Target::Linux).unwrap();
        assert_eq!(find_template(Target::Linux), Some(dir.clone()));
        assert!(template_has_runtime(&dir));
        assert_eq!(template_info(&dir), Some(TemplateInfo::current()));
        assert!(
            install_template(&archive, Target::Windows).is_err(),
            "wrong platform"
        );
        // An Android template keeps its info beside the APK; one from
        // before template.ron is outdated.
        let apk = tpl.with_extension("apk");
        std::fs::write(&apk, android::tests::template()).unwrap();
        let android_dir = install_template(&apk, Target::Android).unwrap();
        assert!(template_outdated(&android_dir, Target::Android).is_some());
        pack_template(&apk, Target::Android, &apk).unwrap();
        let android_dir = install_template(&apk, Target::Android).unwrap();
        assert_eq!(template_info(&android_dir), Some(TemplateInfo::current()));
        assert_eq!(template_outdated(&android_dir, Target::Android), None);
        let _ = std::fs::remove_file(&apk);
        std::env::remove_var("AUTOMATA_TEMPLATES");
    }
}
