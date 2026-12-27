//! `lang/*.csv` as Oberon's Strings page edits them.
//!
//! [`StringTable`] merges the files for reading; this keeps them for writing.
//! Every file's lines are held exactly as read — comments, blank lines,
//! quoting, `@` rows, the byte-order mark, `\r\n` — so a save writes back what
//! a translator left there and only the cells someone edited change. That
//! matters: the file is the source of truth and its diff should be the edit.
//!
//! The page reads what the tables *say* through [`StringsDoc::table`] (the
//! same parser the engine and `ctx.tr` use), so what it shows cannot drift
//! from what a game shows.

use std::ops::Range;
use std::path::{Path, PathBuf};

use automata_core::strings::{normalize_language, parse_csv, STRINGS_DIR};

/// Every `lang/*.csv` file of a project, as a document to edit.
#[derive(Debug, Clone, Default)]
pub struct StringsDoc {
    /// `<base>/lang`.
    dir: PathBuf,
    /// The files, in the order the engine reads them (name order).
    pub files: Vec<File>,
    /// What went wrong reading a file (the merged table reports the rest).
    pub problems: Vec<String>,
}

/// What a row of a table file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A blank line.
    Blank,
    /// A line starting with `#`.
    Comment,
    /// The key column and one column per language: the first row that is
    /// neither blank nor a comment.
    Header,
    /// `@name` or `@font`.
    Special,
    /// A key and its texts.
    Key,
}

/// One row: its cells, which of the file's lines it covers, and whether a
/// save should rebuild those lines from the cells.
#[derive(Debug, Clone)]
pub struct Row {
    /// What the row is.
    pub kind: Kind,
    /// The key, for a [`Kind::Key`] row; the `@name` / `@font` text for a
    /// special one (so the page can find them); nothing otherwise.
    pub label: Option<String>,
    /// The cells as the file has them, with a cell's `\n` escape turned into
    /// a line break (`cells[0]` is the key column).
    pub cells: Vec<String>,
    /// The lines it covers in [`File::lines`] (an appended row covers none).
    span: Range<usize>,
    edited: bool,
}

impl Row {
    /// Whether a save rebuilds this row's lines from its cells.
    #[must_use]
    pub fn is_edited(&self) -> bool {
        self.edited
    }

    fn set(&mut self, column: usize, text: &str) {
        let at = column + 1;
        if self.cells.len() <= at {
            self.cells.resize(at + 1, String::new());
        }
        self.cells[at] = text.replace("\r\n", "\n");
        self.edited = true;
    }

    fn push_cell(&mut self) {
        self.cells.push(String::new());
        self.edited = true;
    }

    fn line(&self) -> String {
        self.cells
            .iter()
            .map(|c| cell_text(c.as_str()))
            .collect::<Vec<_>>()
            .join(",")
    }
}

/// One `lang/*.csv` file.
#[derive(Debug, Clone)]
pub struct File {
    /// `lang/strings.csv`: how problems and the page name it.
    pub name: String,
    path: PathBuf,
    /// Every line, split at `\n` and keeping a `\r` when the file has
    /// `\r\n`, so joining them back reproduces the file exactly (a quoted
    /// cell may hold a bare `\n` of its own).
    pub lines: Vec<String>,
    /// The language code each column heads, in order (`""`: none); the key
    /// column is not in here.
    pub languages: Vec<String>,
    /// The rows, in file order.
    pub rows: Vec<Row>,
    /// The index of the header row, once one was read.
    header: Option<usize>,
    crlf: bool,
    bom: bool,
    ends_newline: bool,
    dirty: bool,
}

impl File {
    /// Whether a save would write this file.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// The header row, if the file has one.
    #[must_use]
    pub fn header_row(&self) -> Option<&Row> {
        self.header.and_then(|i| self.rows.get(i))
    }

