//! The Strings page: the project's `lang/*.csv` in a grid, edited in place.
//!
//! Three rows of chrome — the folder, what the tables say, the grid's
//! header — then a row per key, with a column per language, and `@name` /
//! `@font` on top so a language's name and its font are edited like any
//! other text. Clicking a cell edits it (`Enter` commits, `Esc` leaves it);
//! the buttons add a key, add a language, and save. The file is the truth,
//! so the page writes through [`crate::strings_doc`] and shows what the
//! engine would read.

use std::path::Path;

use super::{ButtonStyle, EditTarget, Rect, Ui};
use crate::canvas::Canvas;
use crate::strings_doc::StringsDoc;
use crate::theme::{color, layout};

/// A row's height.
const ROW: f32 = 26.0;
/// Space around everything.
const PAD: f32 = 18.0;
/// The width the keys get.
const KEY_COL: f32 = 230.0;

/// What the page is asking for in the field at the bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// A new key's name.
    Key,
    /// A new language's code (`ja`, `pt-BR`).
    Language,
}

/// The page: the document it edits, what it last said, and the cell being
/// typed into.
#[derive(Debug, Clone)]
pub struct StringsPage {
    /// The tables, as something to edit.
    pub doc: StringsDoc,
    /// A line above the grid: what just happened (or went wrong).
    pub note: Option<String>,
    /// The field the page is waiting on, when it is.
    pub asking: Option<Ask>,
    /// The cell being edited: a key (or `@name`/`@font`) and a language code.
    pub editing: Option<(String, String)>,
    /// How far the grid is scrolled, in pixels.
    pub scroll: f32,
    /// Whether the page asked to close.
    pub close: bool,
}

impl StringsPage {
    /// Reads the tables under `<base>/lang`.
    #[must_use]
    pub fn new(base: &Path) -> Self {
        Self {
            doc: StringsDoc::load(base),
            note: None,
            asking: None,
            editing: None,
            scroll: 0.0,
            close: false,
        }
    }

    /// The row labels, top to bottom: the two `@` rows, then the keys.
    #[must_use]
    pub fn rows(&self, table: &automata_core::StringTable) -> Vec<String> {
        let mut rows = vec!["@name".to_string(), "@font".to_string()];
        rows.extend(table.entries.keys().cloned());
        rows
    }

    /// Writes a cell — a key's, or `@name`/`@font` — and says what went
    /// wrong when the file that holds the row has no such column.
    pub fn write(&mut self, row: &str, language: &str, text: &str) {
        let written = if row.starts_with('@') {
            self.doc.set_named(row, language, text)
        } else {
            self.doc.set_text(row, language, text)
        };
        if !written {
            self.note = Some(format!(
                "{row}: {language} is not a column of the file that holds it — add the \
                 language first"
            ));
        }
    }

    /// A cell's text, or `None` for one that is empty (untranslated).
    #[must_use]
    pub fn cell(&self, row: &str, language: &str) -> Option<String> {
        if row.starts_with('@') {
            self.doc.named(row, language)
        } else {
            self.doc.own_text(row, language)
        }
    }
}

/// "key"/"keys" and so on.
fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

/// The line above the grid: what the tables hold, and what is missing.
#[must_use]
pub fn summary(table: &automata_core::StringTable, dirty: bool) -> String {
    if table.files.is_empty() {
        return "No `lang/*.csv` yet: add a language to start one.".to_string();
    }
    let keys = table.entries.len();
    let languages = table.languages.len();
    let mut out = format!(
        "{keys} key{} in {languages} language{}",
        plural(keys),
        plural(languages)
    );
    let missing: Vec<String> = table
        .untranslated()
        .into_iter()
        .map(|(language, keys)| format!("{language} {}", keys.len()))
        .collect();
    if missing.is_empty() {
        out.push_str(" — everything is translated");
    } else {
        out.push_str(" — untranslated: ");
        out.push_str(&missing.join(", "));
    }
    if dirty {
        out.push_str(" — unsaved");
    }
    out
}

