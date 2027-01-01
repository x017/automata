# Oberon Studio

**Oberon Studio** is a design tool for your game's menus and HUDs, laid out
like Figma: layers on the left, an infinite canvas with a floating toolbar
in the middle, and **Design** and **Game** tabs on the right. It's a
separate program that comes with Oberon (`oberon-studio`). It draws
everything with the game's own UI code, so what you design is what the game
shows, and it works offline.

It works on the same files as Oberon's [UI editor](ui-editor.md): the
project's `ui/` folder, in the [universal UI format](ui-format.md). Use
whichever you like, or both at once. Each picks up the other's saved
changes within a second.

![Oberon Studio with Starfall Title open: the layers of four screens on the left, the title screen selected on the canvas, and its design size and widget theme on the right](../../assets/ui/studio.png)

## Opening it

- From Oberon: **Window ▸ Oberon Studio (UI Designer)** opens the project
  you're editing.
- From a terminal: `oberon studio` in a project folder, or
  `oberon studio path/to/project` (`oberon-studio` works too).
- From the desktop: the installers add an **Oberon Studio** menu entry
  (Linux) or Start menu shortcut (Windows) next to Oberon's.

A UI document can be passed instead of a folder (`oberon studio
ui/title.ui.json`). Studio opens the project around it.

## The file is your `ui/` folder

Studio treats the project's `ui/` folder as one design file:

| Studio | On disk |
|---|---|
| A **frame** on the canvas | A screen: `ui/<name>.ui.json` (or `.ui.ron`, kept in its spelling) |
| The **Screens** page | The screens directly in `ui/` |
| Any other **page** | A subfolder: page `menus` holds `ui/menus/*.ui.json`, which scripts call `"menus/pause"` |
| A frame's place on the canvas | `extensions.studio` in its file, which the game ignores |
| **Loose layers** (shapes drawn outside every frame) | `.oberon/studio/<page>.scratch.ui.json`, never loaded by the game |

**Changes save by themselves** about half a second after you stop. The
title bar shows a dot while something is unsaved, and **Ctrl+S** saves at
once. Closing the window saves too. Files changed elsewhere (in Oberon, in
a text editor, by git) reload within a second.

Opening a project changes nothing. Frames that have never been moved are
laid out in a row, and only frames you move get a position written to
their file.

A deleted screen, or the old file of a renamed one, goes to
`.oberon/studio/trash/` instead of disappearing. After a rename, Studio
reminds you of the name scripts use now (`ctx.ui.screen("<name>")`).

## Tools

| Tool | Key | What it does |
|---|---|---|
| Move | V | Select, move and resize |
| Hand | H, or hold Space | Pan the canvas |
| Frame | F or A | Drag on empty canvas to make a new screen; inside a frame, to make a frame layer |
| Rectangle, Ellipse, Line | R, O, L | Vector shapes (Shift keeps squares, circles and 45° lines) |
| Pen | P | Click points for a path; Enter, a double-click or a click on the first point ends it |
| Text | T | Click to add a label and type |
| Button | B | Add a button widget |

After drawing, the tool goes back to Move, as in Figma. New frames are
white, shapes light grey, lines get a 2 px black stroke, and text is black
on light backgrounds. New widgets get a free name (`button`,
`button_2`…), because scripts find widgets by name.

## Selecting and editing

- **A click** selects a top-level layer, or a sibling of what's selected.
  **Double-click** goes one level deeper, or edits a text. **Ctrl+click**
  selects the deepest layer under the pointer. **Esc** selects the parent.
  **Shift+click** adds to the selection, and dragging on empty canvas
  selects every layer the box touches.
- **Drag** to move, with snapping to edges, centres and other layers, and
  red guides and distances. **Alt+drag** moves a copy. Drag the handles to
  resize.
- **Right-click** opens the context menu: copy and paste, z-order, group,
  auto layout, components, show/hide, lock and rename.
- The **layers panel** shows every page's frames and layers, top layer
  first. Drag rows to reorder or re-parent them. Click the eye to hide a
  layer and the lock to lock it. Double-click a row to rename it.

## The Design tab

What it shows depends on the selection:

- **A frame (screen):** a size preset (HD 1280×720, Full HD, phone…), its
  position on the canvas, and its **design size**, which the game scales to
  fit any window. Below that is the screen's **widget theme**: text,
  panel, button, accent, focus and other colours, plus the text size.
- **Any layer:** align buttons, **Position** (X, Y and **constraints**,
  meaning which edges it keeps its distance to when the screen changes
  size), **Layout** (width and height, empty means hug the content, and
  **auto layout** as a column, row or stack with gap and padding),
  **Appearance** (opacity, corner radius), **Fill** (solid or gradient),
  **Stroke**, and **Effects** (shadow, blur).
