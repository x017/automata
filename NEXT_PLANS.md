# Next plans

Decisions and priorities agreed in planning conversations, in the order
we intend to tackle them. Each section records **what was decided**,
**why**, and **what's still open**, so work can resume without
re-discussing settled points.

Status: ✅ done · 🟢 decided · 🟡 under discussion · ⚪ not discussed yet

The full phased list of everything still to build, and the order it's built
in, is [`ROADMAP.md`](ROADMAP.md). This file keeps the detailed designs a few
of those phases point to.

---

## 1. Android export ✅ done

### Decisions

| Question | Decision |
|---|---|
| How Python runs on the device | **Bundle real CPython** (officially supported on Android since 3.13, PEP 738). Scripts run unchanged, with the same behaviour as in Oberon and on desktop. |
| First goal | **Sideloading**: an APK you install on your own phone, debug-signed. Google Play (AAB, release signing, store requirements) comes later. |
| Touch input | **Both**: built-in on-screen controls (virtual joystick + buttons mapped to existing keys, so current games work) **and** a touch API (`ctx.input.touches`) for custom input. |
| Next platform after Android | **Web**. |
| How the APK is built | **[python-for-android](https://github.com/kivy/python-for-android)** (p4a, MIT), in the Android workflow (or `android/build_apk.sh` locally). It cross-compiles CPython (3.14) with the standard library, builds the engine as a pyo3/maturin Rust recipe (`RustCompiledComponentsRecipe`), and makes the Gradle project and APK. |
| Window, input and lifecycle on Android | **p4a's SDL3 launcher**. The engine gets an **SDL3 driver** for Android next to the winit driver on desktop. Rendering stays wgpu (Vulkan, GLES fallback). SDL only supplies the window, the events (touch, keys, gamepads, Back) and pause/resume. |
| Game-facing API | **One API everywhere.** Scripts, the Python API, scene files and Oberon don't change. The drivers are internal. New input features (`ctx.input.touches`) work on both, with the mouse standing in for a finger on desktop. |

### Why CPython and not the alternatives

- **Translating Python to Rust** would only work for a subset of Python
  (`entity.state` holds anything, duck typing, the standard library). It
  would make scripts behave differently on the phone than in the editor,
  which undermines the "same scene and scripts everywhere, with tests that
  mean something" promise. It's months of work before a first game runs. It
  stays on the table as an **optional speed-up for hot scripts later**, not
  as the way onto Android.
- **A small interpreter** (RustPython, PocketPy) gives small apps and easy
  builds, but isn't fully compatible with desktop Python. That brings the
  same "works in Oberon, breaks on the phone" problem, in a smaller form.

### What changes architecturally

**Python hosts the engine on both platforms.** On Android, p4a's SDL
activity starts CPython, which runs `automata.player` against the bundled
`game/` folder, and that imports the engine (the same order as desktop).

Inside the engine, the platform layer splits into two **drivers** with
one shape: hand the renderer a surface, turn OS events into engine input
events, and report pause/resume.

```
game (scripts, scenes)            one API
engine (renderer, physics, ...)   shared
winit driver | SDL3 driver        desktop | Android, internal
```

- `automata-input` gets **its own key, button and event types**. It
  re-exports winit's today. Both drivers translate into them. Scripts
  already use key names, so they don't notice.
- The SDL3 driver links to the `libSDL3.so` that p4a builds (SDL 3.4.2 at
  the time of writing), not a second copy.
- The renderer already takes any `wgpu::SurfaceTarget`. On Android the
  surface comes from SDL's `ANativeWindow` and is recreated after
  `SDL_EVENT_DID_ENTER_FOREGROUND` / when the window changes.

Why SDL3 over a NativeActivity launcher with winit: SDL is p4a's
best-tested route (Kivy's), and it already handles gamepads (winit has none
on Android), the on-screen keyboard and text input, rotation, immersive
mode, the Back button and surface loss. The NativeActivity route would
keep one driver, but would need our own CPython start-up (Rust hosting
Python, unpacking the standard library) and our own Gradle files. Its winit
support for keyboards and lifecycle is also less mature. The cost of SDL is
a second driver to maintain, which the emulator run covers.

Other Android work:
- **Lifecycle:** pause/resume, and the drawing surface destroyed and
  recreated at any time.
- **Rendering:** Vulkan / OpenGL ES through wgpu.
- **Audio:** cpal's Android backend.
- **Requirements:** 16 KB memory pages (needed for apps targeting
  Android 15+).

### Delivery model: a template, like Windows and Linux

1. CI runs **p4a** (SDL3 launcher, the engine as a Rust recipe) and
   publishes a **prebuilt Android template APK** (engine + CPython) with
   the other export templates.
2. `automata-cli build --target android` (and Oberon's Build menu)
   copies the template, swaps in `game/` (in p4a's app bundle), re-aligns
   and signs it. **Users need no Android SDK, NDK or p4a** (the same model
   Godot uses).

### Phases (each tested on an Android emulator)

The `Android` workflow's APK build, emulator run and template publish are
dispatched by hand: they take the better part of an hour, and a push runs
only that workflow's compile check. The steps and the checks are the ones
below; `android/README.md` has the commands.

1. **Spike:** a p4a build (SDL3 launcher, engine recipe) that renders a
   scene on the emulator through the SDL3 driver, including pause/resume.
   Our own input types land first, so both drivers share them.
   *Engine side done (E1a):* `automata-input` no longer depends on winit;
   it has its own `KeyCode` (105 keys, with their script names), mouse
   buttons, modifiers, `TouchPhase` and an `InputEvent` that drivers feed
   to `InputState::handle_event`. The winit translation lives in
   `automata-core/src/winit_input.rs`. ([Diagram](docs/assets/ui/e1a_input_types.jpg).)
   *Spike done:* the `Android` workflow builds the APK with p4a and runs it
   on an API 34 emulator:
   - wgpu draws through Vulkan (SwiftShader) on SDL's `ANativeWindow`;
   - taps arrive as touches;
   - Home releases the surface and pauses frames;
   - returning recreates the surface, and frames continue;
   - Back quits.

   The SDL lessons (activity re-creation, lifecycle events through an event
   watch, no gamepad backend) are in `android/README.md`.
   ([Emulator screenshots](docs/assets/ui/e1_android_emulator.jpg): running,
   then after Home and back.)
2. **Python on device:** run Coin Run on a device or emulator.
   *Done:* the workflow builds Coin Run as an exported game and plays it on
   the emulator. `automata-cli stage` writes the game folder a build ships;
   the APK's `android/player/main.py` runs it with `automata.player`, as the
   desktop launcher does. The test checks that:
   - the level loads and its scripts run;
   - keys reach them;
   - its settings land in the app's storage and survive Android killing
     the app.

   Scripts ship as `.py`. The window holds landscape, and activity
   re-creation at launch is allowed early enough.
   ([Screenshots](docs/assets/ui/e1_coin_run_android.jpg).)
3. **Touch:** `ctx.input.touches` (*done in E1a*: fingers with stable
   numbers, start points and phases; the left mouse button is finger 0 on
   desktop and in Oberon), the virtual joystick and buttons, and control
   settings in `build.ron`.
   *Done:* `ctx.input.touch_controls` (in the shared script API, so the
   engine and Oberon's Play both have it):
   - **Sticks:** up to one per half of the screen. A stick appears where
     the thumb lands and holds four keys (or two). `axis()` reads how far
     it's pushed, so existing games get analog walking.
   - **Buttons:** up to six, around the bottom-right corner.
   - **`look`:** dragging on one side adds to `mouse_delta` (FPS-style
     mouse look).

   Keys can be key names or actions, and an action also holds its bound
   keys. Controls show on touch screens (`show: Auto`), or `Always`, or
   when a script sets `visible`. Fingers on a control leave `touches` and
   the left mouse button alone. Games set them up in `build.ron` (Build
   Settings → Touch controls, written to `game.json`) or with
   `touch_controls.set(...)`, as Coin Run does. The controls are drawn
   with the new built-in HUD images `builtin:circle` and `builtin:ring`.
   In the emulator test, Coin Run's stick walks the player into a coin and
   the Jump button lights up.
   ([Screenshots](docs/assets/ui/e1_touch_controls_android.jpg).)
4. **Template + export:** `--target android` in `automata-cli` and
   Oberon, with debug signing.
   *Done:* `android/build_apk.sh template` builds the template APK (the
   player and no game, `arm64-v8a` + `x86_64`). CI publishes it to the
   `export-templates` release (`automata-cli templates download --target
   android`). A build (`automata-cli`'s `android` module, in plain Rust)
   does the following:
   - puts the game under `assets/automata/game/` with a hash stamp;
   - patches the binary manifest (package, label, version) and the
     resource table's package name;
   - drops the old signature, aligns stored entries (4 bytes, 16 KB for
     `.so`) and signs with v2 (RSA 2048 / SHA-256, with its own SHA-256,
     DER and certificate code).

   The key is a per-machine debug key in `~/.config/automata/
   android-debug.key`, with a certificate derived from it, so updates
   install. On the device, `main.py` unpacks the game (the activity
   passes the APK path as `AUTOMATA_APK`) when the stamp changes.
   Oberon has **Build for Android**, the app ID and version code fields,
   and the Android template row. In CI, Coin Run is built this way and
   installs and plays on the emulator. Checked locally against
   `apksigtool` and androguard with real AGP-built APKs.
5. **Size and polish** (*done*): `android/recipes/python3` and
   `android/recipes/sdl3` override p4a's recipes. They leave the stdlib's
   interactive tools, server and mail pieces and pure-Python fallbacks
   out of `stdlib.zip`, and the CJK codecs, test modules and
   SDL3_image/mixer/ttf out of the bundle. The engine is built with fat LTO.
   Each processor type adds **16.5 MB** (arm64-v8a) instead of 20.5 MB, and
   CI held it under 18 MB (the budget is 19.5 MB since F2 video; see
   `.github/workflows/android.yml`). Startup is measured from logcat on the CI
   emulator: the first start (unpacking) takes 3.8 s instead of 5.3 s until
   the scene runs. Release signing with the developer's own key is
   `automata-cli keygen` plus `android.key`, and also takes existing PEM
   keys with their certificates.

### Open questions

- ~~APK size budget, and which standard library modules to drop.~~
  Answered: a budget per processor type in CI (18 MB at first, 19.5 MB
  since F2 video added the AV1 decoder); the list is in
  `android/recipes/python3`.
- ~~Signing: bundle a tool or implement APK signing (v2) in Rust.~~
  Answered: v2 signing in Rust (`automata-cli`'s `android::sign`), with
  release keys from PEM files (`automata-cli keygen`, or an existing key
  exported from a keystore). Still open: password-protected keys, and an
  Android App Bundle (`.aab`) for Google Play.
- ~~How the FPS-style mouse look maps to touch (drag-to-look area?).~~
  Answered: `touch_controls`' `look` side.

### Web, next

Decided and planned in [#7](#7-web-export--decided-phases-15-done).

---

## 2. One scripting API instead of two ✅ done

**Done.** `automata/script_api.py` is the one implementation. Oberon's
`bridge.py` and `scripting.py` are now only its drivers, and
`tests/script_conformance/` runs through both runners in CI. Details are in
*Outcome* below.

Before, Oberon's bridge (`crates/oberon/src/bridge.py`, ~860 lines, standard
library only) and `run_scene` (`automata/scripting.py`, ~570 lines) each
implemented `entity` / `ctx` separately. They also **behaved differently**:
- Oberon applied script writes after all scripts ran; `run_scene` applied
  them immediately.
- Some helpers (`transform.translate`, `input.axis`) existed on one side only.

### Decisions

| Question | Decision |
|---|---|
| Approach | **One shared API layer + a shared test suite.** `entity` / `ctx` are written once, in a standard-library-only Python module, on top of a small backend interface. |
| Backends | **Bridge backend** (Oberon's JSON frames) and **engine backend** (the Rust extension under `run_scene`). Both are thin: read/write transform and attributes, ray cast, sounds, HUD, input, despawn. |
| When writes become visible | **Deferred (Oberon's model) everywhere.** Scripts read the start of the frame plus every write made earlier in it (one shared handle per entity); all writes reach the simulation after every script has run. |
| Play without the Automata package | **Keep zero-setup.** Oberon embeds the shared module, so Play works with any `python3`. No install step, and no version mismatch between Oberon and an installed package. |

### Plan

1. Move the user-facing API into a shared module (e.g.
   `automata/script_api.py`). Oberon `include_str!`s it next to
   `bridge.py` and writes both into `.oberon/`.
2. Reduce `bridge.py` and `scripting.py` to their backends plus
   loading, hot reload and error handling.
3. Switch `run_scene` to deferred writes, and document the frame model once
   for both (Scripting page).
4. **Conformance suite:** small script scenarios (move, ray cast, sound,
   despawn, HUD, write timing, attributes, hot reload) run through both
   runners in CI with the same expected results.
5. Keep the existing coin_run and FPS tests green throughout; they act as
   the end-to-end check.
6. Make the formerly "Oberon only" helpers available everywhere and remove
   those notes from the docs.

### Outcome

- **`crates/automata-python/python/automata/script_api.py`** (standard
  library only): `entity`, `ctx`, script loading, hot reload and error
  reports, built on a `Backend` interface. `ScriptHost.frame(records)` returns
  a `FrameOutput` (writes, sounds, HUD, cursor lock) for the driver to apply.
- **Oberon:** `bridge.rs` `include_str!`s the module and writes it as
  `.oberon/_automata_script_api.py` next to `bridge.py`. `bridge.py` (~300
  lines) keeps the JSON protocol, the Console redirect and the ray casts
  against collider shapes. Play still needs only a plain `python3`.
- **Engine:** `scripting.py` turns `EntityView`s into records and applies
  the output through the engine's buffered writes. `EntityView.attributes`
  gained a setter (a whole-map replacement). Engine-only members (`ctx.events`,
  `ctx.resources`, `ctx.quit()`, `ctx.raw`, the rest of `ctx.physics`) come
  through `Backend.extra`. In Oberon they raise an error that says they need
  `run_scene`.
- **Conformance:** seven scenarios (write timing, transforms and
  read-your-writes, attribute types, cameras, ray casts, scene lookups and
  despawn, input and ctx basics). They run in `oberon`'s
  `script_conformance_scenarios_match_expectations` (real Play loop and
  bridge) and in `tests/python/test_script_conformance.py` (real engine).
  Hot reload and error reports are unit-tested in `test_script_api.py`.
  Sounds and HUD stay covered by the end-to-end FPS tests.
- **Side effect:** `run_scene` no longer looks entities up by name once per
  scripted entity, which was O(n²). With 1000 scripted entities a headless
  frame went from 268 ms to 14 ms. The bridge went from 13.2 to 15.0 ms
  (JSON both ways included). Item #6 will measure properly.
- Entities spawned at runtime with a script now run it under `run_scene`
  too (handles are keyed by id, not name).

## 3. Game UI system ✅ done

**Decision: a full game-UI system**: text, widgets, custom fonts, layout and
focus, and a UI editor in Oberon. It's large, so it ships in phases; the
first phase is small and comes early (see *Order* below).

Building blocks already in place: `ab_glyph` (font rasterizing) is a
workspace dependency, Oberon bundles the Geist font, and `ctx.hud` already
draws images and rectangles in both Oberon (tiny-skia compositing) and the
engine (wgpu sprites).

### Phases

1. **Text** (quick win): `ctx.hud.text("100%", x, y, size=24,
   color=…, align="left" | "center" | "right")` with the built-in font,
   optional shadow/outline. Works in Oberon Play, `run_scene` and exports.
   The engine draws from a glyph atlas texture; Oberon draws through its
   canvas. The FPS gets its "100%" health label.

   ✅ **Done.** `automata_renderer::text` holds the built-in font (Geist
   Medium, moved out of Oberon's assets), the line layout, and a
   `TextAtlas`: glyphs are rasterized once into a 1024² texture and drawn
   as sprites. Oberon's Play HUD already went through the engine renderer,
   so it uses the same atlas instead of its tiny-skia canvas, and text is
   identical in Play, `run_scene` and exports. `ctx.hud.text` lives in the
   shared script API, so both runners validate the same way. `shadow` and
   `outline` take a colour or `True`. Multi-line text works. Under
   `run_scene`, `ctx.screen.measure_text` gives text's size. Oberon has no
   Python-side font metrics, so measuring there waits for phase 4
   (layout). The FPS shows its health percentage and an "ARENA CLEAR"
   banner.
2. **Widgets** (immediate mode, drawn from scripts each frame):
   `if ctx.ui.button("Play", x, y, w, h): …`, labels, progress bars,
   panels, images, toggles, sliders. Hover/pressed states. Clicks on UI are
   consumed, so pressing a button doesn't also fire the blaster. Mouse and
   touch (Android).

   ✅ **Done** (ROADMAP D1). `ctx.ui` is in the shared script API.
   - A press that starts on a widget or panel is held back from
     `ctx.input`.
   - The engine's input turns the first finger on a touch screen into the
     left button, which the Android player (E1) will pick up.
   - `examples/oberon/pause_menu` is the demo.
3. **Custom fonts:** `.ttf` / `.otf` from the project folder
   (`font="fonts/Pixel.ttf"`). They appear in the Assets tab, and export
   checks for missing fonts.

   ✅ **Done** (ROADMAP D2). `font=` also works on `ctx.ui` widgets, through
   `ctx.ui.theme.font`. Characters a font lacks fall back to the built-in
   font.
4. **Layout and focus:**
   - anchors (top-left, centre, bottom-right…) and sizes relative to the
     screen, so the UI fits any resolution, with UI scale for high-DPI and
     phones;
   - rows, columns and stacks;
   - keyboard / gamepad focus navigation;
   - screens (main menu, pause menu, HUD) that can be shown and hidden.

   ✅ **Done** (ROADMAP D3).
   - `ctx.ui.column` / `row` / `stack` with nine anchors, `ui.design_size`
     plus the saved `ctx.settings.ui_scale`, and a `ctx.ui.screens` stack
     whose modal screens block what's under them.
   - Arrow-key and gamepad focus, with gamepad buttons as `pad_*` key
     names everywhere. Oberon's Play now reads gamepads.
   - `ui.screen(name)` returns a truthy scope object, so phase 5's
     `ctx.ui.screen("hud").set(...)` can grow from it.
5. **UI editor in Oberon:** compose screens visually into UI documents
   (e.g. `hud.ui.ron`) on a canvas view with anchors, styles and a theme.
   Scripts bind to them by name:
   `ctx.ui.screen("hud").set("health", 50)`,
   `ctx.ui.screen("menu").clicked("play")`.

   ✅ **Done** (ROADMAP D4).
   - `ui/<name>.ui.ron` documents are edited in Oberon on a canvas with a
     widget tree, properties, preview sizes and per-document themes.
   - Scripts bind with `ctx.ui.screen(name).set / get / clicked /
     changed`, in Play, `run_scene` and exports.
   - `examples/oberon/shape_signal` is the demo.
   - The leftovers came in 0.1.5: completions of document, widget and
     animation names inside `screen("…")`, `set("…")` and `play("…")`;
     real images on the canvas; and resizing and reordering by dragging.
6. **Images, custom widgets and animations** (0.1.5, after the plan was
   done; asked for as "a full UI editor").

   ✅ **Done.**
   - Images: an Image widget's **Fit** (stretch, contain, cover, nine-slice,
     tile), **Region** and **Tint**, previewed in the editor. The same
     options work in `ctx.hud.image`, `ctx.ui.image` and `UiCanvas.image`.
   - Drawing: `ctx.hud` gained lines, polylines, circles, arcs, polygons,
     rounded rectangles and clipping. `ctx.ui.canvas` is a widget you draw
     yourself, and a document's **Custom** widget is drawn by
     `screen.on_draw`.
   - Animations: named animations in documents, with tracks of keys and
     33 eases, authored in the editor's Animation section with a canvas
     preview. Show and hide animations play by themselves. Scripts call
     `play` / `stop` / `playing`, or tween with `animate`.
   - `examples/oberon/control_room` is the demo.
7. **A universal UI format** (0.1.6; asked for "so we can create custom
   ui editors for it").

   ✅ **Done.**
   - `.ui.ron` and `.ui.json` hold one model and convert without loss.
     Files say `format` and `version`. `extensions` hold other tools'
     data, and Oberon keeps it.
   - A spec page (`docs/wiki/oberon/ui-format.md`) and a JSON Schema
     (`docs/ui-format/automata-ui-1.schema.json`), both checked in CI.
   - `oberon ui check | convert | schema`.
8. **Figma-style tools in Oberon's UI editor, and UI everywhere**
   (0.1.7; asked for "figma style ui design and creation" and to "use the
   actual game environment to make beautiful menus or interactive in game
   menus").

   ✅ **Done.**
   - Frames, shapes (rect, ellipse, line, path) and free text; per-node
     styles (fill or gradient, border, radii, shadow, opacity, blur).
   - Components with instances and overrides, and **Detach**.
   - Zoom and pan, multi-select (Shift-click, marquee), snapping with
     guides, align and distribute, nudging, grouping, copy and paste
     style.
   - Menus over the live scene with camera shots, panels in the 3D world
     you click, documents over entities with `bind`, and animation scene
     tracks (`@camera`, `@sound`, `@event`, `@entity/…`).
   - Format version 2 (`automata-ui-2.schema.json`); Oberon writes
     version 1 when nothing from version 2 is used. Spec, schema,
     `oberon ui check` and the script API's loader moved together.
   - `examples/oberon/starfall_title` is the demo.
   - 0.1.8 closed what was left: Oberon's scene view draws world and
     follow documents where the game puts them while editing (**View ▸
     Show UI in Scene**), keyboard and gamepad focus reach world panels
     (in reach) and entity UIs, and Starfall's **Options** works.
9. **Later, optional:** a Python UI studio built on nexa-ui
   (`pip install nexa-ui`). It would read and write the same format, as
   an example of an outside editor.

### Design notes and open questions

- **Immediate-mode API for scripts** (phases 1–4) fits the deferred frame
  model and both runner backends. **UI documents** (phase 5) are retained
  data that the same renderer draws.
- Theming: one default style matching AUTOMATA's look, overridable per
  document.
- Text features to settle: wrapping, rich text (colour spans), right-to-left
  text (probably out of scope at first).

---

## 4. Skeletal animation ✅ done

**Decision: everything**: clips, crossfades, Inspector preview, animation
events, root motion, and a visual animation state machine in Oberon.

### Phases

1. **Import and skinning:** ✅
   - Done: `automata_assets::anim` (rig, clips, sampling, palettes), glTF
     skins and node animation (rigid parts follow their node as one
     joint), GPU skinning (`vs_skinned` in the mesh and shadow shaders,
     128 joints, `DrawList::skinned_mesh`), and a Rust `Animator`
     component.
   - Read glTF skins (joints, inverse bind matrices) and animation channels
     (translation / rotation / scale; linear, step and cubic-spline
     interpolation).
   - GPU skinning in the renderer: four joint weights per vertex, a joint
     matrix buffer per skinned entity.
   - Shadows and the Oberon viewport use the posed mesh.
2. **Playback:** ✅
   - Done: `automata_scene::Animation` (saved in scene files) and an
     `Animator` with eased crossfades, `animate` / `command_animation` /
     `animation_state`; Python `at.Animation`, `view.animation` and the
     script API's `entity.animation`; Oberon's Inspector Animation section
     with a live preview and scrubber; `examples/oberon/robot_plaza`.
   - An Animation component: default clip, speed, play on start.
   - Script API: `entity.animation.play("run", loop=True, fade=0.2,
     speed=1.0)`, `.stop()`, `.playing`, `.time`.
   - Crossfading between clips.
   - In the Inspector: the clip list and a preview scrubber, so animations
     play in the editor without pressing Play.
3. **Events and root motion:** ✅
   - Done: ROADMAP B3 (events in `.import.ron`, `on_animation_event`,
     root motion driving the Character Controller).
   - Per-clip events stored in the model's import settings
     (`.import.ron`), e.g. `("run", 0.3, "footstep")`, delivered to
     scripts as an `on_animation_event(entity, ctx, name)` callback.
   - Optional root motion: the root bone's movement drives the Character
     Controller instead of sliding the feet.
4. **State machine:** ✅
   - Done: ROADMAP B4, with 2D blend spaces and layers with bone masks
     too. Manual: [`animation-graphs.md`](docs/wiki/oberon/animation-graphs.md).
   - An animation graph asset (e.g. `player.anim.ron`) holding:
     - states (clip, speed, loop) and 1D blend spaces (idle / walk / run
       by speed);
     - transitions with conditions on parameters (`speed > 0.1`, triggers
       like `jump`) and fade times.
   - Scripts only set parameters: `entity.animation.set("speed", v)`,
     `entity.animation.trigger("jump")`.
   - **Oberon graph editor:** a node canvas for states and transitions,
     with the active state highlighted live during Play.

### Notes and open questions

- Needs the shared scripting API (#2) first: the animation API goes into
  the shared layer once.
- Oberon's bridge protocol needs animation parameters and state in the
  per-frame messages.
- Example and test assets: a CC0 animated character (Kenney has some).
- Later: attachment points ("hold the blaster in the right hand bone"),
  2D blend spaces, additive layers, IK.

---

## 5. Mesh colliders ✅ done

**Shipped:** `Shape3D::Mesh` / `Shape3D::ConvexHull` (model path in the
scene; built at spawn with import settings and entity scale, shared per
model and scale), the box-fill rule (`automata_physics::box_fill`, Box at
≥ 90%), Inspector dropdown + Model row + error, export check,
`Collider3D.mesh` / `.convex_hull` in Python, mesh raycasts in Oberon Play
(triangles cross the bridge once per session), and Mesh platforms in the
FPS example. Details as built:

- A Mesh on a Dynamic body plays as its convex hull (with a warning);
  kinematic bodies keep their triangles, which suits moving platforms.
- **Fit Collider** keeps the shape you picked; swapping the model picks
  again.
- Shape casts sweep a model shape's convex hull.

The original decision:

**Decision: triangle meshes and convex hulls, chosen automatically.** Rapier
supports both natively.

- **Shapes:**
  - **Mesh** (triangle mesh): for scenery that never moves (no rigid body,
    or Fixed). Exact; ray casts hit the real triangles.
  - **Convex Hull:** works for moving objects (Dynamic / Kinematic).
- **Automatic choice on Add Collider / Fit Collider:**
  - model nearly fills its bounding box → **Box** (cheapest);
  - otherwise, static → **Mesh**;
  - otherwise, moving → **Convex Hull**.

  The Inspector shows the chosen shape, with a dropdown to override it.
- **Source data:** the scene stores a reference to the model, not the
  triangles. Colliders are built from the model after its import settings,
  and **the entity's scale is applied**. That also fixes "physics ignores
  scale" for these shapes.
- **Python:** `at.Collider3D.mesh("models/platform.glb")`,
  `at.Collider3D.convex_hull("models/crate.glb")`.
- **Validation:** a Mesh collider on a Dynamic body is an error in the
  Inspector and in export checks.
- **FPS example:** switch the platforms from approximate boxes to mesh
  colliders.

---

## 6. Performance baseline ✅ done

**Shipped:** `examples/bench/` (scene generator, the shared `bench.py`
script, and `run.py`, which prints the table), plus `oberon --bench`, a
headless Play harness. `run_scene` and exported games write frame stats
when `AUTOMATA_FRAME_STATS` is set. The bridge reports its script time in
each frame reply. `at.Game(fixed_delta=…)` and the player's
`--fixed-delta` make every frame advance 1/60 s, so physics doesn't run
catch-up steps. The numbers and limits are in the *Performance* guide
(`docs/wiki/guides/performance.md`).

Two fixes came out of the first run:

- **Ray casts were linear in the collider count** in both runners, so
  thousands of ray-casting scripts were quadratic. `ColliderSnapshot` now
  builds a BVH once it has 32 or more colliders, and the bridge buckets
  colliders in a grid. Physics at 5,000 entities in `run_scene` went from
  1,066 ms to 274 ms per frame. In Oberon Play, physics at 100 entities
  went from 24 ms to 7 ms.
- **Unpaced headless runs did catch-up physics steps** on slow frames, up
  to four per frame, which made the bench measure a spiral rather than a
  frame. Fixed with `fixed_delta`.

Baseline (2-thread Xeon VM): about 15 µs per plain scripted entity and
50 µs per scripted character controller in a game. Oberon Play takes 1.5
to 2 times as long.

The original decision:

**Decision: run on demand and publish the numbers in the docs** (no CI
tracking or failures).

- `examples/bench/`: a generated scene with **100 / 1,000 / 5,000**
  scripted entities. Each script moves its entity, reads an attribute and
  casts a ray; some scenes have physics bodies.
- Measured in **Oberon Play** (headless harness), **`run_scene`** and an
  **exported build**: average and 95th-percentile frame time, split into
  script time and engine time.
- `python examples/bench/run.py` prints a Markdown table.
- **Docs:** a *Performance* guide with the table, the machine and date, and
  practical limits ("keep scripted entities under N for 60 FPS"). Rerun
  before releases.
- Suggestion: take one quick measurement **before** the shared-API
  refactor (#2), so we know the refactor didn't slow things down.

---

## 7. Web export ✅ done (micropip and WebGPU still open)

ROADMAP E3. Games run in the browser with the same Python scripts as on
desktop and Android.

### Decisions

| Question | Decision |
|---|---|
| How Python runs | **Pyodide 314** (CPython 3.14 compiled to WebAssembly, the same Python version as Android). The engine is a Pyodide extension module: `automata._core` built for `wasm32-unknown-emscripten` (platform `pyemscripten_2026_0`: Emscripten 5.0.3, stable Rust ≥ 1.93). |
| Rendering | **WebGL2 now.** Under emscripten, wgpu 30 draws only through its GLES backend (WebGL2). Its WebGPU backend exists only for `wasm32-unknown-unknown`, which Python can't load extensions from. The renderer already avoids compute shaders and storage buffers (the GLES path), and WebGL2 runs in every current browser, phones included. WebGPU comes later, when wgpu supports it under emscripten. |
| Where Pyodide comes from | **Bundled in every export**, so a build is a self-contained folder or zip that works offline, on itch.io and on any static host. |
| Browsers | **Desktop and phone browsers.** Keyboard, mouse and gamepads, plus touch and the on-screen touch controls Android has. |

### Why not the alternatives

- **WebGPU through a separate wasm module** (engine on
  `wasm32-unknown-unknown`, Python in Pyodide): every API call would cross
  a hand-written JavaScript bridge, i.e. a second binding layer for the
  whole engine, and WebGPU support is still uneven across browsers.
- **JSPI (stack switching) so `game.run()` can block like on desktop:**
  Safari, and so every iPhone browser, doesn't support it.
- **Pyodide from a CDN:** a smaller upload, but games would break when the
  CDN is unreachable or changes.

### How it works

**The browser owns the loop.** A page can't block, so on the web
`game.run()` (and `at.run_scene`) sets the game up and returns, and each
`requestAnimationFrame` runs one frame. In the engine this is a **stepped
run**: `Application` keeps the run's state (input, renderer, draw list)
between frames instead of on `run`'s stack, and each step drives one frame
through the same `Host` trait the winit and SDL drivers use (attach the
surface, input, frame, render). Scripts don't change. Code written *after*
`game.run()` runs right away on the web instead of after the game ends.

**The page** (`index.html` plus a small `player.js`) loads Pyodide, installs
the engine wheel, unpacks the game into Pyodide's file system, points
emscripten at the canvas (`pyodide.canvas.setCanvas3D`) and runs the
player. DOM events (keys by `KeyboardEvent.code`, pointer, touch, wheel,
gamepads from `navigator.getGamepads()`, resize and device pixel ratio,
tab hidden or shown) are queued in JavaScript and handed to the engine at
the start of each frame.

**Audio** (phase 2): cpal has no emscripten backend, so kira mixes into a
`stream` backend: each frame renders that frame's sound where the game
runs, the page takes it (`web_audio()`) and posts it to an AudioWorklet,
which plays it after a ~50 ms buffer. The page starts sound on the first
click, key or tap, as browsers require. See `web/README.md`.

**Games and saves** (phase 3): a web game is the exported game folder,
zipped (`automata-cli stage --zip`), run with `automata.player` as on
desktop. Saves and settings live in `/data/<game>`, an IDBFS mount kept in
IndexedDB; the file store calls `script_api.store_hooks` after each write
and the page syncs right after. Touch controls show when the main pointer
is coarse.

**Template and build** (phase 4): the `web` template is Pyodide's core
files, the engine wheel, `index.html`, `player.js` and the audio worklet
(`web/ci/template.sh`), published as `automata-template-web.tar.gz`.
`automata-cli build --target web` copies it, adds `game.zip` (byte for byte
what `stage --zip` writes) and `player.json`, titles the page, and writes
`build/web/<name>/` plus `<name>-<version>-web.zip` with `index.html` at the
top, for itch.io. `automata-cli serve` plays a build locally; Oberon has
**Build ▸ Build for Web** and **Play in Browser** (build, serve on port
8060, open the browser). CI builds Coin Run that way and plays it.

### Phases (each tested in CI in headless Chromium, WebGL2 through SwiftShader)

1. **Spike:** the stepped run in the engine (tested on desktop). The engine
   wheel builds for Pyodide in CI. A page runs a spinning-cube game, and CI
   loads it in headless Chromium, checks frames run and a screenshot shows
   the cube, and reports download size and startup time (the prototype
   NEXT_PLANS #1 asked for).
2. ✅ **Input and lifecycle:** keyboard, mouse (pointer lock for mouse look),
   wheel, touch, gamepads, resizing and high-DPI, pausing in a hidden tab,
   fullscreen. Audio through an AudioWorklet. CI drives the test game with
   fake keys, mouse, touches and a fake gamepad (`web/ci/input_checks.mjs`).
3. ✅ **Real games:** the player runs a game from `game.zip`, with saves and
   settings in IndexedDB. Coin Run plays in CI: keys reach scripts, the
   setting survives a reload, and touch controls show on a touch screen.
4. ✅ **Template and build:** the `web` template is published to the
   `export-templates` release. `automata-cli build --target web` and
   Oberon's **Build for Web** produce a folder and an itch.io-ready zip.
5. ✅ **Size and startup:** the standard library without what a browser
   game can't use, its start-up modules and the engine's Python
   precompiled, an empty package index, preloads. Start-up halved; CI
   holds the budget (18.5 MB, 11 MB gzipped, first frame within 3 s).

### Open questions

- WebGL2 limits the renderer may hit: answered. Depth textures can't be
  loaded in GLSL, so those passes compare or bind them as float; the
  Beautiful preset's soft shadows search blockers with compares, and every
  preset builds on WebGL2 (`every_shader_translates_for_webgl2`).
- Download size: Pyodide is about 13 MB (about 6 MB gzipped), plus the
  engine. Phase 1 measures it.
- Python packages from PyPI in web builds (micropip): later.

---

## 8. Multiplayer ✅ done

ROADMAP F1. Two to a handful of players in one game, over the internet or a
LAN, with the same scripts and scenes as single player. Planned in its own
round: what was decided, why, what it costs, and what's still open.

**Agreed scope:** two stages. **Stage 1** (F1a–F1h) is co-op and party
games: each player's avatar is simulated by its owner, the server runs
everything else. It covers every way of finding a game (LAN, direct
address, a self-hostable join-code relay, Steam), browser players and
dedicated servers. **Stage 2** (F1i) adds server-checked movement with
prediction and correction, plus lag compensation, for competitive games.
Stage 2 builds on stage 1's replication; nothing is replaced.

### What the engine has today, and what that means

| Fact | Consequence |
|---|---|
| Python hosts the engine on every platform (CPython on desktop and Android, Pyodide in the browser). | Networking can live in Rust (one implementation, tested once) and be driven from both runtimes. |
| Two runtimes run scenes: exported games and `run_scene` (scripts in process, `automata-python/src/game.rs`), and Oberon's Play mode (physics in the editor, scripts in a separate Python process over a pipelined JSON bridge). | Replication reads and writes the **Rust ECS world** (transforms, velocities, animation, attributes), not the Python records, so both runtimes share it. Scripts reach it through one more record key, like `vid` for video. |
| Physics is rapier 0.36 at a fixed step; scripts are ordinary Python with `random`, dicts and floats. | Nothing is bit-for-bit deterministic across x86, ARM and wasm, so **lockstep is out**. Each object has one machine in charge of it, which sends its state to the others. |
| **Behaviour scripts can't spawn entities in Oberon's Play mode** (only `run_scene`'s game-loop `ctx.scene.spawn` can). | Spawning a player's avatar when they join needs it. It comes first, as its own phase, and is useful without networking too. |
| Scene entities have no stable id; the file's order is the same on every machine. | Scene-placed objects are matched by their position in the loaded scene, and joining checks that both sides loaded the same scene (a content hash). Spawned objects get ids from the server. |
| A browser page can't open UDP sockets (Pyodide has none at all). | Browser players connect over **WebSockets** (later maybe WebRTC). A page served over HTTPS (itch.io) may only use `wss://`, so a server that browsers join needs a TLS certificate. |
| Steam is bound through ctypes (E4). | Steam lobbies, invites and Steam's relay (no port forwarding, encrypted) can be added the same way, as another transport. |
| `--headless` runs already exist (player, `run_scene`, CI). | A dedicated server is the headless player with networking on, and needs no new runtime. |

### Decisions

| Question | Proposal |
|---|---|
| Topology | **Client–server.** One machine is the server: a player who hosts and plays (a *listen server*) or a headless *dedicated server*. Clients talk only to it. Not peer-to-peer meshes. |
| Who decides what | **Per object, chosen in the Inspector.** *Server* objects (enemies, doors, crates, scores) are simulated on the server and shown on clients. *Owner* objects (each player's avatar) are simulated by the player who owns them, so their own movement has **no delay**, and the server passes it on with sanity limits (speed, teleports). Stage 2 adds a third choice, *Server (predicted)*, for competitive games. |
| How clients show others | **Snapshot interpolation:** the server sends changed state about 30 times a second (the simulation stays at 60). Clients show other objects about 100 ms in the past, blended smoothly between snapshots, and extrapolate briefly over a lost packet. On clients, server objects' bodies become kinematic, driven by the snapshots. |
| Scripts | **The same scripts run on every machine.** `entity.net.mine` / `ctx.net.server` say where code is in charge, and replicated state from the object's authority overwrites the local copy each tick. Attributes marked *synced* in the Inspector (health, score) are replicated variables. |
| Messages | `ctx.net.send(name, data, to=...)` (reliable or not), received with the existing `ctx.subscribe("net:<name>", fn)`. A message carries its sender. Data is plain values (numbers, text, lists, dicts), with a size limit. |
| Library | **[renet](https://github.com/lucaspoffo/renet)** (MIT/Apache) for connections and channels (reliable-ordered, reliable-unordered, unreliable), fragmentation, acks and RTT. Its core is **sans-IO**: bytes in, bytes out, so it doesn't care whether they came by UDP, a WebSocket or Steam. Its only dependencies are `bytes`, `log` and `octets`, and it has an in-process local client for the host. Replication, interpolation and spawning are ours, because they're tied to our ECS, scenes and scripts. |
| Transports | **UDP** on desktop and Android (renet's netcode handshake, which refuses other games and versions and resists spoofing). **WebSocket** for browser players: the page's JavaScript carries the bytes, like it already does for input and sound. The server listens for both. **Relay**: host and players connect out to a relay, which forwards their packets (no port forwarding). **Steam** networking messages through the ctypes binding. **In memory** for tests and Oberon. |
| Finding a game | **All of them**, in this order: LAN discovery and a direct address (F1e); a **join-code relay** (F1g) that anyone can host with `automata-cli relay`, and that a game names in `build.ron` (we don't run a public one); **Steam** lobbies, invites and relay (F1h). The game's scripts see one API: `ctx.net.host(...)`, `ctx.net.join(address or code)`, `ctx.net.lan_games`. |
| Testing | A **link conditioner** (added latency, jitter, loss, duplication) in the core, used by the tests and offered in Oberon. Most tests run a server and clients **in one process**, headless and repeatable. CI also runs real UDP between processes, a browser client in headless Chromium, and (later) the Android emulator. |
| New code | A crate `automata-net` (renet plus transports and the link conditioner) and a module `automata_core::net` (replication, interpolation, spawning, the `NetworkObject` component), driven by both runtimes like video and audio already are. Python gets `ctx.net`, `entity.net` and `at.NetworkObject`; Oberon gets a **Network** section in the Inspector and multiplayer Play. |

### How a game would use it (sketch)

```python
# scripts/lobby.py, on an empty "Game" entity
def start(entity, ctx):
    ctx.subscribe("net:player_joined", lambda m: ctx.scene.spawn(
        "prefabs/player.prefab", position=(0, 1, 0), owner=m.data["player"]))

def update(entity, ctx):
    if ctx.net.offline and ctx.input.just_pressed("h"):
        ctx.net.host(port=7777, max_players=4)       # play and let others join
    if ctx.net.offline and ctx.input.just_pressed("j"):
        ctx.net.join("192.168.1.20:7777")            # or a LAN game from ctx.net.lan_games

# scripts/player.py, on the player prefab (Network: Authority = Owner)
def update(entity, ctx):
    if not entity.net.mine:
        return                                       # someone else's avatar: just shown
    x = ctx.input.axis("a", "d")
    z = ctx.input.axis("w", "s")
    entity.character_velocity = (x * 5.0, 0.0, z * 5.0)
    if ctx.input.just_pressed("fire"):
        ctx.net.send("shoot", {"from": entity.position}, to="server")
```

In Oberon, the player prefab gets a **Network** section: *Authority:
Owner*, *Sync: Transform, Velocity, Animation*, *Synced attributes:
health*. **Play** gets a *Players: 2* option, which runs Oberon as the host
and opens one more game window as a client, plus *Simulate: 100 ms, 2 %
loss*. The Profiler shows round-trip time, bytes per second and snapshot
sizes.

### Why not the alternatives

- **Lockstep or rollback (GGPO-style):** these need every machine to
  compute exactly the same thing. Python scripts and rapier across
  x86/ARM/wasm don't, so one stray float would desync the game. Rollback
  also re-runs physics and scripts several times a frame.
- **Peer-to-peer meshes:** every peer sends to every other, and cheating and
  NAT problems multiply. Steam's relay gives the "no server to run" benefit
  inside client–server anyway.
- **Server checks everything from the start (prediction and correction for
  every object):** this is right for competitive shooters. But it needs
  each player's movement replayable from inputs, which means rerunning
  their Python script for past frames, and it delays the first playable
  release a lot. As a later, opt-in mode for Character Controllers, it fits
  on top of the same replication.
- **Writing the connection layer ourselves:** reliable channels,
  fragmentation, acks and congestion are solved, testable problems. renet
  is small enough to vendor and read.
- **QUIC / WebTransport (quinn, wtransport):** good, but heavier
  (TLS and certificates on every connection, including LANs). WebTransport
  isn't in every browser yet, and needs `wasm32-unknown-unknown` crates
  where our web build is emscripten.
- **Networking in Python (`socket`, `asyncio`):** it can't run in the
  browser, it would be implemented twice for Oberon's out-of-process
  scripts, and Python code on the hot path costs frame time.

### Phases (each ships and is tested on its own)

| Phase | What | Size |
|---|---|---|
| **F1a** ✅ | **Spawning from scripts** everywhere: `ctx.scene.spawn(prefab, position=, rotation=, name=)` in behaviour scripts, in Oberon Play and `run_scene` alike, returning the new entity. Spawned entities get ids that scripts can keep. | M |
| **F1b** ✅ | **Connections:** `automata-net` (renet, UDP, in-memory transport, link conditioner), plus `ctx.net.host/join/leave`, players, `net:player_joined` / `player_left` / `disconnected` events and `ctx.net.send`. Two headless processes talk in CI. | M |
| **F1c** ✅ | **Replication:** the `NetworkObject` component (scene file, Python, Inspector), with Server or Owner authority, snapshots with delta compression, interpolation, network spawn and despawn, ownership, synced attributes, and late joiners getting the full state. | L |
| **F1d** ✅ | **Oberon and an example:** Play with 2–4 players (extra client windows), network simulation, the Profiler's network view, and a small co-op example (e.g. 2–4 players pushing crates onto pads), with headless tests that play it with latency and loss. | M |
| **F1e** ✅ | **LAN and dedicated servers:** LAN discovery, joining by address, and a **dedicated server** build target (headless Linux, `automata-cli build --target server`). | M |
| **F1f** ✅ | **Browser players:** the WebSocket transport (the page's JavaScript and the server), a guide to `wss://` for itch.io, and CI with a headless Chromium client joining a native server. | M |
| **F1g** ✅ | **Join-code relay:** `automata-cli relay` (UDP and WebSocket), short join codes, `relay:` in `build.ron`, `ctx.net.host(relay=True)` / `ctx.net.join("ABCD-12")`, and CI with host and players behind the relay. | M |
| **F1h** ✅ | **Steam:** lobbies (create, list, join, invite through the overlay) and the Steam networking transport (peer-to-peer through Steam's relay, encrypted). Tested against a fake `steam_api` library, as E4 is, until a Steamworks account is available. | M |
| **F1i** ✅ | **Stage 2, competitive:** *Server (predicted)* authority, where inputs go to the server and clients predict and correct Character Controllers. **Lag compensation**: the server checks hits (`ctx.physics.raycast(..., at=player)`) against where things were on the shooter's screen. Interest management (only nearby objects are sent) and smaller, quantized snapshots. | L |

F1a–F1d make a playable co-op game over a LAN or a direct address. F1e–F1h
are independent of each other, and F1i needs only F1a–F1d.

### Risks and costs

- **Size:** renet and the transports are small (tens of KB). The Android
  budget has 0.7 MB of room left and the web budget 0.5 MB, which is enough.
- **Oberon's pipelined scripts** can run a frame or two behind physics.
  That's fine for owner-authority avatars (the owner's own script drives
  them), but tests must cover it.
- **NAT:** direct IP over the internet needs the host to forward a port.
  LAN, the join-code relay, Steam and dedicated servers don't. We ship the
  relay as a program (`automata-cli relay`) that a game's makers host
  themselves; we don't run a public one for every game made with the
  engine.
- **Security:** plain UDP is unencrypted (fine for LAN and casual games),
  while Steam and `wss://` are encrypted. Owner authority trusts each player
  about their own avatar, so the server only applies sanity limits (speed,
  teleports). Encrypted UDP with connect tokens (renet's secure mode) needs
  a backend to issue tokens, which is a later option.
- **Android:** receiving LAN broadcasts needs a multicast lock on some
  phones (one Java call in the launcher). Testing a phone against a desktop
  host has to be manual; CI covers the emulator against a server on the
  runner.

### Answered in planning

1. *What kind of games?* Co-op and party games first (stage 1), then
   competitive (stage 2, F1i), with lag compensation.
2. *How do players find each other?* All the ways: LAN and direct address,
   a self-hostable join-code relay, and Steam (tested against a fake Steam
   library until a Steamworks account exists).
3. *Browser players?* Yes, in stage 1 (F1f).
4. *Dedicated servers?* Yes (F1e).

### Still open

- ~~The co-op example's game~~: decided in F1d. Crates onto pads
  (`examples/oberon/coop_crates`): one lane, avatar and crate per player,
  and a gate that opens when every player's pad is covered.
- Encrypted UDP with connect tokens (renet's secure mode) needs a backend
  to issue tokens; the relay could become that backend later.
- LAN search covers ports 7777–7786 on one broadcast domain (decided in
  F1e). Games hosted on other ports are joined by address. Testing a phone
  against a desktop host stays manual; the Android emulator's NAT can't
  receive broadcasts from the runner.

---

## 9. Keyframe animation and cutscenes ✅ done (multiplayer time sync still open)

ROADMAP G1 and G2. Asked for after F1a: Oberon can play and blend clips
(the B4 graph editor is its Animator) but can't **make** an animation, and
has nothing to **lay out a cutscene** with. Today clips come from Blender
or Mixamo, and a cutscene is a video (F2) or a hand-written script that
flies the camera between Empty markers with tweens (the camera rail
tutorial). The proposals below stand unless you change them; they're
queued after F1 in ROADMAP's run order and can move up at any time.

### What the engine has today, and what that means

| Fact | Consequence |
|---|---|
| The `Animation` component plays a model's glTF clips (skeletal and node), alone or picked by a graph (`.anim.ron`), with events, root motion and IK. | Keyframe clips plug into the **same component and graphs**: a door's Open/Close clips get the same `entity.animation.play`, events, graph editor and live view as a character's. No second animation system. |
| Clips animate a model's own nodes and bones. Entities and components (lights, materials, attributes) have nothing that animates them over time except tweens. | A keyframe clip animates **entity properties by path** (`transform.position`, `mesh_visual.color`, `point_light.intensity`, `attributes.hp`), on the entity and its named children. |
| Prefabs, materials, graphs and UI documents are RON files with an Oberon editor whose text stays the truth. | Clips (`.clip.ron`) and cutscenes (`.cutscene.ron`) follow suit: diffable files, Edit as Text, one undo step per edit, a Python builder for tests and generators. |
| Both runners (Oberon Play over the bridge, `run_scene`) are held to the same results by the script conformance suite. | Clips and cutscenes are evaluated **in Rust on the ECS world**, so both runners share them; scripts only start, stop and query them. |
| There's no general "hidden" flag on entities. | Cutscenes need show/hide: G2a adds a `Hidden` marker that the renderer, physics queries and scripts respect (`entity.visible`). |

### Decisions (proposed)

| Question | Proposal |
|---|---|
| Where keyframe clips live | `.clip.ron` files in `anims/`: length, loop, tracks and events. A track is a target (`""` for the entity itself, or a child's name), a property path and keys `(time, value, ease)`. Eases are step, linear, smooth (auto tangents) and the 31 tween curves; bezier tangents are editable in the curve view. |
| How they play | The Animation component gets a **Clip Files** list next to the model's clips. Their names (`door_open`) work everywhere a clip name does: `Clip`, graph states, blend spaces, `entity.animation.play`, crossfades and events (`Door:animation:opened`). An entity without a model can have an Animation with only clip files. |
| What can be keyed | Transform (position, rotation, scale), mesh colour and emissive, light colour, intensity and range, camera eye, target and FOV, attributes (numbers, vectors, colours, bools as steps), material parameters of custom shaders, and audio volume. A property the entity lacks is a warning in `automata check`, not a crash. |
| Making them in Oberon | An **Animation** panel along the bottom: a dope sheet (a row per track, keys as diamonds), a time ruler with a scrubbing playhead that previews in the scene view, **Record**, which turns any change in the viewport or Inspector into a key at the playhead, box select, drag, copy and paste, and a curve view for the selected tracks. An events row places named events. |
| Character clips | Phase G1c: pose a rigged model's bones with the rotate gizmo and key them, so short clips (a wave, a lever pull) need no Blender. Mixing keyed bones over a playing clip is left out. |
| Cutscene files | `.cutscene.ron` in `cutscenes/`: length and **tracks**, each bound to a scene entity by name. Track kinds: **Camera** (shots: eye, target, FOV with cuts or blends, or "look through camera X"), **Animation** (play a clip or graph state on a character at a time, with fades), **Keyframes** (an inline clip moving objects), **Audio** (a sound at a time, with fades), **Video**, **Show/Hide**, **Events** (published as `cutscene:<event>` for scripts), **Subtitles** (localized `ctx.tr` keys) and **Fade** (to and from a colour). |
| How a game plays one | `ctx.cutscene.play("cutscenes/intro.cutscene.ron", skippable=True)`, `.skip()`, `.playing`, `.time`, and `cutscene:finished` / `cutscene:skipped` channels. While it plays it drives the camera and, by default, the player's input is held (`hold_input=False` to keep it). Skipping jumps to the end state, so everything lands where the cutscene leaves it. A **Cutscene** component with Play On Start covers intros without code. |
| Making them in Oberon | A **Timeline** tab: tracks on the left, bars and keys on a time ruler, drag and trim, snapping, the scene view looking through the cutscene camera while scrubbing, play in the editor without pressing Play, **Add Shot From View**, and Record shared with G1. |
| Python | `at.Clip` and `at.Cutscene` builders (and `save`), `view.animation` and `ctx.cutscene` in `run_scene`, so tests and generators work headless. |
| Multiplayer | Cutscenes play locally on each machine. With F1, the server starts them with a net message; syncing their time is later. |

### Why not the alternatives

- **A separate keyframe animator component**: two systems that blend
  badly with each other. One Animation component keeps graphs, events and
  the live view for doors and characters alike.
- **Cutscenes as scripts only**: they work today but can't be seen or
  timed in the editor, which is what was asked for.
- **Cutscenes as clips**: one clip can't play other entities' graphs,
  sounds and videos, or hold input; a timeline of tracks can, and reuses
  clips inside it.

### Phases (each ships and is tested on its own)

| Phase | What | Size |
|---|---|---|
| **G1a** | **Keyframe clips**: the `.clip.ron` format, evaluation in Rust for every keyable property, Clip Files on the Animation component (names usable in graphs, events, crossfades), both runners, `at.Clip`, `automata check`, conformance tests. | M |
| **G1b** | **Oberon Animation panel**: dope sheet, playhead preview, Record, key editing, curve view, events row, undo, Edit as Text, live view during Play; an example (a door, a lift and a pulsing light). | L |
| **G1c** | **Bone posing**: rotate a rigged model's bones in the viewport and key them into a `.clip.ron`, with mirror-pose and rest-pose buttons. | M |
| **G2a** | **Cutscene runtime**: the `.cutscene.ron` format, every track kind, `Hidden` / `entity.visible`, `ctx.cutscene`, the Cutscene component, skipping to the end state, both runners, `at.Cutscene`, `automata check`. | M |
| **G2b** | **Oberon Timeline**: the editor tab, preview through the cutscene camera, Add Shot From View, trimming and snapping, Record; an example intro cutscene that hands over to the game. | L |
| **G2c** | **Cutscenes in cutscenes, and letterbox bars**: a Cutscene track playing another `.cutscene.ron` on the parent's clock (scrub, skip, check for cycles, open from the Timeline), and a Letterbox track. Done. | M |

### Still open

- ~~Whether to key IK targets (a hand reaching a lever) as well as
  bones.~~ Not now (left to me after K2b): bone keys pose characters, and
  IK keys need IK solved while a cutscene plays. Worth it once a game
  needs it. Laying keyed bones over a playing clip waits too.
- ~~Whether a cutscene may contain another cutscene.~~ Yes (after K2b):
  ROADMAP G2c.
- Subtitles in a plain `at.Game` loop show as written; only behaviour
  scripts translate string-table keys (the engine has no tables of its
  own outside the script host).
- Cutscenes in multiplayer: G2a plays them locally on each machine; the
  server starting one with a net message is left to the game's scripts.
- ~~Letterbox bars as a track kind, or left to the Fade and Subtitles
  tracks.~~ A track of their own (left to me after K2b): ROADMAP G2c.

## 10. Physics improvements ✅ done

ROADMAP H1–H3. Asked for before release ("can we improve the physics
library"), with the widest scope offered: fixes and game feel, more things
that move (vehicles included), and identical results on every machine.
Run before everything else left on the roadmap.

### What the engine has today, and what that means

| Fact | Consequence |
|---|---|
| Physics is Rapier 0.36 (2D and 3D), wrapped by `automata-physics`: bodies, ball/box/capsule colliders (plus mesh and convex hull in 3D), characters, joints, ragdolls, water, terrain heightfields and tilemap colliders. | Improvements extend the wrapper and the components; no engine switch. Rapier already has what the plan needs (collision groups, CCD, locked axes, a ray-cast vehicle controller, enhanced determinism, serializable worlds), all in `vendor/`. |
| The core runner (`automata-core` `step_physics`: exported games, web, Android, `run_scene`) adds a step whenever less than one step of time has built up, so physics runs once per drawn frame at least. Oberon Play doesn't. | **A real bug**: on a 144 Hz screen a 60 Hz game runs about 2.4× too fast, and the two runners disagree. H1a fixes it first. |
| Drawn positions are the last physics step's, with no smoothing. | Stutter whenever the frame rate isn't a multiple of 60 Hz; H1a interpolates. |
| Colliders have no layers; queries filter only sensors and one excluded entity. | H1b adds named layers and a matrix. |
| Scripts can `raycast`, check `grounded` and read `water_height`; shape casts exist in Rust but not for scripts. | H1e exposes casts and overlaps through `script_api.py` so both runners match (done: both answer from the same snapshot code). |
| F1i (competitive play) needs to rewind and replay physics. | H3a's determinism and snapshots come before F1i. |

### Decisions

| Question | Decision |
|---|---|
| Fixed step | Step on accumulated time only, cap catch-up at 5 steps a frame (as Oberon Play does), and **interpolate** drawn transforms between the previous and current step. Teleports (setting a position from a script) skip interpolation for that body. A **Physics Rate** project setting: 30, 60 (default) or 120 Hz. |
| Layers | 16 named layers per project (`Default` first), a symmetric matrix in Project Settings, and per collider **Layer** + **Collides With** overrides. Queries take `layers=["Enemies", ...]`. Saved by name, so renaming a layer is a project-wide edit in Oberon. |
| One-way platforms | A collider flag with a direction (up by default). Characters and bodies pass through from below and land from above; `entity.drop_through()` lets a character fall through for a moment. Works per tile on tilemaps. |
| Fast bodies | A **Fast** checkbox turns on continuous collision for that body only, since it costs time. |
| 2D shapes | Convex polygon, segment, polyline (open or closed); tilemaps merge solid cells into outlines. Concave sprite outlines split into convex parts. |
| Debug view | One switch in Oberon (view and Play) and `ctx.physics.debug` in games, drawn with the existing gizmo lines; colours by body type and layer. |
| Moving platforms | Kinematic bodies pass their motion to characters standing on them (and their rotation, for spinning platforms). Dynamic bodies ride by friction, as now. |
| Force zones | A **Force Zone** component on a sensor: directional (wind, current, conveyor belt in the air), radial (gravity well, explosion) or impulse once (jump pad), with falloff. |
| Vehicles | Rapier's ray-cast vehicle in 3D: a Vehicle component with wheel entries bound to model nodes; `entity.vehicle.throttle/steer/brake`, default keys and gamepad. 2D cars are a simpler top-down model with grip. |
| Determinism | Turn on Rapier's `enhanced-determinism` for both 2D and 3D, if the benchmark costs stay small (see open questions). Physics steps are numbered; scripts that change physics do it inside the step order. CI runs the same scene on Linux x86_64, Windows, macOS arm64, Android and the web and compares hashes. |
| Snapshots and replays | `ctx.physics.snapshot()` returns an opaque in-memory blob of bodies, colliders, joints and contacts; `restore(blob)` rewinds. Replays record per-tick input, not state, plus the game's build hash. |

### Why not the alternatives

- **Switching to another physics engine** (Jolt, Box2D v3): bigger
  rewrites, C++ (against the pure-Rust, `unsafe`-free build, and harder on
  the web), and Rapier already covers every item above.
- **Variable-step physics**: simpler, but unstable stacks and joints and
  no determinism.
- **Determinism through fixed-point maths**: exact, but a fork of the
  physics engine; Rapier's mode gives the same guarantee across IEEE-754
  platforms.

### Phases (each ships and is tested on its own)

| Phase | What | Size |
|---|---|---|
| **H1a** ✅ | Fixed step bug, interpolation, Physics Rate setting, both runners. | M |
| **H1b** ✅ | Collision layers and matrix, queries by layer. | M |
| **H1c** ✅ | Locked axes, Fast (CCD), max speed, one-way colliders. | M |
| **H1d** ✅ | 2D polygons, segments, polylines, merged tilemap outlines, Outline From Sprite. | M |
| **H1e** ✅ | Show Colliders everywhere; shape casts and overlaps for scripts. | M |
| **H2a** ✅ | Moving platforms that carry, surface speed, Force Zones. | M |
| **H2b** ✅ | Vehicles (3D ray-cast, 2D top-down) and a kart example. | L |
| **H3a** ✅ | Enhanced determinism, cross-platform hash checks, snapshots. | L |
| **H3b** ✅ | Input replays and Oberon's replay view. | M |

### Decided along the way

- Enhanced determinism is always on: it slowed the Lagoon, FPS and
  1000/5000-body benchmarks by no more than the noise (about 2 % at
  most), far under the 10 % that would have made it a project setting.
- Replays play back through the same runner that recorded them (Oberon's
  Play, `run_scene` or an exported game), so Play now steps in lockstep
  with the script runner. Scrubbing starts the run over and runs ahead
  rather than restoring physics snapshots, because only that brings back
  the scripts' own state as well.

### Still open

- Whether vehicles should also support tracked vehicles (tanks) and
  bikes. H2b ships wheeled vehicles with any number of wheels; tanks
  and bikes wait for a game that needs them.

## 11. Level editor ✅ done

ROADMAP I1–I2. Asked for before release, both the 2D and the 3D sets,
after physics.

### What the engine has today, and what that means

| Fact | Consequence |
|---|---|
| Oberon places, moves, rotates and scales entities with gizmos and grid snapping, duplicates them, and drags prefabs into the scene. | The new tools build on the same selection, undo and gizmo code. |
| Tilemaps (C6) have a tile brush, an eraser and 16-tile auto-tiles; cells are numbers in a RON file. | Flips and rotations need bits in the cell; old maps stay valid (no bits = no flip). |
| Terrain (A13) has sculpt and paint brushes over a heightmap. | The prefab scatter brush reuses its brush cursor and stroke code. |
| There's no way to make level geometry in Oberon; walls and floors are primitives or imported models. | I2a's Blocks fill the gap that Hammer- or ProBuilder-style blockout covers elsewhere. |

### Decisions

| Question | Decision |
|---|---|
| Tile tools | Brush, rectangle, line, fill, picker and select tools in the 2D view's toolbar, with shortcuts (B, R, L, F, Alt-click, S). Stamps are saved in the project (`stamps/*.stamp.ron`). |
| Flipped tiles | Cell values keep their meaning; high bits store flip X, flip Y and a 90° rotation. |
| Layers | A 2D level's layers are child entities (tilemaps, object groups, backgrounds) listed in a Layers panel; parallax is a component on the layer. |
| Rule tiles | `.rules.ron` files: patterns over the 8 neighbours with "same", "other" and "any", random variants with weights, and animated tiles. The 16-tile auto-tile stays and keeps working. |
| Blocks | A Block component (kind, size, per-face material and UV offset). Subtract blocks cut the solids they overlap. The game gets the baked mesh and collider, so blocks cost nothing at run time. |
| Scatter | Painted copies are real entities grouped under one parent, so scripts and saving work as usual; large counts draw instanced (A11). |
| Snap points | A **Snap Point** marker on prefab children; dragging snaps to the nearest compatible point within a radius, and Shift turns snapping off. |

### Phases

| Phase | What | Size |
|---|---|---|
| **I1a** ✅ | Tile tools, stamps, flipped and rotated tiles. | M |
| **I1b** ✅ | Layers panel, parallax, rule tiles; a second Pixel Peaks level. | L |
| **I2a** ✅ | Blocks: shapes, face handles, world UVs, subtraction, baking. | L |
| **I2b** ✅ | Prefab brush and scatter. | M |
| **I2c** ✅ | Snap points, vertex and surface snapping, Array; a 3D level built in Oberon. | M |

### Settled

- Blocks stay parametric shapes plus subtraction (I2a), so scene files
  keep a few numbers per block instead of triangles. **Convert to Mesh** is
  the way out to a plain mesh when a shape needs more than that.

## 12. AI game-making through MCP ✅ done

Status: Track J is done (J1a–J2c). The server is **Puck**
(`puck-mcp`). It lives in this repository as the self-contained package
`tools/puck` for now (the user's choice), ready to move to its own
repository.
- It works on files (`oberon scene`, `oberon run`).
- It also drives the open editor live over the link (its `editor_*`
  tools), or an editor without a window (`oberon serve`).

- Setup guides cover Claude Code, Cursor, Codex, VS Code and Claude
  Desktop. `puck-mcp --client-config` prints each client's snippet.
- A scripted MCP client builds a platformer, a shooter and a 3D walk in CI.
- Releases come from a `puck-v*` tag: PyPI, then the MCP registry as
  `io.github.x017/puck`.
- The first release waits on one step only you can do: a trusted
  publisher on pypi.org (details under J2c in the roadmap).

ROADMAP J1–J2. Asked for after H1c: "a full fledged MCP capable of
creating games with Claude Code, Cursor and other harnesses", added to the
roadmap (after animation, before release), possibly in its own repository
under its own name.

### What the engine has today, and what that means

| Fact | Consequence |
|---|---|
| Scenes, prefabs, materials and UI are RON files; scripts are plain Python. An assistant can already write them as text. | The value of an MCP server is what plain file editing lacks: knowing the components and their fields, checking the result, running the game and **seeing** it. |
| `at.Scene` / `at.Entity` build and save scenes from Python, and `at.run_scene(..., headless=True)` plays one for N frames. | The server can make and change scenes through the real engine types (so the files are always valid), and play them without a window. |
| `automata-cli check` reports problems as text; `oberon new/run/test/export/bench/doctor` cover the rest. | These need machine-readable output (JSON) so a server or CI can act on them. |
| Oberon renders offscreen (its screenshot example, CI under lavapipe), but there's no headless "run N frames, save a picture" command. | J1a adds one, so an assistant can look at what it built. |
| Oberon has no way for another program to talk to it. | J1b adds a local editor link; without it the server works on files and Oberon reloads them. |

### Decisions (proposed)

| Question | Proposal |
|---|---|
| Where the code lives | **Split.** The engine repository gets the engine-side pieces that any tool can use (JSON output, headless captures, the component schema, an editor link, docs for language models). The **MCP server** lives in its own repository and talks to the engine only through those, so it can release on its own schedule and be listed in MCP registries. |
| Language | **Python**, with the official MCP SDK. It imports the `automata` package for scenes and headless runs, and installs the way Claude Code, Cursor and Codex expect (`uvx <name>`, or `pip install`). |
| Name | Its own name, since the plain `automata-mcp` is taken on PyPI by another project. Ideas: **Puck** (`puck-mcp`; Oberon's helper in *A Midsummer Night's Dream*, free on PyPI) or `oberon-mcp` (free, plainer). |
| Compatibility | The engine reports a tool-protocol version in `automata --version --json` and the editor link's handshake; the server says which versions it supports and refuses others with a clear message. |
| Safety | Files are written only inside the open project. The editor link listens on localhost only, is off until Oberon or the user turns it on, and needs a token. Every editor change is a normal undo step. |
| What the assistant gets | **Tools** (actions), **resources** (the docs, the component schema, the project's files and scenes) and **prompts** (starting points such as "a 2D platformer", "a 3D walking scene"). Pictures come back as image content, so the model sees them. |

### Tools (sketch)

| Group | Tools |
|---|---|
| Project | `new_project(template)`, `project_info`, `list_assets`, `import_asset` |
| Scenes | `scene_tree`, `add_entity`, `set_component`, `remove`, `instantiate_prefab`, `make_prefab`, `paint_tiles`, `sculpt_terrain` |
| Scripts | `write_script` (checked by the language server), `script_api` (signatures and docs) |
| Checking | `check` (JSON problems), `test` (the project's tests) |
| Running | `run_headless(scene, frames, inputs)` → log, script errors, entity positions and attributes; `screenshot(scene, frame, camera)` → image |
| Building | `export(target)` for desktop, web and Android |
| Editor (with J1b) | `select`, `inspect`, `edit`, `play`, `stop`, `console`, `view_screenshot` |

### Phases

| Phase | Repository | What | Size |
|---|---|---|---|
| **J1a** | engine | `--json` on `check`, `test` and `export`; `automata schema` (every component and field, with types, ranges and defaults, as JSON Schema); `automata run --headless --frames N --input <file> --report out.json --screenshot out.png`; `llms.txt` and `llms-full.txt` built with the docs site. | M |
| **J1b** | engine | Oberon's **editor link**: a local, versioned JSON-RPC protocol over a WebSocket (scene tree, select, inspect, edit through `Intent`s so changes undo, add and remove, paint tiles, Play and Stop, console, viewport picture). A **Settings → AI link** switch and a status badge. | L |
| **J2a** | MCP | The server with project, scene, script, checking, running and building tools that work without Oberon; resources and prompts; tests that drive it like a client. | L |
| **J2b** | MCP | Live editor tools over J1b, so changes appear in the open Oberon and the assistant sees the view. | M |
| **J2c** | MCP | Setup guides for Claude Code, Cursor, Codex, VS Code and Claude Desktop; a set of game-making tasks (a platformer, a top-down shooter, a 3D walk) run by a scripted client in CI to catch regressions; published to PyPI and the MCP registry. | M |

### Still open

- The name, and whether you create the new repository (this session
  works only on the engine's branch) or I set it up from here when J2a
  starts.
- Whether J2a waits for J1b, or ships first with file tools only (proposed:
  ships first).
- Whether the release (v0.1.0) should include the MCP server, or the
  server gets its own first release right after.

## 13. Effects: particles, weather, shader graph ✅ done

ROADMAP K1–K3. Asked for after G1a: "a better particle system", "windy
environment like sand, rain, fog … that is actually well optimized", and a
"custom shader creator … with a UI". Queued after the current list (G, J);
they can move up at any time.

### What the engine has today, and what that means

| Fact | Consequence |
|---|---|
| Particles are simulated on the CPU and drawn as instanced quads (64 bytes each), sorted per batch, soft, lit or additive, with presets and `follow_camera`. | A good base for small effects. Big ones (storms, waterfalls) need a GPU path, and the look needs curves, sub-emitters, collisions and trails. |
| The renderer avoids compute shaders and storage buffers, because the web build draws through WebGL2 and Android through GLES. | GPU particles simulate in **float textures with a render pass** (ping-pong). Rain and snow need no simulation at all: the vertex shader works out each drop from a seed and the time. |
| Wind (`Environment.wind`, `wind_direction`) already moves grass, trees, water and spring bones. Height fog, god rays and motes exist. | Weather is mostly **orchestration**: one setting that drives what's there, plus rain, snow, wet surfaces, fog noise and occlusion. |
| Custom shaders are WGSL behind a fixed, validated interface (`fn material`, `fn post`), with hot reload and errors. | A shader graph only has to **generate that WGSL**. Validation, export, the material editor and keyframes come for free. |

### Decisions (proposed)

| Question | Proposal |
|---|---|
| Particles | One `ParticleEmitter` component, extended. Curves are (time, value) keys like keyframe clips. Sub-emitters name another emitter's preset or file. GPU simulation is a per-emitter choice (`simulation`: Auto, CPU or GPU; Auto picks the GPU for big emitters), and the engine falls back to the CPU path when float render targets are missing. |
| Weather | A `weather` block on the Environment, so there's no new component. Presets blend over time. Precipitation fills a box that follows the camera and costs the same in any level size. A top-down depth map, rendered only when the camera moves far, keeps rain out from under roofs. Wetness and snow are standard-material inputs. |
| Optimisation | Every effect has a cost per quality tier and a particle budget. Low uses cheap screen streaks and no occlusion map. Each phase reports frame times before and after on the Lagoon and FPS views. |
| Shader graph | `.shader.ron` graphs that compile to WGSL. The generated code is visible and can be turned into a normal shader. Graph files stay readable text, like the other assets. |

Status: K1, K2 and K3 are done.

- **K1a:** one extended `ParticleEmitter` has curves, gradients, flipbooks,
  forces, floor and collider collisions, sub-emitters (presets or
  `.particles` files), trails, ribbons, mesh particles and lights.
- **K1b:** big emitters simulate on the GPU in float textures with a render
  pass, and fall back to the CPU without float targets. Every emitter has
  distance LOD and culling, out-of-view batches aren't drawn, and each
  quality tier has a particle budget. `.particles` files open in Oberon's
  Particle editor: a looping preview, a preset gallery, curve and gradient
  editors, sub-emitters and a debug overlay. The Waterfall Shrine example
  shows a GPU waterfall, a brazier and a spell.

- **K2a:** a `weather` block on the Environment with seven presets that
  scripts fade between (`ctx.weather.set("storm", fade=10)`). Rain, snow
  and dust are placed in the vertex shader in a box around the camera,
  and a top-down depth map (redrawn only after big moves) keeps them out
  from under roofs. Gusty wind reaches grass, water, springs and
  particles. Surfaces get wet, with puddles and rain rings, and snow
  covers what faces up. There are drifting fog banks, `FogVolume` boxes,
  and lightning with synthesized thunder, rain and wind sounds.

- **K2b:** the Environment's Weather rows in Oberon (presets and
  sliders) with the weather playing in the scene view while you edit. It
  adds a cutscene Weather track that scrubs exactly like Play,
  `weather.<field>` keys in keyframe clips, and `at.Weather` in Python.
  The Storm Island example rolls a storm over the island. A storm costs
  about 0.25 ms of CPU a frame on Lagoon (the wind's sea spray) and less
  on FPS.

- **K2c:** the server's weather is everyone's: fades, gusts and lightning
  (same bearing and distance from each player's camera) replicate, and
  players joining mid-fade start where it is. Clients' own changes are
  ignored with a note.

- **G2c** (track G, asked for after K2b): a cutscene can play another
  inside it on its own clock, and a Letterbox track brings cinema bars in
  and out. Scrubbing, skipping and the Timeline treat the inner one as if
  its tracks were the parent's; `automata check` catches a cutscene inside
  itself. Curtain Call shows both.

- **K3a:** `.shader.ron` graphs (nodes for maths, texture, time, UV,
  noise, fresnel, panner, mix, remap and the scene inputs) compile to the
  same WGSL a hand-written material or post shader is, so they get its
  checks, hot reload and web and Android export. Params are named shader
  numbers with defaults that the material editor shows by name and keyframe
  clips animate. Problems name the node and its line: in the Console, the
  material editor, the code editor and `automata check`. `at.ShaderGraph`
  builds them in Python. The Shader Lab adds a Force Field material and a
  Night Vision post effect made as graphs.

- **K3b:** Oberon's Shader Graph editor: a node canvas (add, link,
  group, comment, Tidy) with a small picture on every node, a live preview
  on a sphere, cube, plane or the selected mesh, and edits that show on
  every object before saving. View Code shows the WGSL linked line by line
  to the nodes, and Convert to Code turns the graph into a normal shader.
  Every edit is an undo step of the file's text, which Edit as Text shows.
  The Shader Lab's hologram, dissolve and lava materials are graphs now.

Track L (#14) followed: L1a–L1d, L2a, L2b and L3 are done.

### Still open

- ~~Whether K should run before J (the MCP server), or after as queued.~~
  After, as queued.
- ~~Whether particles should collide with the depth buffer on the GPU.~~
  Not for now (left to me after K2b). Colliding emitters stay on the CPU,
  where they hit everything, on screen or not.
- ~~Whether weather should replicate in multiplayer, or stay local.~~ The
  server decides it (after K2b). Done in K2c.

## 14. Building blocks for bigger games ✅ done

ROADMAP L1–L3. It came up after G1b, when the user said they plan "an
openworld hack and slash game like nier automata, not that size". The
first draft of Track L was full of genre features. The user corrected it:
"i do not want a hack and slash game engine". **The engine stays
general-purpose.** It gets only blocks that many genres share, and their
own game builds its mechanics (combos, a drone, bosses, quests) in
scripts. Order: at the bottom of the roadmap, after K. Single player and
desktop first for their game. The example uses models that aren't
cartoony.

### The test for what goes in the engine

A feature goes in when several unrelated genres need it, and when it's
slow or hard to do well in a script (sweeps, thousands of movers, loading
on a background thread). Everything else is game code, or an example.

| Engine (Track L) | Game code (built with it) |
|---|---|
| Hit volumes active during part of an animation, swept, reporting once | Attacks, combos, parries, damage and health |
| Time scale with entities left out; short freezes | Hit-stop, bullet time, a perfect-dodge slow-down |
| Input buffering; how long an action has been held | Jump buffering, queued attacks, charge shots |
| Pooled, swept projectiles in Rust | Guns, bows, a companion that shoots, bullet patterns |
| Target groups and picking what's in view | Lock-on, split framing, aim assist |
| World streaming and far stand-ins | An open world, a long level |

### Decisions (proposed)

| Question | Proposal |
|---|---|
| Hits | Hit volumes are queried in Rust each fixed step and swept from the last pose. They report through `on_hit` with the volume's name, so a game decides what a hit means. There's no health or damage in the engine; attributes already hold numbers. Done in L1a ✅. |
| Time | One world time scale that every system follows, plus a per-entity override. Done in L1b ✅. |
| Projectiles | Shots from a prefab with a Projectile, moved and swept in Rust (not rigid bodies), parked and reused. Hits come through the same `on_hit` as hit volumes. Done in L1c ✅. |
| Camera targeting | A target group framed by its weighted centre and size, and picking what's nearest the middle of the screen and in sight (or the next left or right). Lock-on is a recipe on top. Done in L1d ✅. |
| Streaming | A `.world.ron` grid of cell scenes loaded on a background thread. f32 positions are fine within a few kilometres. Moving the world's origin is only worth doing if worlds grow past that. Done in L2a ✅ (no origin moving). |
| Editing a world | Cells open into the one editor document beside the main scene, so every tool works across them; each entity belongs to the main scene or one cell, by where it came from and where it is. Saving writes only changed cells; Play streams the world as edited. Done in L2b ✅. |

### Still open

- ~~The example's name.~~ **The Old Road** (`examples/oberon/old_road`).
- ~~Whether streaming should also load cells around points other than the
  camera (for a second player, or a vehicle far away).~~ One focus at a
  time, which a game can point anywhere: the World Streamer names an
  entity, and `ctx.world.focus_on` takes an entity or a point (to load a
  place before a cut). Several focuses at once can come later if a game
  needs them.

## 15. Oberon Studio: a separate UI designer 🟢 phase 1 done (0.1.9)

The user asked for the UI designer to be **a separate tool instead of more
of Oberon**, "basically 1:1 of figma but with oberon colorscheme", without
forgetting game integration.

### Decisions

| Question | Decision |
|---|---|
| What it is | A native desktop program in Rust (`crates/oberon-studio`, `oberon-studio`), installed with Oberon and opened from it (`oberon studio`, Window menu). It draws with Oberon's canvas and UI painter, so designs match the game, and it works offline. |
| Oberon's UI editor | **Kept as it is.** Both edit the same files and pick up each other's saves. |
| The file | The project's `ui/` folder: the **Screens** page is `ui/`, and every subfolder is a page. Each frame is a document. Its canvas position is in `extensions.studio`, and loose layers are in `.oberon/studio/<page>.scratch.ui.json`. Nothing is written until you edit. |
| Saving | Autosave about 0.6 s after the last change, external changes reloaded every second, an undo history per page (200 steps, same-field edits merged), and deleted or renamed files moved to `.oberon/studio/trash/`. |
| Scope | Design, prototype and game, the big option, shipped in phases. **All** game features: a live link with Play, the real scene behind frames, bindings and no-code actions, animations and scene keys, export to the UI format. |

### Phases

1. ✅ **Design and game settings (0.1.9).** Pages and frames on an infinite
   canvas, the layers and assets panels, the toolbar (frame, shapes, pen,
   text, button), selection, snapping, resize, auto layout and
   constraints, styles, components with instances, and the Design and Game
   tabs (names, binds, script lines, screen options, show and hide
   animations, placement on the screen, in the world or over entities).
   It also ships with Oberon: `oberon studio`, the menu item, the
   installers and bundles, and CI.
2. **Prototype tab and no-code actions.** Links between frames ("on click:
   open screen / back / close") and actions (play an animation, fire an
   event, set a setting, quit) stored in the document and run by the game
   without scripts. This needs a new format field, so the version goes up,
   and documents that don't use it keep the older one.
3. **Live link.** Studio talks to Oberon's Play: edits apply without
   waiting for the file, and clicking a menu in the running game selects
   it in Studio.
4. **The scene behind frames.** A camera shot from the game behind a
   frame, and world panels and entity UIs previewed on their entities,
   through Oberon's renderer.
5. **Variants, styles and variables.** Component variants, shared colour
   and text styles, and variables (themes, languages).
6. **Animations and scene keys in Studio**, a timeline like Oberon's.

### Still open

- Whether no-code actions (phase 2) should cover settings bindings
  (`ctx.settings`) as two-way binds on sliders and toggles, or as actions.
- How the live link finds Play: the editor link's port file, or a new
  channel just for Studio.

## Order

Agreed: **quick wins first.**

1. **Shared scripting API** (#2) ✅. Everything else touches the script API.
2. **HUD text** (#3, phase 1) ✅.
3. **Mesh colliders** (#5) ✅.
4. **Performance baseline** (#6) ✅.
5. **Skeletal animation** (#4, phases 1–4) ✅ (ROADMAP B1–B4).
6. **Game UI**, the rest (#3, phases 2–5) ✅ (ROADMAP D1–D4).
7. **Android** (#1), then the web.

Placing UI phases 2–5 after animation is a proposal, since you chose
the full UI system after picking this order. Swap them if menus and buttons
matter sooner.

Beyond this list, work follows ROADMAP's order table. Latest: **D7
localization** ✅: `lang/*.csv` string tables read with `ctx.tr`, a saved
`ctx.settings.language` that starts as the computer's, UI documents that
translate their keys, a per-language fallback font, and right-to-left text
with Persian/Arabic letter joining (demo: Shape Signal in English, Spanish,
Japanese and Persian). Before it, D6 editor workflow ✅.
E1 Android export ✅ followed, then E3 web export phase 1 (#7), B4
animation graphs ✅ (state machines with an Oberon graph editor), B5
attachments and IK ✅ (Attach To Bone, Feet On Ground, reach and look-at)
C4 navigation ✅ (baked navmeshes, Nav Agents, `ctx.nav.path`; the FPS
drones chase you round the walls) and C5 AI helpers ✅ (`ctx.ai` state
machines, behaviour trees, sight cones and hearing; the FPS drones now
look, listen, chase and search). A13 terrain ✅ came next: a sculpted,
splat-painted heightmap with a heightfield collider, grass that stands on
it, and an island made only with Oberon's brushes
(`examples/oberon/island`). Then B6 ragdolls ✅: characters go limp
with bodies and joints worked out from their skeletons, take pushes, and
stand back up where they fell with a blend (`entity.ragdoll`; Robot
Plaza's Wobbly falls over when you bump into it). C6 2D toolkit ✅ came
next: sprites with clips, painted tilemaps with auto-tiles and colliders, a
2D follow camera, Oberon's 2D view and tile brush, and *Pixel Peaks*
(`examples/oberon/platformer`). E2 macOS export ✅ followed: a universal
`.app` (Apple Silicon and Intel) from `automata-cli build --target macos`
and Oberon, signed and notarized when a Developer ID is set up. Then E3
web export phase 2 ✅ (#7): keys, mouse and pointer lock, touch, gamepads,
resizing, hidden tabs and full screen in the browser, and sound through an
AudioWorklet, all driven with fake input in CI. E3 phases 3–5 ✅ finished
the web export (real games from `game.zip`, the `web` template and
**Play in Browser**, and a size and start-up budget). Then came E4 Steam
✅: `ctx.steam` achievements, stats and the overlay through a ctypes
binding (safe offline), the Steamworks SDK's library shipped by desktop
builds, Auto-Cloud for `saves/`, and `ctx.input.prompt` button labels for
Xbox, PlayStation, Switch and Steam Deck controllers. F3 custom shaders ✅
came next: your own WGSL for surfaces (`fn material`, named by a
`.mat.ron`) and the whole frame (`fn post`, a Post Shader component). They
sit behind a fixed, validated interface, reload while you type, and a
broken one falls back to the standard look with a `file:line:col` error.
The Shader Lab shows hologram, dissolve and lava materials and CRT, ink and
underwater effects (`examples/oberon/shader_lab`). F2 video playback ✅
followed: a Video Player plays AV1 WebM/MKV/IVF files (rav1d, with Vorbis
sound through symphonia) full screen as an intro or cutscene, or on a mesh
like a TV, with skipping, `entity.video` and `ctx.video`, and checks in
`automata check` and exports. The Picture House shows both
(`examples/oberon/picture_house`). That leaves F1 multiplayer, planned in
its own round (#8 above): co-op and party games first (F1a–F1h: spawning
from scripts, connections, replication, Oberon and an example, LAN and
dedicated servers, browser players, a join-code relay, Steam), then
competitive play (F1i: server-checked movement, prediction, lag
compensation). F1a ✅ came first: behaviour scripts spawn prefabs in Play
and `run_scene` alike (Crate Drop). Keyframe animation and cutscenes (#9,
ROADMAP G1–G2) were added after F1a and are queued after F1. F1b and F1c
✅ followed (connections, then replicated objects). Before release, the
user asked for physics improvements (#10, ROADMAP H) and a level editor
(#11, ROADMAP I) and for the whole roadmap to be done first; they run
next, in that order, then the rest of F1, then G. After H1c, the user asked for an MCP server
for making games with AI assistants (#12, ROADMAP J), queued last, after G.

## Process note

CI was red for weeks before anyone noticed (GPU tests only run on CI's
software renderer). A failing PR check should block further work until it's
fixed.
