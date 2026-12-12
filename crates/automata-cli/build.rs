//! Collects the doc comments of the engine's scene data types (structs,
//! their fields, enums and their variants) into a table `automata-cli
//! schema` describes components and fields with. Only the workspace's own
//! sources are read; nothing is downloaded.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The crates whose types scene files are made of.
const CRATES: [&str; 6] = [
    "automata-core",
    "automata-scene",
    "automata-physics",
    "automata-nav",
    "automata-renderer",
    "automata-audio",
];

fn main() {
    let here = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let crates = here.parent().expect("crates/").to_path_buf();
    let mut files = Vec::new();
    for name in CRATES {
        let src = crates.join(name).join("src");
        println!("cargo:rerun-if-changed={}", src.display());
        collect(&src, &mut files);
    }
    files.sort();
    let mut docs: Vec<(String, String, String)> = Vec::new();
    for file in &files {
        if let Ok(text) = std::fs::read_to_string(file) {
            scan(&text, &mut docs);
        }
    }
    let mut out = String::from(
        "/// `(type, field or variant (\"\" for the type), doc)`, from the sources.\n\
         pub(crate) static DOCS: &[(&str, &str, &str)] = &[\n",
    );
    for (ty, item, doc) in &docs {
        let _ = writeln!(out, "    ({ty:?}, {item:?}, {doc:?}),");
    }
    out.push_str("];\n");
    let dest = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets it")).join("docs.rs");
    std::fs::write(dest, out).expect("OUT_DIR is writable");
    engine_built(&here);
}

/// `AUTOMATA_BUILT`: when the engine's code was committed (Unix seconds),
/// stamped into the export templates this build packs so a newer engine
/// can tell an older template and fetch the current one. The environment
/// variable wins when set; without git (a source tarball) it's 0, unknown.
fn engine_built(here: &Path) {
    println!("cargo:rerun-if-env-changed=AUTOMATA_BUILT");
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(here)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    // A new commit (or checkout) builds this again.
    if let Some(dir) = git(&["rev-parse", "--absolute-git-dir"]) {
        let dir = PathBuf::from(dir);
        println!("cargo:rerun-if-changed={}", dir.join("HEAD").display());
        println!(
            "cargo:rerun-if-changed={}",
            dir.join("packed-refs").display()
        );
        if let Some(head) = git(&["symbolic-ref", "-q", "HEAD"]) {
            println!("cargo:rerun-if-changed={}", dir.join(head).display());
        }
    }
    let built = std::env::var("AUTOMATA_BUILT")
        .ok()
        .or_else(|| git(&["log", "-1", "--format=%ct"]))
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);
    println!("cargo:rustc-env=AUTOMATA_BUILT={built}");
    // `AUTOMATA_SOURCE`: a hash of what templates are built from, the
    // engine crates (not the editor) and the workspace manifest, as git
    // tracks them. Commits that change none of it (the installer, CI) make
    // a newer engine whose templates are still current. "" without git.
    let source = git(&["rev-parse", "--show-toplevel"])
        .zip(git(&[
            "ls-files",
            "--full-name",
            "--",
            ":(top)crates",
            ":(top)Cargo.toml",
            ":(exclude,top)crates/oberon",
        ]))
        .map(|(root, files)| {
            let root = PathBuf::from(root);
            let mut files: Vec<&str> = files.lines().filter(|f| !f.is_empty()).collect();
            files.sort_unstable();
            let mut hash = Fnv::default();
            for file in files {
                let path = root.join(file);
                println!("cargo:rerun-if-changed={}", path.display());
                hash.add(file.as_bytes());
                hash.add(&[0]);
                // As committed: line endings don't count (a Windows
                // checkout may have CRLF).
                let bytes = std::fs::read(&path).unwrap_or_default();
                let mut prev = 0u8;
                for &b in &bytes {
                    if prev == b'\r' && b != b'\n' {
                        hash.add(b"\r");
                    }
                    if b != b'\r' {
                        hash.add(&[b]);
                    }
                    prev = b;
                }
                if prev == b'\r' {
                    hash.add(b"\r");
                }
                hash.add(&[0]);
            }
            format!("{:016x}", hash.0)
        })
        .unwrap_or_default();
    println!("cargo:rustc-env=AUTOMATA_SOURCE={source}");
}