- **Text, images and bars** add their own sections: the text, size, font
  and alignment; the image file, fit and nine-slice; a bar's value range.
  **Font size** shows the text's size (the theme's, greyed in the tooltip,
  until you give it its own): type a number, drag the **Aa** left and right,
  or pick from the list beside it (8 to 96, or **Theme size** to go back).
  **Ctrl+Shift+.** and **Ctrl+Shift+,** make the selected text one bigger or
  smaller.
- **An instance** of a component shows the component, **Detach** and
  **Reset**, and the texts you can change in this copy.

## Components

**Ctrl+Alt+K** turns the selection into a component of its screen, and
the original becomes its first instance. The **Assets** tab lists every
component on the page, with a preview and a search box. Drag one onto a
frame to place an instance. When it comes from another screen, the
component is copied into that screen, since components live in their
document. **Go to main component** and **Detach instance** are on the
context menu, and **Ctrl+Alt+B** detaches too.

## The Game tab

This is where the design meets the game:

- **Widget:** its name, whether it starts shown and enabled, a **bind**
  (in a document over entities: the entity attribute it shows, like
  `health`), and the line of script that reaches it. For a widget inside an
  instance, that's the `<instance>.<widget>` name the game uses. Click
  **Copy** to copy the line.
- **Screen:** whether it's a **screen** that scripts show and hide, or a
  **HUD** that's always there. Also whether it's modal, pauses the game,
  or closes with Escape / Back, plus the animations it plays when shown and
  hidden.
- **Shown on:** **the screen**, **in the world** (a panel on an entity,
  with width, reach and billboard settings), or **over entities**
  (nameplates and health bars on every entity with an attribute, with
  offset, scale and pivot). These are the same
  [placements](ui-editor.md#in-the-world-and-over-entities) Oberon's UI
  editor makes.
- **Open in Oberon to play it live:** opens the project in Oberon. Press
  Play there and screens you change in Studio update in the running game
  within a second. **Play game** in the top bar starts the game on its own
  (`oberon run`) with the screens as they're saved.

## Keys

On macOS, use Cmd for Ctrl.

| Keys | Action |
|---|---|
| Ctrl+Z / Ctrl+Shift+Z or Ctrl+Y | Undo / redo (each page has its own history) |
| Ctrl+C / Ctrl+X / Ctrl+V | Copy / cut / paste |
| Ctrl+D | Duplicate |
| Delete / Backspace | Delete |
| Ctrl+A | Select all |
| Ctrl+G / Ctrl+Shift+G | Group / ungroup |
| Shift+A | Add auto layout |
| Ctrl+Alt+K / Ctrl+Alt+B | Make a component / detach an instance |
| Ctrl+] / Ctrl+[ (with Shift: to the front / back) | Bring forward / send backward |
| Ctrl+Shift+H / Ctrl+Shift+L | Show or hide / lock or unlock |
| Ctrl+R or F2 | Rename |
| Alt+A, H, D / Alt+W, V, S | Align left, centre, right / top, middle, bottom |
| ← → ↑ ↓ (Shift: by 10) | Nudge |
| Enter / Shift+Enter, Tab / Shift+Tab | Select children / parent, next / previous sibling |
| Shift+1 / Shift+2 / Shift+0 | Zoom to fit / to the selection / to 100% |
| Ctrl+wheel, pinch, Ctrl+= / Ctrl+- | Zoom |
| Wheel, Space+drag, middle-drag | Pan |
| Ctrl+\\ | Hide or show the panels |
| Ctrl+Shift+. / Ctrl+Shift+, | Selected text one size bigger / smaller |
| Ctrl+Alt+= / Ctrl+Alt+- / Ctrl+Alt+0 | Studio's own interface (panels, menus, their text) bigger / smaller / back to 100%. Also in the main menu; Studio remembers it |
| Ctrl+S | Save now |

## For tools and CI

`oberon-studio --screenshot out.png [--size 1440x900] [FOLDER]` draws the
window into a PNG without opening one, and writes nothing to the project.
`--version` prints the version.

## Still to come

Studio is shipping in phases. Already in this first phase: design, the
game settings above, and the shared files. Next, roughly in this order:

- a **Prototype** tab: links between frames ("on click, open screen…")
  and other no-code actions (play an animation, fire an event, set a
  setting);
- a **live link** to Play in Oberon: click a menu in the running game to
  select it in Studio;
- the **real game scene** behind frames (a camera shot), with world panels
  and entity UIs previewed on their entities;
- **variants**, colour and text **styles**, and **variables**;
- editing **animations and scene keys** in Studio (Oberon's UI editor has
  them now).