    /// The row holding `key`, if this file has it.
    #[must_use]
    pub fn row_of(&self, key: &str) -> Option<&Row> {
        self.rows
            .iter()
            .find(|r| r.kind == Kind::Key && r.label.as_deref() == Some(key))
    }

    /// The file as a save would write it.
    fn text(&self) -> String {
        let mut out: Vec<String> = Vec::new();
        let mut at = 0;
        for row in &self.rows {
            while at < row.span.start && at < self.lines.len() {
                out.push(self.lines[at].clone());
                at += 1;
            }
            if row.edited {
                // A rebuilt row carries a `\r` when the file's lines do (the
                // `\n` comes from the join below).
                let cr = if self.crlf { "\r" } else { "" };
                out.push(format!("{}{cr}", row.line()));
                at = at.max(row.span.end);
            } else {
                while at < row.span.end && at < self.lines.len() {
                    out.push(self.lines[at].clone());
                    at += 1;
                }
            }
        }
        while at < self.lines.len() {
            out.push(self.lines[at].clone());
            at += 1;
        }
        let mut text = String::new();
        if self.bom {
            text.push('\u{feff}');
        }
        text.push_str(&out.join("\n"));
        if self.ends_newline && !out.is_empty() {
            text.push('\n');
        }
        text
    }
}

/// A cell's text as a file writes it: a line break becomes `\n`, and a cell
/// with a comma, a quote, or a space at either end is quoted (RFC 4180).
#[must_use]
pub fn cell_text(text: &str) -> String {
    let escaped = text.replace("\r\n", "\n").replace('\n', "\\n");
    let quotes = escaped.contains(',') || escaped.contains('"') || escaped.trim() != escaped;
    if quotes {
        format!("\"{}\"", escaped.replace('"', "\"\""))
    } else {
        escaped
    }
}