impl Ui {
    /// Opens the Strings page on this project's tables.
    pub fn open_strings(&mut self, base: &Path) {
        self.menu = None;
        self.picker = None;
        self.dialog = Some(super::dialogs::Dialog::Strings(Box::new(StringsPage::new(
            base,
        ))));
    }

    /// The open page, for the commits below.
    fn strings_page(&mut self) -> Option<&mut StringsPage> {
        match self.dialog.as_mut() {
            Some(super::dialogs::Dialog::Strings(page)) => Some(page),
            _ => None,
        }
    }

    /// Writes a typed cell into the table that holds it.
    pub(super) fn commit_string_cell(&mut self, text: &str) {
        let Some(page) = self.strings_page() else {
            return;
        };
        let Some((row, language)) = page.editing.take() else {
            return;
        };
        page.write(&row, &language, text);
    }

    /// Adds the key someone typed.
    pub(super) fn commit_string_key(&mut self, text: &str) {
        let Some(page) = self.strings_page() else {
            return;
        };
        let key = text.trim();
        if page.doc.add_key(key) {
            page.asking = None;
            page.note = Some(format!("Added {key}."));
        } else {
            page.note = Some(format!(
                "Can't add {key:?}: already there, or no table yet."
            ));
        }
    }

    /// Adds the language someone typed: the code heads the new column, and
    /// its name and font are the `@name` / `@font` cells in the grid.
    pub(super) fn commit_string_language(&mut self, text: &str) {
        let Some(page) = self.strings_page() else {
            return;
        };
        let code = text.trim();
        if page.doc.add_language(code, "", "") {
            page.asking = None;
            page.note = Some(format!(
                "Added {code}: its name and font are the @name and @font cells."
            ));
        } else {
            page.note = Some(format!(
                "Can't add {code:?}: already there, or no table yet."
            ));
        }
    }

