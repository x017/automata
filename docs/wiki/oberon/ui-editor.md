# The UI editor

Game menus and HUDs can be laid out in Oberon instead of in code. Each
screen is a **UI document**, a `ui/<name>.ui.ron` file in the project (or
`ui/<name>.ui.json`: the [UI format](ui-format.md) is open, so other tools
can make screens too). You
compose it on a canvas from columns, rows, buttons, labels, toggles,
sliders, progress bars and images, and give it a theme. You can also add
[custom widgets](#custom-widgets) that your script draws, and
[animations](#animations) that slide, fade, scale and recolour any of them.
Scripts don't draw the document. They fill it in and react to it by the
names you gave its widgets:

```python
def update(entity, ctx):
    hud = ctx.ui.screen("hud")              # ui/hud.ui.ron
    hud.set("score", f"SCORE {score}")      # a label's text
    hud.set("health", player_health)        # a progress bar's value
    if ctx.ui.screen("title").clicked("play"):
        ctx.ui.screens.hide("title")
```

The documents draw the same way in Play, under `run_scene` and in exported
games (an export copies the whole project, `ui/` included). The [script
side](scripting.md#ui-documents) is in Scripting.

![Oberon's UI editor: the widget tree of Shape Signal's title screen on the left, the screen drawn on a 1280×720 canvas in the middle with the Play button selected, and the button's name, text, size and state on the right](../../assets/ui/ui_editor.jpg)

## Making one

**File → New UI Screen…** (or **New UI Screen…** in the Files panel's `+`
menu) asks for a name and creates `ui/<name>.ui.ron` from a template:

- a name ending in `hud` gets a HUD: a score label and a health bar in
  the top-left corner;
- any other name gets a menu screen: a centred panel with a title and Play
  and Quit buttons.

Type a name ending in `.ui.json` (`menu.ui.json`) to make the document in
JSON instead. Oberon keeps each file in the spelling it has.

The screen's name is its path under `ui/` without `.ui.ron` / `.ui.json`:
`ui/hud.ui.ron` is `"hud"`, and `ui/menus/pause.ui.ron` is `"menus/pause"`.
Documents anywhere else aren't found by scripts.

Double-click a `.ui.ron` or `.ui.json` file in the Files panel to open it. UI documents
open as tabs next to your scripts, in the editor instead of as text.

## The editor

| Part | What it does |
|---|---|
| **Toolbar** | **+ Add** a widget, **Duplicate**, **Delete**, move **Up** / **Down** among its siblings, the **Preview** screen size, the **Text** language (when the project has string tables), and **Edit as Text** |
| **Widgets** (left) | The tree: **Screen** (the document itself), then every node. Click one to select it. Hidden ones are dimmed |
| **Canvas** (middle) | The screen as the game draws it, on the preview size: themes, anchors, images and scaling included. Click a widget to select it. Drag a top-level one to move it. Drag one inside a column or row to change its place there; a line shows where it will land. Drag the square **handles** on a selected widget's corners to resize it (labels and toggles size themselves, so they have none) |
| **Properties** (right) | The selected node's properties, or the screen's and its theme's when **Screen** is selected. Click a field, type, and press Enter (or click away). Under them is the line a script uses to reach the widget, like `ctx.ui.screen("title").clicked("play")` |
| **Status line** | The screen's name, how many nodes and names it has, unsaved changes, and names used twice |

**+ Add** puts the new widget inside the selected column, row or stack,
after the selected widget otherwise, or (with **Screen** selected) at the
top level, centred. A pasted or duplicated widget whose name is taken gets
a fresh one (`score_2`), since scripts need names to be unique.

**Preview** lays the screen out on 1280×720, 1920×1080, 800×600 or a
720×1280 portrait phone, so you can check it scales. The document's
**design size** (1280×720 unless you change it) is what it's laid out for.
Like [`ctx.ui.design_size`](scripting.md#scaling-to-any-screen), it scales
to fit any window.

**Text** appears when the project has [string tables](scripting.md#languages)
(`lang/*.csv`). Text that's a key of the tables, like `title.play`, is
shown on the canvas in the language you pick, or as the keys themselves.
That way you can check that a long German or a Japanese label still fits.
The document keeps the key, so the game shows it in the player's language.
Each language's `@font` draws on the canvas too.

![The UI editor showing Shape Signal's title in Japanese, with "Text 日本語" chosen in the toolbar and title.play in the Play button's Text property](../../assets/ui/ui_editor_ja.jpg)

### Keys

Click the canvas or the tree first.

| Keys | Action |
|---|---|
| Delete / Backspace | Delete the selected widget |
| Ctrl+D | Duplicate it |
| Ctrl+C / Ctrl+X / Ctrl+V | Copy / cut / paste widgets |
| ← → ↑ ↓ (Shift: by 10) | Move a top-level widget by its margin |
| Alt+↑ / Alt+↓ | Move it up / down among its siblings |
| Tab / Shift+Tab | Select the next / previous widget in the tree |
| Esc | Select the screen |
| Ctrl+Z / Ctrl+Y | Undo / redo |
| Ctrl+S | Save |

Every change is one undo step. The file is the document, so the unsaved
dot, **Save All**, reloading after an outside change, and *save before
Play* work as they do for scripts. **Edit as Text** shows the file in the
code editor. **Back to the Editor** returns. If the text stops being a
valid document, the editor says why, with a **Fix it as Text** button.

## Nodes

| Kind | Is | A script's `set(name, value)` gives it |
|---|---|---|
| **Column** | Children top to bottom | (`set_visible` hides it with its children) |
| **Row** | Children side by side; **Columns** makes them equal | |
| **Stack** | Children on top of each other | |
| **Label** | Text. **Align**, **Colour**, **Font** | Its text |
| **Button** | `clicked(name)` is True after a click | Its text |
| **Toggle** | A check box with text | On or off (`get` reads it) |
| **Slider** | **Min**, **Max**, **Step** | Its value (`get` reads it) |
| **Progress** | A bar filled to value / max. Its **Text** can use `{value}`, `{max}` and `{percent}` | Its value |
| **Image** | An image file. **Fit**, **Region**, **Slice** and **Tint**: see [Images](#images) | Its file |
| **Space** | Room between widgets | |
| **Custom** | A box your script draws: see [Custom widgets](#custom-widgets) | Its `value` (anything) |

Every node has a **Name** (what scripts use), **Width** and **Height**
(empty means automatic, the same as leaving them out of a `ctx.ui` call),
**Visible**, and for buttons, toggles and sliders, **Enabled**.

Top-level nodes are placed on the screen with an **Anchor** (one of nine:
`top_left`, `top`, …, `center`, …, `bottom_right`) and a **Margin** from
it. With no anchor, **X** and **Y** are the top-left corner. Nodes inside a
layout go where the layout puts them. Columns and rows have a **Gap**
between children and **Padding** inside their edge. With **Panel** on they
draw a panel behind themselves, with an optional **Title**.

## Images

Select an Image widget and click **Picture** to pick from the project's
`.png` and `.jpg` files. The canvas shows the picture itself, fitted the way
the game will fit it. Its other properties:

| Property | What it does |
|---|---|
| **Fit** | `stretch` (the default) fills the box. `contain` fits inside it, keeping the picture's shape. `cover` fills it, keeping the shape, and cuts what sticks out. `slice` is a nine-slice: the corners keep their size and the edges stretch, so one small frame makes panels and buttons of any size. `tile` repeats the picture at its own size |
| **Slice** | The nine-slice border, in the picture's pixels (`8` keeps 8 px at each corner). Setting it alone also means `slice` |
| **Region** | Only part of the file: `x, y, w, h` in its pixels, like one cell of a sprite sheet. Empty: all of it |
| **Tint** | A colour that multiplies the picture's (`#ffffff`, the default, leaves it alone). Animate it with a `color` track |

With no **Width** and **Height** an image is its own size: 1 pixel of the
picture is 1 UI unit. Scripts change the file with `set(name, "ui/other.png")`.

## Custom widgets

A **Custom** widget is a box in the layout that your script draws on each
frame: a radar, a minimap, a gauge, a graph. Give it a **Name** and a size.
The canvas shows its outline and the call a script makes, and then:

```python
def draw_gauge(c):                      # c: a UiCanvas the widget's size
    x, y = c.center
    c.arc(x, y, 40, -120, 120, (0.2, 0.2, 0.2, 1), width=8)
    c.arc(x, y, 40, -120, -120 + 240 * c.value, c.color, width=8)
    c.text(f"{c.value:.0%}", x, y - 9, align="center")

def start(entity, ctx):
    ctx.ui.screen("hud").on_draw("speed", draw_gauge)

def update(entity, ctx):
    ctx.ui.screen("hud").set("speed", entity.attributes["speed"] / 20)
```

The canvas draws from the widget's top-left, in UI units: `rect`,
`rounded_rect`, `circle`, `arc`, `line`, `polyline`, `polygon`, `image` and
`text`. What's drawn outside the box is cut off. `c.value` is what `set`
gave it, `c.color` its **Colour** (the theme's accent by default), and
`c.hovered` / `c.clicked` work like a button's. It moves, scales and fades
with the document's animations like any widget. See
[`ctx.ui.canvas`](scripting.md#drawing-your-own-widgets) for the full list.

## Animations

The **Animation** section, under the selected widget's properties, makes
named animations of the document. Each moves widgets with **tracks**, one
property of one widget over time, and each track has **keys**: at this time
the property is this value, easing on to the next key.

| Property | Means |
|---|---|
| `x`, `y` | Units right and down from where the layout puts it |
| `scale` | Its size, about its middle (`1` is normal) |
| `rotation` | Degrees, clockwise. The canvas doesn't turn widgets, the game does |
| `opacity` | `0` (gone, and it takes no clicks) to `1` |
| `value` | A progress bar's, slider's or Custom widget's value |
| `color` | Its colour (`#rrggbb`), or an image's tint |

To make one:

1. Click **+ New animation**. It's called `anim` (then `anim2`…); type a
   better **Name**, since scripts play it by name.
2. Select a widget in the tree, or **Screen** to animate the whole screen.
   Animated widgets need a name.
3. Pick a **Property** and an **Ease** (`linear`, or `in_`, `out_` and
   `in_out_` versions of `quad`, `cubic`, `quart`, `quint`, `sine`, `expo`,
   `circ`, `back`, `elastic` and `bounce`: the
   [easings.net](https://easings.net) curves).
4. Set the playhead by clicking the timeline bar or typing a time, then
   type the value in the **At …s** field. That adds a key, or changes the
   one at that time. Each key is listed under **Keys** with a ✕ to delete it.
5. **▶ Play** previews it on the canvas, and so does dragging the playhead
   with **Preview** on.

**Loops** makes it start over when it ends. **Length** is how long one
play takes; empty means until the last key. **On show** plays it whenever
`ctx.ui.screens.show` shows the screen; **On hide** plays it before
`screens.hide` takes the screen away. Every change is an undo step, and
renaming or deleting an animation updates On show and On hide.

Scripts play them by name, in real time, so they still move while the game
is paused:

```python
hud = ctx.ui.screen("hud")
hud.play("coin_pop")                     # from the start
if not hud.playing("intro"): ...
hud.stop("pulse")                        # puts what it moved back
hud.animate("health", "value", 0.4)      # a one-off tween, no keys needed
```

## Screens, HUDs and themes

Select **Screen** in the tree for the document's own settings:

| Setting | What it does |
|---|---|
| **HUD** | Shown from the start, under every screen, until a script sets `ctx.ui.screen("hud").visible = False`. Without it the document is a screen, shown with `ctx.ui.screens.show(name)` |
| **Modal** | As a screen, it takes the input; what's under it doesn't react |
| **Pause** | As a screen, `ctx.ui.screens.paused` is True while it's shown |
| **Escape** | As a screen, Escape (or a gamepad's B) closes it |
| **Design W / H** | The size it's laid out for |
| **Theme** | Text size, font, and the eleven [theme colours](scripting.md#game-ui). Empty means the default; type `#rrggbb` (or `#rrggbbaa`) to change one |
| **Animation** | The screen's animations; with **Screen** selected, keys move the whole screen (a menu that slides in, say) |

`ctx.ui.screens.show(name)` uses the document's Modal, Pause and Escape
unless the call passes its own. Each document draws with its own theme and
design size, so a HUD and a menu can look different. Keyboard and gamepad
focus work on documents as on any [screen](scripting.md#keyboard-and-gamepad-focus).

## The file

A document is plain RON (or JSON, for a `.ui.json` file: the same fields,
specified in [The UI format](ui-format.md)). Oberon writes the format and
its version and the screen's settings, then only the theme colours and node
fields that differ from the defaults, so the files stay short and diff
well:

```ron
// A UI screen made in Oberon's UI editor. Scripts reach its widgets by
// name: ctx.ui.screen("hud").set("score", 10)
(
    format: "automata-ui",
    version: 1,
    design_size: (1280.0, 720.0),
    hud: true,
    modal: false,
    pause: false,
    escape: true,
    theme: (accent: Some((0.3, 0.85, 0.75, 1.0))),
    nodes: [
        (
            kind: Column,
            anchor: "top_left",
            x: 28.0,
            y: 24.0,
            children: [
                (kind: Label, name: "score", text: "SCORE 0", size: Some(22.0)),
                (kind: Progress, name: "lives", text: "{value} / {max} lives", value: 3.0, max: 3.0),
                (kind: Image, name: "frame", text: "ui/panel.png", width: Some(200.0), height: Some(60.0), slice: 8.0),
                (kind: Custom, name: "radar", width: Some(200.0), height: Some(200.0)),
            ],
        ),
    ],
    animations: [
        (
            name: "intro",
            tracks: [
                (target: "score", property: "x", keys: [
                    (time: 0.0, value: -300.0, ease: "out_back"),
                    (time: 0.6, value: 0.0),
                ]),
            ],
        ),
    ],
    show_animation: "intro",
)
```

A key's `ease` is how it moves on to the next key; linear ones aren't
written. A `color` key's value is `(r, g, b, a)`, and a track with
`target: ""` moves the whole screen.

The game reads the files directly and checks them for changes every half
second, so saving in Oberon updates a game in Play straight away. A
document with a mistake (`kind: Buton`) is reported once in the Console,
with a suggestion, and the other documents keep drawing.

`oberon ui convert ui/hud.ui.ron` writes the same document as
`ui/hud.ui.json`, and `oberon ui check` finds mistakes in every document
without running the game. Other tools' data in a document's `extensions`
is kept through every edit and save here. See [The UI format](ui-format.md).

## Examples

`examples/oberon/control_room` shows images, custom widgets and
animations. Its scanner panel is a nine-sliced frame image behind a Custom
`radar` widget that the script draws. The panel slides in with the
document's `intro` animation, and a looping `pulse` flashes an alert when
contacts appear.

`examples/oberon/shape_signal` is a small game made this way. One of three
shapes lifts, and you pick it with the HUD's buttons (or 1, 2, 3) before it
drops. Its title screen, HUD and results screen are documents in its
`ui/` folder, each themed in the editor. `scripts/game.py` doesn't draw
anything: it only calls `set`, `clicked` and `changed` by name.

![Shape Signal playing: SCORE 0 at the top left, the time bar and a red "3 / 3 lives" bar at the top right, the lifted, glowing Tower between the Cube and the Slab, and the 1 Cube, 2 Tower and 3 Slab buttons along the bottom](../../assets/ui/shape_signal_hud.jpg)