impl StringsDoc {
    /// Reads every `*.csv` under `<base>/lang`, in name order. No folder
    /// gives an empty document.
    #[must_use]
    pub fn load(base: &Path) -> Self {
        let dir = base.join(STRINGS_DIR);
        let mut doc = Self {
            dir: dir.clone(),
            files: Vec::new(),
            problems: Vec::new(),
        };
        let Ok(read) = std::fs::read_dir(&dir) else {
            return doc;
        };
        let mut paths: Vec<PathBuf> = read
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("csv"))
            })
            .collect();
        paths.sort();
        for path in paths {
            let name = path.file_name().map_or_else(String::new, |n| {
                format!("{STRINGS_DIR}/{}", n.to_string_lossy())
            });
            match std::fs::read_to_string(&path) {
                Ok(text) => doc.add_file(name, path, &text),
                Err(e) => doc.problems.push(format!("{name}: {e}")),
            }
        }
        doc
    }

    /// The folder the files live in (`<base>/lang`).
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The tables as the engine reads them: what the page shows, and the
    /// authority on which keys exist and which are untranslated.
    #[must_use]
    pub fn table(&self) -> automata_core::StringTable {
        let mut table = automata_core::StringTable::default();
        for file in &self.files {
            table.add_file(&file.name, &file.text());
        }
        for problem in &self.problems {
            table.problems.push(problem.clone());
        }
        table
    }

    /// The file holding `key` (the first that does, as the engine reads
    /// them), by name.
    #[must_use]
    pub fn owner(&self, key: &str) -> Option<&str> {
        self.files
            .iter()
            .find(|f| f.row_of(key).is_some())
            .map(|f| f.name.as_str())
    }

    /// `key`'s own text in `language` — no fallback to the default language,
    /// so an untranslated cell reads as empty.
    #[must_use]
    pub fn own_text(&self, key: &str, language: &str) -> Option<String> {
        let table = self.table();
        let entry = table.entries.get(key)?;
        let at = table.language_index(language)?;
        entry.texts.get(at)?.clone()
    }

    /// Writes `text` into `key`'s cell in `language`, in the file that holds
    /// the key. False when no file holds both: a new language goes in with
    /// [`StringsDoc::add_language`] first, and a new key with
    /// [`StringsDoc::add_key`].
    #[must_use]
    pub fn set_text(&mut self, key: &str, language: &str, text: &str) -> bool {
        let want = normalize_language(language);
        let Some(file) = self.files.iter_mut().find(|f| f.row_of(key).is_some()) else {
            return false;
        };
        let Some(column) = file
            .languages
            .iter()
            .position(|code| !code.is_empty() && normalize_language(code) == want)
        else {
            return false;
        };
        let Some(row) = file
            .rows
            .iter_mut()
            .find(|r| r.kind == Kind::Key && r.label.as_deref() == Some(key))
        else {
            return false;
        };
        row.set(column, text);
        file.dirty = true;
        true
    }

    /// The text of the `@name` (or `@font`) row in `language`, when the file
    /// that has the language's column has that row and a cell in it.
    #[must_use]
    pub fn named(&self, label: &str, language: &str) -> Option<String> {
        let want = normalize_language(language);
        for file in &self.files {
            let Some(column) = file
                .languages
                .iter()
                .position(|code| !code.is_empty() && normalize_language(code) == want)
            else {
                continue;
            };
            let Some(row) = file
                .rows
                .iter()
                .find(|r| r.kind == Kind::Special && r.label.as_deref() == Some(label))
            else {
                continue;
            };
            return row
                .cells
                .get(column + 1)
                .cloned()
                .filter(|text| !text.is_empty());
        }
        None
    }

    /// Writes the `@name` or `@font` row's cell for `language`, adding the
    /// row to the end of the file when it has none. False for any other
    /// label, or when no file has the language's column.
    #[must_use]
    pub fn set_named(&mut self, label: &str, language: &str, text: &str) -> bool {
        if label != "@name" && label != "@font" {
            return false;
        }
        let want = normalize_language(language);
        let mut hit: Option<(usize, usize)> = None;
        for (i, file) in self.files.iter().enumerate() {
            if file.header.is_none() {
                continue;
            }
            if let Some(column) = file
                .languages
                .iter()
                .position(|code| !code.is_empty() && normalize_language(code) == want)
            {
                hit = Some((i, column));
                break;
            }
        }
        let Some((i, column)) = hit else {
            return false;
        };
        Self::name_language(&mut self.files[i], label, column, text);
        self.files[i].dirty = true;
        true
    }

    /// Adds `key` to the first file that has a header, with an empty cell per
    /// language the file has. False when the key is taken, or no file can
    /// hold it.
    #[must_use]
    pub fn add_key(&mut self, key: &str) -> bool {
        let key = key.trim();
        if key.is_empty()
            || key.starts_with('@')
            || key.starts_with('#')
            || self.table().entries.contains_key(key)
        {
            return false;
        }
        let Some(file) = self.files.iter_mut().find(|f| f.header.is_some()) else {
            return false;
        };
        let mut cells = vec![String::new(); file.languages.len() + 1];
        cells[0] = key.to_string();
        let at = file.lines.len();
        file.rows.push(Row {
            kind: Kind::Key,
            label: Some(key.to_string()),
            cells,
            span: at..at,
            edited: true,
        });
        file.dirty = true;
        true
    }

    /// Adds a language: a column to every file that has a header, with
    /// `name` and `font` in the first one's `@name` / `@font` rows (added
    /// when it has none). False when the code is taken or there are no
    /// tables yet.
    #[must_use]
    pub fn add_language(&mut self, code: &str, name: &str, font: &str) -> bool {
        let code = code.trim();
        if code.is_empty() || code.starts_with('@') || code.contains(',') || code.contains('"') {
            return false;
        }
        if self
            .table()
            .languages
            .iter()
            .any(|l| normalize_language(l) == normalize_language(code))
        {
            return false;
        }
        let first = self.files.iter().position(|f| f.header.is_some());
        let mut any = false;
        for (i, file) in self.files.iter_mut().enumerate() {
            let Some(header) = file.header else { continue };
            let kinds: Vec<Kind> = file.rows.iter().map(|r| r.kind).collect();
            for (j, row) in file.rows.iter_mut().enumerate() {
                if j == header || kinds[j] == Kind::Key || kinds[j] == Kind::Special {
                    row.push_cell();
                }
            }
            file.languages.push(code.to_string());
            let added = file.languages.len() - 1;
            if let Some(row) = file.rows.get_mut(header) {
                row.set(added, code);
            }
            if first == Some(i) {
                let name = name.trim();
                if !name.is_empty() {
                    Self::name_language(file, "@name", added, name);
                }
                let font = font.trim();
                if !font.is_empty() {
                    Self::name_language(file, "@font", added, font);
                }
            }
            file.dirty = true;
            any = true;
        }
        any
    }

    /// Puts `text` in the column of the `@label` row (adding that row, at the
    /// end of the file, when it has none).
    fn name_language(file: &mut File, label: &str, column: usize, text: &str) {
        let at = file
            .rows
            .iter()
            .position(|r| r.kind == Kind::Special && r.label.as_deref() == Some(label));
        let at = match at {
            Some(i) => i,
            None if file.header.is_some() => {
                let mut cells = vec![String::new(); file.languages.len() + 1];
                cells[0] = label.to_string();
                let span = file.lines.len();
                file.rows.push(Row {
                    kind: Kind::Special,
                    label: Some(label.to_string()),
                    cells,
                    span: span..span,
                    edited: true,
                });
                file.rows.len() - 1
            }
            None => return,
        };
        file.rows[at].set(column, text);
    }

    /// Saves every file that changed; lists them. A file that nobody edited
    /// is not rewritten, so its mtime (and its diff) stays as it was.
    pub fn save(&mut self) -> Result<Vec<String>, String> {
        let mut written = Vec::new();
        for file in &mut self.files {
            if !file.dirty {
                continue;
            }
            let name = file.name.clone();
            std::fs::write(&file.path, file.text()).map_err(|e| format!("{name}: {e}"))?;
            file.dirty = false;
            written.push(name);
        }
        Ok(written)
    }

    /// Whether a save would write anything.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.files.iter().any(|f| f.dirty)
    }

    /// The lines a save would put in `name`'s file, for a diff or a test.
    #[must_use]
    pub fn file_text(&self, name: &str) -> Option<String> {
        self.files.iter().find(|f| f.name == name).map(File::text)
    }

    fn add_file(&mut self, name: String, path: PathBuf, text: &str) {
        let bom = text.starts_with('\u{feff}');
        let body = text.strip_prefix('\u{feff}').unwrap_or(text);
        let crlf = body.contains("\r\n");
        let ends_newline = body.ends_with('\n') || body.ends_with('\r');
        let mut lines: Vec<String> = if body.is_empty() {
            Vec::new()
        } else {
            body.split('\n').map(str::to_string).collect()
        };
        if ends_newline && lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        let parsed = parse_csv(body);
        let mut rows: Vec<Row> = Vec::new();
        for (i, (start, cells)) in parsed.iter().enumerate() {
            let start = start.saturating_sub(1).min(lines.len());
            let end = parsed
                .get(i + 1)
                .map_or(lines.len(), |(next, _)| next.saturating_sub(1))
                .clamp(start, lines.len());
            let kind = classify(cells);
            rows.push(Row {
                kind,
                label: label_of(cells, kind),
                cells: cells.iter().map(|c| c.replace("\\n", "\n")).collect(),
                span: start..end,
                edited: false,
            });
        }
        let header = rows
            .iter()
            .position(|r| r.kind != Kind::Blank && r.kind != Kind::Comment);
        let languages = header
            .and_then(|i| rows.get(i))
            .map(|r| {
                r.cells
                    .iter()
                    .skip(1)
                    .map(|c| c.trim().to_string())
                    .collect()
            })
            .unwrap_or_default();
        if let Some(i) = header {
            rows[i].kind = Kind::Header;
            rows[i].label = None;
        }
        self.files.push(File {
            name,
            path,
            lines,
            languages,
            rows,
            header,
            crlf,
            bom,
            ends_newline,
            dirty: false,
        });
    }
}

