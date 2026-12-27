# Localization — Design Document

**Status:** proposal — M7's second bullet; the table and `ctx.tr` exist, the
authoring and the dialogue do not.

MAGNUS M7, second bullet: *"Localization for game text (UI and dialogue)."*
The engine can already show text in a player's language; what it cannot do is
help a designer *write* those tables, or translate the lines a cutscene says.

## What exists

- **The table.** `lang/*.csv`, first row the language codes (`key,en,es,ja`),
  `@name` and `@font` rows per language, read into
  `automata_core::StringTable` (`crates/automata-core/src/strings.rs`) with
  `{name}` substitution, missing-key warnings and `untranslated()`.
- **From a script.** `ctx.tr("hud.coins", count=n)`, `ctx.tr.font()`,
  `ctx.tr.languages` — text, the language's font, the list. The language is
  `ctx.settings.language`.
- **From a UI document.** A text string that is a key of the table is shown
  translated, both in a running game (the Python side of `ctx.ui`) and in
  Oberon's UI editor preview (`uidoc::translate`, used by `ui_editor.rs`).
- **Checked in CI.** `oberon check` reports keys with no text in a language
  and fonts that aren't there (`lang/*.csv @font (ko): font … not found`).
- **Fonts and scripts.** Per-language font rows, fallback chains, and the
  missing-glyph warnings that say which character a font couldn't draw.

## The gap

1. **Nobody can author a table without leaving the editor.** Adding a
   language today means editing a CSV by hand and remembering the `@name`
   and `@font` rows, then running `oberon check` to find what is untranslated.
2. **Dialogue is not translatable.** A cutscene's lines are written in the
   document; there is no key for them, so subtitles stay in the language the
   scene was authored in. This is the half of the bullet that no slice of the
   engine covers yet.
3. **A language change needs a restart** to reach UI documents already shown.

## Slices

| Slice | What | Touches | Verify |
| --- | --- | --- | --- |
| **A** | Dialogue: a cutscene line may be a table key, resolved when it is spoken (subtitles, the line the HUD shows, and the editor's preview of it), with a warning for a key with no text | `automata-core`, `automata-python`, `oberon` | CI |
| **B** | Oberon's **Strings** page: the languages, the keys, which are untranslated, add a key or a language, edit a cell, and save back to `lang/*.csv` without touching the file's shape | `crates/oberon` | CI |
| **C** | Polish: a language change re-translates what is on screen, `oberon check --lang CODE` for one language at a time, and the wiki page (there is none — `ctx.tr` is documented only inside `scripting.md`) | all three | CI |

## Rules

1. **Keys stay the author's, text stays the translator's.** A line that is
   not a key is shown as written; the engine never invents a key.
2. **Missing text degrades loudly, once.** The key (with a warning), like
   `ctx.tr` today; the same rule for a dialogue line.
3. **The CSV stays the source of truth.** No second database; the page edits
   the file and the file diffs.
4. **Fonts come with languages.** A language added in the page records its
   `@font` (the table already supports it), because a font that cannot draw
   the text is a broken translation.

**Done when:** a designer adds a language, translates the menus, the HUD and
a cutscene without opening a text editor, and plays the game in all of them.

## Non-goals

- **No machine translation.** The page edits what a translator wrote.
- **No plural rules or per-language grammar templates.** `{name}` substitution
  is the whole vocabulary; a game that needs more can use `ctx.tr` directly.
- **No translation of the editor itself.** This is game text, as the bullet
  says. Oberon's own UI language is a separate question.
