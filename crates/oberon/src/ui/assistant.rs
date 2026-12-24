//! The Assistant tab of the bottom dock (M6): a message log, an input
//! field, and one spawned run of the configured agent command per turn.
//!
//! Send (or Enter) starts a turn: the command runs in the project folder
//! with the scene preamble and the message written to its stdin, and its
//! stdout/stderr stream back into the log. Reader threads push lines
//! over an mpsc channel that `State::drain` empties once per frame, so
//! the UI never blocks on the child. When Puck is on the PATH it is
//! attached as the agent's MCP server (slice B), scene edits made
//! through the AI link are counted and noted when the turn ends, and no
//! keys are stored here — the command's own login is what the agent
//! uses.

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use super::{ButtonStyle, CursorHint, EditTarget, PlayState, Rect, TextEdit, Ui};
use crate::canvas::Canvas;
use crate::doc::Document;
use crate::theme::{color, layout};

/// Height of one log row.
const LINE_H: f32 = 17.0;
/// The log keeps this many rows; older ones drop off the front.
const MAX_LINES: usize = 500;
/// Height of the message field at the bottom.
const INPUT_H: f32 = 28.0;
/// Gap around the panel's contents.
const PAD: f32 = 8.0;
/// The scene preamble never grows past this many lines.
const PREAMBLE_LINES: usize = 40;

