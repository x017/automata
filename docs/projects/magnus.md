# MAGNUS

The plan for **what to add to the engine**: the capability roadmap that sits
next to [SAVANT](savant.md) (which is about making what exists cleaner,
faster and easier to maintain and use).

The guiding idea: AUTOMATA's identity is *Python gameplay on a native
engine, with everything as diffable text, scriptable headless*. Additions
should deepen that, not widen the feature list toward engines that already
have more renderer tricks.

## Principles

1. **Deepen the identity, don't chase feature parity.** A new renderer
   effect is table stakes; a better Python workflow is a moat.
2. **Every addition ships whole:** the engine code, the Python API, the
   editor row/menu, an example, a test, and docs.
3. **Fill the roadmap before inventing.** L1 is the one open phase.
4. **"Make games easy" is a feature.** Higher-level helpers count as much
   as engine systems.

## Status

⬜ not started · 🔨 in progress · ✅ done

---

## M1. Gameplay building blocks (the open L1 phase)

High-level, Python-native helpers on top of the raw API: a state machine,
behavior trees, inventory, dialogue, quests, spawners, camera rigs, a
game-state stack. Every action game in `examples/` hand-rolls these.

- ✅ A small `automata.gameplay` module (pure Python, tested).
- ✅ Machine Requiem refactored onto one of them as the proof.
- ✅ Wiki chapter for each block.

Deferred past done-when: inventory, dialogue, quests, spawners and
camera rigs — no example needs them yet; each ships with its chapter
when one does.

**Done when:** a new game can get a wave system, a boss pattern and a menu
stack without copying a 600-line script.

## M2. The dev loop: Python debugging first-class

- ✅ In-game error overlay: traceback, source line, "reload script".
- ✅ Breakpoints / a debugger for Play and `run_scene` (debugpy or built-in) (`7381e9f`).
- ✅ Runtime inspector: pause, step a frame, entity state and script
  variables.
- ✅ An in-game console / REPL to poke at a running game (`80514c5`).
- ✅ Profiling for the script side, not just Oberon's frame profiler (`801e643`).

**Done when:** a script bug is diagnosable inside the game, not by reading a
log after it crashes.

## M3. Async gameplay: `await` in scripts

Coroutines for "wait 0.5 s", "move over 2 s", "play this sequence", the way
Godot's `await` works. Driven by the runner itself — zero Rust.

- ✅ `await ctx.wait(seconds)`, tween handles, and awaiting an animation (`a451e10`).
- ✅ Script tasks that survive hot reload sanely (`a451e10`).
- ✅ Examples using it instead of manual timers (`a451e10`).

**Done when:** timed gameplay reads top to bottom instead of as a pile of
state timers.

## M4. A generated Python surface

Hand-maintained `_core.pyi` and API docs drift from the Rust bindings.

- ✅ Generate `_core.pyi` (and the API-reference entries) from the PyO3
  signatures (`0658281`).
- ✅ Type-check the examples with the generated stubs (`3b99731`).
- ✅ CI fails when a bound API has no stub (`0658281`).

**Done when:** autocomplete is trustworthy and a PyO3 change can't silently
leave Python behind. ✅ The stub and the api-reference index regenerate
from `crates/automata-python/src` (`scripts/gen_core_stub.py --check`),
`test_stub_surface.py` runs in the Python-bindings job and fails on any
registration/stub mismatch, and `scripts/check_examples_types.py` reports
0 errors over `examples/python` and every game's `scripts/`.

## M5. Scriptable editor: Oberon extensions in Python

There's no plugin API today. "Python-first" should include the editor.

Design for review (no code yet): [docs/design/extensions.md](../design/extensions.md).

- ✅ An extension API: custom panels, menu items, tools, importers
  (`50a7660`). All four declare; tools and importers run from the
  terminal, menus and panels light up with the editor host.
- ⬜ A `oberon extensions` command and a docs page. Docs page done
  (`181ef9a`); the command lands with the editor host.
- ✅ One example extension in the repo (`50a7660`):
  `examples/extensions/level_tools.py`.

**Done when:** a user can add a tool to Oberon without touching Rust.
✅ `python -m automata.ext run …` — no Rust in sight. Editor host
follow-up: draw the declared menus/panels, the `oberon extensions`
command, and the extensions manager page.

## M6. AI-native

The MCP engine side exists (Track J) and Puck lives in `tools/puck`.

- ✅ A first-party MCP server in this repo, with a documented, permissioned
  tool set. It already ships as `tools/puck` (`puck-mcp`): every tool
  carries read-only/destructive annotations, writes are confined to the
  project folder, the editor link keeps its token consent, and
  `docs/wiki/oberon/puck.md` + `puck-setup.md` document the set.
