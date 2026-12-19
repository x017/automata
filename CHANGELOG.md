# Changelog

## How versions count

Versions are `x.y.z`.

- **Every huge feature adds one to `z`**: a new engine system the size of a
  [roadmap](ROADMAP.md) track, such as multiplayer or world streaming.
  Fixes and small additions don't get a version of their own. They come
  out with the next one.
- **Every 10 `z`s, `y` goes up by one and `z` starts again at 0**. So
  0.1.9 is followed by 0.2.0, not 0.1.10.
- **Every 10 `y`s, `x` goes up by one and `y` starts again at 0**. So
  0.9.9 is followed by 1.0.0. `x` stays 0 until then.
- **Fixes come out as releases too, from 0.1.1 on.** A batch of fixes
  adds one to `z`, so one version doesn't stand for many different builds
  (0.1.0 did, and that hid stale templates and engines).

Every part of the engine also says exactly which build it is, as
`0.1.1 (built 2026-12-12 19:24 UTC, source ce47aabd)`: when its code was
committed and a hash of the engine sources. See "Every part says which
build it is" under 0.1.1.

The version is set once, in `[workspace.package]` in `Cargo.toml`. Every
crate and the Python wheel (`automata-engine`) take it from there.

## 0.1.9: Oberon Studio, a UI designer laid out like Figma

**Oberon Studio** is a new program that comes with Oberon: a design tool
for game menus and HUDs, laid out like Figma and drawn in Oberon's
colours. It draws screens with the game's own UI code, so a design looks
the way the game will show it, and it works offline. It's the first phase
of a larger plan (see `NEXT_PLANS.md` #15). Oberon's own UI editor is
unchanged, and both work on the same files. Nothing here changes the UI
format.

- **The project's `ui/` folder is one design file.** Every screen is a
  frame on an infinite canvas, and every subfolder of `ui/` is a page.
  Frames keep their place in `extensions.studio`, which the game ignores.
  Shapes drawn outside every frame stay in
  `.oberon/studio/<page>.scratch.ui.json`, where the game never looks.
  Changes save by themselves when you pause. Files changed elsewhere
  reload within a second. Deleted and renamed screens go to
  `.oberon/studio/trash/`. Opening a project writes nothing.
- **Figma's layout and tools:** layers and assets on the left, a floating
  toolbar (move, hand, frame, rectangle, ellipse, line, pen, text,
  button), and Design and Game tabs on the right. Selection works as in
  Figma (click for the top level, double-click to go deeper, Ctrl+click
  for the deepest, Esc for the parent). You also get snapping with red
  guides and distances, Alt+drag to duplicate, a context menu, and the
  usual keys, with each page undone on its own.
- **Design tab:** frame size presets and the design size; position,
  constraints, size and auto layout; opacity, radius, fills and gradients,
  strokes, shadows and blur; text, image and bar settings; and the
  screen's widget theme.
- **Components:** Ctrl+Alt+K makes one. The Assets tab lists them with
  previews, and you drag one onto a frame to place an instance (copied
  into that screen if it came from another). You can detach, reset and go
  to the main component.
- **Game tab:** widget names, whether a widget starts shown and enabled,
  binds, and the script line that reaches a widget (with an instance's
  `<instance>.<widget>` name). For a screen: screen or HUD, modal, pause,
  Escape, and its show and hide animations. **Shown on** sets the screen,
  a world panel or over entities, with all their settings. **Open in
  Oberon** goes there to play the game live. **Play game** starts it with
  `oberon run`.
- **Everywhere you'd look for it:** `oberon studio [FOLDER]`, **Window ▸
  Oberon Studio (UI Designer)** in Oberon, `oberon-studio` on the PATH,
  and an **Oberon Studio** menu entry or Start menu shortcut from both
  installers. The release archives include it.
  `oberon-studio --screenshot FILE` draws it without a window for CI,
  which runs it on Starfall Title and on new projects.
- Docs: [Oberon Studio](docs/wiki/oberon/studio.md).

## 0.1.8: placed UI in the editor, keys for world panels, and fixes

What 0.1.7 left out, and a batch of fixes. Nothing here changes the UI
format, so documents stay at the version they were.

- **Placed UI shows in the scene view while you edit.** World panels are
  drawn in perspective on their entities and follow documents (nameplates,
  health bars) over every entity they match, with the values those
  entities have now, as the game will show them. The document open in the
  UI editor shows as you edit it; others are picked up from the project's
  `ui/` folder within a second of being saved. **View ▸ Show UI in Scene**
  turns it off.
- **Keyboard and gamepad reach world panels and entity UIs.** With
  `ctx.ui.keyboard_navigation = True`, Tab, the arrow keys and the d-pad
  move the focus to their buttons (an arrow to the nearest one that way on
  screen) and Enter or A presses them. A world panel takes the focus only
  within its reach. The focus ring stays 2 pixels wide on far panels and
  small plates, where it used to shrink to nothing.
- **Starfall Title's Options work.** **Options** opens a screen
  (`ui/options.ui.json`) with the volume, the interface size and a
  nameplates toggle, applied as they change and kept in `ctx.settings`.
  Back, Escape or B returns to the title, and the sign and the lanterns'
  **Light** buttons can be reached with the keyboard and gamepad.
- **Fixed: the `2d` template's player stuck at x -5.45.** Its first ledge
  sat one tile above the floor, a wall at head height. The ledges are now
  one-way tiles (solid from above), so the player runs under them and
  jumps up through them. New 2D projects get a test that runs the floor.
- **Coin Run moves with a Character Motor.** It speeds up and slows down,
  turns to face its way, has coyote time and a jump buffer, and its
  diagonals are no faster. A test holds its feel to that. The Coin
  Collector and Oberon-to-Python tutorials follow it.
- **`oberon projects upgrade --dry-run`** lists what upgrading each
  project would do (change the pin, make or fill `.venv`) and changes
  nothing.
- **Fixed: pasting text copied in another app into Oberon on Windows.**
  Paste reads the Windows clipboard through PowerShell, keeping any text
  and line breaks.
- **Fixed: `oberon self uninstall` and `self update` left a temporary
  folder behind** with a copy of the installer. Both remove it, and the
  Windows installer tidies the copy it ran from.
- **Play warns about an old or missing `.venv` once**, not every time
  Play is pressed; it warns again when that changes.
- **Puck's 2D platformer** gives its player a Character Motor (its prompt
  says so, and the coyote time and jump buffer it asks for come with it).
