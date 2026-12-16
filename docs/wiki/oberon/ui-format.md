# The UI format

Game screens and HUDs are **UI documents**: `ui/<name>.ui.ron` or
`ui/<name>.ui.json` files in the project. Oberon's [UI editor](ui-editor.md)
makes them, but they belong to no single editor. This page is the
format's specification, written so you can make your own editor, a
converter from a design tool, or a generator script, and the game will
draw what it writes.

- **One model, two spellings.** A `.ui.json` file and a `.ui.ron` file
  hold exactly the same fields, and they convert into each other without
  losing anything. JSON is what most tools read and write. RON is what
  Oberon has always written, and it keeps comments.
- **Versioned.** Every file says `"format": "automata-ui"` and a
  `"version"`. This page describes **version 1**. The engine and Oberon
  refuse files from a newer version instead of drawing them wrong.
- **Room for your data.** Your tool keeps its own data (guides, locks,
  notes, links back to a design file) in `extensions`, on the document or
  on any node. The game ignores it, and Oberon writes it back unchanged
  on every save.
- **A JSON Schema.**
  [`docs/ui-format/automata-ui-1.schema.json`](../../ui-format/automata-ui-1.schema.json)
  describes every field, with its type, default and meaning. Editors such
  as VS Code use it to complete and check `.ui.json` files, because each
  file links to it with `$schema`.

```json
{
  "$schema": "https://raw.githubusercontent.com/x017/automata/main/docs/ui-format/automata-ui-1.schema.json",
  "format": "automata-ui",
  "version": 1,
  "hud": true,
  "nodes": [
    {
      "kind": "Column",
      "anchor": "top_left",
      "x": 28.0,
      "y": 24.0,
      "children": [
        {"kind": "Label", "name": "score", "text": "SCORE 0", "size": 22.0},
        {"kind": "Progress", "name": "lives", "text": "{value} / {max} lives", "value": 3.0, "max": 3.0}
      ]
    }
  ]
}
```

That file, saved as `ui/hud.ui.json`, is a working HUD. A script reaches
it with `ctx.ui.screen("hud").set("score", "SCORE 10")`, just as if it had
been made in Oberon.

A larger example, with a theme, an animation and extensions, is
[`docs/ui-format/example.ui.json`](../../ui-format/example.ui.json).
[`examples/oberon/shape_signal`](../../../examples/oberon/shape_signal)
uses both spellings: its results screen is `ui/results.ui.json`, and its
title screen and HUD are `.ui.ron` files.

## Files and names

| Rule | Detail |
|---|---|
| Where | Under the project's `ui/` folder. Subfolders are allowed. |
| Name | The path under `ui/` without the ending: `ui/hud.ui.json` is `"hud"`, `ui/menus/pause.ui.ron` is `"menus/pause"`. Scripts use this name. |
| Encoding | UTF-8. |
| Both spellings | If `ui/hud.ui.ron` and `ui/hud.ui.json` both exist, the game uses the `.ui.ron` file and logs a warning. Keep one. |
| Reloading | The game checks the files every half second while it runs. A save from any tool updates a game in Play. |

## The document

The top level is an object (in RON, a `( … )` struct). Every field can be
left out, and then it has the default shown here.

