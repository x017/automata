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
    // Which build of the engine this is: see automata-stamp.
    automata_stamp::emit();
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