- **Docs:** a table of `CharacterController`'s options and how a standing
  character moves (physics guide); the first-game error table shows
  Oberon's actual hints; the platformer tutorial points to Cloud Tower for
  one-way platforms; the site's notes on its banners and `Dither.scene`
  are right. A test checks the motor warning
  ("Statue: its Character Motor needs a Character Controller on the same
  entity to move it").

## 0.1.7: design UI like Figma, and put it anywhere in the game

Oberon's UI editor now works like a design tool, and UI documents can be
shown over the live scene, on panels in the 3D world and over entities,
with animations that direct the scene. These add fields, so they raise
the [UI format](docs/wiki/oberon/ui-format.md) to **version 2**
([`automata-ui-2.schema.json`](docs/ui-format/automata-ui-2.schema.json)).
Oberon still writes version 1 when a document uses none of them, so
older engines can read it.

- **Shapes and frames.** New node kinds: `Frame` (a box whose children
  sit where you put them, anchored or at x, y, as in a design tool),
  `Rect`, `Ellipse`, `Line` and `Path` (closed, concave allowed). The
  toolbar has ▢ ■ ● ╱ ▲ T tools for them and for free text.
- **Styles.** Any node can have a `style`: fill or a linear or radial
  gradient, border, a radius or four corner radii, a drop shadow,
  opacity (which fades everything inside) and an edge blur. Styles on
  buttons and progress bars replace their box. The editor and the game
  draw them with the same triangles.
- **Components.** **Make component** turns a widget into a reusable
  component; `Instance` nodes copy it, with per-part overrides of text,
  colour, value, visibility, enabled and style. Parts are named
  `instance.part`, and a click on any part counts for the instance.
  **Detach** turns an instance back into plain widgets.
- **Canvas tools.** Zoom about the pointer and pan, Shift-click and
  marquee multi-select, snapping to edges and middles with guides (Alt:
  free), align and distribute, arrow-key nudging, Ctrl+A, Ctrl+G to group
  in a frame, and copy/paste style (Ctrl+Alt+C / V).
- **UI everywhere** (a document's `placement`, **Show on** in the editor):
  - **Over the live game:** screens draw over the running scene, as
    before, and now direct it.
  - **In the world:** a panel on an entity (or in the world), so many
    metres wide, maybe facing the camera, drawn in perspective and
    clicked with the mouse within its reach.
  - **Over entities:** a copy over every entity matching a name pattern
    or having an attribute: nameplates, health bars, prompts. A widget's
    `bind` fills it from that entity's attribute or name, and
    `screen.clicked_on(widget)` says whose copy was clicked.
- **Scene tracks.** Animation tracks on `@camera` (`shot`: glide or cut
  to an entity's view; `fov`), `@sound` (`play`), `@event` (`emit`,
  read with `screen.fired(name)` or on the channel `ui:<name>`) and
  `@entity/<name>` (`animation`, `visible`). A title's intro can fly the
  camera over the level, ring a bell and raise a banner while the menu
  slides in.
- **Scripts:** `ctx.hud.shape(kind, x, y, w, h, fill=, gradient=,
  radius=, border=, shadow=, blur=, opacity=, points=)` draws the same
  styled vector shapes, and `with ctx.hud.warp(w, h, corners):` bends
  what's drawn onto four screen points (signs on walls, with
  `camera.to_screen`). `UiScreen.fired` and `UiScreen.clicked_on` are new.
- **Format and tools:** `oberon ui check` knows version 2 (missing or
  recursive components, overrides of parts that don't exist, short paths
  and gradients, bad placements, unknown scene tracks, v2 fields in a
  version 1 file). `oberon ui schema` prints version 2's schema, and
  `--v1` version 1's. `scripts/check_ui_format.py` validates documents
  against both.
- **Renderer:** `automata_renderer::vector` tessellates rounded
  rectangles, ellipses, paths and lines with gradients, borders, shadows
  and soft edges into coloured triangles, and the HUD carries them
  (`HudShape`) with an optional perspective warp.
- **Example:** `examples/oberon/starfall_title`: a title menu over its
  own level, with camera shots, a sound and a banner in the intro, two
  instances of a `MenuButton` component, nameplates over every lantern
  and a clickable sign on the gate. Its tests run in CI.
- **Docs:** [The UI editor](docs/wiki/oberon/ui-editor.md) (frames and
  shapes, styles, components, scene keys, in the world and over
  entities), [The UI format](docs/wiki/oberon/ui-format.md) (version 2)
  and [Scripting](docs/wiki/oberon/scripting.md#ui-documents).

## 0.1.6: the universal UI format

UI documents are now an open format, so you can build your own UI editors,
converters and generators, and the game draws what they write. The spec is
[The UI format](docs/wiki/oberon/ui-format.md).

- **One model, two spellings.** A screen can be `ui/<name>.ui.json` as
  well as `ui/<name>.ui.ron`. Both hold exactly the same fields, and they
  convert into each other without loss. A test converts every document in
  the repository RON → JSON → RON and checks that nothing changed, text
  included.
- **Versioned.** Documents now say `format: "automata-ui"` and
  `version: 1`; Oberon adds both the next time it saves. Files without
  them still load as version 1. Oberon and the engine refuse a newer
  version, or another format, with a message saying to update, instead of
  drawing it wrong.
- **Extensions.** `extensions` on the document and on every node hold
  other tools' data, keyed `x-yourtool`. The game ignores them, and Oberon
  keeps them through every edit, save and conversion.
- **JSON Schema.**
  [`docs/ui-format/automata-ui-1.schema.json`](docs/ui-format/automata-ui-1.schema.json)
  describes every field with its type, default and meaning. `.ui.json`
  files link to it with `$schema`, so VS Code and other editors complete
  and check them. A Rust test keeps the schema's field lists and kinds
  equal to the engine's types.
- **`oberon ui`:**
  - `oberon ui check [PATH…] [--json]` loads documents the way the game
    does and points at problems by path (`nodes[1].children[0].anchor`).
    Errors are files that don't load. Warnings cover what the game ignores
    or draws oddly: unknown fields, names used twice, tracks with no
    widget, unknown eases, colours out of range, missing images and fonts,
    and a `.ui.json` hidden by a `.ui.ron`.
  - `oberon ui convert FILE… [--to json|ron] [--out PATH|-] [--replace]`
    changes a document's spelling.
  - `oberon ui schema` prints the JSON Schema.
- **Oberon:**
  - `.ui.json` documents open in the UI editor, show in the Files panel,
    and complete screen and widget names in scripts.
  - Each file keeps its own spelling when saved. **New UI Screen…** makes
    JSON when the name ends in `.ui.json`.
- **The game:**
  - The script API loads `.ui.json` too, and draws it exactly like the same
    document in RON (tested).
  - If a screen has both files, the `.ui.ron` wins, with a warning.
    Replacing one file with the other while the game runs carries on from
    the new file.
- **Examples:** Shape Signal's results screen is now
  `ui/results.ui.json`, and `docs/ui-format/example.ui.json` shows a
  theme, an animation and extensions.
- **CI:** `scripts/check_ui_format.py` checks that the schema is valid and
  rejects bad documents. Every `.ui.json`, and every `.ui.ron` written as
  JSON, must pass it. Round trips through the `oberon` binary must lose
  nothing, and `oberon ui check` must be clean on the examples.
- **Under the hood:** `automata_assets::json::Json` can be serialized and
  deserialized with serde, inside any format, and has `Json::pretty()`.

## 0.1.5: the full UI editor, with images, custom widgets and animations

- **Images in UIs.** An Image widget picks its picture from the project's
  `.png` and `.jpg` files and shows it on the editor's canvas, where 0.1.4
  drew a placeholder. **Fit** is `stretch`, `contain`, `cover`, `slice`
  or `tile`:
  - `slice` is a nine-slice: the corners keep their size and the edges
    stretch, so one small frame image makes panels of any size.
  - **Region** takes one cell of a sprite sheet, and **Tint** colours the
    image.

  The same options work in scripts:
  `ctx.hud.image(path, x, y, size, fit="slice", slice=8, region=…)`,
  `ctx.ui.image(…)` and `UiCanvas.image(…)`.
- **Drawing your own widgets.**
  - `ctx.hud` can now draw `line`, `polyline`, `circle` and `arc` (filled,
    or as a ring or band), plus `polygon` and `rounded_rect`, and
    `with ctx.hud.clip(…)` cuts drawing to a box.
  - `ctx.ui.canvas(w, h)` is a widget that a script draws on in its own
    units. It's placed by layouts like any other, clips what's drawn to
    its box, and has `hovered` and `clicked`.
  - UI documents have an eleventh widget kind, **Custom**. It's a box in
    the layout that the script draws with
    `ctx.ui.screen("hud").on_draw("radar", fn)`.

  Everything draws the same in Play, `run_scene` and exports. All shapes
  are quads on the renderer's white texture, so they batch with sprites.
- **UI animations.** Documents hold named animations. Each has tracks of
  keys for `x`, `y`, `scale`, `rotation`, `opacity`, `value` or `color`,
  and each key has one of 33 eases (the easings.net set).
  - In the editor, the new **Animation** section makes and edits them.
    Pick a property and an ease, set the playhead on the timeline, and
    type a value. **▶ Play** and **Preview** show the animation on the
    canvas.
  - **On show** and **On hide** play an animation whenever the screen
    opens or closes.
  - Scripts call `screen.play("intro")`, `stop` and `playing`, or tween
    one property with `screen.animate("health", "value", 0.4)`.
  - UI animations run in real time, so pause menus still move while the
    game is paused.
- **Editing.** On the canvas:
  - square handles resize the selected widget;
  - dragging a widget inside a column or row moves it to another place
    there, with a line showing where it lands.

  The script editor completes the project's document names in
  `ctx.ui.screen("…")`, `screens.show("…")` and `hide("…")`. It completes
  a document's widget names in `set("…")`, `get`, `clicked`, `changed`,
  `set_visible`, `set_enabled`, `on_draw` and `animate`, and its animation
  names in `play("…")`, `stop` and `playing`. The document comes from the
  call itself or from a name assigned above (`hud = ctx.ui.screen("hud")`).
  The completion tables also gained the new `ctx.hud` and `ctx.ui.canvas`
  members and `image`'s new keywords.
- **New example: [Control Room](examples/oberon/control_room).** Its
  scanner panel is a nine-sliced frame image behind a Custom radar widget
  drawn by the script. The panel slides in with an authored `intro`
  animation, contacts flash a looping `pulse`, and a charge dial is drawn
  on `ctx.hud` with arcs. CI plays it headless.
- **Docs:** [The UI editor](docs/wiki/oberon/ui-editor.md) has new
  Images, Custom widgets and Animations sections. Scripting has a new
  section, "Drawing your own widgets", and the `ctx.hud` and `UiScreen`
  tables are complete.

## 0.1.4: a first game in 30 minutes, three small games, clearer errors

- **[Your first game in 30 minutes](docs/wiki/tutorials/first-game.md).**
  A new tutorial goes from `oberon new` to *Gem Dash*: collect five gems
  before the clock runs out. Along the way it covers a prefab and
  spawning, attributes, a HUD, starting over, reading an error on
  purpose, a test, and an export. It is linked from the README, the wiki
  home, the Oberon manual, Installing, and the tutorials index (as "Start
  here").
- **CI follows the tutorial the way a reader would.** The new
  `scripts/check_tutorial.py` reads `<!-- check: … -->` comments in the
  page. It runs `oberon new`, writes and edits the files exactly as the
  page shows them, plays the game headless and in Play (`oberon bench`),
  checks that the deliberate mistake prints the error the page shows,
  runs `oberon test`, and compares the finished project with
  [`examples/oberon/gem_dash`](examples/oberon/gem_dash). If the page or
  the engine drifts, the "First-game tutorial, step by step" CI step
  fails.
- **Three small example games, each with a README and tests:**
  - [`gem_dash`](examples/oberon/gem_dash): the tutorial's game.
  - [`dodge_ball`](examples/oberon/dodge_ball): dodge or jump the balls
    rolling across an arena as they come faster. It adds lives,
    randomness, messages between scripts (`ctx.publish`), and a saved
    best time.
  - [`brick_break`](examples/oberon/brick_break): the classic, in 2D,
    built on the 2D template. It adds a paddle, a bouncing ball, levels,
    and a grid of spawned bricks.
- **Clearer script errors** in `oberon run`, `oberon test`, `run_scene`,
  Oberon's Play Console, and exported games:
  - The report names the hook and the entity (`error in update(Player):`)
    and shows only your own files, with paths from the project, not the
    engine's frames.
  - It ends with a `hint:` for the usual first mistakes:
    - a misspelt name (`did you mean 'transform'?`, also for entity
      names, keys, and attributes);
    - `entity.position` (it's on the transform);
    - changing a tuple in place;
    - adding tuples;
    - a missing `import math`;
    - a `state` value read before it's set;
    - `ctx` used outside a hook;
    - a hook with the wrong arguments;
    - a value that's None (with the usual reasons, such as a spawned
      entity having no components until its first frame);
    - a package that isn't installed.
  - The engine no longer logs the same error again as an `ERROR` line.
  - New warnings:
    - a misspelt hook (`def udpate`), when the script loads;
    - setting something entities don't have (`entity.positon = …`),
      once.
  - Setting an attribute to a value it can't hold (a pair of numbers, a
    dict) now fails on the line that sets it and says what attributes
    can hold. It used to fail later, inside the engine.
  - See [Errors](docs/wiki/oberon/scripting.md#errors).

## 0.1.3: faster Play, and a speed check in CI

- **Oberon's Play sends scripts only what changed.** Play runs scripts in
  a separate Python process and used to send it every entity and every
  collider each frame, whole. Now each frame carries only the fields that
  changed (an entity that only moved sends its place), entities that
  stood still send nothing, and only the colliders that moved go across.
  The script side keeps the rest and finds the nearby colliders for ray
  casts by moving just the ones that moved. On the bench machine, at 1,000
  entities, a mostly still level (nine in ten crates, one in ten walking
  characters) runs at **13.3 ms a frame instead of 22.4** (1.47 times
  `run_scene` instead of 2.73), 1,000 moving cubes at 27.2 instead of
  29.9 ms, and 1,000 walking characters at 60.4 instead of 63.8 ms. See
  [Performance](docs/wiki/guides/performance.md).
- **Attributes set to the value they already had aren't written back**
  (`entity.attributes["height"] = h` every frame, mostly unchanged), in
  Play, `run_scene`, exported games and web builds alike. A different
  type still counts as a change: `1` isn't `1.0` or `True`.
- **A speed check runs in CI** (`scripts/check_speed.py`): the bench
  scenes at 100 and 1,000 entities under `run_scene` and Play. It fails
  when a frame goes over a generous budget, when Play takes more than 2.5
  times as long as `run_scene` on the same scene, or when 1,000 entities
  cost more than 15 times what 100 do (something growing with the square
  of the count). A failed check is measured again before it counts, and
  the table goes to the job summary.
- **A new bench scene, `level`**: nine in ten entities are crates that
  stand still, one in ten is a scripted walker. It's closer to most games
  than `scripts` and `physics`, where everything moves every frame.
  `examples/bench/run.py` runs it by default.
- Play resolves each script's path once per frame rather than once per
  entity.
- Fixed: a frame Play's script side drops (a replay starting over) still
  takes in the meshes and the navigation mesh it carries, which are sent
  only once.

## 0.1.2: the Character Motor

- **New: the Character Motor**, a built-in component that walks and jumps
  a character. It eases up to speed and back down, steers less in the
  air, turns to face where it walks, forgives late and early jumps
  (coyote time and a jump buffer), falls under its own gravity, and rides
  Force Zones and jump pads. It runs in the engine every physics step, so
  a character moves the same in Oberon's Play, `run_scene`, exported
  games and web builds, at any frame rate. Scripts only say where to go:
  `entity.motor.move(x, z)` and `entity.motor.jump()`, with
  `entity.motor.grounded`, `velocity` and every setting readable (and the
  settings settable) as the game runs. Add it in Oberon's Inspector (Add
  Component → Character Motor, a row per setting) or from Python
  (`CharacterMotor(speed=6)`, `CharacterMotor.platformer()`); it's saved
  with the scene (`character_motor`). Setting `character_velocity` by hand
  still works for characters without one. See "The character motor" in
  the physics guide.
- **The `3d` and `2d` templates use it.** Their `scripts/player.py`
  shrinks to reading the keys (the 3D one also moves the camera); the feel
  numbers moved from the script to the Player's Character Motor in the
  Inspector, with the same values. The walk test now finds Play and
  `run_scene` agree exactly at 60 and 144 fps (they were within 5 mm).
- **Fixed:** a jump pad's launch could be missed by a character moved in
  the same physics step it entered the pad.
- A new script conformance scenario, `character_motor`, holds what scripts
  see of a motor to the same answers in Play and `run_scene`.
- `automata check` warns about a Character Motor without a Character
  Controller.

## 0.1.1: physics you can trust

- **Every part says which build it is.** Fixes used to land under the
  same version, so "works in Play, broken in the build" came down to a
  stale template, engine or Oberon that looked current. Now:
  - an exported game's `logs/last_run.log` starts with the player's build
    (`automata-player 0.1.1 (built …, source …)`), then the engine's
    (`AUTOMATA engine …`); web builds print the engine's in the browser
    console. Python has `automata.__build__` and `automata.build_label()`.
  - Oberon's **About** box and Build settings show the engine build, and
    the Build page marks a template from an older build **Older build**,
    with **Update**.
  - a project whose `.venv` has an older build of the same engine version
    gets a warning in the Console and in `oberon doctor`, `oberon venv`
    and `oberon projects` (`older-build`). `oberon setup` reinstalls it
    from Oberon's wheel; Oberon reads the build from the installed engine
    without starting Python.
  - `oberon self update` and `self check` see a newer build of the same
    version (the release now carries a `BUILD` file); `oberon self info`,
    `--version --json`, `oberon doctor` and `automata-cli templates list`
    show builds. Plain `--version` still prints only the version, as the
    installers read it.
  - **Windows:** installing while Oberon is running no longer fails. The
    new build goes in beside the running one (`versions\0.1.1-1a2b3c4d`)
    and `current` points at it; older side-by-side builds are removed on
    the next install.
  - **Tested on every runner.** A new test walks the `3d` and `2d`
    new-project players with the same keys in Oberon's Play and under
    `run_scene` (what exported games run) at 60 and 144 fps; they must
    cover what their `SPEED` says and stop within 10 cm of each other
    (they agree to 5 mm). CI runs it with the engine installed, so it
    can't skip. The browser test checks the console names a stamped
    engine build, and the exported launcher's test checks the log's first
    line.

- **Every physics call works in Oberon's Play.** `ctx.physics.velocity`,
  `set_velocity`, `apply_impulse`, `apply_force`, `gravity()`,
  `set_gravity`, `body_count()`, `zone_force`, `launch`, `ground`,
  `cast_ray`/`ray_result`, `cast_shape`, `overlap` and `splash`, and
  `ctx.physics2d`, used to work only under `run_scene` and stopped a
  script in Play with an error. They now work in Play, `run_scene` and
  exports alike. The script conformance scenario `physics_bodies` runs one
  script through both and checks they give the same answers.
- **Fixed:** `apply_force` pushed forever instead of for one physics step
  (3D and 2D).
- **New-project players feel better.** The `3d` and `2d` templates'
  `scripts/player.py` now speed up and slow down (`ACCELERATION`,
  `DECELERATION`, with `AIR_CONTROL` for steering in the air) instead of
  starting and stopping dead, still jump for `COYOTE_TIME` (0.1 s) after
  running off a ledge, and remember a jump pressed up to `JUMP_BUFFER`
  (0.12 s) before landing. The 3D player turns to face where it walks
  (`TURN_SPEED`), its diagonals are no faster than straight lines, and its
  camera trails it, turns smoothly and looks a little ahead
  (`CAMERA_SMOOTH`, `CAMERA_AIM_SMOOTH`, `CAMERA_LOOK_AHEAD`). Every
  setting is a named number at the top of the script with a comment. Play
  tests walk and jump both templates with simulated keys.
- **The Console can be copied from.** Click a line, drag over lines or
  Shift+click to select, then Ctrl+C, the new **Copy** button or the
  right-click menu (**Copy**, **Copy All**, **Select All**, **Clear
  Console**). Copy with nothing selected copies every shown line; Ctrl+A
  selects them all; lines hidden by the level filters stay out. A file
  and line link still opens its script when clicked, but now on release,
  so a drag across a traceback selects it.
- **Fixed: copying in Oberon didn't reach other apps on Windows or
  macOS.** The clipboard only spoke to X11 and Wayland, so Copy in the
  script editor (and now the Console) stayed inside Oberon. Windows now
  copies through `clip.exe` (as UTF-16, so any text survives, and without
  a console window flashing up), macOS through `pbcopy` and `pbpaste`.
  Pasting text copied in another app into Oberon on Windows still isn't
  supported.
- **Fixed: web and exported builds (Linux, Windows, macOS) walked the old
  way after the walking fixes.** Games are built from a downloaded
  export template, and an installed template was only replaced when its
  engine read older scene files. Fixes don't change the version or the
  scene format, so builds kept using the template from before the fixes.
  Templates now record when their engine code was committed and a hash of
  its sources. Oberon and `automata-cli build` download the published
  template when the installed one is from an older build, checking at
  most once an hour and falling back to the installed template if the
  download fails. A new test walks a turning character the way exported
  games step (physics, smoothing, then scripts) at 30 to 165 fps, steady
  and uneven: smoothing must cost no distance (the old code covered
  half).
- **Fixed: a character that turns to face where it walks no longer loses
  speed.** Motion smoothing decided "a script moved this" by comparing the
  whole pose, so a script that set the rotation every frame (facing the way
  it runs, the usual thing to do) looked like a teleport: the smoothed,
  one-step-old position was handed back to physics each frame, which bled
  off part of every step. A character asking for 7 m/s walked at half to a
  quarter of that (1.75 m/s at 144 FPS) in Oberon's Play and in windowed
  games, worst on fast screens, while headless `run_scene` with a fixed
  timestep (smoothing off) looked fine. Position and rotation are now
  judged apart: turning an entity keeps its smoothing, moving it is still
  a teleport. A Play test walks a scripted, turning character at 144 FPS
  and checks it keeps its 7 m/s.
- **Colliders follow their entity's scale, like its mesh** (3D and 2D).
  Boxes, balls and capsules used to ignore `Transform.scale`, so a
  collider had to repeat the scale in metres, and a script or clip that
  grew an entity left its collider behind. Now sizes and offsets are in
  the entity's own units: a unit cube scaled to 40 × 1 × 40 takes
  `Collider3D.cuboid(1, 1, 1)`. A box stretches along each axis, a ball
  takes the largest axis, and a capsule takes its length from Y and its
  radius from X (and Z). Changing the scale at run time resizes the
  collider. Oberon's **Fit** and **Add Collider** give sizes in the mesh's
  units, and its 2D shape editor draws at the scale.
- **Breaking, handled for saved scenes:** scene files are now version 2.
  Version 1 scenes, prefabs and world cells are converted as they load
  (sizes and offsets divided by the scale), so they collide as before.
  Python code that builds scenes and writes the scale into the collider
  (`scale=size` with `cuboid(*size)`) needs `cuboid(1, 1, 1)` instead.
  The example games' builders and levels are updated.
  The conformance scenario `scaled_colliders` checks a scaled floor and a
  block grown by a script in Play and `run_scene`.
- **Fixed: games exported after the scene format change wouldn't start.**
  Templates are kept per engine version, and the version stayed 0.1.0, so
  a template downloaded before the change was still used. Its engine
  reads only version 1 scenes, so the game stopped at once with "scene
  file version 2 is newer than supported version 1" on every platform.
  Templates now carry a `template.ron` with their engine version and the
  newest scene file version they read. Oberon's Build and
  `automata-cli build`/`check` download a newer template when the
  installed one is outdated (or don't build, saying why). The Build page
  and `templates list` show **Outdated**. Templates without the file count
  as outdated. **If you exported a game that won't start, download the
  templates again and build again.**
- **Fixed: web builds with soft particles stopped on the first frame**
  with "wgpu error: Validation Error … Attempted to use Texture with
  'depth' label … with conflicting usages" (rain in Machine Requiem, for
  one). Soft particles read the scene's depth in the pass that has it
  attached read-only. WebGL2 and GLES can't do that, and wgpu counts the
  attachment as written there. On those, particles now draw hard instead
  (`RenderContext::supports_read_only_depth`); desktop is unchanged. The web
  smoke test's game has soft smoke now, so CI catches this.
- **Fixed:** the `modular_keep` level and `game.zip` were still version 1,
  which failed CI and kept the web template from being republished.
- **Fixed: jumps were lost on screens faster than 60 Hz.** Scripts run
  every drawn frame, but physics steps 60 times a second, so on a 120, 144
  or 240 Hz screen some frames have no step between them. A script that
  jumped (`vy = JUMP` while grounded) read `grounded` again on the next
  frame, before any step had moved the character, and put it back on the
  ground. Depending on timing, the jump went nowhere or became a tiny hop.
  This happened in Oberon's Play, `run_scene` and exported games alike.
  Now a character whose `character_velocity` points up doesn't count as
  grounded (`entity.grounded`, `ctx.physics.grounded`,
  `ctx.physics2d.grounded`). A jump now reaches the same height at 60,
  144 and 240 Hz.
- **Fixed: characters shivered while standing and walking.** The character
  controller pushed out of the ground by 1 cm whenever it touched it, 100
  times Rapier's default. A character pressed into the floor (the usual
  `vy = -2` while grounded) bobbed 1 cm every few steps, and sometimes
  sank 4 cm and climbed back up. A camera following it showed the
  shiver. It now uses Rapier's default (0.1 mm): a standing character
  stays put, and a walking one stays within a few millimetres. This
  changes physics on purpose, so the cross-platform fingerprint in
  `tests/determinism/expected.txt` is new.
- **Faster scripts.** The work the script runner does around your code
  every frame cost more than most scripts themselves: an `update` that did
  nothing cost about 6.7 µs per entity. Each entity's view copied every
  component for every frame (now one shared copy), the runner asked for
  each value with a separate call (now one call per frame for the whole
  scene), and attribute and position reads and writes went through extra
  objects and checks (now direct, with a fast path for writes that only
  move or change attributes). In Oberon's Play, ray casts against unturned
  colliders skip the rotation maths. On the benchmark scenes, 1,000
  scripted entities, measured on the same machine before and after:
  - `run_scene` and exported games: 39 → 53 FPS (scripts scene) and
    22 → 27 FPS (physics scene); an empty `update` costs about 3.9 µs.
  - Oberon's Play: script time 22 → 15 ms a frame, 26 → 31 FPS on the
    scripts scene. Play's remaining gap is the trip to the script process
    and back.
  Scripts don't change. The script conformance suite now also checks a
  script that moves its entity by setting only `transform.position`.
- **Fixed: `examples/bench/run.py` couldn't measure exports.** The
  development template it makes had no `template.ron`, so the CLI took it
  for a pre-0.1.1 template and refused to build. It now writes one. The
  performance guide's table is re-measured with every runner on one
  machine.
- **Fixed: walking and sprinting dragged as if through heavy friction.**
  Scripts keep a standing character down with a downward speed
  (`vy = -2`), and Rapier's character controller, given the walk and that
  press in one move, lost speed. On level ground it had no sideways
  direction to split the move along, so on many steps the walk was dropped:
  a capsule walking at 5 m/s made 1.4 m/s on one floor and 0.05 m/s on a
  floor of tiles, where the next tile's edge read as a wall. A 2D box made
  2.2 m/s on tiles. Walking up a 10° slope cost a tenth of the speed and a
  25° slope a third. With snap to ground, a standing character also sank
  slowly into the floor. Now a grounded character that isn't jumping walks
  a little higher, out of reach of the floor and its seams (walls, slopes
  and steps still stop or lift it), and is then put down its offset above
  the ground. Characters move at the speed scripts give them, on one floor
  or tiles, in 2D and 3D, up and down slopes up to 25° (40° at about four
  fifths). Slopes too steep to climb still stop them. The fingerprint in
  `tests/determinism/expected.txt` is new again.
- **Oberon: find and edit the scripts behind what you select.** The
  Inspector's **Script** section now shows for every entity:
  - its own script with **Edit Script** and **Detach**, or a one-click
    **Add Script** that makes `scripts/<name>.py` from the template, named
    after the entity, and attaches it (**Choose…** picks another);
  - **On its parents**: the scripts on what it's attached to, up the
    **Attach To** chain;
  - **Used by name**: lines of project scripts that look it up
    (`ctx.scene["Crate"]`), each with **Edit**, which opens at the line.

  **Settings → Script Editor → Open script on select** (Off, Tab, Switch)
  opens that script when you click a model in the Scene view or Hierarchy.
- **Oberon: a Python script finder.** **Ctrl+E** (**Find Script**) lists
  the project's scripts by name or folder, with the entities each is on.
  **Tab**, or **Ctrl+Shift+F** (**Search in Scripts**), searches inside
  every script instead: a line per match, highlighted, opening at the line.
  It's smart case, includes unsaved edits, and starts with the code
  editor's selection.
- **Oberon: interface scale shortcuts and presets.** **Window** has
  Interface Bigger / Smaller / 100% (Ctrl+= / Ctrl+- / Ctrl+0), **Settings
  → Appearance** has preset buttons (75% to 200%), and the command palette
  has them too.
- **Game UI scale.** `ctx.settings.ui_scale` now scales `ctx.hud` as
  well as `ctx.ui`: positions, sizes and text grow together, and
  `ctx.hud.size` is in HUD units, so corner layouts stay in their corners.
  New: `ctx.hud.scale` (assign `1` for raw pixels), `ctx.hud.pixel_size`
  and `ctx.hud.mouse_position`. Players change the scale with **Ctrl+= /
  Ctrl+- / Ctrl+0** in any game, and a moment of "UI 120%" confirms it.
  `ctx.ui.scale_keys = False` turns that off. In Oberon's Play,
  **Ctrl+Alt+= / - / 0** (or Window and Settings → Appearance) previews
  the game at another UI scale without changing the player's saved
  setting. Nothing changes at the default scale of 1.

- **Oberon installs with one line, and can update and remove itself.**
  `curl -fsSL …/releases/download/oberon/install.sh | sh` (Linux) and
  `irm …/install.ps1 | iex` (Windows) download the newest Oberon, check
  its SHA-256 and install it for your user only. They put `oberon` on
  `PATH` and add a menu entry (Start menu and **Settings > Apps** on
  Windows). They also do `--version`, offline `--archive` and
  `--uninstall [--purge]`. Versions sit side by side, and the two newest
  are kept. **`oberon self update [--check] [--version V]`** and
  **`oberon self uninstall`** rerun the installer with the choices it
  recorded. The Export templates workflow tests both installers (Windows
  PowerShell 5.1 and 7) and publishes the downloads to the `oberon` and
  `oberon-v<version>` releases. See
  [Installing Oberon](docs/wiki/oberon/installing.md).
- **`oberon projects`** lists the projects you've made, set up or opened,
  with their `.venv` state and engine version. It also has `open`,
  `path`, `add`, `forget [--missing]`, and `upgrade [--all] [--dry-run]`,
  which moves projects to this Oberon's engine (re-pinning
  `pyproject.toml` and reinstalling).
