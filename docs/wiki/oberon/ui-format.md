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
  `"version"`. This page describes **versions 1 and 2**. Version 2 adds
  [vector shapes and styles](#styles), [frames](#frames),
  [components](#components-and-instances), [placement in the world and
  over entities](#placement) and [scene tracks](#scene-tracks); every
  field it adds is marked *v2* below. The engine and Oberon refuse files
  from a newer version instead of drawing them wrong.
- **Room for your data.** Your tool keeps its own data (guides, locks,
  notes, links back to a design file) in `extensions`, on the document or
  on any node. The game ignores it, and Oberon writes it back unchanged
  on every save.
- **A JSON Schema.**
  [`docs/ui-format/automata-ui-2.schema.json`](../../ui-format/automata-ui-2.schema.json)
  describes every field, with its type, default and meaning
  ([`automata-ui-1.schema.json`](../../ui-format/automata-ui-1.schema.json)
  is version 1 alone). Editors such as VS Code use it to complete and
  check `.ui.json` files, because each file links to it with `$schema`.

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
[`docs/ui-format/example-v2.ui.json`](../../ui-format/example-v2.ui.json)
is a version 2 title menu: a gradient, a frame, styled buttons from one
component, and an intro that flies the camera between two shots.
[`examples/oberon/starfall_title`](../../../examples/oberon/starfall_title)
uses all of version 2 in a running game: that menu over the live scene,
nameplates that follow the lanterns, and a sign on the gate you click in
the 3D world.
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
| `components` | [component](#components-and-instances)\[\] | `[]` | *v2.* Reusable pieces that `Instance` nodes copy. |
| `placement` | [placement](#placement) or null | null | *v2.* Where it's shown: on the screen (null), on a panel in the world, or over entities. |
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
| `Frame` | *v2.* A box whose children sit where they say inside it (anchored, or at `x, y` from its corner), like a frame in a design tool. Default size 320 × 200. |
| `Rect` | *v2.* A rectangle, its corners rounded by its style. |
| `Ellipse` | *v2.* An ellipse filling its box. |
| `Line` | *v2.* An open line through its `points` (none: across its box). |
| `Path` | *v2.* A closed shape through its `points`; it may be concave. |
| `Instance` | *v2.* A copy of a [component](#components-and-instances). |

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
| `style` | [style](#styles) or null | null | *v2.* Fill or gradient, border, corners, shadow, opacity and blur. Any node can have one. |
| `points` | `[[x, y], …]` | `[]` | *v2.* `Line` and `Path`: the points, in design units from the node's top-left corner. |
| `component` | string | `""` | *v2.* `Instance`: the name of the component it copies. |
| `overrides` | object | `{}` | *v2.* `Instance`: changes to the component's nodes, by node name (`""` is the component's root): `{"title": {"text": "Hello"}}`. |
| `bind` | string | `""` | *v2.* In a document [placed](#placement) in the world or over entities: the entity attribute that gives this widget its value (`"health"`), or `"name"` for the entity's name. |
| `children` | node\[\] | `[]` | Layouts and frames: what's inside, in order. |
| `extensions` | object | `{}` | [Other tools' data](#extensions) for this node. |

How layouts size and place their children is defined by the engine's
layout code, and a test keeps the editor's copy of it in step with the
game's. To see exactly where things land, open the document in Oberon's UI
editor or run the game.

## Styles

*Version 2.* A `style` paints a node the way a design tool does. Every
field is optional:

```json
"style": {
  "fill": [0.08, 0.08, 0.12, 0.8],
  "gradient": {"kind": "linear", "angle": 90, "stops": [
    {"position": 0, "color": [1, 0.3, 0.5, 1]},
    {"position": 1, "color": [0.3, 0.4, 1, 1]}]},
  "border": 1, "border_color": [1, 1, 1, 0.15],
  "radius": 12, "radii": [12, 12, 0, 0],
  "shadow": {"x": 0, "y": 6, "blur": 16, "spread": 0, "color": [0, 0, 0, 0.5]},
  "opacity": 0.9, "blur": 0
}
```

| Field | Default | Meaning |
|---|---|---|
| `fill` | null | A colour. Null: the kind's own (shapes: the theme's accent, lines: its text colour; buttons and progress bars keep theirs, so hover and press still show). |
| `gradient` | null | Replaces the fill. `kind` is `linear` or `radial`; `angle` is in degrees as in CSS (180, the default, runs top to bottom; 90, left to right); `stops` are two or more `{position, color}`. |
| `border`, `border_color` | `0`, the theme's border | An edge inside the box, this many units thick. For a `Line`, its thickness and colour. |
| `radius` | `0` | Rounds every corner. |
| `radii` | null | Rounds each corner: top-left, top-right, bottom-right, bottom-left. Wins over `radius`. |
| `shadow` | null | A drop shadow: offset `x`, `y`, `blur`, `spread`, `color`. |
| `opacity` | `1` | Fades the node **and everything inside it** (it multiplies down the tree, and with animations' `opacity`). |
| `blur` | `0` | Softens the shape's edge over this many units. |

On a layout, frame or widget, the style is drawn behind it. On a button
or progress bar it replaces the box, and the bar's fill follows the
corners.

## Frames

*Version 2.* A `Frame` is a box. Its children aren't laid out in a row
or column: each sits on its own, with its `anchor` (now relative to the
frame) or at `x, y` from the frame's corner, as top-level nodes do on the
screen. Frames go anywhere: on the screen, inside a column (which gives
them a slot), inside other frames.

## Components and instances

*Version 2.* A component is a piece of UI you reuse: a fancy button, a
card, an inventory slot. It lives in the document's `components`, and
`Instance` nodes copy it:

```json
"components": [{"name": "MenuButton", "node": {"kind": "Stack", "height": 56,
  "style": {"radius": 12, "fill": [0.08, 0.08, 0.12, 0.8]},
  "children": [{"kind": "Button", "name": "label", "text": "Button"}]}}],
"nodes": [{"kind": "Column", "children": [
  {"kind": "Instance", "name": "play", "component": "MenuButton",
   "overrides": {"label": {"text": "Play"}}},
  {"kind": "Instance", "name": "quit", "component": "MenuButton",
   "overrides": {"label": {"text": "Quit"}, "": {"style": {"radius": 4}}}}]}]
```

| Rule | Detail |
|---|---|
| What's copied | The component's `node`, with the instance's `name`, `anchor`, `x`, `y`, `visible`, and its `width`, `height` and `style` when set. |
| Overrides | By the name of a node in the component (`""`: its root). Each may change `text`, `color`, `value`, `visible`, `enabled` and `style`. |
| Names | Named nodes inside are renamed `<instance>.<name>`, so scripts reach them: `screen.set("play.label", "Go")`. A click inside an instance also clicks the instance: `screen.clicked("play")`. |
| Nesting | Components may hold instances of others, up to 8 deep. One that holds itself is drawn only that far. |
| Missing | An instance of a component the document doesn't have draws nothing (and `oberon ui check` says so). |

## Placement

*Version 2.* `placement` says where the document is shown. Without one,
it's on the screen like any other.

| Field | Default | Meaning |
|---|---|---|
| `mode` | `"screen"` | `screen`, `world` (a flat panel in the scene, clicked with the mouse) or `follow` (over entities: nameplates, health bars, prompts). |
| `entity` | `""` | World: the entity the panel sits on (empty: at `offset` in the world). Follow: the entities followed, by name; `*` and `?` match any letters (`"Enemy*"`). |
| `attribute` | `""` | Follow: only entities with this attribute (every entity with it, when `entity` is empty). |
| `offset` | `[0, 0, 0]` | Where, in metres from the entity (or the world's origin). |
| `rotation` | `[0, 0, 0]` | World: the panel's turn in degrees (x, y, z), added to its entity's. At 0 it faces +Z. |
| `width` | `0` | World: the panel's width in metres; its height follows the design size. 0: 2 m. |
| `billboard` | `false` | World: it turns to face the camera. |
| `reach` | `0` | World: it takes clicks only from this close, in metres. Follow: it's hidden farther away. 0: no limit. |
| `scale` | `1` | Follow: its size, times what a 1280 × 720 design would get on this screen. |
| `pivot` | `[0.5, 1]` | Follow: the point of the design that sits on the entity, as fractions of `design_size` (the default is the bottom middle). |

A placed document is shown like any other: a HUD (`hud: true`) from the
start, a screen while it's shown. It's drawn under the screens and HUDs
on the screen.

- **Follow:** one copy per entity, drawn over it, nearer ones on top.
  Widgets with a `bind` show that entity's attribute (or name), and
  `screen.clicked_on(name)` says whose copy was clicked.
- **World:** the panel is drawn in perspective over the scene, and the
  mouse clicks it where it is. It isn't drawn while the camera sees its
  back, and isn't drawn at all once any corner goes behind the camera.
  Keyboard and gamepad focus skip it.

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

### Scene tracks

*Version 2.* A track whose `target` starts with `@` acts on the game
instead of a widget, so a menu's animation can direct the scene around
it:

| `target` | `property` | Keys are | What a key does |
|---|---|---|---|
| `@camera` | `shot` | entity names | Moves the scene's camera to that entity's view: its Camera's, or looking along its -Z. A key with a curve ease (`smooth`, `in_out_cubic`…) glides there until the track's next key (the last key: over a second); others cut. |
| `@camera` | `fov` | numbers | The camera's field of view, in degrees, as it moves between keys. |
| `@sound` | `play` | sound files | Plays the sound once. |
| `@event` | `emit` | names | Fires the event: `screen.fired(name)` is true in the next frame, and it's published on the channel `ui:<name>`. |
| `@entity/<name>` | `animation` | clip names | Plays that clip on the entity. |
| `@entity/<name>` | `visible` | numbers | Shows (above 0.5) or hides the entity. |

Name keys (`shot`, `play`, `emit`, `animation`) fire once, as the
animation passes them; they're strings in the file: `{"time": 0.5,
"value": "ShotGate"}`.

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
oberon ui schema > automata-ui.schema.json       # version 2's
oberon ui schema --v1 > automata-ui-1.schema.json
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
- text that won't read on what's behind it: the theme's text on its panels,
  buttons and accent, and a label's own colour on the panel behind it, under
  WCAG's 4.5:1 (or 3:1 for text 24 units and up). Text over the game world
  isn't judged — the scene decides what it sits on, so give it a panel or an
  outline;
- images and fonts missing from the project;
- a `show_animation` that doesn't exist;
- a `.ui.json` hidden by a `.ui.ron` of the same name;
- *v2:* version 2 fields in a file that says version 1; instances of
  missing components, components without names or holding themselves,
  overrides of nodes a component doesn't have; paths with fewer than
  three points; gradients with fewer than two stops; unknown placements,
  world panels without a width, follow documents that follow nothing; and
  scene tracks that don't exist or whose keys are the wrong type.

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

Every version that adds fields raises `version`; version 2 (Oberon
0.1.7) added the ones marked *v2*. An older Oberon or engine refuses a
newer file and says to update, instead of drawing it without the new
parts or dropping them on save. Oberon writes version 1 when a document
uses nothing from version 2, so every reader can still open it. Do the
same in your tool: write the lowest version that holds what you wrote.