    /// Draws the page's body inside a dialog rectangle.
    pub(super) fn draw_strings_body(
        &mut self,
        canvas: &mut Canvas,
        r: Rect,
        page: &mut StringsPage,
    ) {
        canvas.text(r.x + PAD, r.y + 16.0, 15.0, "Strings", color::accent_soft());
        let folder = format!("{}/lang", page.doc.dir().display());
        canvas.text_clipped(
            r.x + PAD,
            r.y + 40.0,
            layout::FONT_SIZE,
            &folder,
            color::text(),
            r.w - 2.0 * PAD,
        );
        let table = page.doc.table();
        let line = page
            .note
            .clone()
            .unwrap_or_else(|| summary(&table, page.doc.is_dirty()));
        canvas.text_clipped(
            r.x + PAD,
            r.y + 62.0,
            layout::FONT_SIZE,
            &line,
            color::accent_soft(),
            r.w - 2.0 * PAD,
        );

        // The columns: the keys, then one per language (its `@name` if it has
        // one, else its code).
        let rows = page.rows(&table);
        let languages: Vec<String> = table.languages.clone();
        let x0 = r.x + PAD;
        let grid_w = r.w - 2.0 * PAD;
        let cols = languages.len().max(1);
        let col_w = ((grid_w - KEY_COL - 4.0) / cols as f32).max(48.0);
        let top = r.y + 88.0;
        let bottom = r.y + r.h - 86.0;

        // The header row.
        canvas.text(
            x0 + 6.0,
            top + 6.0,
            layout::FONT_SIZE,
            "Key",
            color::text_dim(),
        );
        for (j, language) in languages.iter().enumerate() {
            let x = x0 + KEY_COL + j as f32 * col_w;
            canvas.text_clipped(
                x + 6.0,
                top + 6.0,
                layout::FONT_SIZE,
                table.name(language),
                color::text_dim(),
                col_w - 8.0,
            );
        }

        // Scrolling: the wheel over the grid, within what there is to show.
        let visible = (bottom - top - ROW).max(0.0);
        let content = rows.len() as f32 * ROW;
        let over_grid = Rect::new(x0, top + ROW, grid_w, visible).contains(self.p.x, self.p.y);
        if over_grid && self.p.scroll != 0.0 {
            page.scroll -= self.p.scroll * ROW * 2.0;
        }
        page.scroll = page.scroll.clamp(0.0, (content - visible).max(0.0));

        if self.edit.is_none() {
            page.editing = None;
        }
        let editing = page.editing.clone().filter(|_| {
            self.edit
                .as_ref()
                .is_some_and(|e| e.target == EditTarget::StringCell)
        });
        let row_top = top + ROW;
        for (i, row) in rows.iter().enumerate() {
            let y = row_top + i as f32 * ROW - page.scroll;
            if y + ROW < row_top || y > bottom {
                continue;
            }
            let is_special = row.starts_with('@');
            canvas.text_clipped(
                x0 + 6.0,
                y + 6.0,
                layout::FONT_SIZE,
                row,
                if is_special {
                    color::text_faint()
                } else {
                    color::text()
                },
                KEY_COL - 8.0,
            );
            for (j, language) in languages.iter().enumerate() {
                let rect = Rect::new(x0 + KEY_COL + j as f32 * col_w, y, col_w - 2.0, ROW - 2.0);
                let here = editing
                    .as_ref()
                    .is_some_and(|(er, el)| er == row && el == language);
                let text = page.cell(row, language);
                canvas.fill_rect(rect.x, rect.y, rect.w, rect.h, color::field());
                if here {
                    canvas.stroke_rect(rect.x, rect.y, rect.w, rect.h, color::accent(), 1.0);
                    self.draw_edit_text(canvas, rect, rect.x + 6.0);
                    continue;
                }
                match &text {
                    Some(text) => canvas.text_clipped(
                        rect.x + 6.0,
                        rect.y + 6.0,
                        layout::FONT_SIZE,
                        text,
                        color::text(),
                        rect.w - 10.0,
                    ),
                    None => canvas.text_clipped(
                        rect.x + 6.0,
                        rect.y + 6.0,
                        layout::FONT_SIZE,
                        "untranslated",
                        color::text_faint(),
                        rect.w - 10.0,
                    ),
                };
                if self.hot(rect) && self.p.pressed {
                    // A cell halfway typed is kept before another is begun.
                    if self
                        .edit
                        .as_ref()
                        .is_some_and(|e| e.target == EditTarget::StringCell)
                    {
                        let typed = self
                            .edit
                            .as_ref()
                            .map_or_else(String::new, |e| e.buffer.clone());
                        if let Some((old_row, old_language)) = page.editing.take() {
                            page.write(&old_row, &old_language, &typed);
                        }
                        self.edit = None;
                    }
                    page.editing = Some((row.clone(), language.clone()));
                    self.edit = Some(super::TextEdit {
                        id: 0,
                        target: EditTarget::StringCell,
                        buffer: text.unwrap_or_default(),
                        rect,
                        fresh: true,
                        attr: None,
                    });
                }
            }
        }

        // The field the page is asking for, when it is.
        if let Some(ask) = page.asking {
            let y = r.y + r.h - 78.0;
            let (label, target) = match ask {
                Ask::Key => ("New key", EditTarget::StringNewKey),
                Ask::Language => ("New language", EditTarget::StringNewLanguage),
            };
            canvas.text(r.x + PAD, y + 8.0, layout::FONT_SIZE, label, color::text());
            let field = Rect::new(r.x + PAD + 130.0, y, 260.0, 26.0);
            canvas.fill_rounded(field.x, field.y, field.w, field.h, 3.0, color::field());
            if self.edit.as_ref().is_some_and(|e| e.target == target) {
                canvas.stroke_rounded(
                    field.x,
                    field.y,
                    field.w,
                    field.h,
                    3.0,
                    color::accent(),
                    1.0,
                );
                self.draw_edit_text(canvas, field, field.x + 6.0);
            } else {
                canvas.text_clipped(
                    field.x + 6.0,
                    field.y + 6.0,
                    layout::FONT_SIZE,
                    "click and type",
                    color::text_faint(),
                    field.w - 12.0,
                );
                if self.hot(field) && self.p.pressed {
                    self.edit = Some(super::TextEdit {
                        id: 0,
                        target,
                        buffer: String::new(),
                        rect: field,
                        fresh: true,
                        attr: None,
                    });
                }
            }
        }

        // The buttons.
        let by = r.y + r.h - 42.0;
        let mut bx = r.x + PAD;
        if self.button(
            canvas,
            Rect::new(bx, by, 92.0, 28.0),
            "Add key",
            ButtonStyle::Normal,
        ) {
            page.asking = Some(Ask::Key);
            page.note = None;
        }
        bx += 100.0;
        if self.button(
            canvas,
            Rect::new(bx, by, 130.0, 28.0),
            "Add language",
            ButtonStyle::Normal,
        ) {
            page.asking = Some(Ask::Language);
            page.note = None;
        }
        bx += 138.0;
        if self.button(
            canvas,
            Rect::new(bx, by, 92.0, 28.0),
            "Save",
            ButtonStyle::Accent,
        ) {
            match page.doc.save() {
                Ok(written) if written.is_empty() => {
                    page.note = Some("Nothing to save.".to_string());
                }
                Ok(written) => {
                    page.note = Some(format!("Wrote {}.", written.join(", ")));
                    page.editing = None;
                }
                Err(e) => page.note = Some(format!("Couldn't save: {e}")),
            }
        }
        if self.button(
            canvas,
            Rect::new(r.x + r.w - 130.0, by, 110.0, 28.0),
            "Close",
            ButtonStyle::Normal,
        ) {
            page.close = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(name: &str) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "automata-strings-page-{}-{}-{name}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("lang")).unwrap();
        dir
    }

    #[test]
    fn the_rows_are_the_at_rows_then_the_keys() {
        let dir = project("rows");
        std::fs::write(
            dir.join("lang/strings.csv"),
            "key,en,ja\nmenu.play,Play,プレイ\nmenu.quit,Quit,\n",
        )
        .unwrap();
        let page = StringsPage::new(&dir);
        assert_eq!(
            page.rows(&page.doc.table()),
            ["@name", "@font", "menu.play", "menu.quit"]
        );
        assert_eq!(page.cell("menu.play", "ja").as_deref(), Some("プレイ"));
        // An empty cell is untranslated, not the default language's text.
        assert_eq!(page.cell("menu.quit", "ja"), None);
        assert_eq!(page.cell("@name", "ja"), None);
        let table = page.doc.table();
        assert_eq!(
            summary(&table, false),
            "2 keys in 2 languages — untranslated: ja 1"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_summary_says_what_is_missing_and_what_is_not() {
        let dir = project("summary");
        std::fs::write(dir.join("lang/a.csv"), "key,en,ja\nk,A,あ\n").unwrap();
        let page = StringsPage::new(&dir);
        assert_eq!(
            summary(&page.doc.table(), false),
            "1 key in 2 languages — everything is translated"
        );
        assert_eq!(
            summary(&page.doc.table(), true),
            "1 key in 2 languages — everything is translated — unsaved"
        );
        let empty = StringsDoc::load(&project("summary-empty"));
        assert!(summary(&empty.table(), false).starts_with("No `lang/*.csv` yet"));
    }

    #[test]
    fn a_cell_written_through_the_page_lands_in_the_file() {
        let dir = project("cell");
        std::fs::write(dir.join("lang/a.csv"), "key,en,ja\nmenu.play,Play,\n").unwrap();
        let mut page = StringsPage::new(&dir);
        assert!(page.doc.set_text("menu.play", "ja", "プレイ"));
        assert!(page.doc.is_dirty());
        page.doc.save().unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("lang/a.csv")).unwrap(),
            "key,en,ja\nmenu.play,Play,プレイ\n"
        );
        assert_eq!(page.cell("menu.play", "ja").as_deref(), Some("プレイ"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
