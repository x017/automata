//! The Assistant tab of the bottom dock (M6): a message log, an input
//! field, and one spawned run of the configured agent command per turn.
//!
//! Send (or Enter) starts a turn: the command runs in the project folder
//! with the message written to its stdin, and its stdout/stderr stream
//! back into the log. Reader threads push lines over an mpsc channel
//! that `State::drain` empties once per frame, so the UI never blocks
//! on the child. No keys are stored here — the command's own login is
//! used (slice B attaches Puck so the agent can act on the scene).

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use super::{ButtonStyle, CursorHint, EditTarget, Rect, TextEdit, Ui};
use crate::canvas::Canvas;
use crate::theme::{color, layout};

/// Height of one log row.
const LINE_H: f32 = 17.0;
/// The log keeps this many rows; older ones drop off the front.
const MAX_LINES: usize = 500;
/// Height of the message field at the bottom.
const INPUT_H: f32 = 28.0;
/// Gap around the panel's contents.
const PAD: f32 = 8.0;

/// What a log row is: the command's output, the message that started
/// the turn, or a note from the panel itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// A line the spawned command wrote to stdout or stderr.
    Out,
    /// The message this panel sent.
    Mine,
    /// The panel speaking (a refusal, a spawn failure, an exit).
    Note,
}

/// One row of the panel's log.
#[derive(Debug, Clone)]
pub(super) struct LogLine {
    /// Which sort of row it is.
    pub kind: Kind,
    /// The row's text, without a prefix (the drawing adds one).
    pub text: String,
}

/// A message from the reader threads: one output line, or the child's
/// exit.
#[derive(Debug)]
enum Msg {
    /// One line from stdout or stderr.
    Line(String),
    /// The child reaped; `None` when it has no exit code (a signal).
    Done(Option<i32>),
}

/// The panel's state: the log, the draft message, and the live turn.
#[derive(Debug, Default)]
pub(super) struct State {
    /// Rows of the log, oldest first.
    pub log: VecDeque<LogLine>,
    /// The draft message (kept when the field loses focus).
    pub input: String,
    /// Rows scrolled up from the tail (0 = following it).
    scroll: f32,
    /// The receiver of the live turn's reader threads.
    rx: Option<Receiver<Msg>>,
    /// Whether a spawned command is still running.
    running: bool,
}

impl State {
    /// Appends a row, dropping the oldest once over [`MAX_LINES`].
    fn push(&mut self, kind: Kind, text: String) {
        self.log.push_back(LogLine { kind, text });
        if self.log.len() > MAX_LINES {
            self.log.pop_front();
        }
    }