fn classify(cells: &[String]) -> Kind {
    let blank = cells.iter().all(|c| c.trim().is_empty());
    if blank {
        return Kind::Blank;
    }
    if cells
        .first()
        .is_some_and(|c| c.trim_start().starts_with('#'))
    {
        return Kind::Comment;
    }
    match cells.first().map(|c| c.trim()).unwrap_or_default() {
        "@name" | "@font" => Kind::Special,
        "" => Kind::Blank,
        _ => Kind::Key,
    }
}

fn label_of(cells: &[String], kind: Kind) -> Option<String> {
    match kind {
        Kind::Key | Kind::Special => cells.first().map(|c| c.trim().to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A file with everything a real one has: a byte-order mark, `\r\n`, a
    /// comment, a quoted comma, an escaped line break and one that is real.
    const TABLE: &str = "\u{feff}key,en,es,ja\r\n\
        @name,English,Español,日本語\r\n\
        @font,,,fonts/JP.ttf\r\n\
        # menus\r\n\
        menu.play,Play,Jugar,プレイ\r\n\
        \r\n\
        hud.coins,\"Coins: {count}, total\",\"Monedas: {count}\",\r\n\
        two.lines,\"First\nSecond\",Uno\\nDos,\r\n";

    fn scratch(name: &str) -> PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "automata-strings-doc-{}-{}-{name}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("lang")).unwrap();
        dir
    }

    fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = scratch(name);
        for (file, text) in files {
            std::fs::write(dir.join("lang").join(file), text).unwrap();
        }
        dir
    }

    #[test]
    fn a_file_saves_back_exactly_as_it_was() {
        let dir = project("round-trip", &[("strings.csv", TABLE)]);
        let doc = StringsDoc::load(&dir);
        assert_eq!(doc.problems, Vec::<String>::new());
        assert_eq!(doc.files.len(), 1);
        assert_eq!(doc.files[0].name, "lang/strings.csv");
        // Nothing edited: byte for byte, byte-order mark and line endings too.
        assert_eq!(doc.file_text("lang/strings.csv").unwrap(), TABLE);
        let table = doc.table();
        assert_eq!(table.problems, Vec::<String>::new());
        assert_eq!(table.get("menu.play", "ja"), Some("プレイ"));
        assert_eq!(table.get("two.lines", "es"), Some("Uno\nDos"));
        // The row that spans two lines spans them.
        let two = doc.files[0].row_of("two.lines").unwrap();
        assert_eq!(two.span, 7..9);
        assert_eq!(two.cells[1], "First\nSecond");
        assert_eq!(doc.owner("two.lines"), Some("lang/strings.csv"));
        // An empty cell is untranslated, not the default language's text.
        assert_eq!(doc.own_text("hud.coins", "ja"), None);
        assert_eq!(doc.own_text("two.lines", "ja"), None);
        assert_eq!(
            doc.own_text("two.lines", "en").as_deref(),
            Some("First\nSecond")
        );
        assert_eq!(doc.own_text("menu.play", "es").as_deref(), Some("Jugar"));
        assert_eq!(doc.own_text("nope", "es"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_edited_cell_changes_one_line_and_nothing_else() {
        let dir = project("one-cell", &[("strings.csv", TABLE)]);
        let mut doc = StringsDoc::load(&dir);
        assert!(!doc.is_dirty());
        assert!(doc.set_text("menu.play", "ja", "プレイしよう"));
        assert!(doc.is_dirty());
        let text = doc.file_text("lang/strings.csv").unwrap();
        assert!(text.contains("menu.play,Play,Jugar,プレイしよう\r\n"));
        assert!(!text.contains("プレイ\r\n"));
        // Same number of lines, and every other line as it was.
        assert_eq!(text.lines().count(), TABLE.lines().count());
        let after: Vec<&str> = text.lines().filter(|l| !l.contains("menu.play")).collect();
        let before: Vec<&str> = TABLE.lines().filter(|l| !l.contains("menu.play")).collect();
        assert_eq!(after, before);
        assert_eq!(doc.table().get("menu.play", "ja"), Some("プレイしよう"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_comma_or_a_line_break_is_quoted_and_escaped() {
        let dir = project("quoting", &[("strings.csv", TABLE)]);
        let mut doc = StringsDoc::load(&dir);
        assert!(doc.set_text("menu.play", "es", "Jugar, ya\nahora"));
        assert!(doc.set_text("menu.play", "en", "Play \"now\""));
        let text = doc.file_text("lang/strings.csv").unwrap();
        assert!(text.contains("menu.play,\"Play \"\"now\"\"\",\"Jugar, ya\\nahora\",プレイ\r\n"));
        // A save writes it, and reading it back gives the same text.
        let written = doc.save().unwrap();
        assert_eq!(written, ["lang/strings.csv".to_string()]);
        assert!(!doc.is_dirty());
        let again = StringsDoc::load(&dir);
        let table = again.table();
        assert_eq!(table.problems, Vec::<String>::new());
        assert_eq!(table.get("menu.play", "es"), Some("Jugar, ya\nahora"));
        assert_eq!(table.get("menu.play", "en"), Some("Play \"now\""));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_key_goes_at_the_end_with_empty_cells() {
        let dir = project("add-key", &[("strings.csv", TABLE)]);
        let mut doc = StringsDoc::load(&dir);
        assert!(doc.add_key("menu.quit"));
        assert!(!doc.add_key("menu.quit"));
        assert!(!doc.add_key("menu.play"));
        assert!(!doc.add_key("@nope"));
        assert!(!doc.add_key("  "));
        let text = doc.file_text("lang/strings.csv").unwrap();
        assert_eq!(text, format!("{TABLE}menu.quit,,,\r\n"));
        // Untranslated everywhere but the default language, from the table's
        // point of view too.
        let table = doc.table();
        assert_eq!(table.problems, Vec::<String>::new());
        assert_eq!(table.untranslated().len(), 2);
        assert!(table.get("menu.quit", "ja").is_none());
        doc.save().unwrap();
        let again = StringsDoc::load(&dir);
        assert!(again.table().entries.contains_key("menu.quit"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_language_is_a_column_in_every_file_and_a_name_in_the_first() {
        let dir = project(
            "add-language",
            &[
                ("a.csv", "key,en\nmenu.play,Play\n"),
                ("b.csv", "key,en\nmenu.quit,Quit\n"),
            ],
        );
        let mut doc = StringsDoc::load(&dir);
        assert!(doc.add_language("ja", "日本語", "fonts/JP.ttf"));
        assert!(!doc.add_language("ja", "", ""));
        assert!(!doc.add_language("", "", ""));
        assert_eq!(
            doc.file_text("lang/a.csv").unwrap(),
            "key,en,ja\nmenu.play,Play,\n@name,,日本語\n@font,,fonts/JP.ttf\n"
        );
        assert_eq!(
            doc.file_text("lang/b.csv").unwrap(),
            "key,en,ja\nmenu.quit,Quit,\n"
        );
        let table = doc.table();
        assert_eq!(table.problems, Vec::<String>::new());
        assert_eq!(table.languages, ["en", "ja"]);
        assert_eq!(table.name("ja"), "日本語");
        assert_eq!(table.font("ja"), Some("fonts/JP.ttf"));
        // Every key is untranslated in it, and reads in the default language.
        assert_eq!(
            table.untranslated(),
            vec![(
                "ja".to_string(),
                vec!["menu.play".to_string(), "menu.quit".to_string()]
            )]
        );
        assert_eq!(table.get("menu.quit", "ja"), Some("Quit"));
        // The cells it added are the ones the page can fill in.
        assert!(doc.set_text("menu.quit", "ja", "終了"));
        assert_eq!(doc.table().get("menu.quit", "ja"), Some("終了"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_language_can_be_named_and_given_its_font() {
        let dir = project("named", &[("a.csv", "key,en\nmenu.play,Play\n")]);
        let mut doc = StringsDoc::load(&dir);
        // A language added without a name or a font gets neither row.
        assert!(doc.add_language("ja", "", ""));
        assert_eq!(
            doc.file_text("lang/a.csv").unwrap(),
            "key,en,ja\nmenu.play,Play,\n"
        );
        assert_eq!(doc.named("@name", "ja"), None);
        // The page fills them in, and the rows appear.
        assert!(doc.set_named("@name", "ja", "日本語"));
        assert!(doc.set_named("@font", "ja", "fonts/JP.ttf"));
        assert_eq!(
            doc.file_text("lang/a.csv").unwrap(),
            "key,en,ja\nmenu.play,Play,\n@name,,日本語\n@font,,fonts/JP.ttf\n"
        );
        let table = doc.table();
        assert_eq!(table.name("ja"), "日本語");
        assert_eq!(table.font("ja"), Some("fonts/JP.ttf"));
        assert_eq!(doc.named("@name", "ja").as_deref(), Some("日本語"));
        assert_eq!(doc.named("@name", "fr"), None);
        assert!(!doc.set_named("@colour", "ja", "x"));
        assert!(!doc.set_named("@name", "fr", "x"));
        // A second edit changes the cell, not the file's shape.
        assert!(doc.set_named("@name", "ja", "日本語 (ja)"));
        assert_eq!(doc.named("@name", "ja").as_deref(), Some("日本語 (ja)"));
        doc.save().unwrap();
        assert_eq!(
            StringsDoc::load(&dir).file_text("lang/a.csv").unwrap(),
            doc.file_text("lang/a.csv").unwrap()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_without_the_language_cannot_take_the_text() {
        let dir = project(
            "no-column",
            &[("a.csv", "key,en\nk,A\n"), ("b.csv", "key,ja\nk,あ\n")],
        );
        let mut doc = StringsDoc::load(&dir);
        // `k` is a.csv's (the first definition wins), and a.csv has no ja.
        assert_eq!(doc.owner("k"), Some("lang/a.csv"));
        assert!(!doc.set_text("k", "ja", "x"));
        assert!(!doc.is_dirty());
        assert!(doc.set_text("k", "en", "B"));
        assert_eq!(doc.table().get("k", "en"), Some("B"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_untouched_file_is_not_rewritten() {
        let dir = project(
            "untouched",
            &[("a.csv", "key,en\nk,A\n"), ("b.csv", "key,en\nm,M\n")],
        );
        let before = std::fs::metadata(dir.join("lang/b.csv"))
            .unwrap()
            .modified()
            .unwrap();
        let mut doc = StringsDoc::load(&dir);
        assert!(doc.set_text("k", "en", "A2"));
        let written = doc.save().unwrap();
        assert_eq!(written, ["lang/a.csv"]);
        assert_eq!(doc.file_text("lang/b.csv").unwrap(), "key,en\nm,M\n");
        let after = std::fs::metadata(dir.join("lang/b.csv"))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(before, after);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_project_without_tables_holds_nothing_and_takes_nothing() {
        let name = format!("automata-strings-none-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut doc = StringsDoc::load(&dir);
        assert!(doc.files.is_empty());
        assert!(doc.table().is_empty());
        assert!(!doc.add_key("menu.play"));
        assert!(!doc.add_language("ja", "", ""));
        assert!(!doc.is_dirty());
        assert!(!doc.set_text("menu.play", "ja", "プレイ"));
        assert_eq!(doc.dir(), dir.join(STRINGS_DIR));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
