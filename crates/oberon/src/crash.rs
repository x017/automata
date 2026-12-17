//! Crash reports, and keeping the editor alive through a bug in one frame.
//!
//! A panic in the editor used to end the process with the message on a
//! terminal nobody was looking at: the window just vanished, taking unsaved
//! work with it. Now the panic hook writes the message, where it happened
//! and a backtrace to `~/.config/oberon/crash.log` (and the terminal), and
//! the window's event handler catches the panic: the Console shows the
//! error and the editor carries on. Only a panic that repeats frame after
//! frame (the editor can't recover) ends it, after saving a recovery copy.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Mutex, Once};

/// The last panic, for the Console: `(message and place, report file)`.
static LAST: Mutex<Option<(String, Option<PathBuf>)>> = Mutex::new(None);
static INSTALL: Once = Once::new();

/// Panics in a row (without a good frame between them) that end the editor.
pub const GIVE_UP_AFTER: u32 = 5;

/// Where crash reports go: next to the preferences.
#[must_use]
pub fn report_path() -> Option<PathBuf> {
    crate::project::Prefs::path().map(|p| p.with_file_name("crash.log"))
}

/// Installs the panic hook (once). The default hook still runs, so the
/// message also reaches the terminal.
pub fn install() {
    INSTALL.call_once(|| {
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let message = describe(info);
            let backtrace = std::backtrace::Backtrace::force_capture();
            // (Unit tests panic on purpose; they leave the real log alone.)
            let file = report_path().filter(|_| !cfg!(test)).and_then(|path| {
                let mut text = String::new();
                let _ = writeln!(
                    text,
                    "Oberon {} crashed: {message}\n\n{backtrace}",
                    env!("CARGO_PKG_VERSION")
                );
                std::fs::create_dir_all(path.parent()?).ok()?;
                std::fs::write(&path, text).ok()?;
                Some(path)
            });
            if let Ok(mut last) = LAST.lock() {
                *last = Some((message, file));
            }
            default(info);
        }));
    });
}

/// The message and where it happened: `message (at file:line)`.
fn describe(info: &std::panic::PanicHookInfo<'_>) -> String {
    let payload = info.payload();
    let message = payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown error".to_string());
    match info.location() {
        Some(at) => format!("{message} (at {}:{})", at.file(), at.line()),
        None => message,
    }
}

/// The last panic's message and report file, taken.
#[must_use]
pub fn take_last() -> Option<(String, Option<PathBuf>)> {
    LAST.lock().ok().and_then(|mut l| l.take())
}

/// What the Console says about a caught panic.
#[must_use]
pub fn console_message(message: &str, file: Option<&std::path::Path>) -> String {
    let report = file.map_or_else(String::new, |f| format!(" Report: {}.", f.display()));
    format!(
        "Oberon hit a bug and skipped what it was doing: {message}.{report} \
         Your work is still open; please save it and report the bug."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_caught_panic_is_described_for_the_console() {
        install();
        let caught = std::panic::catch_unwind(|| {
            let v: Vec<u8> = Vec::new();
            v[3]
        });
        assert!(caught.is_err());
        let (message, _file) = take_last().expect("the hook saw it");
        assert!(message.contains("index out of bounds"), "{message}");
        assert!(message.contains("crash.rs:"), "{message}");
        let text = console_message(&message, Some(std::path::Path::new("/x/crash.log")));
        assert!(text.contains("index out of bounds") && text.contains("Report: /x/crash.log."));
        assert!(take_last().is_none(), "taken once");
    }
}
