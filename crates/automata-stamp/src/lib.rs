//! Stamps a crate with which build of the AUTOMATA engine it is, from its
//! build script:
//!
//! ```no_run
//! // In build.rs's `main`:
//! automata_stamp::emit();
//! ```
//!
//! The crate then reads two compile-time environment variables:
//!
//! - `AUTOMATA_BUILT`: when the engine's code was committed (Unix seconds),
//!   0 when unknown (built without git).
//! - `AUTOMATA_SOURCE`: a 16-digit hash of what export templates and the
//!   engine wheel are made from (the engine crates, not the editor, and the
//!   workspace manifest, as git tracks them), "" when unknown.
//!
//! Every crate that calls it gets the same two values from the same
//! checkout, so Oberon, `automata-cli`, export templates and the Python
//! engine (`automata.__build__`) can tell whether they're the same build.
//! Versions stay the same between releases while fixes land; this is how
//! one tells an older build.

use std::path::{Path, PathBuf};

/// Prints the `cargo:` lines that set `AUTOMATA_BUILT` and
/// `AUTOMATA_SOURCE` for the crate whose build script calls it, and
/// rebuild it when the commit or the engine sources change. Setting
/// `AUTOMATA_BUILT` in the environment overrides the commit time, and
/// `AUTOMATA_STAMP_REPO` names the git checkout to read when the crate is
/// built from a copy without `.git` (the web wheel is).
///
/// # Panics
///
/// When run outside a build script (`CARGO_MANIFEST_DIR` unset).
pub fn emit() {
    println!("cargo:rerun-if-env-changed=AUTOMATA_STAMP_REPO");
    let here = std::env::var_os("AUTOMATA_STAMP_REPO")
        .filter(|v| !v.is_empty())
        .map_or_else(
            || PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it")),
            PathBuf::from,
        );
    engine_built(&here);
}

/// See [`emit`].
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

/// How a build is shown to people: `"0.1.0 (built 2026-12-12 19:24 UTC,
/// source 47899f6c)"`, or just the version when it has no stamp. The same
/// as `automata.build_label()` in Python.
#[must_use]
pub fn label(version: &str, built: u64, source: &str) -> String {
    let mut parts = Vec::new();
    if built > 0 {
        parts.push(format!("built {}", utc_minute(built)));
    }
    if !source.is_empty() {
        parts.push(format!("source {}", &source[..source.len().min(8)]));
    }
    if parts.is_empty() {
        version.to_string()
    } else {
        format!("{version} ({})", parts.join(", "))
    }
}

/// `"YYYY-MM-DD HH:MM UTC"` for Unix seconds.
fn utc_minute(secs: u64) -> String {
    let days = secs / 86_400;
    let rem = secs % 86_400;
    // Days to a civil date (Howard Hinnant's algorithm), from 1970-01-01.
    #[allow(clippy::cast_possible_wrap)]
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        rem / 3600,
        rem % 3600 / 60
    )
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

#[cfg(test)]
mod tests {
    #[test]
    fn labels_read_as_dates() {
        assert_eq!(super::label("0.1.0", 0, ""), "0.1.0");
        assert_eq!(
            super::label("0.1.0", 1_797_094_351, "d2861bdb5f27c7a7"),
            "0.1.0 (built 2026-12-12 16:52 UTC, source d2861bdb)"
        );
        assert_eq!(
            super::label("1.0.0", 951_782_400, ""),
            "1.0.0 (built 2000-02-29 00:00 UTC)"
        );
    }
}