- **`oberon pythons`** lists the Python interpreters Oberon finds (its
  own, `PATH`, the `py` launcher and uv). It reads the engine wheel's tags
  to say which of them can run the engine. `oberon pythons install`
  gets one with uv. **`oberon venv`** shows a project's `.venv`, and
  `oberon venv rebuild --python 3.12` makes it again from another
  interpreter and puts your packages back.

## 0.1.0

The first version: everything on the [roadmap](ROADMAP.md), 92 phases in
twelve tracks.

- **Engine core:** a Rust workspace with a fixed-timestep loop, a
  windowed and a headless runtime, an ECS scene with events, and
  [wgpu](https://wgpu.rs) rendering. There's Python scripting through PyO3
  in three styles (decorators, plain functions and subclasses), and behaviour
  scripts behave the same in Oberon's Play and in `run_scene`.
- **Graphics (A):** a sky and sun, PBR materials, shadows, water, grass,
  terrain, quality presets, post effects and custom WGSL shaders.
- **Animation and characters (B):** skeletal animation, animation graphs,
  attachments and IK, ragdolls and spring bones.
- **Gameplay systems (C):** navigation meshes and agents, AI helpers
  (state machines, behaviour trees, sight and hearing), and a 2D toolkit
  (sprites, tilemaps, 2D cameras).
- **UI and editor (D):** HUD text, a game UI system, localization with
  right-to-left text, and Oberon, the editor: a scene view, Inspector,
  code editor with LSP, and graph editors for animation and shaders.
- **Platforms (E):** builds for Windows, Linux, macOS, Android and the
  web, plus Steam.
- **Multiplayer and video (F):** connections, replication, LAN and
  dedicated servers, browser players, a join-code relay, competitive play
  with prediction and lag compensation, and video playback.
- **Cutscenes (G):** keyframe animation, cutscenes with subtitles, weather
  and letterbox bars, and cutscenes inside cutscenes.
- **Physics (H):** physics settings, body settings, one-way platforms,
  force zones, vehicles and collision layers.
- **Level editor (I):** blocks with subtraction, prefab brushes and snap
  points.
- **AI game-making (J):** Puck, an MCP server for making games with AI
  assistants.
- **Effects (K):** particles, weather, and shader graphs with an editor.
- **Building blocks for bigger games (L):** hit volumes, time control and
  input buffering, projectiles, camera targeting, world streaming with
  Oberon's World view, and switching colliders from scripts
  (`entity.solid`).
- **Examples:** 35 Oberon examples (from Coin Run to The Old Road and
  Machine Requiem) and Python examples, each with tests that run on CI.
- **Fixed before release:** an entity attached to a bone of a *scaled*
  character (and a hit volume riding it) sat where the bone would be at
  scale 1, short of the hand the model draws; hits from a hit volume on an
  entity spawned while the game runs came with `hit.other` None (and a
  character standing on a spawned platform had no `entity.ground`); and
  `hit.projectile` raised on a hit volume's hit instead of being None.