    /// Takes everything the reader threads have produced since the last
    /// frame; a finished child ends the turn (and a dirty exit is a
    /// note).
    fn drain(&mut self) {
        let mut lines = Vec::new();
        let mut done = None;
        let mut disconnected = false;
        if let Some(rx) = &self.rx {
            loop {
                match rx.try_recv() {
                    Ok(Msg::Line(line)) => lines.push(line),
                    Ok(Msg::Done(code)) => done = Some(code),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        for line in lines {
            self.push(Kind::Out, line);
        }
        // A disconnect without a `Done` means a reader thread died with
        // the child; end the turn rather than leaving Send disabled.
        if done.is_none() && disconnected {
            done = Some(None);
        }
        if let Some(code) = done {
            self.running = false;
            self.rx = None;
            if code != Some(0) {
                let why = match code {
                    Some(status) => format!("the command exited with {status}"),
                    None => "the command ended without an exit code".to_string(),
                };
                self.push(Kind::Note, why);
            }
        }
    }
}

impl Ui {
    /// The bottom dock's Assistant tab: the log, then the message field
    /// and Send.
    pub(super) fn assistant_body(&mut self, canvas: &mut Canvas, rect: Rect) {
        self.assistant.drain();

        // The log fills everything above the input row.
        let input_y = rect.y + rect.h - PAD - INPUT_H;
        let log = Rect::new(
            rect.x + PAD,
            rect.y + PAD,
            rect.w - 2.0 * PAD,
            input_y - rect.y - 2.0 * PAD,
        );
        let visible = ((log.h - 4.0) / LINE_H).floor().max(0.0) as usize;
        if self.hot(log) && self.p.scroll != 0.0 {
            self.assistant.scroll += self.p.scroll * 3.0;
        }
        let len = self.assistant.log.len();
        let max_scroll = len.saturating_sub(visible) as f32;
        self.assistant.scroll = self.assistant.scroll.clamp(0.0, max_scroll);
        let skip = self.assistant.scroll.round() as usize;
        let end = len - skip.min(len);
        let start = end.saturating_sub(visible);

        if len == 0 {
            let hint = if self.prefs.assistant_command.trim().is_empty() {
                "Set a command in Settings ▸ Assistant — each Send runs it in the project folder."
            } else if !self.prefs.assistant_enabled {
                "The assistant is off — turn it on in Settings ▸ Assistant."
            } else {
                "Send a message: the command runs once and its output streams back here."
            };
            canvas.text_clipped(
                log.x,
                log.y + 4.0,
                layout::SMALL_SIZE,
                hint,
                color::text_faint(),
                log.w,
            );
        }
        for (i, line) in self
            .assistant
            .log
            .iter()
            .skip(start)
            .take(end - start)
            .enumerate()
        {
            let y = log.y + 4.0 + i as f32 * LINE_H;
            let (text, c) = match line.kind {
                Kind::Mine => (format!("› {}", line.text), color::accent_soft()),
                Kind::Note => (line.text.clone(), color::text_dim()),
                Kind::Out => (line.text.clone(), color::text()),
            };
            canvas.text_clipped(log.x, y, layout::FONT_SIZE, &text, c, log.w);
        }

        // The message field: click to edit, Enter (or Send) to turn.
        let editing = self
            .edit
            .as_ref()
            .is_some_and(|e| e.target == EditTarget::AssistantInput);
        let field = Rect::new(rect.x + PAD, input_y, rect.w - 2.0 * PAD - 64.0, INPUT_H);
        canvas.fill_rounded(
            field.x,
            field.y,
            field.w,
            field.h,
            layout::RADIUS,
            color::field(),
        );
        canvas.stroke_rounded(
            field.x,
            field.y,
            field.w,
            field.h,
            layout::RADIUS,
            if editing {
                color::accent()
            } else {
                color::border()
            },
            1.0,
        );
        let text_y = field.y + (field.h - layout::FONT_SIZE) / 2.0 - 1.0;
        if editing {
            self.draw_edit_text(canvas, field, field.x + 8.0);
        } else if self.assistant.input.is_empty() {
            canvas.text_clipped(
                field.x + 8.0,
                text_y,
                layout::FONT_SIZE,
                "Message the assistant…",
                color::text_faint(),
                field.w - 16.0,
            );
        } else {
            canvas.text_clipped(
                field.x + 8.0,
                text_y,
                layout::FONT_SIZE,
                &self.assistant.input,
                color::text(),
                field.w - 16.0,
            );
        }
        if !editing && self.hot(field) && self.p.pressed {
            self.edit = Some(TextEdit {
                id: 0,
                target: EditTarget::AssistantInput,
                buffer: self.assistant.input.clone(),
                rect: field,
                fresh: false,
                attr: None,
            });
        }

        // Send: one turn at a time.
        let send = Rect::new(rect.x + rect.w - PAD - 56.0, input_y, 56.0, INPUT_H);
        let draft = self.assistant_draft();
        let can =
            !self.assistant.running && !draft.trim().is_empty() && self.prefs.assistant_enabled;
        let label = if self.assistant.running {
            "…"
        } else {
            "Send"
        };
        let style = if can {
            ButtonStyle::Accent
        } else {
            ButtonStyle::Disabled
        };
        if self.button(canvas, send, label, style) && can {
            self.edit = None;
            self.assistant.input.clear();
            self.assistant_turn(&draft);
        }
        if self.hot(send) {
            self.cursor = CursorHint::Pointer;
        }
    }

    /// The message being written: the live field buffer while it is
    /// being edited, the stored draft otherwise.
    fn assistant_draft(&self) -> String {
        match &self.edit {
            Some(edit) if edit.target == EditTarget::AssistantInput => edit.buffer.clone(),
            _ => self.assistant.input.clone(),
        }
    }

    /// Runs one turn: writes `message` to the command's stdin and
    /// streams its output into the log. One turn at a time; a missing
    /// command or a failed spawn is a note, never a crash.
    pub(super) fn assistant_turn(&mut self, message: &str) {
        let message = message.trim().to_string();
        if message.is_empty() {
            return;
        }
        if self.assistant.running {
            self.assistant
                .push(Kind::Note, "still running — wait for the answer".into());
            return;
        }
        if !self.prefs.assistant_enabled {
            self.assistant.push(
                Kind::Note,
                "the assistant is off (Settings ▸ Assistant)".into(),
            );
            return;
        }
        let command = self.prefs.assistant_command.trim().to_string();
        if command.is_empty() {
            self.assistant
                .push(Kind::Note, "no command set — Settings ▸ Assistant".into());
            return;
        }
        self.assistant.push(Kind::Mine, message.clone());

        let mut cmd = std::process::Command::new(&command);
        cmd.args(split_args(&self.prefs.assistant_args))
            .current_dir(&self.project_root)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(err) => {
                self.assistant
                    .push(Kind::Note, format!("can't start `{command}`: {err}"));
                return;
            }
        };
        if let Some(mut stdin) = child.stdin.take() {
            // The message is one line; the child sees EOF when we let
            // go of the handle.
            let _ = writeln!(stdin, "{message}");
        }
        let (tx, rx) = mpsc::channel();
        if let Some(out) = child.stdout.take() {
            let tx = tx.clone();
            thread::spawn(move || {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    if tx.send(Msg::Line(line)).is_err() {
                        break;
                    }
                }
            });
        }
        if let Some(err) = child.stderr.take() {
            let tx = tx.clone();
            thread::spawn(move || {
                for line in BufReader::new(err).lines().map_while(Result::ok) {
                    if tx.send(Msg::Line(line)).is_err() {
                        break;
                    }
                }
            });
        }
        thread::spawn(move || {
            let code = child.wait().ok().and_then(|status| status.code());
            let _ = tx.send(Msg::Done(code));
        });
        self.assistant.rx = Some(rx);
        self.assistant.running = true;
    }
}

/// Splits the settings Arguments string into the command's argv
/// (whitespace only; quotes are not interpreted).
fn split_args(args: &str) -> Vec<String> {
    args.split_whitespace().map(str::to_string).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn split_args_pieces_on_whitespace() {
        assert_eq!(split_args("  -p --json  "), ["-p", "--json"]);
        assert_eq!(split_args(""), [] as [std::string::String; 0]);
        assert_eq!(split_args("   \t "), [] as [std::string::String; 0]);
    }

    #[test]
    fn the_log_keeps_only_the_latest_rows() {
        let mut state = State::default();
        for i in 0..MAX_LINES + 25 {
            state.push(Kind::Out, i.to_string());
        }
        assert_eq!(state.log.len(), MAX_LINES);
        assert_eq!(state.log.front().map(|l| l.text.as_str()), Some("25"));
    }

    #[test]
    fn no_command_is_a_note_not_a_crash() {
        let mut ui = Ui::new();
        ui.assistant_turn("hello there");
        assert!(!ui.assistant.running);
        let notes: Vec<String> = ui
            .assistant
            .log
            .iter()
            .filter(|l| l.kind == Kind::Note)
            .map(|l| l.text.clone())
            .collect();
        assert_eq!(notes.len(), 1, "log: {notes:?}");
        assert!(notes[0].contains("Settings"), "note: {}", notes[0]);
    }

    #[test]
    fn a_disabled_assistant_refuses_but_stays_quiet() {
        let mut ui = Ui::new();
        ui.prefs.assistant_enabled = false;
        ui.assistant_turn("hi");
        assert!(!ui.assistant.running);
        assert!(ui
            .assistant
            .log
            .iter()
            .any(|l| l.kind == Kind::Note && l.text.contains("off")));
    }

    #[test]
    #[cfg(unix)]
    fn a_turn_streams_the_answer_back() {
        let mut ui = Ui::new();
        ui.prefs.assistant_enabled = true;
        ui.prefs.assistant_command = "cat".into();
        ui.prefs.assistant_args = String::new();
        ui.project_root = std::env::temp_dir();
        ui.assistant_turn("ping");
        assert!(ui.assistant.running, "cat should have spawned");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            ui.assistant.drain();
            let echoed = ui
                .assistant
                .log
                .iter()
                .any(|l| l.kind == Kind::Out && l.text.contains("ping"));
            if !ui.assistant.running && echoed {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "the turn never finished (running = {})",
                ui.assistant.running
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
}
