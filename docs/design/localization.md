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
- **Cutscene subtitles.** A `Line.text` may be a key, and the overlay that
  draws bars, fade and subtitle (`ScriptHost._draw_cutscene`) resolves it
  through `ctx.tr` — in a behaviour-script game and in Play. The editor's
  cutscene preview did **not**: it drew the key (fixed in slice A).
- **Checked in CI.** `oberon check` reports keys with no text in a language
  and fonts that aren't there (`lang/*.csv @font (ko): font … not found`).
- **Fonts and scripts.** Per-language font rows, fallback chains, and the
  missing-glyph warnings that say which character a font couldn't draw.

## The gap

1. **Nobody could author a table without leaving the editor** (slices B1 and
   B2 fixed this): adding a language meant editing a CSV by hand, remembering
   the `@name` and `@font` rows, and running `oberon check` to find what was
   untranslated.
2. **`at.Game` games got the key, not the text** (slice A2 fixed this). The
   overlay that resolves a subtitle lives on `ScriptHost`, which
   behaviour-script games and Play have; an `at.Game` game draws its own HUD,
   and its frame had no `tr` either, so the key was all there was.
3. **The editor's cutscene preview drew the key** (slice A fixed this).
4. **A language change needs a restart — or so it was believed** (slice C
   showed it doesn't). A UI document's text is resolved through
   `Ui._doc_text` every frame it is drawn, and `Hud.text` attaches the
   language's font as the fallback on the same pass, so assigning
   `ctx.settings.language` mid-session changes the next frame. Nothing had
   tested it; slice C added that test (`test_changing_the_language_changes_
   what_is_drawn`) rather than a new mechanism.

## Slices

| Slice | What | Touches | Verify |
| --- | --- | --- | --- |
| **A** ✅ | Dialogue, the editor's side: the cutscene preview draws the line the player would read — the key resolved through `lang/*.csv` in the language being previewed, the line as written when it isn't a key (`timeline_sheet::subtitle_text`, tested) | `crates/oberon` | CI |
| **A2** ✅ | Dialogue, the `at.Game` side: the frame callback gets `ctx.tr` (the tables read from the working folder) and `ctx.cutscene.subtitle` already in the player's language (`script_api.game_strings`, `TranslatedCutscene`, tested) | `automata-python` | CI |
| **B1** ✅ | The table as something to edit: every file's lines and line endings kept, a cell written, a key or a language added, and only the rows someone touched rewritten — so a save's diff is the edit (`oberon::strings_doc`, tested) | `crates/oberon` | CI |
| **B2** ✅ | Oberon's **Strings** page (File ▸ Strings…): a row per key and a column per language, `@name`/`@font` edited like cells, untranslated cells said so, add a key or a language, type into a cell and save | `crates/oberon` | CI |
| **C** ✅ | Polish: the live switch proven (a test that assigns `ctx.settings.language` between frames and reads the next frame's HUD in the new language and font), `oberon check --lang CODE` (a language's `@font` and its missing keys, and a code the tables lack is an error), and `ctx.tr`'s own wiki page (`docs/wiki/oberon/localization.md`) | `automata-python`, `automata-cli`, `crates/oberon`, docs | CI |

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