- ✅ An in-editor assistant that can see the scene and act through the
  editor link. The Assistant tab (M6, slices A–C; design in
  `docs/design/assistant.md`): Settings ▸ Assistant hosts the user's
  agent CLI, every turn carries a depth-2 scene preamble on stdin,
  Puck attaches as the agent's MCP server, edits through the link
  come back as a note ("3 edits — Ctrl+Z"), turns resume one
  conversation (claude `--resume`, codex `exec resume`), a running
  turn stops on demand, and the log finds/copies. Documented in
  `docs/wiki/oberon/assistant.md`.
- ✅ Guidance for agents (`AGENTS.md`, see SAVANT S1).

**Done when:** an agent can build and test a small game end to end with the
tools this repo ships.

## M7. Shipping conveniences

- ✅ Save-slot versioning and migration (design in `docs/design/saves.md`):
  the `engine` envelope with a payload `version` and a migration table, the
  game's `ctx.save.version` and `on_migrate`, a picture beside each slot, and
  Oberon's Save/Load page (slices A, B and C).
- ✅ Localization for game text (UI and dialogue), in slices A, A2, B1, B2
  and C: the table and `ctx.tr`, the editor's cutscene preview drawing a
  key's text, `at.Game` games getting `ctx.tr` and translated subtitles,
  `strings_doc` with Oberon's Strings page that edits a table in place,
  `oberon check --lang CODE` for one language at a time, and a page for it
  in the wiki (`docs/wiki/oberon/localization.md`). A language change
  re-renders on the next frame; a test holds that (`docs/design/
  localization.md`).
- ✅ An accessibility pass (subtitles, colourblind-safe UI, remappable
  everything): `ctx.subtitles` with reading-speed pacing and the player's
  own size and band, `ctx.hud.measure`, `oberon ui check` measuring text
  contrast against WCAG, and `ctx.settings.conflicts` so a rebinding screen
  can't silently steal a key — with the wiki's Accessibility page for
  makers (`docs/design/accessibility.md`).
- ✅ Steam packaging (iOS export is deferred for now): the game already
  ships Valve's `steam_api` and `ctx.steam`; `oberon export steampipe`
  writes the two SteamPipe scripts that upload a staged build (app, depot
  and branch in `build.ron` or **Build ▸ Build Settings**, `--preview` to
  dry-run) and prints the `steamcmd` line, `oberon check` warns when Steam
  is on with no depot, and the wiki's Steam page carries the
  upload-and-release checklist. What's left is Steam's own paperwork —
  the store page, pricing and review — and the platform chores that are
  already exported (signed Windows installer, notarised macOS app).

**Done when:** someone can ship a real commercial game without leaving the
engine for basic platform chores.

---

The tracks below are additions to the engine itself (Rust crates), as
opposed to the workflow ones above. Each still ships whole: engine code,
Python API, editor, example, test and docs.

## M8. Rendering depth

What's absent today: no light from off screen.

- ✅ Temporal AA, and drawing below native: every frame's projection is
  nudged by a fraction of a pixel (a Halton 2,3 walk, `taa::jitter`), and
  the resolve in `taa` mixes each pixel with what it showed last frame —
  reprojected through the depth buffer and the previous view-projection,
  clamped to the 3×3 neighbourhood, and dropped when the surface there is
  more than 5% nearer or further. Two HDR history targets swap per frame and
  a resize (or leaving the preset) starts the history over. FXAA stays the
  final sRGB pass, for what moves. `Renderer::set_render_scale` draws the
  scene at 0.5 to 1 of the window and lets that last pass stretch it back,
  which is where the frame time comes back; it applies to Beautiful, the one
  preset with an offscreen scene.
- ✅ Motion vectors, so a moving object's edges stop leaning on the depth
  test and the 3×3 clamp. Every opaque instanced mesh writes where its
  pixels were last frame into an `Rg16Float` target (`velocity`, drawn right
  after the scene pass, depth-tested against it so only the visible surface
  writes). The previous model matrix rides the instance stream
  (`Instance::prev`), filled from the draw list's frame-to-frame history
  (`DrawList::track_motion`, keyed by entity and by scatter placement), so
  the resolve reprojects a walking character or a moving camera exactly.
  Skinned meshes, water, particles and the sky have no vector and keep the
  depth fallback. Enabling the resolve also stores the scene's depth for that
  pass. The sharpening that pairs with under-native rendering is in the last
  pass too: a contrast-limited unsharp mask whose strength follows how far
  below native the scene is drawn (`Post::sharpen`, `post.style.w`), so
  0.75 gets half of what 0.5 gets and native gets nothing. The resolve itself
  starts on for every build but the browser one: the GL a page usually gets
  (often software) cannot spare two more full-size half-float targets and a
  per-pixel reprojection, so the wasm player starts with it off and turns it
  on through `Renderer::set_temporal_aa` when it knows the GPU can afford it —
  nothing measures that for it yet.