/// The CLIs the settings page has one-click presets for: label, the
/// command to run, and its arguments (the message goes to stdin).
pub(super) const PRESETS: [(&str, &str, &str); 2] = [
    ("claude", "claude", "-p"),
    ("codex", "codex", "exec --skip-git-repo-check -"),
];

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
    /// The scene summary the next turn starts with (rebuilt every
    /// frame from the open document).
    preamble: String,
    /// Scene edits made through the AI link since the turn started.
    link_edits: u32,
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
    /// frame; a finished child ends the turn (a dirty exit and any
    /// edits that landed are notes).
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
            let edits = std::mem::take(&mut self.link_edits);
            if edits > 0 {
                let s = if edits == 1 { "" } else { "s" };
                self.push(Kind::Note, format!("{edits} edit{s} — Ctrl+Z to undo"));
            }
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
    pub(super) fn assistant_body(&mut self, canvas: &mut Canvas, doc: &Document, rect: Rect) {
        self.assistant.preamble = scene_preamble(doc, self.play != PlayState::Editing);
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

    /// One more scene change made through the AI link; the panel notes
    /// the total when the turn ends (called from `present::link`).
    pub fn assistant_link_edit(&mut self) {
        self.assistant.link_edits = self.assistant.link_edits.saturating_add(1);
    }

    /// Runs one turn: writes the scene preamble and `message` to the
    /// command's stdin and streams its output into the log. One turn at
    /// a time; a missing command or a failed spawn is a note, never a
    /// crash.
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
        self.assistant.link_edits = 0;

        // What the agent receives: the scene preamble, then the message.
        let mut text = String::new();
        if !self.assistant.preamble.is_empty() {
            text.push_str(&self.assistant.preamble);
            text.push_str("\n\n");
        }
        text.push_str(&message);

        let mut argv = split_args(&self.prefs.assistant_args);
        let cli = cli_of(&command);
        if self.prefs.assistant_attach {
            match puck_launch() {
                Some((puck, base)) => {
                    if let Some(extra) = attach_argv(&cli, &puck, &base) {
                        argv.extend(extra);
                    } else {
                        let why = format!(
                            "no Puck preset for `{cli}` — attach it by hand (see Setting up Puck)"
                        );
                        self.assistant.push(Kind::Note, why);
                    }
                }
                None => {
                    let why = "Puck isn't on the PATH — starting without it (pip install puck-mcp)";
                    self.assistant.push(Kind::Note, why.into());
                }
            }
        }

        let mut cmd = std::process::Command::new(&command);
        cmd.args(argv)
            .current_dir(&self.project_root)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        // Puck finds this editor (and a Claude Code run waits for MCP
        // servers) without any setup in the project.
        if let Ok(exe) = std::env::current_exe() {
            cmd.env("PUCK_OBERON", exe);
        }
        cmd.env("MCP_TOOL_TIMEOUT", "600000");
        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(err) => {
                self.assistant
                    .push(Kind::Note, format!("can't start `{command}`: {err}"));
                return;
            }
        };
        if let Some(mut stdin) = child.stdin.take() {
            // The turn is one block of text; the child sees EOF when we
            // let go of the handle.
            let _ = writeln!(stdin, "{text}");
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

/// The compact scene summary every turn starts with: one header line,
/// the selection, then the entities — never more than
/// [`PREAMBLE_LINES`] lines, so the agent sees what's on screen without
/// a wall of text. No scene open means no preamble.
fn scene_preamble(doc: &Document, playing: bool) -> String {
    let Some(path) = &doc.path else {
        return String::new();
    };
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let mut head = format!("scene: {name}");
    if playing {
        head.push_str(" · playing");
    }
    if doc.dirty() {
        head.push_str(" · unsaved");
    }
    let _ = write!(head, " · {} entities", doc.entities.len());
    let selected = doc.selection();
    if !selected.is_empty() {
        let _ = write!(head, " · {} selected", selected.len());
    }
    let mut out = vec![head];
    if !selected.is_empty() {
        let names: Vec<String> = selected
            .iter()
            .map(|&id| match doc.index_of(id) {
                Some(i) => format!("#{} {}", doc.entities[i].id, doc.entities[i].name()),
                None => format!("#{id}"),
            })
            .collect();
        out.push(format!("selected: {}", names.join(", ")));
    }
    let total = doc.entities.len();
    // One line stays free for the "+N more" note when it truncates.
    let room = PREAMBLE_LINES.saturating_sub(out.len() + 1);
    let show = total.min(room);
    for e in doc.entities.iter().take(show) {
        let mut line = format!("  #{} {}", e.id, e.name());
        let comps = crate::editor_link::components(&e.data);
        if !comps.is_empty() {
            let _ = write!(line, " [{}]", comps.join(", "));
        }
        if doc.is_selected(e.id) {
            line.push_str(" (selected)");
        }
        out.push(line);
    }
    if total > show {
        out.push(format!("  … +{} more", total - show));
    }
    out.join("\n")
}

/// The CLI part of the configured command, lower-cased: `/usr/bin/claude`
/// and `Claude.exe` both come out as `claude`.
fn cli_of(command: &str) -> String {
    let name = Path::new(command)
        .file_name()
        .map_or_else(|| command.to_string(), |n| n.to_string_lossy().into_owned());
    let base = name.strip_suffix(".exe").unwrap_or(&name);
    base.to_lowercase()
}

/// How to start Puck here: `puck-mcp` when it's on the PATH, else
/// `uvx puck-mcp` (the same ladder `puck-mcp --client-config` uses).
/// Nothing found means the turn runs without Puck.
fn puck_launch() -> Option<(String, Vec<String>)> {
    if find_on_path("puck-mcp").is_some() {
        return Some(("puck-mcp".into(), Vec::new()));
    }
    if find_on_path("uvx").is_some() {
        return Some(("uvx".into(), vec!["puck-mcp".into()]));
    }
    None
}

/// The extra argv that attaches Puck for the CLIs with a documented
/// command-line way to take MCP servers (see `puck-setup.md`). `puck`
/// is the program, `base` how to start it before `--project`.
fn attach_argv(cli: &str, puck: &str, base: &[String]) -> Option<Vec<String>> {
    let mut server = base.to_vec();
    server.extend(["--project".to_string(), ".".to_string()]);
    let list = quoted_list(&server);
    match cli {
        "claude" => {
            let json =
                format!(r#"{{"mcpServers":{{"puck":{{"command":"{puck}","args":[{list}]}}}}}}"#);
            Some(vec!["--mcp-config".to_string(), json])
        }
        "codex" => Some(vec![
            "-c".to_string(),
            format!("mcp_servers.puck.command=\"{puck}\""),
            "-c".to_string(),
            format!("mcp_servers.puck.args=[{list}]"),
            "-c".to_string(),
            "mcp_servers.puck.default_tools_approval_mode=\"approve\"".to_string(),
            "-c".to_string(),
            "mcp_servers.puck.startup_timeout_sec=30".to_string(),
            "-c".to_string(),
            "mcp_servers.puck.tool_timeout_sec=600".to_string(),
        ]),
        _ => None,
    }
}

/// `"a", "b"` — the list body both the MCP JSON and the TOML override
/// want (the words come from our own presets, never from the user's
/// free text, so they need no escaping).
fn quoted_list(items: &[String]) -> String {
    items
        .iter()
        .map(|a| format!("\"{a}\""))
        .collect::<Vec<_>>()
        .join(",")
}

/// Looks `cmd` up on this machine's PATH.
pub(super) fn find_on_path(cmd: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    find_on_path_in(cmd, &path)
}

/// [`find_on_path`] with the PATH handed in, so tests can point it at a
/// folder they made.
fn find_on_path_in(cmd: &str, path: &OsStr) -> Option<PathBuf> {
    #[cfg(windows)]
    let names = [
        format!("{cmd}.exe"),
        format!("{cmd}.cmd"),
        format!("{cmd}.bat"),
        cmd.to_string(),
    ];
    #[cfg(not(windows))]
    let names = [cmd.to_string()];
    for dir in std::env::split_paths(path) {
        for name in &names {
            let full = dir.join(name);
            if is_executable(&full) {
                return Some(full);
            }
        }
    }
    None
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(windows)]
fn is_executable(path: &Path) -> bool {
    path.metadata().is_ok_and(|m| m.is_file())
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
    fn edits_that_landed_are_noted_when_the_turn_ends() {
        let (tx, rx) = mpsc::channel();
        tx.send(Msg::Done(Some(0))).unwrap();
        let mut state = State {
            rx: Some(rx),
            running: true,
            link_edits: 3,
            ..State::default()
        };
        state.drain();
        assert!(!state.running);
        assert_eq!(state.link_edits, 0);
        assert!(state
            .log
            .iter()
            .any(|l| l.kind == Kind::Note && l.text.contains("3 edits")));
        assert!(state.log.iter().any(|l| l.text.contains("Ctrl+Z")));
    }

    #[test]
    fn the_preamble_summarises_the_scene() {
        let mut doc = Document::new();
        doc.path = Some(PathBuf::from("levels/one.ron"));
        doc.add_entity_named("Player");
        doc.add_entity_named("Sun");
        let player = doc.entities[0].id;
        doc.selected = Some(player);
        let text = scene_preamble(&doc, false);
        assert!(text.starts_with("scene: one.ron"), "{text}");
        assert!(text.contains("2 entities"), "{text}");
        assert!(text.contains("selected: #"), "{text}");
        assert!(text.contains("Player"), "{text}");
        assert!(text.lines().count() <= PREAMBLE_LINES, "{text}");
    }

    #[test]
    fn the_preamble_caps_at_forty_lines() {
        let mut doc = Document::new();
        doc.path = Some(PathBuf::from("level.ron"));
        for i in 0..60 {
            doc.add_entity_named(&format!("E{i}"));
        }
        let text = scene_preamble(&doc, false);
        let lines = text.lines().count();
        assert!(lines <= PREAMBLE_LINES, "{lines} lines:\n{text}");
        assert!(text.contains("more"), "{text}");
    }

    #[test]
    fn no_scene_means_no_preamble() {
        let doc = Document::new();
        assert_eq!(scene_preamble(&doc, false), "");
    }

    #[test]
    fn attach_is_built_for_the_known_clis() {
        let claude = attach_argv("claude", "puck-mcp", &[]).expect("claude attaches");
        assert_eq!(claude[0], "--mcp-config");
        assert!(claude[1].contains("\"puck\""), "{}", claude[1]);
        assert!(claude[1].contains("--project"), "{}", claude[1]);
        let codex = attach_argv("codex", "uvx", &["puck-mcp".to_string()]).expect("codex attaches");
        assert!(codex.iter().any(|a| a.as_str() == "-c"));
        assert!(codex.iter().any(|a| a.contains("approval_mode")));
        assert!(codex.iter().any(|a| a.contains("uvx")));
        assert!(attach_argv("my-agent", "puck-mcp", &[]).is_none());
    }

    #[test]
    fn cli_names_come_off_paths_and_exe_suffixes() {
        assert_eq!(cli_of("/usr/local/bin/claude"), "claude");
        assert_eq!(cli_of("Claude.exe"), "claude");
        assert_eq!(cli_of("codex"), "codex");
    }

    #[test]
    #[cfg(unix)]
    fn path_search_finds_only_executables() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("automata-path-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tool = dir.join("fake-claude");
        std::fs::write(&tool, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = dir.as_os_str();
        assert!(find_on_path_in("fake-claude", path).is_some());
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(find_on_path_in("fake-claude", path).is_none());
        assert!(find_on_path_in("missing-tool", path).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(unix)]
    fn a_turn_streams_the_answer_back() {
        let mut ui = Ui::new();
        ui.prefs.assistant_enabled = true;
        ui.prefs.assistant_command = "cat".into();
        ui.prefs.assistant_args = String::new();
        ui.prefs.assistant_attach = false;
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
