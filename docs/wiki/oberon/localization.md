# Localization

A game that can be played in more than one language keeps its words out of
its code: the text lives in **string tables**, and the code asks for it by
**key**.

![Shape Signal's title in Japanese: シェイプ・シグナル in amber over the tagline, プレイ, 音量, キーのヒントを表示 and the 言語: 日本語 button](../../assets/ui/shape_signal_ja.jpg)

## The table

A string table is a CSV file in the `lang/` folder next to your scene. The
first column is a key; each other column is a language:

```text
key,en,es,ja
@name,English,Español,日本語
@font,,,fonts/MPLUSRounded1c-Medium.ttf
# menus
menu.play,Play,Jugar,プレイ
hud.coins,Coins: {count},Monedas: {count},コイン: {count}
"menu.quit","Quit, now",Salir,終了
```

Save it as UTF-8, from a spreadsheet app or a text editor.

- The header names the languages with codes like `en`, `es`, `pt-BR` or
  `zh-Hans`. The first one is the default.
- `@name` gives each language's name in itself, for a language menu.
- `@font` gives a language a font for the characters your fonts lack (see
  [Fonts per language](#fonts-per-language)).
- Rows starting with `#`, and blank rows, are skipped. A cell with a comma
  or a line break goes in "double quotes", and `\n` also makes a line
  break.
- Every `lang/*.csv` file is read, in name order, so a big game can be
  split into `menus.csv`, `dialogue.csv` and so on. They needn't have the
  same columns.

## Asking for the text

```python
ctx.ui.button(ctx.tr("menu.play"), x, y)              # "Play", "Jugar", "プレイ"
ctx.hud.text(ctx.tr("hud.coins", count=coins), 16, 16)
```

**`ctx.tr(key, language=None, **values)`** gives the key's text in the
player's language. `{name}` placeholders are filled from the keyword
arguments, with Python's format rules (`{score:,}`, `{time:.1f}`).
Nothing in a table stops the game:

| What went wrong | What you see |
|---|---|
| The language's cell is empty | The first language's text, and a Console warning naming the file and line (`lang/strings.csv:5: hud.coins has no ja text; using en`) |
| The key isn't in any table | The key itself on screen, and a warning that suggests a close one — a missing translation is visible rather than silent |
| A placeholder wasn't given | It's left as written (`Coins: {count}`), with a warning |
| A duplicate key, an odd `@` row, too many cells | A warning with the file and line; the first entry wins |

Each warning shows once. `ctx.tr` also has:

| | |
|---|---|
| `ctx.tr.languages` | The language codes, in column order: `("en", "es", "ja")` |
| `ctx.tr.language` | The language text comes in now (the same as `ctx.settings.language`) |
| `ctx.tr.name("es")` | `"Español"` (from `@name`; the code when there's none). No argument: the current language |
| `ctx.tr.font("ja")` | The language's `@font`, or `None` |
| `ctx.tr.has("menu.play")`, `"menu.play" in ctx.tr` | Whether a table has the key |
| `ctx.tr.keys("menu.")` | The keys, sorted, optionally only those starting with a prefix |

`ctx.tr` is on the frame in both a behaviour script and an `at.Game`: the
update callback's `ctx.tr` is the same object (the tables are read from the
working folder, which is the project's), so a game loop translates its HUD
the same way — and `ctx.cutscene.subtitle` comes back in the player's
language when the line is a key, the way the engine's own overlay draws it
for behaviour scripts.

## Choosing the language

`ctx.settings.language` starts as the computer's language when a table has
it. `es-MX` finds `es`, and `pt` finds `pt-BR`. Otherwise it's the first
column. Setting it switches every text at once and is saved with the other
settings. A language the tables don't have raises `ValueError`, listing the
ones they do. A language button can step through them:

```python
if ctx.ui.button(ctx.tr("menu.language", name=ctx.tr.name()), x, y):
    langs = ctx.tr.languages
    ctx.settings.language = langs[(langs.index(ctx.tr.language) + 1) % len(langs)]
```

Nothing needs restarting: text is read through the tables every frame it is
drawn, so the frame after that assignment is in the new language, font and
all. Edited tables reload while the game plays too, which is how a
translator can work beside a running game.

## UI documents translate themselves

When a label's, button's, toggle's or progress bar's text, or a panel's
title, is a key of the tables, the player sees that key's text. Write
`menu.play` as the Play button's text in the [UI editor](ui-editor.md);
`screen.get()` still gives the key. Text a script sets with `screen.set()`
is translated the same way, so `set("verdict", "hud.miss")` works, and so
does `set("score", ctx.tr("hud.score", score=s))`.

## Editing the table in Oberon

**File ▸ Strings…** shows the tables as a grid: a row per key, a column per
language, and `@name` / `@font` on top so a language's name and its font
are edited like any other cell. Click a cell and type — `Enter` commits,
`Tab` moves to the next cell, `Esc` leaves it as it was — and an empty one
reads *untranslated*. **Add key** and **Add language** grow the table,
**Save** writes it back. The file stays the file: only the rows someone
edited are rewritten, so comments, blank lines, quoting and the line
endings are exactly as the translator left them, and the diff is the edit.

`ctx.tr("` completes keys with their text in the first language, and the UI
editor's **Text** menu shows a document in any language, or as keys.

## Checking one language

`oberon check --lang ja` says what a build would need for Japanese: whether
its `@font` is there and will ship, and which keys it has no text for. A
code the tables don't have is an error, so `--lang sp` doesn't quietly pass.

```console
$ oberon check --lang ja
warning: lang/*.csv: 2 keys without ja text (menu.quit, hud.tips); they show in en
```

Without `--lang` it reports every language. Either way, **Export** ships
`lang/`, stops with an error if a language's `@font` is missing, isn't a
font, or won't ship, or if `lang/` is excluded from the build, and lists the
keys each language lacks.

## Fonts per language

Text in a language with an `@font` is drawn with your font first and the
language's font for the characters your font lacks. The pixel title above is
Press Start 2P in English and Spanish, and its kana come from M+ Rounded in
Japanese.

Fonts for Chinese, Japanese and Korean are large (3–20 MB). For a game with
a fixed script, a subset with only the characters you use keeps it small;
Shape Signal's is 113 KB. fontTools' `pyftsubset` makes one:

```console
pyftsubset MPLUSRounded1c-Medium.ttf --text-file=lang/strings.csv --output-file=fonts/JP.ttf
```

Full-width characters count as twice as wide when layouts estimate text
size, so Japanese labels get the room they need.

## Right-to-left languages

Persian, Arabic, Urdu and Hebrew need nothing special in the table: write
the text in reading order, as you'd type it. The renderer takes care of the
rest:

- **Joining:** Persian and Arabic letters take their joined forms from
  their neighbours, including پ چ ژ گ ک ی, and لا becomes one ligature.
  The half-space (ZWNJ, U+200C) breaks a join, as in «می‌روم».
- **Ordering:** a line whose first letter is right-to-left reads right to
  left. Numbers (`120`, `۴۵`, `1,250`, `80%`) and Latin words inside it
  keep their own order, and brackets are mirrored.
- **Alignment:** in a left-aligned label of several lines, right-to-left
  lines line up on its right edge.

This uses the presentation-form characters most Persian and Arabic fonts
have. Vazirmatn, which Shape Signal uses, does. When you cut a font down,
keep U+FB50–U+FDFF and U+FE70–U+FEFF:

```console
pyftsubset Vazirmatn.ttf --unicodes="U+0020-007E,U+0600-06FF,U+200C-200F,U+FB50-FDFF,U+FE70-FEFF" --output-file=fonts/FA.ttf
```

Not yet: diacritics placed by a font's positioning rules (they're drawn at
the font's default spot, which suits Persian's occasional marks), scripts
that need full shaping (Devanagari, Bengali, Thai), and mirrored layouts
(widgets keep their places; set a label's `align="right"` for
right-to-left text).

![Shape Signal's title in Persian: سیگنال شکل in amber over the tagline, the بازی button, صدا with the volume slider, the hints toggle and the زبان: فارسی button](../../assets/ui/shape_signal_fa.jpg)

## The two rules

**Keys are the author's; text is the translator's.** Code and documents
name keys, and a translator needs only the CSV. **The CSV stays the source
of truth** — the editor edits those files, it doesn't hold a copy. A
language carries its font, so `ja` is a translation and the font that can
draw it.

Not here, and not planned: machine translation, plural rules, and
translating the editor's own interface.