- ✅ Render scale through the settings a game can reach:
  `ctx.settings.render_scale` (0.5 to 1, kept in `settings.json` and applied
  by the runtime before the next frame), `at.Game(render_scale=…)` for where
  it starts, **Render Scale** in the Graphics panel for the editor, and the
  same value read back through `ctx.screen.render_scale`. A game's setting
  overrides the editor's while Play runs, like its quality.
- ✅ Clustered / forward+ lighting for many lights. Each frame bins its point
  lights on the CPU into a 16 x 9 tile grid by 16 depth slices (one octave
  each, so the far field gets larger cells), a light landing in every cell
  its sphere covers plus a slice either way; the packing travels as an
  `Rgba32Uint` texture the forward shaders read with `textureLoad` — a
  texture rather than a storage buffer, because the browser build runs on
  WebGL2, which has neither storage buffers nor compute shaders. A pixel
  shades only its cell's lights (at most eight, the frame's nearest and
  brightest first), so a pixel's cost no longer grows with the frame's
  light count, and the cap on a frame's lights went from 32 to 64 — a
  light is 64 bytes of the light uniform, which stays inside the 16 KiB
  block every WebGL2 device must offer.
- ✅ Screen-space bounce light (`automata-renderer`'s `ssgi`). A
  half-resolution pass marches six short cosine-weighted rays from each
  pixel's view position through the depth buffer and gathers the colour of
  the surfaces they run into — the light those surfaces throw back —
  weighted by a cosine and distance falloff; a depth-aware blur smooths
  it, and the resolve adds it before tone mapping, scaled by
  `Environment::global_illumination` (default 1, 0 = off) and by a neutral
  albedo, because the frame keeps no material buffer to read the real one
  from. One bounce, diffuse only, and only what is on screen: it runs on
  the Beautiful preset, where the depth and the lit HDR image it needs
  already exist.
- ⬜ Light probes, for the light that comes from off screen (the half of
  GI a screen-space gather can't see).
  *Partly done:* a frame carries up to four probes (`automata-renderer`'s
  `probe`), four spherical-harmonic coefficients each, blended by distance
  and added to the diffuse light of both shading paths — the shader's
  `probe_irradiance` mirrors `LightProbe::sample`. `probe::gather` projects
  a cubemap of the surroundings into a probe (solid-angle weighted, shaded
  with the clamped-cosine lobe), so the coefficients can be measured
  instead of invented. `Renderer::bake_light_probe` renders the scene into
  six 90° faces from a probe's centre, reads them back and gathers them, so
  a probe carries the sky, sun and meshes the frame draws rather than a
  hand-written hemisphere. Still missing: a component in Oberon to place,
  bake and see one, and a capture path that keeps radiance above white
  (the faces are the tonemapped image, so anything brighter clamps).
- ✅ Occlusion culling from the frame before (`automata-renderer`'s
  `culling`). The scene's depth becomes a max-depth pyramid — half the frame,
  then a quarter down to a coarse grid of a few dozen texels, each texel
  holding how *far* away the scene is there, built with two fullscreen
  passes because WebGL2 has no compute — and the coarsest level is copied
  back for the CPU, one frame late, in three rotating slots so no frame ever
  waits for a map (the shape `timing` uses). Next frame a mesh whose bounding
  sphere projects wholly behind every texel it covers is behind what was
  drawn there and is skipped: whole-mesh, before batching, on High, Ultra and
  Beautiful on a desktop or phone. Not in the browser build, where the GL a
  page gets has no `glGetBufferSubData` and a map panics inside wgpu — the same
  reason temporal AA is off there; those frames draw everything. Everything
  undecidable draws — no answer yet, a map in flight, a
  camera that moved more than half a metre or turned more than ~2°, an
  orthographic camera, a sphere at the near plane, one spanning more than four
  coarse texels, one whose centre is off screen, a depth texel that recorded
  no surface at all (a buffer nothing wrote to reads as the near plane) — and
  the margin grows with
  distance, because the depth is a frame old. The forward path's depth had to
  become `Depth32Float` (from `Depth24Plus`, which cannot be sampled) to be
  readable at all. Shadows still draw every caster the frustum sees: culling a
  caster by the camera's view would drop a shadow that is still on screen.
- ✅ Compressed textures for shipping (`automata-renderer`'s `compressed`,
  `automata-assets`'s `ktx2`, `automata-cli texture`). `automata-cli texture
  assets/` writes `rock.bc.ktx2` beside `rock.png`: the pixels pre-cut into
  BC1 blocks (8 bytes per 4×4 texel) or, when the image has transparency in
  it, BC3 (16 bytes, its alpha an eight-value ramp of its own), with the mip
  chain boxed down and cut the same way. Encoding runs on the CPU in
  `compressed`: each block's endpoint pair is taken from the box around its
  sixteen colours, from the same box pulled in a sixteenth a side, and from
  the direction those colours actually spread along (not always a channel —
  a red-to-green ramp has its spread square to all three), each candidate
  tried with every texel on its nearest palette entry and the one leaving
  the least error kept. The same module decodes blocks back to RGBA, which
  is what the browser build needs: `Image` carries the blocks *and* the
  pixels, the model, material and sprite uploads give the GPU the blocks
  where `TEXTURE_COMPRESSION_BC` is there and the pixels where it isn't
  (WebGL2 has no BC at all — ETC2, below, is what it has), and an image
  whose source PNG is gone decodes
  its pixels out of the blocks, so thumbnails, mean colours and collision
  outlines keep working. `ktx2` reads and writes the container (header, level
  index, blocks — no data-format descriptor) and refuses
  Basis-supercompressed files by name rather than misreading them.
- ✅ ETC2 beside BC (`automata-renderer`'s `compressed` and its `etc2`
  module, `automata-assets`'s `ktx2`, `automata-cli texture`). The blocks a
  phone and a browser sample are ETC2's, not BC1's, so `automata-cli texture`
  now writes both families of every image — `rock.bc.ktx2` and
  `rock.etc2.ktx2`, each in the format its transparency calls for (BC1/BC3,
  ETC2 RGB/ETC2 RGBA). The encoder is ETC2's own model, not BC1's relaid out:
  two base colours and a table of modifier steps, in the individual mode
  (four bits a channel) and the differential one (five, plus a three-bit
  delta to the other half), both splits of the block tried; plus planar, a
  least-squares plane through the block's sixteen colours, whose spare bits
  are set so the decoder's delta overflow names that mode — the mode is not a
  field, it is which channel's delta leaves its range. Each candidate is
  decoded back and the one landing closest to the texels wins, which puts a
  ramp within a step of the source. ETC2 RGBA keeps its alpha in an EAC half
  (a base, a multiplier, one of sixteen step tables, sixteen three-bit
  indices). `Image` holds every variant that ships beside it and each upload
  — model colour, PBR map, sprite — gives the GPU the first one the device
  samples: `TEXTURE_COMPRESSION_BC`, or `TEXTURE_COMPRESSION_ETC2` where that
  is the one there, so a browser or Android build samples blocks instead of
  pixels. The decoder reads all five modes (T and H included, which this
  encoder does not write), so a file from another encoder reads too, and a
  device with neither family still gets the decoded pixels.
- ⬜ Mesh compression, and Basis-supercompression: transcoding ETC1S/UASTC
  out of a `.ktx2` (refused by name today) is what a project shipping one
  source texture per GPU would gain.
- ✅ A render graph (`automata-renderer`'s `graph`). `graph::FRAME` is the
  frame's pass order and the only one: `execute_frame` walks it once with an
  arm per pass and no sequencing of its own, so reordering the frame is
  reordering that array. The same list decides the GPU timing marks and
  therefore the Profiler's rows, which is how **Occlusion** — the depth
  pyramid the next frame culls against, folded into the scene's span until
  now — became a row of its own. A new pass is a variant, an arm and an entry,
  and it shows up in the Profiler without being announced.
- ✅ GPU timing queries per pass (`automata-renderer`'s `timing`). A frame
  writes a timestamp before its first pass and after each — Shadows, Sky map,
  Point shadows, Scene, Occlusion — resolves them into a buffer and starts an
  asynchronous map at submit; three slots rotate, so a frame never overwrites
  an answer still on its way, and a slot that hasn't answered is skipped
  rather than waited for (a wait inside a frame is what the browser can never
  finish). `Features::TIMESTAMP_QUERY` is asked for where the adapter has it,
  and `Renderer::gpu_pass_times` hands back the last frame's milliseconds per
  pass, a few frames late by design.
- ✅ Those figures in the Profiler tab: a row per pass next to the CPU
  series — **On the GPU**, under **Inside the frame**, with last / average /
  worst and the frame's whole GPU time under them. The rows fill in a few
  frames after the first draw, and a device that cannot write timestamps
  shows "no timings on this device" instead.

**Done when:** the same scene scales from mobile to desktop without
hand-retuning the look, and every pass's cost is visible.

## M9. Physics depth

- ⬜ Soft bodies and cloth (spring bones exist for animation; there's no
  cloth simulation).
- ⬜ Convex decomposition for mesh colliders, and fracture/destruction.
- ⬜ Solver tuning and CCD for fast dynamic bodies.
- ⬜ Debug draw for every collider and joint shape.

**Done when:** cloth and breakable props don't need custom scripts.

## M10. Animation depth

- ⬜ Blend trees / blend spaces, animation layers and additive clips (the
  graph editor exists; blending is the missing half).
- ⬜ Morph targets / facial animation.
- ⬜ Animation compression for large casts.
- ⬜ Motion matching as the later, data-driven layer.

**Done when:** locomotion and actions blend without a hand-written state
machine per character.

## M11. Audio depth

- ⬜ Mixer buses and effects (reverb, EQ, compressor), ducking.
- ⬜ Better spatialization and occlusion.
- ⬜ Streamed and adaptive music.

**Done when:** a shipped game can mix dialogue, music and effects properly.

## M12. Assets and runtime

- ⬜ Async asset loading and background import (world cells stream already;
  the rest doesn't).
- ⬜ Full hot reload for every asset type.
- ⬜ A shipping package format (binary scene/blob archive) and a
  compression pipeline.
- ⬜ Scene/ECS save and load snapshots.
- ⬜ Crash reports (minidumps) and a startup log for support.

**Done when:** a big project loads incrementally and a shipped build is
compact.

## M13. 2D

- ⬜ 2D lighting and shadows (tilemaps, sprites and layers exist; the light
  pass doesn't).
- ⬜ Sprite normal maps.
- ⬜ A pixel-perfect camera.

**Done when:** a 2D game can be atmospheric without faking lights with
sprite images.

## M14. Core and performance

- ⬜ A job system so scene systems run in parallel: `automata_core::jobs`
  is in (chunked, ordered, no dependencies, no `unsafe`) and tested;
  the first consumer — draw-list encoding — is next.
- ⬜ Parallel render command encoding.
- ⬜ Allocator tuning (mimalloc) and arenas in hot paths.
- ⬜ Free-threaded Python / subinterpreters for scripts when PyO3 supports
  them.
- ✅ Per-subsystem benchmarks with a baseline (SAVANT S4):
  `scripts/bench.py` measures each subsystem in its own process —
  frame times for the bench scenes and for four real examples, peak
  memory, import and first-frame start-up — against
  `benchmarks/baseline.json`, dividing the machine's speed out with a
  calibration loop, and CI fails a metric that is more than 10%
  slower. The wiki's Performance guide has the metrics and how to
  record a new baseline.

**Done when:** a frame profile shows the main thread is no longer the
ceiling.

## M15. Graphics backends and platforms

- ⬜ A WebGPU backend for the web player (it's WebGL2 today).
- ⬜ Steam Deck verification and Linux ARM64 builds.
- ⬜ Console backends only if the project ever wants them.

**Done when:** the web player runs on the modern backend rather than the
legacy subset.

---

## Later / moonshots

Ideas worth keeping on the shelf, to pick up when the tracks above are done:

- Virtual geometry / meshlets, bindless textures, GPU-driven rendering.
- Lightmap baking and HDR display output with proper color management.
- Volumetric clouds, an upgraded ocean simulation, procedural world
  generation.
- Async compute and WASM threads.
- Mobile GPU tuning and local co-op input.
- Time-travel debugging on top of replays.

## Not now

- **iOS export** (deferred by request).
- **Networking depth** (rollback, prediction, interest management,
  matchmaking): deferred by request, though it's the biggest action-game
  differentiator when it's time.
- Chasing parity for its own sake: an effect no example uses and no player
  asks for.

## Order

M1 first (it closes the roadmap and makes games easier immediately), then
M2 and M3 (the everyday dev loop), M4 (cheap, prevents drift), M5 and M6
(community and AI), with M7 as the commercial-readiness pass.

Engine-side, measure first (M14's benchmarks), then M8 (scaling the look)
and M12 (shipping size and loading) since they touch every platform, then
M11 (audio polish), M9 and M10 (depth), M13 for the 2D audience, and M15 as
platform needs arise.