| Field | Type | Default | Meaning |
|---|---|---|---|
| `$schema` | string | — | JSON only: the schema's URL, for editors. Readers ignore it. |
| `format` | string | `"automata-ui"` | What the file is. Any other value is refused. |
| `version` | integer | `1` | The version of the format it's written in. Readers refuse a version newer than theirs. |
| `design_size` | `[w, h]` | `[1280, 720]` | The screen size it's laid out for. The game scales it to fit any screen. |
| `hud` | bool | `false` | A HUD: shown from the start, under every screen. Otherwise it's a screen, shown with `ctx.ui.screens.show(name)`. |
| `modal` | bool | `true` | As a screen: it takes the input, so what's under it doesn't react. |
| `pause` | bool | `false` | As a screen: `ctx.ui.screens.paused` is true while it's shown. |
| `escape` | bool | `true` | As a screen: Escape, or a gamepad's B, closes it. |
| `theme` | [theme](#the-theme) | `{}` | Colours and text this document changes from the engine's theme. |
| `nodes` | [node](#nodes)\[\] | `[]` | The top-level nodes, drawn in order, so later ones are on top. |
| `animations` | [animation](#animations)\[\] | `[]` | Animations that scripts can play. |
| `show_animation` | string | `""` | The animation that plays each time the screen shows. Empty: none. |
| `hide_animation` | string | `""` | The animation that plays as the screen hides. The screen stays up, taking no clicks, until it ends. |
| `extensions` | object | `{}` | [Other tools' data](#extensions). |

Units are **design units**: pixels at `design_size`. Colours are
`[r, g, b, a]`, sRGB, each 0 to 1.

## Nodes

A node is one widget or layout. Only `kind` is required. A field that
doesn't apply to the node's kind is ignored.

| `kind` | What it is |
|---|---|
| `Column` | A layout: its children top to bottom. |
| `Row` | A layout: its children left to right. |
| `Stack` | A layout: its children on top of each other. |
| `Label` | Text. |
| `Button` | A button with text. |
| `Toggle` | A checkbox with its text. |
| `Slider` | A horizontal slider. |
| `Progress` | A progress bar. |
| `Image` | A picture from the project. |
| `Space` | Empty room in a layout. |
| `Custom` | A box the game's script draws with `screen.on_draw(name, fn)`. It clicks like a button. |

Writers should use these spellings. Readers also accept lower case
(`"button"`).

| Field | Type | Default | Meaning |
|---|---|---|---|
| `kind` | string | — | One of the kinds above. |
| `name` | string | `""` | The name scripts use: `screen.set(name, value)`, `screen.clicked(name)`. Keep names unique in a document. |
| `text` | string | `""` | The text of a label, button or toggle. For a progress bar, its text, with `{value}`, `{max}` and `{percent}` filled in. For an image, its file, from the project folder. |
| `anchor` | string | `""` | Top-level nodes only: `top_left`, `top`, `top_right`, `left`, `center`, `right`, `bottom_left`, `bottom` or `bottom_right`. Empty: placed at `x, y` from the top left. |
| `x`, `y` | number | `0` | Top-level nodes: the position, or the margin from the anchor. |
| `width`, `height` | number or null | null | The size. Null means the kind's own size, or what its layout gives it. |
| `gap` | number | `10` | Layouts: the space between children. |
| `padding` | number | `0` | Layouts: the space inside the edges. |
| `columns` | integer | `0` | Rows: equal cells. 0: each child has its own width. |
| `panel` | bool | `false` | Layouts: draw a panel behind the children. |
| `title` | string | `""` | Columns and rows with a panel: the panel's title. |
| `size` | number or null | null | Text size. Null: the theme's. |
| `color` | colour or null | null | A label's text, a progress bar's fill, an image's tint or a panel's fill. Null: the theme's. |
| `align` | string | `"left"` | Labels: `left`, `center` or `right`. |
| `font` | string | `""` | Labels: a `.ttf` or `.otf` file in the project. Empty: the theme's font. |
| `value` | number | `0` | Sliders and progress bars: the value. Toggles: on when it isn't 0. |
| `min` | number | `0` | Sliders: the smallest value. |
| `max` | number | `1` | Sliders and progress bars: the largest value. |
| `step` | number | `0` | Sliders: values snap to this. 0: no snapping. |
| `enabled` | bool | `true` | When false, the node is dimmed and never clicks. |
| `visible` | bool | `true` | When false, the node isn't drawn. Scripts can show it with `set_visible`. |
| `fit` | string | `""` | Images: `stretch`, `contain`, `cover`, `slice` or `tile`. Empty: `stretch`, or `slice` when `slice` is set. |
| `region` | `[x, y, w, h]` or null | null | Images: the part of the file to show, in its pixels (a sprite sheet's cell). Null: all of it. |
| `slice` | number | `0` | Images: a nine-slice border in the file's pixels. The corners keep their size and the edges stretch. 0: none. |
| `children` | node\[\] | `[]` | Layouts: what's inside, in order. |
| `extensions` | object | `{}` | [Other tools' data](#extensions) for this node. |

How layouts size and place their children is defined by the engine's
layout code, and a test keeps the editor's copy of it in step with the
game's. To see exactly where things land, open the document in Oberon's UI
editor or run the game.

## The theme

Every field is optional, and a field that's left out (or null) keeps the
engine's value. Colours: `text`, `text_dim`, `panel`, `button`, `hover`,
`press`, `accent`, `on_accent`, `track`, `border` and `focus` (what each
one paints is in [Scripting](scripting.md#game-ui)). Text: `text_size` (a
number) and `font` (a `.ttf` or `.otf` file in the project).

## Animations

```json
{"name": "intro", "looping": false, "length": 0, "tracks": [
  {"target": "score", "property": "x", "keys": [
    {"time": 0.0, "value": -300.0, "ease": "out_back"},
    {"time": 0.6, "value": 0.0}
  ]}
]}
```

| Object | Field | Meaning |
|---|---|---|
| animation | `name` | What scripts call it: `screen.play("intro")`. Required. |
| | `looping` | It starts over when it ends. Default `false`. |
| | `length` | Seconds. 0, the default, means until the last key. |
| | `tracks` | What it moves. |
| track | `target` | The widget's `name`. Empty: the whole screen. |
| | `property` | `x` or `y` (an offset in design units), `scale` (1 is as laid out), `rotation` (degrees clockwise), `opacity` (0 to 1), `value` (a slider's or progress bar's) or `color`. Required. |
| | `keys` | Its keys, in time order. |
| key | `time` | Seconds from the animation's start. Required. |
| | `value` | A number, or a colour for `color` tracks. Required. |
| | `ease` | How the value moves on to the next key: `linear` (the default), `step`, `smooth`, or a Penner ease such as `in_sine`, `out_cubic`, `in_out_back` or `out_bounce` (the schema lists all 33). |

Animations run in real time, so they keep playing while the game is
paused.

## Extensions

`extensions` is an object on the document and on every node. Its keys
name tools and start with `x-`. What's inside each key is up to that tool:

```json
"extensions": {
  "x-studio": {"locked": true, "guides": [640, 360]},
  "x-figma-import": {"node_id": "12:345"}
}
```

| Promise | Detail |
|---|---|
| The game ignores it. | Nothing in `extensions` changes what's drawn. |
| Oberon keeps it. | Edits in Oberon's UI editor, `oberon ui convert` and the switch between RON and JSON all write every extension back unchanged. |
| Tools share the file. | Read the keys you know, and write back the ones you don't. |

Fields outside `extensions` that aren't in this specification are
**not** kept. The game ignores them, Oberon drops them when it saves, and
`oberon ui check` warns about them. Put your data in `extensions`.

In RON, extensions are a map: `extensions: {"x-studio": {"locked": true}}`.
JSON `null` is written as `None`.

## The two spellings

| JSON | RON |
|---|---|
| `{"kind": "Label", "text": "Hi"}` | `(kind: Label, text: "Hi")` |
| `"width": 300.0` | `width: Some(300.0)` |
| `"width": null`, or left out | `width: None`, or left out |
| `"design_size": [1280.0, 720.0]` | `design_size: (1280.0, 720.0)` |
| `"color": [1.0, 0.5, 0.0, 1.0]` | `color: Some((1.0, 0.5, 0.0, 1.0))` |
| `"extensions": {"x-a": [1, 2]}` | `extensions: {"x-a": [1, 2]}` |
| `"$schema": "…"` | (not written) |

RON files start with a comment naming the screen. When Oberon saves a
document, it writes the format, the version and the screen's settings,
then only the fields that differ from their defaults, so files stay short
and diff well. Your tool may write the defaults too: a reader can't tell
the difference.

## Checking and converting: `oberon ui`

```sh
oberon ui check                       # every document in the project's ui/
oberon ui check ui/hud.ui.json --json # one file, as JSON for tools
oberon ui convert ui/hud.ui.ron       # writes ui/hud.ui.json beside it
oberon ui convert ui/hud.ui.ron --replace          # …and deletes the .ui.ron
oberon ui convert ui/menu.ui.json --to ron --out -  # print it as RON
oberon ui schema > automata-ui.schema.json
```

`check` loads each document the way the game does. **Errors** stop the
document from loading:

- it isn't JSON or RON;
- a newer version or another format;
- an unknown kind;
- a `design_size` that isn't above 0.

**Warnings** point at things the game ignores or draws oddly:

- fields outside the specification;
- the same widget name used twice;
- anchors on nested nodes, or unknown anchors;
- tracks whose widget doesn't exist, unknown properties or eases, and keys
  out of time order;
- colours outside 0 to 1;
- images and fonts missing from the project;
- a `show_animation` that doesn't exist;
- a `.ui.json` hidden by a `.ui.ron` of the same name.

Each problem says where it is, like
`nodes[1].children[0].anchor`. `check` exits 1 when a document has errors.
With `--json` it prints one object for tools:

```json
{"protocol": "oberon-ui-check/1", "ok": true, "files": [
  {"file": "ui/hud.ui.json", "screen": "hud", "format": "json", "loads": true,
   "problems": [{"severity": "warning", "at": "nodes[0].colour", "message": "…"}]}
]}
```

## Writing a tool for it

- **Read:** parse the JSON, read the fields you know, and treat a missing
  field as its default. Refuse `version` values above the ones you
  support.
- **Write:** write `format` and `version` first. Keep `extensions`, and
  everything else you read and didn't change, as it was. Use your own
  `x-yourtool` key for your data.
- **Check:** run `oberon ui check` on what you write, or validate it
  against the schema. CI does both for every document in this repository
  (`scripts/check_ui_format.py`).
- **Preview:** put the file in a project's `ui/` folder while the game
  runs in Oberon's Play. It reloads within half a second.

Future versions will add fields, such as the shapes, styles and components
planned for Oberon's editor in 0.1.7. Every version that adds fields
raises `version`. An older Oberon or engine then refuses the file and says
to update, instead of drawing it without the new parts or dropping them on
save. Documents that don't use anything new keep version 1, so every
reader can still open them.
