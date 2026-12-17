# The UI editor

Game menus and HUDs can be laid out in Oberon instead of in code. Each
screen is a **UI document**, a `ui/<name>.ui.ron` file in the project (or
`ui/<name>.ui.json`: the [UI format](ui-format.md) is open, so other tools
can make screens too). You
compose it on a canvas from columns, rows, buttons, labels, toggles,
sliders, progress bars and images, and give it a theme. Like a design tool,
it has [frames and vector shapes](#frames-and-shapes) with
[styles](#styles) (gradients, borders, rounded corners, shadows),
[components](#components) you reuse with overrides, and zoom, multi-select,
snapping and align. You can also add
[custom widgets](#custom-widgets) that your script draws, and
[animations](#animations) that slide, fade, scale and recolour any of them,
and that [direct the scene](#scene-keys): move the camera between shots,
play sounds and entity clips. A document can be shown on the screen, on a
[panel in the 3D world, or over entities](#in-the-world-and-over-entities)
as nameplates and health bars.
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

For designing many screens side by side, [Oberon Studio](studio.md) (a
separate, Figma-style tool that comes with Oberon) edits the same files:
**Window ▸ Oberon Studio (UI Designer)**.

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
| **Toolbar** | **+ Add** a widget; the shape tools ▢ Frame, ■ Rect, ● Ellipse, ╱ Line, ▲ Path and T Text; **Align**; **Duplicate**, **Delete**, move **Up** / **Down** among its siblings; the **Preview** screen size, the **Text** language (when the project has string tables), and **Edit as Text** |
| **Widgets** (left) | The tree: **Screen** (the document itself), then every node. Click one to select it. Hidden ones are dimmed |
| **Canvas** (middle) | The screen as the game draws it, on the preview size: themes, anchors, styles, images and scaling included. Click a widget to select it; Shift-click adds or removes one, and dragging on empty canvas selects every widget the box touches. Drag a top-level one (or a frame's child) to move it, with the whole selection. It snaps to the screen's edges and middle and to other widgets' edges and middles, and guide lines show what it lines up with; hold Alt to move it freely. Drag one inside a column or row to change its place there; a line shows where it will land. Drag the square **handles** on a selected widget's corners to resize it (labels and toggles size themselves, so they have none). The wheel zooms about the pointer, and dragging with the middle or right button pans |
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
| ← → ↑ ↓ (Shift: by 10) | Nudge the selected top-level and frame widgets |
| Ctrl+A | Select the selected widget and all its siblings (with none selected, every top-level widget) |
| Ctrl+G | Group the selection in a frame |
| Ctrl+Alt+C / Ctrl+Alt+V | Copy / paste a style |
| Ctrl+= / Ctrl+- / Ctrl+0 | Zoom in / out / back to fit |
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
| **Frame** | A box whose children sit where you put them: see [Frames and shapes](#frames-and-shapes) | |
| **Rect**, **Ellipse** | A shape filling its box | (`set_visible`) |
| **Line**, **Path** | An open line, or a closed shape, through its **Points** | (`set_visible`) |
| **Instance** | A copy of a [component](#components) | (`set_visible`; its parts by `instance.part`) |

Every node has a **Name** (what scripts use), **Width** and **Height**
(empty means automatic, the same as leaving them out of a `ctx.ui` call),
**Visible**, and for buttons, toggles and sliders, **Enabled**.

Top-level nodes are placed on the screen with an **Anchor** (one of nine:
`top_left`, `top`, …, `center`, …, `bottom_right`) and a **Margin** from
it. With no anchor, **X** and **Y** are the top-left corner. Nodes inside a
layout go where the layout puts them. Columns and rows have a **Gap**
between children and **Padding** inside their edge. With **Panel** on they
draw a panel behind themselves, with an optional **Title**.

## Frames and shapes

A **Frame** is what a design tool calls one: a box, with its own style,
whose children aren't laid out in a flow but sit where you drag them,
anchored to the frame's edges or at X, Y from its corner. The toolbar's
shape tools put a new frame, shape or text on the screen, or inside the
selected frame. **Group in a frame** (Ctrl+G, or in **Align**) wraps the
selected top-level widgets in a frame that fits them, keeping where they
are.

**Rect** and **Ellipse** fill their box. **Line** and **Path** go
through their **Points**, typed as `x,y x,y …` in units from the box's
top-left corner. A line with no points runs across its box, and a path
needs three or more; it can be any shape, concave too.

**Align** lines up the selected widgets' left edges, middles, right
edges, tops or bottoms, or spaces three or more out evenly, across or
down.

## Styles

Every node has a **Style** section; a design tool's styles, drawn the
same way in the editor and in the game:

| Field | Is |
|---|---|
| **Fill** | Its colour (`#rrggbb` or `#rrggbbaa`). Empty: the kind's own |
| **Gradient** | Off, linear or radial, with an **Angle** (degrees: 180 is top to bottom) and **From** and **To** colours. The file can hold more stops |
| **Border**, **Border col.** | An edge inside the box, and its colour. A line's thickness and colour |
| **Radius** | Rounded corners: one number, or four (`4, 8, 0, 0`: top-left, top-right, bottom-right, bottom-left) |
| **Shadow** | On or off, with its **Offset** (`x, y`), **Soft** (blur), **Spread** and **Shadow col.** |
| **Opacity** | `0` to `1`; it fades everything inside too |
| **Blur** | Softens the edge |

A style on a button or progress bar replaces its box, keeping its hover
and press colours unless you give it a fill. **Copy style** and **Paste
style** (Ctrl+Alt+C, Ctrl+Alt+V) move a style to every selected widget.

## Components

A component is a widget you design once and use many times: a menu
button, a card, an inventory slot. Select a widget and click **Make
component**: it becomes a component of the document, and the widget an
**Instance** of it. The **Components** list (at the end of the
screen's settings) has every component, each with **Insert**.

Select an instance to change what it copies (**Copies**) and to
**override** its parts' text: each named text in the component has a
field, and an empty one keeps the component's. Change the component and
every instance follows. **Detach** turns an instance back into plain
widgets.

Scripts reach an instance's parts by `instance.part`, and a click
anywhere in it counts for the instance:

```python
title = ctx.ui.screen("title")
title.set("play.label", "Continue")
if title.clicked("play"): ...
```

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

### Scene keys

The **Property** menu also has properties of the game, so a menu's
animation can direct the scene around it:

| Property | Its keys | Does |
|---|---|---|
| `camera shot` | entity names | Moves the camera to that entity's view (its Camera's, or along its -Z). A curve ease glides there until the next key; `linear` cuts |
| `camera fov` | degrees | The camera's field of view |
| `sound play` | sound files | Plays the sound |
| `event emit` | names | `screen.fired(name)` is True in the next frame |
| `entity animation` | clip names | Plays the clip on the entity named in **Entity** |
| `entity visible` | `1` or `0` | Shows or hides that entity |

Name keys fire once, as the animation passes them. Put empty entities
where you want the camera to go, and a title's `intro` can fly over the
level, cut to the gate and ring a bell while the menu fades in.
[Starfall Title](#examples) does.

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

| **Show on** | Where the document is shown: see [In the world and over entities](#in-the-world-and-over-entities) |

`ctx.ui.screens.show(name)` uses the document's Modal, Pause and Escape
unless the call passes its own. Each document draws with its own theme and
design size, so a HUD and a menu can look different. Keyboard and gamepad
focus work on documents as on any [screen](scripting.md#keyboard-and-gamepad-focus).

## In the world and over entities

**Show on** (with **Screen** selected) moves a document off the screen:

- **a panel in the world**: a flat screen in the scene, on the entity
  named in **On entity** (or in the world), at its **Offset** and
  **Rotation**, **Width** metres wide, optionally turning to **Face
  camera**. Players click it with the mouse, from within **Reach**
  metres. Use it for a terminal, a shop sign, a scoreboard on a wall.
- **entities (follow)**: one copy over every entity named in
  **Entities** (`Enemy*` matches every name starting with Enemy) or
  having the attribute in **With attr.**, at its **Offset**, its design's
  **Pivot** on the entity, sized by **Scale**, hidden past **Hide past**
  metres. Use it for nameplates, health bars and "press E" prompts.

In both, a widget's **Bind** (in its properties) fills it from the
entity: an attribute's name (`health`) gives a progress bar its value or a
label its text, and `name` gives the entity's name. `screen.clicked_on(name)`
says whose copy was clicked:

```python
plates = ctx.ui.screen("lantern")         # follow: every entity with "flame"
lantern = plates.clicked_on("light")
if lantern:
    lantern.set("flame", 1.0)
```

Keyboard and gamepad reach them too, with `ctx.ui.keyboard_navigation =
True` (focus outside modal screens): Tab or the arrow keys (or the d-pad)
move the focus to their buttons, an arrow to the one nearest that way on
screen, and Enter (or A) presses. A world panel's buttons take the focus
only from within its **Reach**.

While you edit a scene, Oberon draws its placed documents in the scene
view where the game will show them: world panels in perspective on their
entities, follow documents over every matching entity, with the bound
values the entities have now. **View ▸ Show UI in Scene** turns that off.
Oberon looks for them in the project's `ui/` folder and picks up a
changed document within a second; the document open in the UI editor is
shown as you edit it.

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

`examples/oberon/starfall_title` is a title menu made of the game's own
scene. A gradient shade and a styled menu frame with two instances of a
`MenuButton` component sit over the live level; the `intro` animation
flies the camera from the sky to the gate, plays a sound and raises a
banner, and Play glides into the game. Nameplates with flame bars follow
every lantern, and a sign on the gate is a UI panel you click in the
world.

`examples/oberon/shape_signal` is a small game made this way. One of three
shapes lifts, and you pick it with the HUD's buttons (or 1, 2, 3) before it
drops. Its title screen, HUD and results screen are documents in its
`ui/` folder, each themed in the editor. `scripts/game.py` doesn't draw
anything: it only calls `set`, `clicked` and `changed` by name.

![Shape Signal playing: SCORE 0 at the top left, the time bar and a red "3 / 3 lives" bar at the top right, the lifted, glowing Tower between the Cube and the Slab, and the 1 Cube, 2 Tower and 3 Slab buttons along the bottom](../../assets/ui/shape_signal_hud.jpg)