/// 64-bit FNV-1a: small, and the same everywhere.
struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv {
    fn add(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

fn collect(dir: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, files);
        } else if path.extension().is_some_and(|e| e == "rs") {
            files.push(path);
        }
    }
}

/// What the scanner is inside.
enum Inside {
    Nothing,
    /// A `pub struct` or `pub enum` body, entered at brace depth `depth`.
    Type {
        name: String,
        depth: i32,
        is_enum: bool,
    },
}

/// Finds `/// docs` on `pub struct`/`pub enum` items, their `pub` fields
/// and their variants.
fn scan(text: &str, docs: &mut Vec<(String, String, String)>) {
    let mut pending: Vec<String> = Vec::new();
    let mut inside = Inside::Nothing;
    let mut depth = 0i32;
    for raw in text.lines() {
        let line = raw.trim();
        if let Some(doc) = line.strip_prefix("///") {
            pending.push(doc.strip_prefix(' ').unwrap_or(doc).to_string());
            continue;
        }
        if line.starts_with("#[")
            || line.starts_with("#![")
            || line.is_empty() && !pending.is_empty()
        {
            continue;
        }
        let doc = plain(&pending.join(" "));
        pending.clear();
        let opens = i32::try_from(line.matches('{').count()).unwrap_or(0);
        let closes = i32::try_from(line.matches('}').count()).unwrap_or(0);
        match &inside {
            Inside::Nothing => {
                let decl = line
                    .strip_prefix("pub struct ")
                    .map(|r| (r, false))
                    .or_else(|| line.strip_prefix("pub enum ").map(|r| (r, true)));
                if let Some((rest, is_enum)) = decl {
                    let name: String = rest
                        .chars()
                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                        .collect();
                    if !doc.is_empty() {
                        docs.push((name.clone(), String::new(), doc));
                    }
                    if opens > closes {
                        inside = Inside::Type {
                            name,
                            depth,
                            is_enum,
                        };
                    }
                }
            }
            Inside::Type {
                name,
                depth: at,
                is_enum,
            } => {
                // Only items directly in the body (depth + 1).
                if depth == at + 1 && !doc.is_empty() {
                    let item = if *is_enum {
                        line.chars()
                            .take_while(|c| c.is_alphanumeric() || *c == '_')
                            .collect::<String>()
                    } else {
                        line.strip_prefix("pub ")
                            .and_then(|r| r.split_once(':'))
                            .map(|(f, _)| f.trim().to_string())
                            .unwrap_or_default()
                    };
                    if !item.is_empty() && !item.contains(' ') {
                        docs.push((name.clone(), item, doc));
                    }
                }
            }
        }
        depth += opens - closes;
        if let Inside::Type { depth: at, .. } = &inside {
            if depth <= *at {
                inside = Inside::Nothing;
            }
        }
    }
}

/// A doc comment as plain text: rustdoc links (``[`X`](path)``,
/// ``[`X`]``) become `` `X` ``, and runs of spaces one space.
fn plain(doc: &str) -> String {
    let chars: Vec<char> = doc.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '[' && chars.get(i + 1) == Some(&'`') {
            i += 1;
            continue;
        }
        if c == ']' && i > 0 && chars[i - 1] == '`' {
            i += 1;
            if chars.get(i) == Some(&'(') {
                let mut depth = 0;
                while i < chars.len() {
                    match chars[i] {
                        '(' => depth += 1,
                        ')' => {
                            depth -= 1;
                            if depth == 0 {
                                i += 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
            }
            continue;
        }
        if c.is_whitespace() {
            if !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            out.push(c);
        }
        i += 1;
    }
    out.trim().to_string()
}
