# Roadmap

Every remaining feature, cut into phases that each ship on their own. Say
**"proceed"** and the next ⬜ phase in the [run order](#run-order) gets
built, tested, documented, pushed and reported. Then it's ticked ✅ here.

Each phase names the code it touches today, what "done" looks like, and a
size: **S** = about a day, **M** = a few days, **L** = a week or more.
Big multi-part designs that were already agreed live in
[`NEXT_PLANS.md`](NEXT_PLANS.md) (Android, game UI, skeletal animation);
the phases below link to them rather than repeat them.

Status: ✅ done · 🔨 in progress · ⬜ not started

## Every phase is done when

1. **Engine, Python and Oberon all have it** where it applies: the Rust
   crate, the scene file (`automata-core/src/scene_file.rs`, saved only
   when set, so old scenes stay byte-identical), Python
   (`automata-python/src/*.rs` + `_core.pyi`, or the shared
   `script_api.py` for script helpers, so Oberon Play and `run_scene`
   behave the same), and the Oberon Inspector / menus.
2. **Tests:** CPU unit tests; an offscreen GPU test for anything visible
   (`automata-renderer` `offscreen_*`, run on CI's software GPU); Python
   tests; Oberon UI tests for new rows and menus; the script conformance
   suite for new script API.
3. **Performance checked:** High and Beautiful frame times on the Lagoon
   and FPS views, before and after. Heavy effects stay off below their
   preset, following the agreed split: the sky, sun and nicer shadows also
   go on High; SSAO, refraction, lens flare, DoF and god rays are
   Beautiful only.
4. **Docs:** the wiki pages (`docs/wiki/...`), the API reference, and
   `scripts/build_site.py`.
5. **An example uses it** (Coin Run, FPS, Lagoon, or a new one) and its
   `build_level.py` regenerates the RON files.
6. **Gates:** `cargo fmt`, clippy `-D warnings` per crate, all test
   suites, CI green, then a report with before/after renders.

When a whole huge feature (a track's worth) is finished, the version goes up
by one `z`, and after `x.y.9` comes `x.(y+1).0`
([how versions count](CHANGELOG.md#how-versions-count)). Everything up to
and including Track L is **0.1.0**.

---

## Track A: Graphics

The "make it look like an indie game, not a toy" request. A1–A10 finish it;
A11–A13 are the big-world features after.

### A0. Sky, sun, lens flare, endless water ✅
### A0b. Materials: roughness, metal, normal maps, glow; Sphere primitive ✅
### A0c. Glowing objects light their surroundings ✅
### A4. Shadows from point lights (glowing objects) ✅
Done ahead of A1, at the user's request. High shadows the 2 nearest glow
lights, Ultra and Beautiful the 4 nearest (six-face shadow cubes, 384 /
512 px; soft taps on Beautiful). A "Glow Shadows" toggle is on meshes
(`glow_shadows=`, scene `Surface`, Oberon). Spotlight shadows move to A3,
together with spotlights.

**Performance fix (after A3).** A4–A3 had made every preset slower, Low
and Medium included, because they all ran one forward shader carrying all
the shadow code. The forward path now has one entry point per mix of
shadows a frame samples (none, sun, point lights, both), picked per frame:
Low and Medium never compile point shadow code, and High skips it when no
shadowed light is in view. Point shadow cube faces are cached and redrawn
only when their light or the casters they see change (still scenes redraw
none). The lookup is branch-free and matrix-free, skipped where a light is
too faint to show, and takes one bilinear compare on High (2x2 on Ultra,
8 taps on Beautiful). Software-GPU timings (1280×720, best run, ms):
Low back to its pre-A4 cost (Coin Run 315 before A4, 765 at A3, 340 now;
Lagoon 876 → 1350 → 876), Night Lights High 851 → 777, Ultra 1117 → 854,
Beautiful 1808 → 1432.

### A1. Shadows I: crisp sun shadows on High and Ultra ✅
Sun shadows are split into cascades: 2 on High and 3 on Ultra (2048 px each), plus
Beautiful's 4. Cascades cross-fade at their edges and fade out at the
shadow distance, and pull in to the level's size in small levels. The forward path uses
bilinear 4-tap filtering with a normal offset. Shaded sides lean toward
the sky colour when the sky dome is on. The sun has Shadow Distance and
Shadow Softness (scene, Python, Oberon Graphics tab and Inspector).
Measured cost: High +0–7%, Ultra within noise. (The 8-tap rotated Poisson
was too slow on High, at +15–24%.)

### A2. Shadows II: Beautiful's contact-hardening shadows and ambient occlusion ✅ M
Done. PCSS in `sample_cascade`: an 8-read blocker search (sunlit pixels
stop there), then 12 bilinear taps over a penumbra of tan(sun radius) ×
softness × caster distance, 1–16 texels. A depth prepass of the opaque
meshes into its own target (`ssao.rs`; the scene keeps its own depth, so
see-through meshes draw as before) feeds one half-resolution pass:
12-sample hemisphere AO over 1.5 m (normals from depth, squared) plus a
12-step, 0.45 m contact ray toward the sun, and the view depth. Two
depth-aware 7-tap blurs, then a depth-aware upsample in `fs_beautiful`.
AO dims ambient only; contact shadows multiply the sun shadow.
`Environment.ambient_occlusion` (0–2, default 1) in scene files, Python
and Oberon (Graphics tab and Inspector, "Occlusion"). Beautiful meshes
bind a separate light layout (binding 5), so High's pipelines are
untouched; a GPU test checks the crease darkens on Beautiful and High is
byte-identical at any strength. Measured cost: Coin Run about 2× faster
(the blocker search skips filtering in sun), FPS about +12%.

### A3. Placeable point lights and spotlights ✅ S
Done. `PointLight` and `SpotLight` scene components (colour, intensity,
range with 0 = auto, source radius, Cast Shadows; spots add cone and inner
angles). A spot shines along its entity's −Z. They work in scene files
(`point_light` / `spot_light`), Python (`at.PointLight`, `at.SpotLight`)
and Oberon: Create menu, Add Component, Inspector rows, light-coloured
viewport icons, and range rings or the cone out to its range on
selection. The renderer's `PointLight` gained `spot: Option<SpotCone>`.
`PointLightData` grew to 16 floats, carrying the axis and a cos-space
falloff scale/offset (a point light is scale 0, offset 1, so it is
unchanged). Shadow slots became a budget of six layers per shadowed point
light: a point light takes six cube faces, a spot one perspective view
over its cone plus 4°. So High's two slots shadow up to twelve spots.
Casters are culled by a cone test. A light inside a small mesh (bounding
radius up to 0.3 m plus the light's radius: a bulb, flame or lens) leaves
it out of its shadow. GPU test: a spot lights inside its cone, not
outside, and a blocker shades it on presets with point shadows. Demo:
`examples/oberon/night_lights` (a torch on a wall and two headlights, all
shadowed, with no light from a glowing mesh).

### A5. Water interaction I: ripples and wakes ✅ M
Done. `automata_physics::ripples::RippleField`: a 256² damped wave
equation, 0.25 m per cell (64 m across), with an edge sponge, scrolled in
whole cells to follow the view (centred 0.3 of its width ahead of the eye).
`apply_water` gives every dynamic **and kinematic** body crossing the
surface a dent (a cosine bump of its waterplane radius, as deep as its
draft); each step the field loses the new dent and gets the old one back,
so dropping in, bobbing and moving all make waves. Faster than the ripple
speed (1.6 m/s), moving makes a Mach-cone V (close to Kelvin's 19.5° at
boat speeds). Hitting the water faster than 1.5 m/s adds a splash. Foam
comes from how fast a dent moves the water and fades over a few seconds.
Calm water costs nothing; running, ~0.25 ms per step in release.
`PhysicsWorld3D::{splash, set_ripple_view, ripples, ripple_height}`; the
engine drivers and Oberon Play aim it at the drawn camera and hand a
`RippleMap` snapshot (RGBA half floats: height, slopes, foam) to
`DrawList::set_ripples`. The renderer uploads it to a new water binding
only when it changes. `water.wgsl` adds its height to the vertices and its
slopes (×3) to the normal, fading it at the field's edges, plus foam from
the field and on ripple crests, on every preset. Script API:
`ctx.water.splash(position_or_entity, strength)` and `ctx.water.height`
(shared API, so Oberon too, over the bridge as `splashes`), and
`ctx.physics.splash` for engine scripts. The Lagoon's crate now drops in
at Play start and its boat is kinematic, steered round the island by
`scripts/motor_boat.py`, riding the waves. `render_still` gained
`PLAY=seconds` to render a moment of Play. Tests: the ring speed and
symmetry, calming down, still dents making no waves, a V wake and calm
water ahead, the field following the view, a dropped crate's rings, a
moving body's wake, splashes (Rust, Python, the Oberon bridge), half-float
packing, and a GPU test that rings and foam change the water on Low and
Beautiful.
- Spec was: a ripple heightfield simulated around the camera, stamped by
  bodies crossing the surface; ripple normals and height in `water.wgsl`;
  V-shaped wakes and foam on crests; `ctx.water.splash(position,
  strength)`.
- **Done when:** dropping a crate in the Lagoon sends rings outward, and
  the boat leaves a wake. ✅

### A6. Particles ✅ L
Done. `automata_scene::ParticleEmitter` (28 fields: rate, burst,
duration, one-shot, lifetime, shape point/sphere/box/cone, cone angle,
speed, gravity, drag, size/colour over life with HDR colours, fades, spin,
stretch, blend, lit, soft, sprite or texture + sprite sheet, world or
local space) with six presets (Fire, Smoke, Sparks, Dust, Splash, Magic)
and `set_field` by name, shared by Python and the Oberon bridge.
`simulate_particles` runs every emitter on the CPU (a `ParticleState` per
entity; one-shot emitters despawn when done) in both engine drivers and
Oberon Play; `preview_particles` replays finished effects instead, for the
editor's live preview. `spawn_burst` / `burst` make one-off effects and
extra particles. Renderer (`particles.rs`, `particles.wgsl`): instanced
camera-facing quads, one draw per emitter, in their own pass after the
scene and water with the depth attached read-only, so they fade softly
where they meet it; alpha and additive pipelines; a procedural 5-sprite
sheet (dot, spark, star, flame, puff) or a loaded texture with frame
animation; lit particles take the sun, ambient and placed lights (per
particle, no shadows); stretched sparks along their velocity; HDR colours bloom on
Beautiful. Every preset draws them. Python: `at.ParticleEmitter(**fields)`,
`.preset(name, **fields)`, `.replace`, scene files, `ctx.scene.burst` /
`burst_emitter`; the shared script API has `ctx.particles.burst(effect,
position, direction, count, **fields)` and `ctx.particles.emit(entity,
n)`, over the bridge as `bursts` / `emits`. Oberon: Create → Particles,
Add Component → Particle Emitter, an Inspector section (preset, shape,
sprite and blend menus; glow fields keep HDR colours editable with the
colour picker), a flame icon, live preview while editing (particles carry
over edits). The FPS player's shots burst sparks along the hit normal
(hotter ones on drones); `examples/oberon/campfire` has fire, lit smoke,
embers and a crackle script. `render_still` gained `SHOOT` and `AIM`.
Tests: emission, bursts, one-shot cleanup, preview replay, shapes,
over-life curves, sprite sheets, fields by name, scene-file round trips,
GPU drawing (blend, soft edges, lit), Python, the bridge, the Inspector,
and the FPS example played in Oberon throwing sparks.
- Spec was: an instanced billboard pipeline with soft edges, additive or
  alpha blending, sprite-sheet animation and lit or unlit particles; a
  `ParticleEmitter` (rate, bursts, lifetime, shapes, velocity, gravity,
  drag, size/colour/alpha over life, world or local space) simulated on
  the CPU; Fire, Smoke, Sparks, Dust, Splash, Magic presets; Python
  `at.ParticleEmitter.preset("fire")` and `ctx` bursts; Oberon Inspector,
  live preview and Create → Particles.
- **Done when:** the FPS blaster throws sparks on hit, and a campfire
  example burns and smokes. ✅

### A7. Water interaction II: splashes, underwater, caustics ✅ M
Done: bodies and characters that hit the water faster than 1.5 m/s throw a
splash burst sized by their entry speed, and `Water.wind` above 0.5 blows
spray off the crests near the camera. With the camera under the surface,
every preset fogs and absorbs colour toward blue-green, shows the surface
from below (with total internal reflection) and a wobbling waterline, and
the main audio track goes through a 650 Hz low-pass (engine and Oberon
Play; `ctx.audio.set_low_pass` for scripts). Medium and up draw animated
caustics (`Water.caustics`) on whatever is under the nearest four waters.
The Lagoon has a swimmer on the pier (Tab, run, jump, C to dive) and the
orbit camera follows it under.
- Spec was: splash bursts (A6) sized by the entry speed, plus droplets and
  spray on wave crests in strong wind; an underwater view with fog and
  colour absorption, a wobbling waterline and muffled audio (a low-pass
  filter in `automata-audio`); animated caustics projected onto geometry
  under the water.
- **Done when:** jumping into the Lagoon splashes, and diving shows a
  blue-green world with moving caustics. ✅

### A8. A post chain for every preset, and colour grading ✅ M
Today only Beautiful has HDR, bloom and FXAA (`post.rs`). The styles
need post effects on High too.
- A lighter LDR post chain on Medium and up: colour grading (exposure,
  contrast, saturation, temperature/tint, lift/gamma/gain), vignette,
  film grain and chromatic aberration; cheap bloom on High.
- `Environment` fields for each, plus a "Post" section in the Graphics
  tab.
- **Done when:** a desaturated, overexposed NieR grade and a warm,
  saturated BotW grade can be dialled in on High. ✅

Done: `Environment` grades the frame after tone mapping on Medium and up
(white balance, lift/gamma/gain, contrast, saturation, vignette, grain,
chromatic aberration) and High/Ultra get a cheap quarter-resolution bloom;
Beautiful folds the same grade into its HDR resolve. Five looks
(`PostEffects::PRESETS`: Neutral, Bleached, Vivid, Film, Noir) in Python
(`post="bleached"`, `with_post`) and in Oberon's new Post group. A neutral
grade with no bloom skips the pass entirely.

### A9. Atmosphere: height fog, god rays, depth of field, dust ✅ M
- Height fog: thick in valleys, thin up high, lit by the sun.
- God rays on Beautiful: screen-space light shafts from the sun, blocked
  by geometry.
- Depth of field on Beautiful: the focus distance auto-follows the
  camera's target (or is set manually), with bokeh-like blur.
- Dust motes floating in sunbeams, a camera-attached particle preset
  (A6).
- **Done when:** the NieR checklist from planning (desaturated and
  overexposed grade, height fog, strong soft bloom, god rays, DoF, grain,
  chromatic aberration, vignette, dust) is all there. ✅

Done: `Environment` gained `fog_height`/`fog_falloff` (fog integrated
along each view ray through an exponential height layer, every preset)
and `fog_sun`; on Beautiful, `god_rays` (a quarter-resolution radial blur
of the sky around the sun, masked by depth so geometry casts shafts) and
`depth_of_field` (a half-resolution disc blur whose circle of confusion
follows `focus_distance`, or the camera's target, with a depth-aware
gather and upsample so in-focus edges don't halo). The `"motes"` particle
preset fills a box around the camera (`follow_camera`, particles wrap),
and lit particles take the sun's shadow. Daylight and dusk turn on height
fog and god rays; the lagoon example wears the full list (Film look plus
all four). Python keywords, the stub, and Oberon rows for all of it.

### A10. Style presets: Realistic, Semi-realistic, BotW, A Short Hike, NieR ✅ L
- Shading modes: **toon** (banded diffuse with a tint ramp and tinted
  shadows), rim light, and a painted-sky mode.
- **Outlines** (a depth/normal edge pass) and **pixelation** (render at
  low resolution, nearest-neighbour upscale, optional palette).
- A **Style** dropdown in the Graphics tab, stored on `Environment`. Each
  style sets environment, post and shading values. Styles mix: pick one,
  then override any knob, and the label shows "Custom".
- Python: `at.Environment.style("nier")`.
- **Done when:** the same Lagoon scene renders in all five styles, side
  by side in the docs.

Done: `Environment` gained toon bands (with softness, flat highlights),
a shade tint, rim light and a painted sky, shared by the forward and
physically based shaders so they work on every preset. Outlines come from
a second difference of 1/depth (silhouettes and creases, drawn before
water so it covers them). Pixels and a dithered palette run in the grade
pass (Medium to Ultra) or FXAA's (Beautiful), sized for a 720 px screen.
`Environment::STYLES` and `with_style` set five looks while keeping the
scene's colours and sky, and `style_name` reads "Custom" once a knob
changes. Python has `Environment.style("nier")`, `with_style`, `styles()`
and `style_name`. Oberon has a Style group (dropdown plus every knob) in
the Graphics tab and the Inspector. `docs/assets/rendering/styles.jpg`
shows the Lagoon in all five.

### A11. Big worlds: culling, instancing, LOD ✅ M
The main pass draws every mesh. Only shadows are culled today
(`mesh_spheres` in `renderer.rs`).
- Frustum culling in the main and shadow passes.
- Automatic instancing: same mesh and material → one draw call.
- Distance LOD: models can ship `_LOD1`/`_LOD2` meshes, or fade out past
  a distance.
- `examples/bench` gains a 10,000-tree forest.
- **Done when:** the forest runs at least 3× faster than today on High.

Done: `examples/bench/forest.py` renders 10,000 trees, with a sun casting
shadows, fog, and the camera among the trees. On lavapipe at 1280×720
High it went from 9,493 to 1,098 ms per frame (8.6×, pixel-identical),
and to 723 ms (13×) with `draw_distance=80`. Every frame, the renderer
picks each mesh's level and fade, culls against the camera frustum (sun
cascades and point-light faces cull their own way), and groups what's
left into instanced batches. Batches are keyed by content: a mesh's
geometry hash and a material's uniform plus textures. Per-instance
transforms go in one growing vertex buffer, which avoids per-mesh uniform
buffers and bind groups, and binding at an offset keeps it working on
GLES and WebGL. Skinned meshes still draw one by one. glTF nodes named
`…_LODn` become per-part levels, with distances from the import settings
(`lod_distances`) or from the model's size, scaled by the graphics preset.
`draw_distance` (scene files, Python constructors) culls past a distance,
shadow included, and dithers out over the last tenth through a pipeline
override constant. Not done yet: an Inspector field for the draw distance.

### A12. Grass and foliage (BotW-style fields) ✅ L
Builds on A11's instancing.
- A `Grass` component: blades painted onto surfaces in Oberon with a
  brush (density, height, colour variation), drawn as instanced blades
  with distance fade.
- Wind (shared with water and trees), and blades that bend away from the
  player and objects.
- Foliage scatter: paint models (rocks, flowers, bushes) onto ground.
- **Done when:** a field of grass sways around the walking player with
  no frame drop on High.

Done: `Grass` grows blades over an area plus brush strokes (soft discs
that paint or erase, stored in the entity's space and saved in scene
files). Fields are grown once, cached, and split into 8 m chunks. Each
chunk is baked into a GPU vertex buffer the first time it's seen, so a
frame uploads nothing for grass and draws each visible chunk in one
call, nearest first. Distance thins blades toward `draw_distance` (in
rank order, with a smooth shrink at the cut), and past 12 m a blade is
one triangle instead of five. The vertex shader sways blades in the
`Environment`'s new `wind` and `wind_direction`, which spring bones and
water spray share. Blades bend away from the bottom of every character
and moving body's collider (the 8 nearest the camera). `Scatter` draws
the entity's model at many painted spots, instanced. In Oberon, Grass
and Scatter get Inspector sections with a brush: Paint or Erase, four
sizes and three strengths, on whatever surface is under the cursor, one
undo step a stroke. The Environment gets Wind rows. `examples/oberon/meadow`
has a 30 × 30 m field (52,000 blades, a path erased through it), painted
wildflowers, scattered low-poly rocks, flowers and trees, a runner with a
Character Controller and a ball to kick.

Performance could only be measured on lavapipe, a software rasterizer.
At 1280×720 on High the meadow takes 1,686 ms a frame against 687 ms
with no foliage. At 320×180 it's 264 against 61, so most of what's left
is fill rate. Baking chunks and the far-blade LOD brought it down from
2,761 ms with instanced blades. On lavapipe the extra cost is a frame
drop. On a real GPU a frame's grass is one draw per visible chunk with no
uploads, but "no frame drop on High" still needs checking on real
hardware. Not done yet: a brush stroke regrows and rebakes the whole
field (fine at this size, a hitch on huge fields), and painting doesn't
follow terrain until A13 (now it does).

### A13. Terrain ✅ L
- ✅ A `Terrain` component: a square heightmap (33 to 1025 heights a side,
  resampled when changed) centred on its entity, drawn in 32-cell chunks
  (a stroke rebuilds only the chunks it touched) with a 4-layer splat
  material (grass, rock, sand, dirt: colour, optional
  texture, tile size). Oberon's Inspector has sculpt brushes (Raise,
  Lower, Smooth, Flatten to where the stroke began, Noise) and layer
  paint brushes in four sizes and three strengths, one undo step a
  stroke, in the entity's space. Plus Auto Paint (by height and slope)
  and Import Heightmap (greyscale PNG/JPEG). Create → Terrain makes one.
  Saved as two base64 PNGs (a 129² terrain is about 35 KB).
- ✅ A Rapier heightfield collider, rebuilt when sculpted and moved with
  its entity. Ray casts hit it, in games, in scripts during Oberon's Play,
  and under the editor's brush.
  Water: Auto Paint reads the first Water's height for the beach line,
  and the Water's shoreline foam and depth colour meet the ground.
- ✅ Grass and Scatter over a terrain stand on its surface and follow it
  when it's re-sculpted (`follow_terrain`, on by default).
- ✅ Python: `at.Terrain` (`sculpt`, `paint`, `auto_paint`, `shape`,
  `load_heightmap`, `height_at`, `normal_at`, `weights_at`) and
  `at.TerrainLayer`.
- ✅ **Done:** `examples/oberon/island`, a 128 m island with a beach and a
  cove, two grassy hills, a dirt path and a cliff headland. Every height
  and colour comes from Oberon's brushes and Auto Paint:
  `crates/oberon/tests/island.rs` replays the strokes through the
  editor's own calls and checks the level still matches. Manual:
  [Terrain](docs/wiki/oberon/terrain.md). Not done yet: no terrain LOD
  (every chunk at full detail, so 1025² is heavy), and Grass/Scatter have no
  Follow Terrain toggle in the Inspector (Python and scene files only).

---

## Track B: Animation and characters

The plan is [`NEXT_PLANS.md` #4](NEXT_PLANS.md#4-skeletal-animation--in-progress-phase-1-).
Import and GPU skinning are ✅.

### B1. Animation playback ✅ L
NEXT_PLANS #4 phase 2:
- An `Animation` component (default clip, speed, play on start).
- `entity.animation.play("run", loop=True, fade=0.2)`, `.stop()`,
  `.playing`, `.time` in `script_api.py`.
- Crossfades.
- An Inspector clip list with a preview scrubber that plays in the
  editor.
- A CC0 animated character example.

Done: `automata_scene::Animation { clip, speed, looping, play_on_start }`
is saved in scene files, and an `Animator` plays it with smoothstep
crossfades (a fade interrupted mid-way blends on from the pose shown).
Scripts get `entity.animation.play(clip, loop, fade, speed, restart)`,
`.stop(fade)`, `.clip`, `.time` (settable), `.duration`, `.playing`,
`.speed`, `.clips` and `.length(clip)`. An unknown clip raises `KeyError`,
and asking for the playing clip again keeps it going, so scripts can pick
a clip every frame. Python games get the same as `view.animation`, plus
`at.Animation`. Oberon gives a dropped-in animated model an Animation set
to its idle clip, holds each model on its clip's first frame while
editing, and the Inspector's Animation section has a clip menu, Speed,
Loop, Play On Start and a Preview row (play/pause and a scrubbing time
bar) that animates in the scene view without pressing Play. Newly
materialized models keep their animator's pose instead of flashing the
rest pose. `examples/oberon/robot_plaza` uses Quaternius' CC0
RobotExpressive: a player script that blends Idle, Walking, Running, Jump
and Wave, a greeter that waves when you come near, and robots that dance,
sit (a one-shot holding its last frame) and walk in slow motion. Docs:
[Models → Animation](docs/wiki/oberon/models.md#animation).

### B2. Spring bones: hair, cloth, tails ✅ M
- Verlet chains on chosen bones (stiffness, drag, gravity, wind), with
  sphere and capsule colliders on the body so hair doesn't pass through
  shoulders.
- Configured in the model's import settings (`.import.ron`), with an
  Oberon editor that picks the chain roots.
- **Done when:** a character's ponytail and skirt swing and settle as it
  runs and stops.

Done: `ImportSettings.springs` holds chains (root bone, stiffness, drag,
gravity, wind, thickness) and sphere/capsule colliders (bone, offset,
radius, length), saved in `<model>.import.ron` and copied into the rig.
`automata_scene::SpringSim` simulates each swinging bone's tip with Verlet
in world space (substepped, the entity's move spread across substeps),
springs it towards its animated place, keeps the bone's length, projects it
out of colliders onto the reachable circle, and turns the bone to follow.
Forks (a skirt's waistband) stay put while their branches swing; teleports
reset. Springs damp in proportion to their rate so long chains settle
instead of whipping. The `Animator` runs it after the clip with the
entity's `GlobalTransform`, and models with springs but no clips get one.
Scripts get `entity.animation.springs` and `.reset_springs()`. Oberon's
Import block has a Springs section (+ Chain, + Collider, per-chain and
per-collider numbers, × to remove), with bones picked from a searchable
palette that lists likely roots first. `examples/oberon/ponytail_park` has
a generated CC0 runner with a ponytail and an eight-panel skirt; a Rust
test runs it, stops it and checks the hair trails, swings forward, stays
out of the head and settles. Docs:
[Models → Spring bones](docs/wiki/oberon/models.md#spring-bones).

### B2b. Clips from other files ✅ S
- A model borrows the animations of other glTF files made for the same
  skeleton (one file per move, as animation packs and Mixamo ship them).
- **Done when:** a clip from another file plays on the model like its own.

Done: `ImportSettings.clips` lists the files (relative to the model, saved
in `<model>.import.ron`). Loading the model loads each file's clips and
retargets them onto the model's rig by bone name (`Clip::retarget`), so the
node order may differ and keys for missing bones are dropped. A file with
one clip names it after the file (`run.glb` gives `run`); a file with
several gives `file:Clip` (`sword:Slash`). Names stay exact, and a name the
model already has keeps the model's clip, with a warning. Missing or broken
files are skipped with a warning but still watched, so hot reload and
`automata_assets::dependencies` (Oberon's reload, the export check) cover
them. Oberon's Import block has a Clip files section (+ Clips from file…,
a palette of the project's other glTF files; each file with the clips it
gave, red when it gave none; × to remove). Ponytail Park's emotes (1 waves,
2 cheers) come from `models/anims/emotes.glb`, a skeleton-only file from
`make_runner.py`. Docs:
[Models → Clips from other files](docs/wiki/oberon/models.md#clips-from-other-files).

### B3. Animation events and root motion ✅ M
NEXT_PLANS #4 phase 3. Events are named moments in clips, marked under
`events` in `<model>.import.ron` (`(clip: "Run", time: 0.18, name:
"footstep")`, borrowed clips included). They're stored on the `Clip`
(sorted, clamped). The `Animator` collects the events its playhead passes
each step: forwards, backwards, across loop wraps, and at exactly the
start of a fresh play. A one-shot clip fires `end`, and a clip fading out
fires nothing. They go into a ring of the latest 32 with a per-entity
`seq`, carried to scripts in `AnimationState.events` (bridge `ev`), so
skipped bridge frames lose nothing. `script_api` delivers each once,
at the start of the next frame, to `on_animation_event(entity, ctx, name)`
and to the channel `<entity>:animation:<event>`. The new channels API is
`ctx.subscribe(pattern, fn)` with `*`/`?` wildcards, plus `unsubscribe`,
`publish` and `Subscription.cancel()`. Re-subscribing is a no-op,
subscribers follow hot reloads, errors report against the subscriber's
script, and subscriptions end with their entity.

Root motion (`Animation.root_motion`, the Inspector's Root Motion row,
`entity.animation.root_motion`) uses `ClipMotion`: the shallowest bone
with a translation channel, measured in model space. Its ground (XZ)
travel is pinned out of the pose and moves the entity instead, so a jump's
height stays in the animation. Characters get a `CharacterMotion` that
`PhysicsWorld3D::move_characters` consumes on top of their velocity, so
walls stop them. Other entities have their transform moved directly. The
Preview bar shows event ticks. Ponytail Park: footstep dust from one
`*:animation:footstep` subscription, and a 3-key Leap (2.4 m, borrowed
from `emotes.glb`) by root motion. Play sessions now pin model paths to the
document's folder. Docs:
[Models → Animation events](docs/wiki/oberon/models.md#animation-events),
[Models → Root motion](docs/wiki/oberon/models.md#root-motion).

### B3b. Key store for scripts ✅ M
Engine state by key, Redis style, in `script_api.KeyStore` (Oberon's Play
and `run_scene` alike): `ctx.get` / `ctx.set` / `ctx.scan` / `ctx.keys` /
`ctx.ref`. Keys are `entity:component:field`. The components are
`animation` (clip, time, speed and root_motion settable; setting `clip`
plays it), `transform` (position, rotation, scale) and `attr`. Shorter keys
give the component handle or the entity. `get`/`set`/`ref` take one exact
key: a shared name is an error that points to `scan`, and wildcards are
refused. `scan`/`keys` take `*`/`?`, keep scene order and skip entities
without the component or field. Wrong entity, component, field or attribute
names raise `KeyError` with a difflib "did you mean". Read-only fields raise
`AttributeError`, and `set` won't create attributes. `ctx.ref` returns a
`ComponentRef` / `FieldRef` that re-resolves on each use and raises once
its entity is gone. Colons are refused in entity names (`at.Entity`,
`Entity.name`, Oberon's rename). Oberon's Inspector notes shared names
and names with `:` under the entity name. Ponytail Park: C makes the
Spectator cheer through `ctx.ref("Spectator:animation")`. Docs:
[Scripting → Keys](docs/wiki/oberon/scripting.md#keys),
[Channels](docs/wiki/oberon/scripting.md#channels).
### B4. Animation state machine and graph editor ✅ L
NEXT_PLANS #4 phase 4. Scope: everything (1D and 2D blend spaces, and
layers with bone masks).
- ✅ Graph files and the runtime: `.anim.ron` with parameters (float, int,
  bool, trigger), layers (weight, bone mask), states (a clip, a 1D or a 2D
  blend space, speed, loop), and transitions (conditions, triggers, exit
  time, fade, Any State). The `Animator` runs it; `Animation.graph` names
  the file. Manual: [`animation-graphs.md`](docs/wiki/oberon/animation-graphs.md).
- ✅ Scripts and Play: `entity.animation.set` / `get` / `trigger` /
  `state` / `layer_state` / `layer_weight` / `play_state` (the same on
  `view.animation`), `at.Animation(graph=…)`, graph state and requests
  over Oberon's bridge, the Inspector's Graph row (pick, make from the
  model's clips, or drop a `.anim.ron`), `automata-cli check` validating
  graphs against the model, and Robot Plaza's player driven by
  `anims/robot.anim.ron` (waving on a `["Torso"]` layer while it walks).
- ✅ The Oberon graph editor: `.anim.ron` files open in a tab with a node
  canvas (drag states, pan, zoom, right-click to add states and draw
  transitions, Any State and the entry marked), panels for parameters,
  layers and masks (bones picked from the model), states and transitions
  with their conditions, and 1D and 2D blend space editors with draggable
  points. During Play the selected entity's live state glows with its
  progress, a firing transition lights up, parameters show their values,
  and unsaved edits run at once, picking up where the graph was.
- ✅ Docs and an example: the manual's
  [Animation graphs](docs/wiki/oberon/animation-graphs.md) page (format,
  scripts, the editor) and Robot Plaza's graph-driven player.

### B5. Attachments and IK ✅ M
- ✅ Attach any entity to a bone: the `Attachment` component
  (`automata_scene::attach`) places it by an offset in the bone's space,
  keeping its own size, chaining (a gem on a sword in a hand) and
  surviving loops. Scene files' `attach: (to, bone)`, `at.Attach`,
  `entity.attach` / `detach` / `attached_to` in scripts (and on
  `view`), and Oberon's **Attach To Bone** component (Follow and Bone
  menus, the gizmo moving it in the world and storing the offset, shown
  on the edit-time pose and the animation preview).
- ✅ Two-bone IK (`automata_scene::ik`): legs and heads found by bone
  names (Blender, Mixamo, Quaternius, Unreal styles, IK-control rigs with
  feet off the shins and helper bones). **Feet On Ground** plants each
  foot on colliders while running (meshes in the editor and games without
  physics), drops the hips and tilts the foot to the slope.
  `animation.reach(bone, target)` bends an arm or leg to a point or an
  entity, and `animation.look_at(target)` turns the head and neck within
  limits, all easing in and out over the playing clip or graph.
- ✅ Docs and an example: the manual's
  [Attachments & IK](docs/wiki/oberon/attachments-and-ik.md) page, and
  Robot Plaza's top hat, steps and ramp, a Stepper standing on a step and
  a Greeter that watches you.

### B6. Ragdolls ✅ M
Needs C1 (joints).
- ✅ Capsule bodies and joints generated from the skeleton
  (`RagdollLayout::of`, cached per model): a capsule per main bone sized
  from the skinned mesh around it, mass shared by volume, hinges for knees
  and elbows, cone-limited ball joints elsewhere, small bones and spring
  bones (hair, skirts) left to their parents. Works from the usual bone
  names (camelCase, `_L`/`.R`, `mixamorig:`); checked on the runner and the
  robot.
- ✅ Switching between animated and ragdoll: a `Ragdoll` component
  (`active`, `mass`, `stiffness`, `blend_time`). Limp bodies start at the
  posed bones with the character's velocity; the entity's own capsule and
  Character Controller sleep; ray casts report the entity. Stiffness holds
  the pose it went limp in. Pushes go on a named bone or spread by mass.
  Switched off, the entity is placed on the ground under the hips, as high
  as it stood, and the animation blends back in over `blend_time`.
  Ragdolls settle (extra solver passes, damping once calm) so they come to
  rest however they land.
- ✅ Scripts: `entity.ragdoll.on(push=..., bone=...)`, `.off()`, `.push()`,
  `.limp`, `.resting`, `.blending`, `.weight`, `.hips`; Python
  `at.Ragdoll`; Oberon's Inspector section (Start Limp, Mass, Stiffness,
  Blend Time) and bridge.
- ✅ **Done:** Robot Plaza's **Wobbly** falls over when you walk into it and
  gets back up. Manual: [Ragdolls](docs/wiki/oberon/ragdolls.md). Not done
  yet: no get-up animation (it blends from how it lay into its clip).

---

## Track C: Gameplay systems

### C1. Physics joints ✅ M
Rapier's joint sets are already created and stepped in
`world2d_impl.rs` / `world3d_impl.rs`, but nothing exposes them.
- Fixed, hinge, ball, slider, rope and spring joints, with limits and
  motors.
- Scene components, Python and an Oberon target-entity picker.
- **Done when:** a swinging door, a rope bridge and a chain demo work.

Done. `Joint` is a scene component holding an entity's body to another
entity's (by name) or to the world:
- **Kinds:** hinge, ball, slider, fixed, rope and spring, with an anchor,
  an axis, limits (radians or metres), and a motor. A motor either turns
  at a speed or pulls to a target; its 400/80 default settles in about
  0.6 s with no overshoot.
- **Breaking:** `break_force` snaps a joint, and `JointState` reports its
  value, force and whether it's attached.
- **3D and 2D:** the 2D world takes only entities with a `Collider2D`.
- **Scripts:** `entity.joint` / `view.joint` read the angle and force, and
  set the motor, limits, `enabled` and `connected`. `ctx.get("Door:joint:angle")`
  works too. A snap calls `on_joint_broken` and publishes
  `<name>:joint:broken`.
- **Oberon:** an Inspector section with a Connected To menu, showing only
  the rows each kind uses (degrees or metres). Renames carry over to
  joints, and export validation warns about joints with no body or no
  partner.
- **Demo:** `examples/oberon/joint_yard` has a motor-driven door, a
  ten-plank rope bridge holding a crate, and an eight-link chain whose
  wrecking ball snaps a welded sign.

### C2. Tweens and timers ✅ S
- In `script_api.py`, so both runners get them:
  `ctx.tween(entity, "position", to, 0.5, ease="out_cubic")`,
  `ctx.after(2.0, fn)`, `ctx.every(1.0, fn)`, with cancel handles.
- 20 easing curves.

Done: `ctx.tween(entity, field, to, seconds, ease=...)` moves position,
rotation, scale, an attribute or any writable key field (`"animation:speed"`),
with `start`, `delay`, `loop` (forever or n plays), `yoyo`, `on_update` and
`on_done`. Whole numbers stay whole, and a new tween on the same field
replaces the old one. `ctx.tween_value` tweens a value of your own (HUD
fades). `ctx.after` / `ctx.every(..., times=)` call `fn(*args)`. Tweens
and timers return handles with `cancel()`, `pause()` and `resume()`, plus
`finish()` and `value` / `progress` on tweens. All 31 Penner curves (`linear`
plus `in_`/`out_`/`in_out_` of 10 families) are in `EASINGS` and
`ctx.ease(name, t)`, and they take forgiving spellings (`"easeOutCubic"`).
They move once a frame by `ctx.time.delta`, before `update`. They end
with the entity whose script made them (or the one they move), pause
with a script paused by an error, follow hot reloads, and report errors
like subscribers. A new `tests/script_conformance/tweens` scenario holds
Oberon's Play mode and `run_scene` to the same frames. The engine-side
conformance runner now uses `fixed_delta=1/60`, so both count the same
time. The campfire's crackle now books its pops with `ctx.after`.
`at.Game`'s object-oriented loop doesn't have them yet.

### C3. Save games and settings ✅ S
- `ctx.save["coins"] = 12`, plus slots, stored as JSON in the platform's
  user-data folder, so it works in exports.
- Player settings (volume, graphics quality, key bindings) persisted
  automatically.

Done. `ctx.save` is a dict of JSON values. It's written atomically at the
end of any frame that changed it, nested edits included. A broken file is
set aside with a warning. Slots are `saves/<slot>.json`, with `use`,
`slots()`, `exists`, `delete` and `clear`. `ctx.settings` is a separate
`settings.json` shared by every slot:
- `volume` sets the master volume, both in Oberon and under `run_scene`.
- `graphics` sets the preset. In Play it overrides the editor's preset
  until Stop.
- `bind` and `rebind` make actions that `ctx.input.pressed("jump")`
  understands (mouse buttons too). `any_just_pressed()` drives "press a
  key" screens.

Saved settings apply on the first frame. Saves go to:
- Oberon: `.oberon/save`, which is never exported.
- `run_scene`: `.oberon/save` next to the scene. Headless runs keep
  nothing.
- Exported games: `automata.player` uses the user-data folder named after
  the game (`%APPDATA%`, `~/Library/Application Support`, or XDG).

`$AUTOMATA_SAVE_DIR` overrides all of them. Coin Run remembers its best
run and lifetime coins, binds its controls as actions, and cycles the
graphics preset on F2. The coin-collector tutorial gained a step 7 for
this. Games run from a `main` script on the object-oriented `at.Game`
loop don't get `ctx.save` yet.

### C4. Navigation ✅ L
- ✅ A navmesh baked from static colliders (the new `automata-nav` crate:
  voxelise → walkable cells eroded by the agent radius → regions →
  rectangular polygons, with automatic jump and drop links across gaps
  and hand-placed `NavLink`s). The `Navigation` component holds the bake
  settings and the saved `<scene>.nav.ron`, which is reused while it
  matches the level and re-baked (with a warning) when it doesn't.
  Oberon's **Bake** button saves it, and the scene view overlays the
  walkable area and the jump arcs.
- ✅ `ctx.nav.path(a, b)` (plus `nearest`, `reachable`, `path_length`,
  `ready`; funnel-pulled corner paths) and a `NavAgent` component: speed,
  acceleration, steering round corners, avoidance between agents, jump
  links on an arc, characters moved through their controller and others
  hovering. `entity.nav.go(point | entity | name)`, `stop`, `arrived`,
  `path` and friends in scripts, in Python games and Oberon's Play mode
  alike.
- ✅ **Done:** the FPS drones are Nav Agents. Come close or shoot one and
  it chases you round the walls and down the platforms, stopping at
  firing range. Manual: [Navigation](docs/wiki/oberon/navigation.md).

### C5. AI helpers ✅ S
- ✅ Pure-Python state-machine and behaviour-tree helpers in the script
  API (`ctx.ai.state_machine`: states as functions or enter/update/exit,
  switching by returned name or `when` rules, `time` in state, history;
  `sequence`, `selector`, `parallel`, `action`, `condition`, `wait`,
  `invert`, `succeed`, `repeat`, `cooldown` nodes with
  `SUCCESS`/`FAILURE`/`RUNNING`). The same classes are `automata.ai` for
  Python games.
- ✅ Perception: `ctx.ai.can_see` (a sight cone turned by the viewer's
  rotation, with a line-of-sight ray cast that walls block) and
  `visible`; hearing with `ctx.ai.noise(position, radius, kind)` and
  `ctx.ai.hear(listener)`, each noise heard once per listener.
- ✅ **Done:** the FPS drones are a three-state machine (idle → chase →
  search): they look around, notice you when they see you, hear your
  shots, search where they lost you, and only hold back at firing range
  with a clear shot. Manual: [AI](docs/wiki/oberon/ai.md).

### C6. 2D toolkit ✅ L
- ✅ Sprites: a `Sprite2D` component (image, size, tint, flips, pixel art,
  layer) drawn in world space under a `Camera2D`, and sprite sheets
  (columns × rows) with named clips (`first..last`, fps, loop) that
  `animate()` plays. Python `at.Sprite` / `at.SpriteClip`; scripts use
  `entity.sprite.play()`, `.stop()`, `.clip`, `.finished`, `.frame` and
  `.flip_x`.
- ✅ Tilemaps: a `Tilemap` component (a grid of cells from one tileset,
  bottom-left origin) with auto-tiles, which pick one of 16 tiles from the
  neighbours. Solid maps get a box collider per row of cells in 2D physics,
  rebuilt when the cells change. Python `at.Tilemap` (`from_rows`, `get`,
  `set`, `fill`, `resize`, `tile_at`, `cell_at`) and `at.AutoTile`.
- ✅ `CameraFollow2D`: a target, an offset, smoothing, a dead zone and level
  bounds.
- ✅ 2D physics in play: colliders without a rigid body are fixed ground,
  character controllers follow script teleports, and `entity.grounded`
  works in 2D.
- ✅ Oberon:
  - Create entries for **Sprite**, **Tilemap**, **Camera 2D** and
    **2D Player**.
  - Inspector sections, including a clips editor and a tile palette. The
    tile brush paints tiles and auto-tiles, with erase and undo.
  - The **2D view** (key `2`): flat, with pan and zoom and no Z gizmo
    axis. It opens by itself for 2D scenes.
  - Sprites, the follow camera and 2D physics in Play mode.
  - The `2d` project template now uses all of these.
- ✅ **Done:** *Pixel Peaks* (`examples/oberon/platformer`) is a 64-cell
  level with an auto-tiled ground, coins, slimes and a flag. The tutorial
  builds it in Oberon. Besides the player script it has two short ones: a
  slime patrol and a parallax sky. Manual: [2D games](docs/wiki/oberon/2d.md).
  Tutorial: [A 2D platformer](docs/wiki/tutorials/platformer.md).
  - Not done yet: script ray casts look at the 3D world only.
    `Camera3D.ortho` isn't used by shadows, water, post effects, SSAO, the
    editor view or the audio listener (2D sounds play without distance
    fading). 2D scenes are unlit.

---

## Track D: UI and editor

### D0. The `oberon` command: CLI, new projects, a bundled Python ✅ M
One `oberon` binary for everything, and new projects that work in any IDE
from the first minute, like an engine that ships its own SDK. Today
`oberon` takes a scene path or `--bench`, uses whatever `python3` is on
the PATH and finds a language server only if one is installed.
- **Subcommands:**
  - `oberon` / `oberon open [scene|folder]` opens the editor (a project
    picker with no argument).
  - `oberon new <name> [--template 3d|2d|empty]` makes a project.
  - `oberon run [scene]` plays a scene in a window without the editor.
  - `oberon test` runs the project's tests headless in its venv.
  - `oberon export --target windows|linux|android …` wraps automata-cli.
  - `oberon bench` (today's `--bench`).
  - `oberon python …` / `oberon pip …` run the project's own interpreter.
  - `oberon doctor` checks the GPU, Python, the venv and the language server.
  - `--help` on each, with an exit code and messages a CI log can use.
- **The template:** `oberon new` writes `level.ron`, `scripts/` (a typed
  starter script), `models/`, `sounds/`, `tests/test_level.py`, `README.md`,
  `.gitignore`, a `pyproject.toml` pinning `automata-engine` to the
  editor's version, `pyrightconfig.json` and `.vscode/settings.json`
  pointing at `.venv`.
- **A bundled Python:** the Oberon download carries a standalone CPython
  (python-build-standalone) and the matching `automata-engine` wheel.
  `oberon new` makes `.venv` from them offline, with `uv` if it's there and
  `python -m venv` if not, so a machine with no Python works. Opening an
  older project offers to upgrade its wheel to the editor's version.
- **Typing from the first line:** the wheel ships `_core.pyi`, `py.typed`
  and typed `Entity` / `Context` / `Message` / `ComponentRef` classes for
  behaviour scripts. Templates write
  `def update(entity: Entity, ctx: Context)`, so VS Code, PyCharm and
  Oberon's own editor complete `ctx.get(...)`, `entity.animation.play(...)`
  and the rest, and flag typos. basedpyright goes into the venv as a dev
  dependency, so Oberon's code editor has a language server with nothing
  to install.
- **One interpreter:** Play, `oberon run`, `oberon test` and the language
  server all use the project's `.venv`. The preferences' Python path stays
  as an override.
- **Done when:** on a clean Windows and Linux machine with no Python, unzip
  Oberon, run `oberon new mygame`, then `code mygame`. `ctx.` completes
  with docs and a misspelt `entity.animaton` is underlined. `oberon open`,
  Play, `oberon run` and `oberon test` all work, and the same steps pass in
  CI.

Done: `oberon` has `open`, `new`, `setup`, `run`, `test`, `export`, `bench`,
`python`, `pip`, `doctor`, `help` and `--version`. Each has `--help`, and
the exit codes are 0, 1, and 2 for bad usage. `run`, `test`, `python` and
`pip` pass their child's code through. The parser is hand-written: no
argument crate is vendored, and `oberon level.ron` and `--bench` still
work. `oberon new` writes the three templates with a typed starter script,
tests, a pinned `pyproject.toml`, `pyrightconfig.json` and `.vscode/`.
It then makes `.venv` offline from the bundle, with uv when it's on the
PATH and `python -m venv` otherwise.

`scripts/bundle_oberon.py` assembles the download: `oberon`, a
python-build-standalone CPython in `python/`, and `wheels/` with the
engine built by that same interpreter, plus basedpyright and pytest.
`OBERON_PYTHON` and `OBERON_WHEELS` stand in for the bundle in source
builds. `automata.script_api` is fully annotated (99 signatures, with
dynamic attributes hidden from type checkers). Oberon's new-script
template is typed too.

Play, `run`, `test`, `doctor` and the code editor's language server all
resolve the project's `.venv`, and the preferences' interpreter still
wins. The new Export-workflow job `oberon sdk` builds the bundle on Linux
and Windows, hides every other Python, and on each runner:
- runs `new` for each template, then `doctor`, `test`, `run --headless`
  and `export check`
- checks that `.venv` came from the bundled interpreter
- runs `scripts/check_completions.py`, which drives
  `basedpyright-langserver` over LSP: `ctx.` must complete with docs, and
  `entity.animaton` must be flagged

Different from the plan:
- An outdated or missing `.venv` gets a Console message naming
  `oberon setup --upgrade`, not an upgrade dialog.
- `oberon open` with no argument opens the current folder's project, or the
  starter scene, not a picker.
- `export --target android` waits for E1.

### D1. Game UI widgets ✅ M
[`NEXT_PLANS.md` #3](NEXT_PLANS.md#3-game-ui-system--decided-phase-1--done)
phase 2: `ctx.ui.button/label/progress/panel/toggle/slider`, with
hover/press states and clicks consumed by the UI.

Done:
- **Widgets:** `ctx.ui` has immediate-mode `button`, `toggle`, `slider`,
  `progress`, `label`, `panel` and `image`, placed by their top-left
  corner in screen pixels.
- **States and identity:** widgets show hover and pressed states and take
  `enabled=`. They're told apart by their text and owner entity, or by an
  `id=`.
- **Theme:** `ctx.ui.theme` is monochrome by default, like Oberon, and
  takes sRGB colours.
- **Clicks stay with the UI:** a press that starts on a widget or panel is
  the UI's until it's released, so `ctx.input` mouse queries and
  mouse-bound actions don't see it. `ctx.input.mouse_position` and
  `mouse_over_ui` are new.
- **Shared code:** it's all in `script_api.py`, so Play, `run_scene` and
  exports behave the same. Oberon now sends the cursor to scripts.
- **Touch:** the engine's input treats the first finger down as the left
  button where it touches.
- **Settings:** assigning an unchanged value to `ctx.settings` no longer
  writes it again.
- **Demo:** `examples/oberon/pause_menu` has a pause menu, a settings
  screen and a HUD with a Menu button over shapes that a click in the
  game kicks. `render_still` gained `CURSOR=` and `CLICK=` to picture it.

### D2. Custom fonts ✅ S
#3 phase 3: `.ttf`/`.otf` files from the project, shown in Assets and
checked on export.

Done:
- **Scripts:** `font="fonts/Pixel.ttf"` works on `ctx.hud.text`,
  `ctx.screen.text`, `ctx.screen.measure_text` and `ctx.ui.label`, and
  `ctx.ui.theme.font` sets it for every widget. Paths are relative to the
  scene folder, like images.
- **Renderer:** the text atlas holds several fonts. Each file loads once.
  Characters a font lacks come from the built-in Geist, and a bad file is
  reported once and drawn with Geist. The same code runs in Play,
  `run_scene` and exports.
- **Oberon:**
  - The Assets tab has a **Fonts** filter with "Aa" previews and an
    Import… button (also GameObject ▸ Import Font…).
  - Dropping a font on the window copies it into `fonts/` and puts its
    script path on the clipboard.
  - The Files tree has a font icon and *Copy Path for Scripts*.
  - Completions now cover `ctx.hud.` and `ctx.ui.theme.`.
- **Export:** validation finds `.ttf`/`.otf` string literals in the
  shipped scripts. A font that's missing, outside the project, excluded or
  not a font is an error.
- **Demo:** `examples/oberon/pause_menu` draws its titles and HUD numbers
  in Press Start 2P (OFL) from its `fonts/` folder.

### D3. UI layout, focus and screens ✅ M
#3 phase 4:
- Anchors and resolution scaling.
- Rows, columns and stacks.
- Gamepad and keyboard focus.
- Menu, pause and HUD screens.

Done:
- **Layouts:** `ctx.ui.column`, `row` (with `columns=n` equal shares) and
  `stack` are `with` blocks that nest. Widgets inside them leave out
  `x, y`. A layout can draw a panel and a title behind its contents.
- **Anchors and scaling:**
  - Layouts take the nine anchors (`"top_left"` … `"bottom_right"`) with a
    margin, and `ui.place` anchors a single box. Anchored layouts are
    right on their first frame.
  - `ui.design_size` scales the UI to fit any window, and the player's
    saved `ctx.settings.ui_scale` multiplies that.
- **Screens:**
  - `ctx.ui.screens` is a stack (`show`, `hide`, `toggle`, `back`,
    `clear`, `paused`, `modal`). `ui.screen(name)` puts the widgets drawn
    after it on that screen.
  - Modal screens draw on top and block the widgets and clicks under
    them.
  - Escape or the pad's B closes the top screen.
- **Focus:**
  - Inside a modal screen (or with `ui.keyboard_navigation`), the arrow
    keys, the d-pad or the left stick move a focus ring to the nearest
    widget.
  - Enter, Space or A presses the focused widget, left and right move
    sliders, and Tab cycles. Held directions repeat.
  - Keys the UI used are hidden from `ctx.input`.
- **Gamepads as keys:** `"pad_south"` … `"pad_r3"` work with
  `ctx.input` and `settings.bind` in Play (Oberon now reads gamepads),
  `run_scene` and exports.
- **Oberon:** completions for the new `ctx.ui.` members, `ctx.ui.screens.`
  and the `pad_*` key names.
- **Demo:** `examples/oberon/pause_menu` is rebuilt with these. It's laid
  out for 1280×720 and has menu and settings screens with a UI size
  setting, and it works with the mouse, the keys or a gamepad.

### D4. UI editor in Oberon ✅ L
#3 phase 5: `hud.ui.ron` documents composed on a canvas, with themes;
scripts bind to them by name.

Done:
- **Documents:** `ui/<name>.ui.ron` is plain RON: the screen's options
  (HUD, modal, pause, escape), its design size, theme overrides and a tree
  of nodes. The ten node kinds are column, row, stack, label, button,
  toggle, slider, progress, image and space. Oberon writes only what
  differs from the defaults. The screen's name is its path under `ui/`.
- **The UI editor:** `.ui.ron` tabs open on a canvas that draws the screen
  as the game does, on a choice of preview sizes. Next to it are a widget
  tree and a properties panel for nodes, the screen and its theme.
  - Click to select, drag top-level nodes, and use Add, Duplicate, Delete,
    Up/Down, copy/paste and the arrow keys.
  - The tab's text is the source of truth. Every change is one undo step,
    and saving, reloading and *Edit as Text* work as they do for scripts.
  - **File → New UI Screen…** makes one from a HUD or menu template. The
    Files panel has an icon and an **Edit UI Screen** item for documents.
- **Scripts:** `ctx.ui.screen(name)` returns a `UiScreen` with `set`,
  `get`, `clicked`, `changed`, `set_visible`, `set_enabled`, `widgets`,
  `visible` and `document`.
  - A wrong name raises `KeyError` with "did you mean", and a wrong type
    raises `TypeError`.
  - HUD documents draw from the start, and screens draw while shown.
    `screens.show` takes the document's options.
  - Documents hot-reload, and a broken one is logged once.
  - Everything works in Play, `run_scene` and exports.
- **One layout:** `oberon::uidoc::layout` copies the script API's layout
  rules. A shared fixture (`crates/oberon/tests/fixtures/ui_layout.json`)
  is checked by both the Rust and the Python tests, so the canvas puts
  every widget where the game does.
- **Oberon:** completions for `ctx.ui.screen(...)` members and `ui.space`.
- **Demo:** `examples/oberon/shape_signal` is a game whose title, HUD and
  results screens are all documents. Its script only binds by name.

Added in 0.1.5 (images, custom widgets and animations):
- **Images:** Fit (stretch, contain, cover, nine-slice, tile), Region and
  Tint on Image widgets, drawn for real on the canvas, with a picture
  picker. `ctx.hud.image`, `ctx.ui.image` and `UiCanvas.image` take the
  same options.
- **Drawing:** `ctx.hud` lines, polylines, circles, arcs, polygons,
  rounded rectangles and `clip`. `ctx.ui.canvas` returns a `UiCanvas` you
  draw on. A document's eleventh kind, **Custom**, is drawn by
  `screen.on_draw(name, fn)`.
- **Animations:** documents hold named animations: tracks of keys for
  x, y, scale, rotation, opacity, value and colour, with 33 eases. The
  editor's Animation section authors them, with a timeline, typed keys and
  a canvas preview. Show and hide animations play by themselves, and
  scripts call `play`, `stop`, `playing` and `animate`.
- **Editing:** resize handles, drag-to-reorder inside layouts, and
  completions of document, widget and animation names in `screen("…")`,
  `set("…")`, `play("…")` and the rest.
- **Demo:** `examples/oberon/control_room`.

Added in 0.1.6 (the universal UI format):
- **Format:** documents are `format: "automata-ui"`, `version: 1`, in two
  lossless spellings, `.ui.ron` and `.ui.json`. Other tools' data goes in
  `extensions`, which Oberon keeps.
- **Spec and schema:** `docs/wiki/oberon/ui-format.md` and
  `docs/ui-format/automata-ui-1.schema.json`. A Rust test keeps the schema
  equal to the types, and CI validates every document against it.
- **Tools:** `oberon ui check`, `oberon ui convert` and `oberon ui schema`.
- **Everywhere:** Oberon's UI editor, Files panel and completions, and the
  script API in Play, `run_scene` and exports, all read `.ui.json`.

Added in 0.1.7 (design like Figma, UI everywhere):
- **Editor:** frames, rect, ellipse, line and path shapes and free text;
  per-node styles (fill, gradients, borders, corner radii, shadows,
  opacity, blur); components with instances and overrides; zoom and pan,
  multi-select, snapping with guides, align and distribute, nudging,
  grouping, copy and paste style.
- **Everywhere:** documents placed over entities (nameplates, health
  bars, prompts, with `bind`) or on clickable panels in the 3D world, and
  animation scene tracks that move the camera between shots, play sounds,
  fire events and drive entities.
- **Format version 2**, with `automata-ui-2.schema.json`; documents that
  use none of it stay version 1.
- **Scripts:** `ctx.hud.shape`, `ctx.hud.warp`, `fired`, `clicked_on`.
- **Demo:** `examples/oberon/starfall_title`.

Added in 0.1.8: placed documents drawn in Oberon's scene view while
editing (View ▸ Show UI in Scene), keyboard and gamepad focus for world
panels and entity UIs, and Starfall's Options screen.

Added in 0.1.9: **Oberon Studio** (`oberon studio`), a separate,
Figma-style designer for the same `ui/` files: every screen is a frame on
one canvas, every subfolder a page, with components, auto layout and
constraints, and the game's settings (names, binds, screen options,
placement). Its later phases are in [`NEXT_PLANS.md`](NEXT_PLANS.md) #15.

### D5. Material assets and editor ✅ M
`.mat.ron` material files shared across entities, with texture slots for
primitives too; an Oberon material editor with a live preview; drag a
material onto an object.

Done:
- **Material files:** `materials/<name>.mat.ron` holds a colour, roughness,
  metalness, glow (emission, strength, glow light and shadows), four
  texture slots (base colour, normal, glTF roughness-metal, emission),
  normal strength, tiling, offset and *pixelated*. Map paths are relative
  to the material file. A Mesh Renderer names one with `material:` in the
  scene; it overrides the colour and surface (and a model's own
  materials). Every entity naming a file shares one GPU material, so they
  batch. A missing or broken file logs once and falls back to the
  object's own colour.
- **Renderer:** materials gained UV tiling and offset, applied to every
  map and the normal perturbation.
- **Hot reload:** `automata_assets::refresh` notices material and texture
  changes on disk; editors preview unsaved edits everywhere with
  `set_material_preview`.
- **The material editor:** `.mat.ron` tabs open on a live GPU preview
  (sphere, cube or plane, in a studio world of its own) beside sliders,
  colour fields, texture slots with thumbnails, **Choose…** and drag-in
  images, and tiling. The tab's text is the source of truth (undo, save,
  *Edit as Text*); a slider drag is one undo step and shows on every
  object using the material before it's saved.
- **Using materials:** drag a material from the Files panel (or the
  editor's preview) onto an object in the scene view, a Hierarchy row or
  the Inspector; the Inspector's **Material** row chooses, opens or
  clears it; **File → New Material…**; Files-panel icons and **Edit
  Material** / **Use on** items. Moving a material retargets the scene.
- **Python and export:** `MeshRenderer.cube/sphere/quad/model(material=…)`
  (validated eagerly) and a read-only `.material`. Export validation
  errors on missing, broken or outside-project materials and warns about
  missing textures.
- **Demo:** `examples/oberon/workshop`, a room dressed only with shared
  materials whose textures `textures.py` draws with the standard library.
- Not yet: a colour picker for material colours (hex fields today) and
  editing materials at runtime from scripts.

### D6. Editor workflow ✅ M
Multi-select editing (change a field on 20 entities at once); prefab
variants and per-instance overrides; a profiler panel (scripts / physics /
render per frame); snapping and duplicate-along-a-line.

Done:
- **Linked prefabs:** an entity's `prefab: (path, index, overrides)` links
  it to entity `index` of a `.prefab` file. Loading fills every field the
  instance doesn't override from the prefab (`automata_core::prefab`), so
  editing the file updates every instance; name, position, rotation and the
  link are always the instance's own. Overrides are computed on save as
  dotted field paths (`mesh_visual.color`, `attributes.hp`).
- **Variants:** a `.prefab` whose entities are themselves linked to another
  prefab stores only their differences (nesting up to 16 deep). Oberon's
  **Create Variant…** writes one from a modified instance.
- **Oberon's Prefab block:** the Inspector shows the file, the instance
  count, **Apply** (writes the overrides into the prefab, updating every
  other instance), **Revert** (all, or one override at a time), **Unlink**
  and **Select All**; Hierarchy rows of instances are blue. Instantiating
  from the Files panel links, and prefab files are watched (500 ms) and
  re-applied on change.
- **Multi-select:** Ctrl/Shift+click in the Hierarchy (Shift: a run) and
  the scene view, Shift+drag box select, Ctrl+A. Every Inspector edit,
  attribute, component add/remove/paste and the gizmo (about the lead,
  keeping the layout) applies to the whole selection as one undo step;
  duplicate, copy/paste, delete and nudge too.
- **Snapping:** a Snap toggle with cycling steps for move (0.5 m), rotate
  (15°) and scale (0.1); Ctrl flips it for one drag; saved in preferences.
- **Duplicate Along a Line** (Ctrl+Shift+D): copies, a per-copy offset and
  turn about Y; one undo step; prefab links kept.
- **Profiler:** a bottom-dock tab graphing 240 frames of scripts (from the
  script runner's own timing), physics, render and editor UI against the
  whole frame, with now/avg/max, hover read-outs, Pause and Clear.
- **Python:** `Prefab.load`, `Prefab.path`, linked `instantiate`,
  `Entity.prefab` (set or unlink), and `Scene.save` writing overrides.
  `Entity.add` now replaces an existing component of the same kind.
- **Demo:** `examples/oberon/lamplight_lane`, a night street of linked
  lamps (a warm variant), fence panels in a line and crates with an
  overridden Heavy Crate, built by `build_level.py`.
- Not yet: nested prefabs inside prefabs (other than variants), overriding
  single vector components (a position-like field overrides as a whole),
  and the profiler for exported games.

### D7. Localization ✅ S
- String tables (CSV) with `ctx.tr("menu.play")`, a language setting, and
  fonts falling back per language.

Done:
- **String tables:** every `lang/*.csv` (UTF-8, BOM allowed) next to the
  scene: a `key` column and one column per language code, `@name` and
  `@font` rows, `#` comments, quoted cells and `\n`. Parsed the same way in
  Rust (`automata_core::StringTable`) and Python. Duplicates, odd rows and
  extra cells are warned about with file and line.
- **`ctx.tr(key, language=None, **values)`:** fills `{name}` placeholders;
  an empty cell gives the first language's text, a missing key gives the
  key with a did-you-mean, and an unfilled placeholder stays. Each warns
  once. Also `languages`, `language`, `name()`, `font()`, `has()`/`in`
  and `keys(prefix)`. Edited tables hot-reload in Play.
- **`ctx.settings.language`:** starts as the computer's language when a
  table has it (`es-MX` → `es`, `pt` → `pt-BR`), else the first column.
  It's saved in `settings.json`; an unknown code raises `ValueError` with
  the list.
- **UI documents translate themselves:** label, button, toggle and
  progress text and panel titles that are table keys show in the player's
  language. Full-width characters count double in layout estimates (Rust
  and Python agree).
- **Fonts per language:** HUD text carries the language's `@font` as a
  fallback. The renderer tries the text's font, then the fallback, then
  the built-in font, and reports characters no font has once. This works
  in Oberon's Play, standalone `run_scene` and exports.
- **Oberon:** `ctx.tr("` completes keys with their first-language text.
  The UI editor's **Text** menu previews a document in any language or as
  keys, and loads the tables' `@font`s into the editor canvas.
- **Export** warns about table problems and untranslated keys. It errors
  on a missing or unshippable `@font`, or on excluded tables.
- **Right-to-left text** (`automata_renderer::bidi`), in every text layout:
  - Arabic-script joining through presentation forms, including Persian
    letters, ZWNJ/ZWJ and the لا ligature. Forms the fonts lack stay as the
    plain letter.
  - A simplified bidi algorithm: the line takes the direction of its first
    strong letter, numbers and Latin runs keep their order, neutrals
    resolve, brackets mirror.
  - Right-to-left lines align right inside a left-aligned block. A space
    takes the width of its neighbour's font.
  - The UI editor's canvas and Text menu use it too.
- **Demo:** Shape Signal in English, Spanish, Japanese and Persian, with a
  Language button on the title, a 113 KB Rounded M+ subset for the kana
  and a 54 KB Vazirmatn subset for Persian.
- Not yet: plural rules (`{count}` picks a form), mark positioning from
  GPOS, full shaping for Indic scripts and Thai, mirrored UI layouts, and
  a table editor inside Oberon. Text in Oberon's own panels (entity and
  file names, the code editor) isn't joined.

---

## Track E: Platforms

### E1. Android export ✅ L
The phases in [`NEXT_PLANS.md` #1](NEXT_PLANS.md#1-android-export--in-progress)
(CPython on device, a template like Windows/Linux, emulator CI). The
template is built in CI with python-for-android's **SDL3 launcher**. The
engine gets an internal SDL3 driver for Android next to winit on desktop,
and its own input types. The game-facing API stays the same everywhere.
- ✅ **E1a, the engine's own input types:** `automata-input` has no winit
  dependency; keys (105, named in one table shared by both script runners,
  `at.Key` and Oberon's Play), mouse buttons, modifiers and touch phases
  are its own, fed by an `InputEvent` from each driver. Losing focus lets
  go of held keys. New keys: numpad, punctuation, navigation, locks and
  Android's `"back_button"`.
- ✅ **`ctx.input.touches`:** every finger, with a stable number, start
  point, `moved` and `just_started`/`just_ended`; the first finger is
  still the left mouse button. On desktop and in Oberon the left mouse
  button is finger 0. `at.Touch` in the engine API.
- ✅ **The SDL3 driver and a p4a build that renders on an emulator:**
  windowed games run through a platform `Host` that any driver can
  drive (winit on desktop; `android/engine`'s SDL3 driver installs itself
  when `automata` is imported on Android). The renderer can drop and
  recreate its surface (background/foreground) and keep every GPU
  resource. The `Android` CI workflow builds the spike APK with
  python-for-android, then runs it on an API 34 emulator. The test checks
  that it draws, takes a tap, survives Home and coming back on a new
  surface, and quits on Back (see `android/README.md`).
- ✅ **Coin Run on the emulator:** `automata-cli stage` writes the
  folder an export ships, and `android/build_apk.sh` packages it with an
  entry point that runs it through `automata.player`, like the desktop
  launcher. In CI, Coin Run loads, its scripts take keys, and its settings
  survive Android killing the app (saves go to the app's private storage).
- ✅ **Touch controls:** `ctx.input.touch_controls` puts thumbsticks
  (which appear under the thumb and give `axis()` analog values), up to six
  buttons, and a `look` drag area (`mouse_delta`) on the screen. They hold
  key names or actions; an action also holds its keys. They show on touch
  screens, or `Always` (the mouse works them). They're set up in
  `build.ron` (Build Settings → Touch controls; `game.json` hands them to
  the player and Oberon's Play) or from a script. There are built-in HUD
  images `builtin:circle`/`builtin:ring`. Coin Run has a move stick, a turn
  stick and Jump. On the emulator its stick walks into a coin and Jump
  lights up.
- ✅ **`--target android` with debug signing:** CI publishes a template
  APK (Python, the engine and the player, for `arm64-v8a` and `x86_64`)
  to the `export-templates` release. `automata-cli build --target android`
  and Oberon's **Build for Android** add the game to a copy, give it the
  game's app ID (`android.package` in `build.ron`), name and version (in
  the compiled manifest and resource table), and align and sign it (APK
  Signature Scheme v2) with a debug key made once per machine. This needs
  no Android SDK, NDK or Java. The player unpacks the game on first start,
  and again only when an update changes it. In CI, Coin Run built this
  way installs and plays on the emulator.
- ✅ **Size, startup time and release signing:** python-for-android's
  `python3` and `sdl3` recipes are overridden in `android/recipes/`. The
  stdlib zip loses the REPL, debugger, pydoc, doctest, unittest,
  profilers, wsgiref/xmlrpc/dbm, the mail clients and the pure-Python
  fallbacks. The bundle loses the CJK codecs, CPython's test modules and
  SDL3_image/mixer/ttf. The engine is built with fat LTO. Each processor
  type now adds 16.5 MB (arm64-v8a) / 17.3 MB (x86_64) instead of
  20.5 / 21.5 MB, and the template went from 42.1 to 33.8 MB. CI fails above
  18 MB per processor type (`android/ci/apk_size.py`), and the spike checks
  on the emulator that 79 common stdlib modules import. First start (with
  unpacking) on the CI emulator went from 5.3 s to 3.8 s until the scene
  runs, and later starts take 3.6 s, mostly SwiftShader's GPU setup
  (`android: startup`, from logcat milestones). `automata-cli keygen` makes
  a release key (RSA 2048 plus a self-signed certificate, PEM). Builds sign
  with `android.key` / `--key` / `$AUTOMATA_ANDROID_RELEASE_KEY`, which
  also take existing PKCS #8 / PKCS #1 keys with their own certificate, so
  apps published with them keep updating. `android.abis` / `--abis` ship
  only some processors. Oberon has the **Android release key** (browse,
  **New**) and **Android processors** fields. CI verifies release-signed
  builds with `apksigner`. An Android App Bundle (`.aab`) for Google Play
  is out of scope.

### E2. macOS export ✅ M
- A macOS template build in CI (Apple Silicon and Intel) and an `.app`
  bundle from the Export dialog.
- Signing and notarisation are documented.

Done: `--target macos` (**Build ▸ Build for macOS**, the macOS platform
toggle) writes `build/macos/<name>.app` from any host: one bundle for
Apple Silicon and Intel, macOS 11+. CI builds a template on an arm64 and
an Intel runner and merges them. The launcher is made universal with
`lipo`, and each processor's Python sits next to the other as
`Contents/MacOS/python3-<arch>` plus `Contents/Resources/runtime-<arch>/`.
The interpreter's `libpython` link points into the bundle, so the
interpreter running inside the app makes macOS treat the game as the app
(name, icon, Dock). Started from Finder, the launcher `exec`s into Python
and logs to `~/Library/Logs/<name>/`. `build.ron`'s `macos` section and
Oberon's Build page set the bundle ID and an icon (a PNG is wrapped as
`.icns`). The `Info.plist` gets the name, version and minimum OS. A
universal zip keeps the executable flags. `scripts/sign_macos.sh` signs
every native file innermost first, then the app, using the hardened runtime
and `macos.entitlements`. The export page documents notarisation
(`notarytool`, `stapler`) and Gatekeeper's **Open Anyway** for unsigned
builds. CI runs the universal *Coin Run* natively, under Rosetta when the
runner has it, unzipped, and ad-hoc signed.

### E3. Web export ✅ L
[`NEXT_PLANS.md` #7](NEXT_PLANS.md#7-web-export--decided-phases-15-done):
Pyodide 314 (CPython 3.14), with the engine as a Pyodide extension module
drawing through WebGL2 (wgpu's GLES backend under emscripten). Pyodide is
bundled in every export, and it targets desktop and phone browsers.
- ✅ Spike: a stepped run (the browser owns the loop), the engine wheel for
  Pyodide, and a spinning cube in headless Chromium in CI, with size and
  startup time: 17.1 MB download (10.0 MB gzipped), first frame 2.7 s
  after navigation on SwiftShader. See [`web/README.md`](web/README.md).
- ✅ Input and lifecycle: keys, mouse and pointer lock, touch, gamepads,
  resizing, hidden tabs, full screen; audio through an AudioWorklet (kira
  mixes each frame into a `stream` backend the page plays). CI drives the
  test game with fake keys, mouse, touches and a fake gamepad.
- ✅ Real games: the player runs an exported game from `game.zip`
  (`automata-cli stage --zip`, reproducible), with saves and settings in
  IndexedDB (IDBFS, synced after each write) and touch controls on touch
  screens. CI plays Coin Run from the repo's `game.zip`: keys, a coin, the
  setting and the best run surviving a reload, touch controls. `game.apk`
  beside it is the same game for Android, committed by the Android
  workflow after its emulator test. Playing a real level found two WebGL2
  traps of wgpu's GL backend, now fixed and checked: the sky read a mesh's
  uniform slot (and wasn't drawn), and one-layer shadow arrays were taken
  for 2D textures.
- ✅ Template and build: the `web` export template (Pyodide, the engine
  wheel, the page, the audio worklet) is published to `export-templates`;
  `automata-cli build --target web` writes `build/web/<name>/` and an
  itch.io-ready `<name>-<version>-web.zip` (`index.html` at the top);
  `automata-cli serve` plays a build locally; Oberon has **Build ▸ Build
  for Web** and **Play in Browser** (builds, serves from the editor, opens
  the browser). CI builds Coin Run from the template, checks its
  `game.zip` is the repo's byte for byte, serves it with `automata-cli
  serve` and plays it.
- ✅ Size and startup budget: the template's standard library is trimmed
  (`web/ci/stdlib-drop.txt`) and the modules a game imports at start are
  precompiled, as is the engine wheel's Python; the package index is empty
  and the page preloads Pyodide and fetches the game in parallel. Start-up
  halved (first frame 3.2 s → 1.6 s in the smoke test, Coin Run 4.4 s →
  2.2–3.7 s after a reload under SwiftShader) at the same 17.5 MB (10.4 MB gzipped). CI fails
  over 24 MB, 15 MB gzipped (18.5 / 11 until F1c's replication, 11.5
  until F1g's join codes, 19 / 12 until F1h), or a
  first frame later than 3 s, and posts
  `web: size and start-up`.

### E4. Steam integration ✅ M
`ctx.steam` (and `automata.steam` for code-first games): a ctypes binding
to the flat API of Valve's `steam_api` library, so nothing is compiled
against the SDK. Every call is safe without Steam (Play, the web, Android,
Steam not running): achievements and stats then last the session and are
logged. See [Steam](docs/wiki/oberon/steam.md).
- ✅ Achievements and stats: `unlock`, `progress`, `stat`, `set_stat`,
  `add_stat`, `reset`. An unlock is stored at the end of its frame, while
  stats go at most once a minute and at exit. Older libraries that need
  `RequestCurrentStats` wait for `UserStatsReceived`. Manual callback
  dispatch is used, so no C++ is needed.
- ✅ The overlay: `open_overlay`, `open_store`, `open_url`, plus
  `overlay_open` and `on_overlay` from `GameOverlayActivated`. Exported
  games connect before their window opens.
- ✅ Export: **Steam app ID** and **Steamworks SDK** in Build Settings
  (`build.ron`'s `steam`). Windows, Linux and macOS builds ship the SDK's
  `steam_api` library and put the app ID in `game.json`. `restart` hands
  a copy started outside Steam to Steam.
- ✅ Cloud saves: Steam Auto-Cloud on `saves/` in the user-data folder,
  with root overrides so saves follow players across Windows, macOS and
  the Deck. Settings stay on each computer. `ctx.steam.cloud` says whether
  syncing is on.
- ✅ Steam Deck and controller glyphs: `ctx.input.prompt(action)` gives the
  key's label on the device used last (`device`), in the connected pad's
  family (`controller`: Xbox, PlayStation, Switch, Steam Deck, generic,
  from gilrs or browser `Gamepad.id` names). The built-in font gained
  □ ☰ ⧉ for them.
- Tests: a fake `steam_api` (C, built by the test) checks init, restart,
  batching, the overlay callback, an older SDK, failure and offline use,
  and exported games. The exporter's tests copy the library from a fake
  SDK.

---

## Track F: Later, big and optional

### F1. Multiplayer ✅ L
Client–server multiplayer with the same scenes and scripts as single
player. Planned in its own round: the decisions, reasons, risks and
sketches are in [`NEXT_PLANS.md` #8](NEXT_PLANS.md#8-multiplayer--decided).
Stage 1 (F1a–F1h) is co-op and party games: each player's avatar is
simulated by its owner and the server runs the rest. Stage 2 (F1i) is
competitive play. Connections use renet (sans-IO) in a new `automata-net`
crate; replication lives in `automata_core::net`.

#### F1a. Spawning from scripts ✅ M
`ctx.scene.spawn(prefab, position=, rotation=, name=)` in behaviour
scripts, the same in Oberon Play and `run_scene`, returning the new
entity, whose id scripts can keep. Needed for players' avatars, and useful
alone. See [Spawning while the game runs](docs/wiki/oberon/prefabs-and-attributes.md#spawning-while-the-game-runs).
- ✅ Scripts (`script_api`): `ctx.scene.spawn(prefab, position, rotation,
  scale, name, attributes)` takes a `.prefab` path and returns the root's
  handle at once, with a stand-in id that it keeps for life. The driver
  answers next frame with the real id, and the host translates ids both
  ways (records, writes, raycast hits, emitter bursts). Place and attribute
  writes made in the spawn frame fold into the request. Other writes wait
  until the entity exists. A spawn that fails drops the handle with a
  Console warning. A missing file raises `FileNotFoundError` at the call.
- ✅ Engine: `ctx.scene.spawn` takes `rotation`, `scale`, `name` and
  `attributes` too, and returns a ticket. `ctx.scene.spawned[ticket]` is
  the new id on the next frame. `run_scene` scripts may also pass an
  `at.Prefab` or `at.Entity`.
- ✅ Oberon Play: the bridge reply carries `spawns`, and the next frame
  carries `spawned`. `PlaySession::spawn_prefab` adds every entity of the
  file (variants resolved) to the simulation, the display document and
  the scripts' view. Characters get the built-in controller.
  `automata_core::scene_file::spawn_entity` is the per-entity half of
  `apply_to_world`.
- ✅ Tests: a `spawn` scenario in the script conformance suite (both
  runners), host unit tests, engine and `run_scene` tests, Oberon spawn
  and bridge tests.
- ✅ Example: `examples/oberon/crate_drop`, physics crates and a gold
  variant dropped by a script, with tests under `run_scene` and Oberon's
  bridge.

#### F1b. Connections ✅ M
`automata-net`: renet over UDP and an in-memory transport, plus a link
conditioner (latency, jitter, loss). `ctx.net.host/join/leave`, the player
list, `net:player_joined` / `net:player_left` / `net:disconnected`, and
`ctx.net.send` messages received with `ctx.subscribe`. Two headless
processes talk in CI. See [Multiplayer](docs/wiki/oberon/multiplayer.md).
- ✅ Engine: the `automata-net` crate. A `Session` hosts (`host_on`) or
  joins (`join_address`) over UDP or the process-wide in-memory network
  (`memory:<port>`). A small handshake (request, cookie, accept or deny)
  checks the game's name and version hashes and the player limit, and
  hands out player ids (the host is 1, never reused). renet (vendored,
  MIT/Apache; octets BSD-2-Clause) carries reliable-ordered and unreliable
  channels. Join, leave and disconnect events with reasons, a 5 s timeout,
  messages to all, others, the server or one player (forwarded by the
  host), RTT and bandwidth, and a link conditioner (latency, jitter, loss,
  duplicates). Offline, messages to all or the server loop back.
- ✅ Python: `automata.NetSession` (the session, for tools and tests),
  and `ctx.net` in behaviour scripts: `host`, `join`, `leave`, `kick`,
  `send`, `simulate`, `mode` and its flags, `me`, `players`
  (`NetPlayer`), `rtt`, `port`, `bandwidth`, `game` (from `build.ron`).
  Events arrive as `net:connected`, `net:player_joined`,
  `net:player_left`, `net:disconnected` and `net:<name>` messages (with
  `msg.sender`). `run_scene` owns a session and closes it at the end.
- ✅ Oberon Play: the bridge reply carries `net` requests, and Play runs
  the session (`oberon::net::PlayNet`) and sends its state and events back
  in the next frame. Play's Stop leaves the game.
- ✅ Tests: 27 `automata-net` tests (handshake, refusals, timeouts,
  ordering, the conditioner), Python session and `ctx.net` tests, a `net`
  scenario in the script conformance suite (both runners), Oberon
  request and two-session tests, and a Play test where the Lobby hosts
  through the real bridge.
- ✅ Example: `examples/oberon/net_lobby`, host or join, a seat per player
  and emotes, with tests that play it in-process and as **two headless
  processes over UDP** (in CI).
- Browsers have no UDP: `host` and `join` report `net:disconnected` there
  until F1f.

#### F1c. Replication ✅ L
- ✅ `automata_core::NetworkObject` (scene files, prefabs): Authority
  (Server or Owner), Sync Transform / Velocity / Animation, synced
  attributes and Max Speed for owner objects.
- ✅ `automata_net::replication`, the world-free half: object states,
  snapshots and updates encoded against the last state each player
  acknowledged (delta compression; baselines kept until acked), a
  30 Hz send clock, and interpolation tracks that show copies 0.1 s in the
  past and extrapolate for at most 0.25 s over loss. Engine messages use a
  new `SYS` message kind (`Session::send_system`), so the protocol version
  is now 2: F1b-era peers are refused at the handshake.
- ✅ `automata_core::net::Replicator`, the world half, running after the
  frame's script writes and physics wherever a session runs (`run_scene`
  and exported games, Oberon Play): scene objects matched by name
  (`Name#n`) with a hash check on join (mismatched scenes leave with a
  warning); the server's spawns of Network Object prefabs (`NetSpawn`,
  `ctx.scene.spawn(..., owner=)`) made on every machine with the
  server's name for them; despawns everywhere; a leaver's spawns removed and
  their scene objects handed back to the server; full state for late
  joiners; owner moves relayed by the server and clamped to Max Speed.
  Copies get `NetIdentity` and the physics `Remote` marker (the body
  follows its Transform kinematically and character controllers skip it).
- ✅ Python: `at.NetworkObject`, `entity.net` (`EntityNet`: `mine`, `id`,
  `owner`, `authority`, `velocity`, `networked`), `ctx.scene.spawn(...,
  owner=)`, `EntityView.network_object` / `.net` and
  `SceneView.replicate(session)`; `run_scene` replicates over `ctx.net`'s
  session by itself.
- ✅ Oberon: the Inspector's **Network Object** component (Authority,
  the three sync flags, Max Speed, and a checkbox per attribute to sync),
  Play replicating through `PlayNet` (`PlaySession` is the `NetHost`), and
  received attributes copied into the display document scripts read.
  `automata-cli check` warns about synced attributes the entity lacks and
  Max Speed on server objects.
- ✅ Tests: `automata-net` encoding and track tests, 7 end-to-end core
  tests (scene objects, owners, spawns, leavers, late joiners, mismatched
  scenes, and copies settling over a lossy link: 80 ms ± 30 ms, 20% loss,
  5% duplicates), physics `Remote` tests, Python API tests, a `net_objects`
  conformance scenario (both runners), Oberon field tests, and an Oberon
  test where Play hosts Net Courtyard through the real bridge and the
  engine's replicator joins it.
- ✅ Example: `examples/oberon/net_courtyard`, owner avatars spawned per
  player, a server beacon with a synced `laps` and a server physics ball,
  with tests that play it as **two headless processes over UDP** (in CI).

#### F1d. Oberon and a co-op example ✅ M
- ✅ Starting a game from the environment, before the scripts' first frame
  (`run_scene`, exported games and Oberon's runner alike):
  `AUTOMATA_NET_HOST` (a port, `0`, or `memory:<port>`),
  `AUTOMATA_NET_MAX_PLAYERS`, `AUTOMATA_NET_JOIN`, `AUTOMATA_PLAYER_NAME`
  and `AUTOMATA_NET_SIMULATE` (`"latency=100ms, jitter=10ms, loss=2%"`,
  `script_api.parse_net_simulate`). `ctx.net.started_for_you`; while that
  game lasts the scripts' own `host()` / `join()` are skipped (logged
  once). `run_scene(base_dir=)` runs a scene copy with scripts and prefabs
  from another folder.
- ✅ Oberon: the toolbar's **Players** button (right of Play): 1 to 4
  players and a simulated connection (Off, Good 30 ms, Fair 100 ms + 2%
  loss, Poor 250 ms ± 50 + 5% loss; delays each way). With 2 or more, Play
  hosts on a free UDP port (`ScriptBridge::start_with_env`), writes the
  edited scene to `.oberon/play/players.ron` (`play::play_scene_ron`) and,
  once hosting, opens a `run_scene` window per extra player that joins as
  Player 2–4 (`players::ExtraPlayers`, `GuestLaunch`); their output goes to
  the Console as `[Player n]`, and Stop closes them.
- ✅ The Profiler's **Network** view (Frames | Network in its toolbar):
  round trip, sent and received bytes per second, the largest snapshot and
  all snapshots of the last send (now / avg / max), the players with their
  round trips, a bandwidth and round-trip graph, and the figures in
  **Copy**. `PlayNet::sample()` → `NetSample`; the core `Replicator`
  counts objects and message sizes (`RepStats`).
- ✅ Example: `examples/oberon/coop_crates`, 2 to 4 players pushing crates
  onto pads to sink a gate: the server spawns an owner avatar and a server
  crate per player on `net:player_joined`, pushes crates, raises a light
  per covered pad, and syncs the score on the Game's attributes. Nothing
  in it hosts or joins; alone it plays one lane.
- ✅ Tests: the core `stats_count_objects_and_message_sizes`, Python tests
  for the environment start and `parse_net_simulate`, Oberon unit tests
  (setups and their environment, the guest command, windows opening once
  hosted and reporting back, the Players menu, the Network view), an
  Oberon test where Play hosts Co-op Crates for **three players over the
  "Fair" connection** with two engine sessions joining over UDP, and the
  example's tests, which play it as **three headless processes over UDP
  with 100 ms each way and 2% loss** (in CI).

#### F1e. LAN and dedicated servers ✅ M
- ✅ LAN discovery in `automata-net`: a search broadcasts a small
  `DISCOVER` (game, version, a nonce; padded so answering can't amplify)
  about once a second to UDP ports 7777–7786 (`LAN_PORTS`) from the game's
  own socket, and every host on one of those ports answers with an `INFO`
  (protocol, game, version, instance, players, max, dedicated, name).
  `LanSearch` keeps one `LanGame` per host instance (the same host heard on
  several addresses is listed once), marks other versions not compatible,
  sorts compatible ones first, measures the ping, and forgets a host that stops
  answering after 3.5 s. `Session::search_lan` (in memory too, for tests)
  starts over for another game, version or network.
- ✅ Dedicated servers: `Session::set_dedicated` hosts without playing
  (the server keeps `HOST_ID` but isn't in `players()`, gets no join event
  for itself, and `max_players` counts players only).
- ✅ Python: `ctx.net.lan_games` (`LanGame` with `address`, `name`,
  `players`, `max_players`, `full`, `dedicated`, `compatible`, `ping`),
  which searches while scripts read it and stops 180 frames after; by hand
  `search_lan(memory=)` / `stop_lan_search()`; `ctx.net.join(LanGame)`;
  `ctx.net.host(..., dedicated=True)` and `ctx.net.dedicated`;
  `AUTOMATA_NET_DEDICATED` and `AUTOMATA_NET_SERVER_NAME`. `NetSession`
  gains `host(dedicated=)`, `search_lan`, `lan_games`, `searching_lan`.
  Oberon's Play does both through new `NetOp`s.
- ✅ `automata-cli build --target server` (aliases `dedicated`,
  `dedicated-server`): the Linux player as a headless dedicated server,
  with `build.ron`'s `server: (port, max_players, name)` in its game.json,
  a `Dockerfile` (only `libudev1` added), a systemd unit, a `README.txt`
  and a `.tar.gz`. Any desktop build runs as a server with `--server`
  (`--port`, `--max-players`, `--name`; the environment wins). On Linux
  and macOS the launcher `exec`s Python for a server, so `SIGTERM` from
  `docker stop` or systemd reaches it; the server says goodbye to its
  players and exits.
- ✅ Android: `build_apk.sh` asks for `INTERNET` (which python-for-android
  doesn't add) and `CHANGE_WIFI_MULTICAST_STATE`; `AutomataActivity`
  holds a Wi-Fi multicast lock while in front, so a hosting phone hears
  searches.
- ✅ Examples: the Net Lobby lists the network's games while offline
  (**1**–**3** join; `LOBBY_FIND=1`), and Co-op Crates runs on a dedicated
  server (it logs arrivals and starts a fresh round when everyone has
  left; `build.ron` has a `server` section and the `Server` target).
- ✅ Tests: `automata-net` (finding hosts in memory and over UDP, other
  versions, forgetting closed hosts, starting over, dedicated hosts),
  Python (`NetSession`, `ctx.net.lan_games` searching only while read, the
  environment, `player.py`'s server options and `SIGTERM`), the CLI's
  `builds_a_dedicated_server_from_the_linux_template`, Oberon's
  `play_finds_lan_games_and_hosts_dedicated_servers`, the Net Lobby
  finding a host **over UDP in another process**, and **two players
  solving Co-op Crates on a dedicated server** process, which then starts
  the round over.

#### F1f. Browser players ✅ M
The WebSocket transport (in the web page and the server), a `wss://` guide
for itch.io, and a headless Chromium client joining a native server in CI.

- ✅ Server side (`automata_net::websocket`, no new dependencies): RFC 6455
  by hand, with SHA-1 and Base64 for the handshake, frames (masking,
  fragments put back together, ping/pong, close), at most one packet per
  message, non-blocking on the session's thread. `HostTransport` is what
  `Session::host_on` now binds: UDP and, on the same port number over TCP,
  WebSockets (`WsListener`). A browser player is an `Addr::Ws` the session
  treats like any address. A plain HTTP request gets a line saying it's a
  game server, an old WebSocket version a 426. Slow readers (512 KB queued),
  stalled handshakes (5 s) and too many connections are dropped.
- ✅ `Transport::closed`: a connection that closed. The host drops a browser
  player whose tab went away at once (`"left"`, not a time-out), and a client
  whose socket never opened gets `"couldn't connect: …"` straight away.
- ✅ Native client `WsClient` for `ws://` addresses (`resolve` takes
  `ws://host:port/path`; `wss://` natively is refused with a pointer to
  UDP), used by tests and tools.
- ✅ The browser (`automata_net::page`): in the web player the page holds
  the sockets. `PageTransport` queues open/send/close commands, which the
  page takes after each frame (`web_net_take`, one packed byte string)
  and carries out with `WebSocket` (`ws://`, or `wss://` for a bare
  `host:port` on HTTPS pages). It hands back messages (`web_net_deliver`)
  and closes (`web_net_closed`). The web engine turns the bridge on, so
  `join_address` uses it for every non-`memory:` address. Hosting and LAN
  searches say they can't. `?join=` and `?name=` on the page's URL join as
  the game starts. `window.automata.net` counts it all for CI. A `ws://`
  URL from an HTTPS page fails with a message about `wss://`.
- ✅ Fix: an exported game's `ctx.net.game` came from its folder's name
  (`game`, version `""`) because exports have no `build.ron`, so exports
  couldn't join hosts in Oberon or `run_scene`, and any two exported games
  could join each other. It now reads the name and version from
  `game.json`.
- ✅ Docs: "Players in a web browser" in the multiplayer guide, with the
  `wss://` setup for itch.io (Caddy, or nginx with the upgrade headers,
  in front of the game port), exporting's web section, `web/README.md`'s
  bridge table. Server builds' `Dockerfile` and `README.txt` open the TCP
  port too.
- ✅ CI (`web.yml`): the player job builds Net Lobby for the web from the
  template; a new job builds the native engine, hosts Net Lobby headless
  (`web/ci/net_host.py`, port 7790) and opens the web build in headless
  Chromium with `?join=ws://127.0.0.1:7790&name=Browser`
  (`web/ci/net_lobby.mjs`). Both sides must see both players, waves must
  cross both ways, the page's counters must agree, and closing the tab must
  make the host see a prompt `"left"`.
- ✅ Tests: `automata-net` (SHA-1/Base64/RFC examples, frames round-trip and
  incomplete, fragments and pings, plain HTTP and old versions, a
  WebSocket and a UDP player on one host trading messages, a closed tab
  leaving at once, a browser game joining through a fake page and a dead
  address failing at once), Net Lobby `test_a_guest_joins_over_a_websocket_as_browsers_do`,
  and the server build's `Dockerfile` and `README.txt`.

#### F1g. Join-code relay ✅ M
`automata-cli relay` (UDP and WebSocket) that a game's makers host, short
join codes, `relay:` in `build.ron`, `ctx.net.host(relay=True)` and
`ctx.net.join("ABCD-12")`. No port forwarding.

- ✅ The relay (`automata_net::relay`, no new dependencies): `Relay` binds
  UDP and, on the same port number over TCP, WebSockets (port 7778 by
  default) and forwards packets between a host and its players without
  reading them; the game's own handshake still runs end to end. A host
  says `HOST` and gets `HOSTING` with a code; players send `JOIN` + code
  + packet, and the host sees each one as a slot (`Addr::Relay(n)`) with
  `FROM`/`TO`. `GONE` tells the host a player's socket closed (a browser
  tab: `"left"` at once). Errors: no such game, full, closed, protocol.
  Limits: 4096 games, 256 players each; a host silent for 15 s and a
  player silent for 30 s are dropped. Native only (kept out of the web
  build's size budget).
- ✅ Join codes (`JoinCode`): four letters and two digits, `ABCD-12`,
  never `I` or `O`; typed in any case, with or without the dash or a space.
- ✅ `Session::host_relay` (hello every 0.5 s until answered, then every
  2 s; gives up after 5 s with `"couldn't host: the relay at … didn't
  answer"`; `"lost the relay at …"` later), `join_code()`, `set_relay`, and
  `join("ABCD-12")` / `join("ABCD-12@relay")` through `RelayClient`, in
  the browser too (over the page's WebSocket).
- ✅ `automata-cli relay [--port N]`, logging games opening and closing.
  `relay:` in `build.ron`, copied into `game.json` by every export.
- ✅ Scripts: `ctx.net.host(relay=True)` or `relay="addr"`, `ctx.net.code`,
  `ctx.net.relay`, `ctx.net.join(code)`; `AUTOMATA_NET_RELAY` and
  `AUTOMATA_NET_HOST=relay`; the web page's `?join=CODE&relay=…`.
  `at.NetRelay` runs one in a test's process (UDP or in memory). Oberon's
  Profiler shows `Hosting · join code ABCD-12`. Net Lobby: **R** hosts
  with a code and the HUD shows it.
- ✅ Docs: "Join codes: no ports to open" in the multiplayer guide
  (running a relay, systemd, `wss://` for browsers, what it sees),
  exporting, `web/README.md`, the Net Lobby README.
- ✅ Tests: `automata-net` (codes, a host and two players trading through
  a relay in memory and over UDP and WebSockets, unknown codes, a relay
  that goes away), the CLI (`build.ron` → `game.json`, the command's
  errors), Python (`NetRelay`, hosting and joining by code, errors), Net
  Lobby's two processes meeting with a lowercase code. CI (`web.yml`):
  `automata-cli relay`, a native host, a native player and headless
  Chromium all behind it (`web/ci/net_relay.mjs`).

#### F1h. Steam ✅ M
Steam lobbies (create, list, join, overlay invites) and Steam networking
(peer-to-peer through Steam's relay), through the ctypes binding. Tested
against a fake `steam_api`, like E4, until a Steamworks account exists.

- ✅ The transport (`automata_net::steam`): `SteamTransport` gives the
  session packets addressed to `Addr::Steam(id)` (`steam:<id>`), and
  `SteamLink`, the session's end of it, hands them to whoever talks to
  Steam (`take`, `deliver`, `failed`). That's the Python binding, so
  `automata-net` doesn't link Steam. `Session::host_steam` /
  `join_steam(me, host, identity)`, `steam_host()`, `leave_quietly()`. A
  plain `join("steam:…")` explains that it needs a game running with
  Steam. Outbox and inbox are capped at 4096 packets.
- ✅ The binding (`automata.steam`): `ISteamMatchmaking` lobbies
  (`create_lobby`, `find_lobbies` with filters, `join_lobby`,
  `leave_lobby`, lobby data, members, size, owner) through call results,
  `ISteamFriends` names and the overlay's invite dialog,
  `GameLobbyJoinRequested_t` and `+connect_lobby` invites, and
  `ISteamNetworkingMessages` (`send_packet`, `receive_packets`,
  session requests, accepts and failures) after
  `InitRelayNetworkAccess`. Shutdown leaves the lobbies.
- ✅ Scripts: `ctx.net.host(steam=True | "friends" | "public" |
  "private" | "invisible")`, `ctx.net.join(SteamLobby | "lobby:<id>" |
  "steam:<id>")`, `ctx.net.steam`, `.lobby`, `.steam_lobbies` (searched
  while read, as `lan_games` is), `search_steam_lobbies()`,
  `stop_steam_lobby_search()`, `invite()`, the `net:invite` event (it joins
  when offline), and `AUTOMATA_NET_HOST=steam`. Lobby data names the
  game, version, host and name. `NetDriver` runs it all through
  `_SteamGame`. Without Steam (Oberon's Play, the browser, Android),
  `net:disconnected` says why. Oberon turns Steam requests into that as
  well. Kept out of the web and Android builds (the Android template also
  stops shipping the engine's type stubs, which kept it under its 20 MB
  budget). Budgets raised afterwards: web 24 MB raw / 15 MB gzipped,
  Android 24 MB per processor type.
- ✅ The fake `steam_api` gained multiplayer: users meet in
  `FAKE_STEAM_DIR`, lobbies are files, packets go over UDP on 127.0.0.1,
  and it covers invites (`FAKE_STEAM_INVITE`, `FakeSteam_Invite`) and a
  Steam without lobbies.
- ✅ Tests: `automata-net` (two sessions over a Steam link, a user who
  isn't online), Python (two processes trading packets through a lobby,
  invites and `+connect_lobby`, three script hosts as Steam users hosting,
  listing, joining, inviting and leaving, a direct `steam:<id>` join, the
  no-Steam errors), Oberon (Steam requests in Play).
- ✅ Docs: "Steam: lobbies, friends and invites" in the multiplayer guide,
  and a pointer from the Steam page.

#### F1i. Competitive: server-checked movement ✅ L
*Server (predicted)* authority: inputs go to the server, and clients
predict and correct Character Controllers. Lag compensation for hit checks,
interest management, and quantized snapshots. See
[Competitive games](docs/wiki/oberon/multiplayer.md#competitive-games).
- ✅ Wire (`automata-net::replication`, protocol 3): varints and zigzag
  numbers; positions to the millimetre (raw floats past ±8 km), rotations
  as smallest-three packed in 4 bytes (under 0.2° off), velocities in
  cm/s. A moving object's entry fell from 46 bytes to at most 23.
  `RepMsg::Input` carries a batch of the newest 64 inputs (`seq`, frame
  length, velocity, rotation). Snapshots acknowledge each player's last
  input done, and updates report which server time the player is showing.
- ✅ Physics: `PhysicsWorld3D::drive_character` (one Character Controller
  move, outside the step), `place_character`, and
  `ColliderSnapshot::moved` (the same colliders with some moved, for
  rewound ray casts).
- ✅ `automata_core::net`: `Authority::Predicted`. The owner's replicator
  records `character_velocity` each frame as an input, walks the character
  at once, sends inputs about 60 times a second, and on each server state
  replays the inputs not yet done, easing out small differences (snapping
  past 1.5 m). The server does each player's inputs in order through the
  Character Controller, with each frame at most 0.1 s, a time allowance
  (no more time than really passed, 0.3 s of slack) and the horizontal
  speed within Max Speed. Lag compensation: the server keeps a second of
  history and each player's view lag, and `rewind(player, now)` /
  `rewind_motions` (descendants included) give where things were on their
  screen, up to 0.5 s back. Interest management: `NetworkObject.range`
  sends an object only to players with something of theirs that close;
  others keep their copy where it was, with `NetIdentity.relevant` false.
- ✅ Scripts: `at.NetworkObject(authority="predicted", range=)`,
  `entity.net.relevant`, and `ctx.physics.raycast(..., at=player)` (a
  player, an id, or an entity they own), in `run_scene` (the engine's
  collider snapshot, moved) and Oberon Play (the bridge sends each lagging
  player's motions, and the runner moves the shapes). `automata-cli`
  warns about a Predicted object without a Character Controller.
- ✅ Oberon: Authority cycles Server, Owner, Predicted; Max Speed shows
  for Owner and Predicted; a Range field.
- ✅ Example: [Net Arena](examples/oberon/net_arena/README.md): predicted
  avatars, a pillar, a sweeping drone shot with `at=`, and a lantern with
  a range.
- ✅ Tests: `automata-net` (quantization, inputs, acks), physics (driving
  and placing characters, moved snapshots), core (prediction over a lossy
  link, a cheater's inputs clamped, interest by range, rewinding, and
  prediction meeting a wall on both machines with physics), Python
  (`range`, `predicted`, `relevant`, `at=`), Oberon (the fields, rays
  with `at=` through the bridge), and Net Arena as two processes over a
  60 ms connection: the pillar stops the guest at the same place on both
  machines, the server scores at least three in four of the guest's shots
  (checked against the present, far fewer would hit), and the lantern
  never reaches the guest.

### F2. Video playback ✅ M
Intro videos and cutscenes over the whole screen, and videos on a mesh (a
TV, a cinema screen), with their sound. A **Video Player** component plays
one file. See [Video](docs/wiki/oberon/video.md).
- ✅ Decoding: the new `automata-video` crate. It reads WebM/MKV (EBML,
  SimpleBlock and BlockGroup, with its own keyframe index for seeking) and
  IVF, decodes AV1 with rav1d (the
  Rust port of dav1d, 8-bit only, no assembly) on a worker thread (in step
  on the web), converts YUV 4:2:0 to RGBA, and decodes Vorbis sound tracks
  with symphonia. AV1 only: VP9, VP8 and Opus are recognised and
  rejected with the ffmpeg setting to use, because one modern decoder
  keeps the build small and AV1 compresses best. An unplayable sound track
  plays the picture silently, with a warning.
- ✅ Runtime (`automata_core::video`): `VideoPlayer` (clip, Full Screen or
  On Mesh, Play On Start, Loop, Volume, Skippable, Fit: Contain, Cover or
  Stretch) and `VideoPlayback`. The picture follows the sound's clock, so
  they stay together. A full-screen video draws under the HUD; on a mesh
  it becomes the material's base colour map, with the rest of the
  material kept. Any key, click, tap or gamepad button skips a skippable
  one. Headless runs keep clocks, events and sound.
- ✅ Scripts: `entity.video` (`play`, `pause`, `resume`, `stop`, `skip`,
  `seek`, `playing`, `paused`, `finished`, `skipped`, `time`, `duration`).
  Python has `at.VideoPlayer`, `ctx.video` (including `state` and
  `covering`) and `at.check_video`. The scene file has `video_player`.
- ✅ Oberon: the Video Player in the Inspector (size, length, frame rate,
  sound, and why it won't play), **GameObject → Import Video…**, dragging
  a video into the scene (full screen) or onto an entity (its mesh), Files
  panel icons and menus, imports copied into `videos/`, and Play mode with
  skipping and pausing.
- ✅ Export: `automata check` and builds fail on a missing or non-AV1
  video and warn about its sound; the web server knows `.webm`/`.mkv`.
  The decoder adds about 0.6 MB per processor type to Android's
  template (17.9 MB arm64, 18.8 MB x86_64), so its CI budget went from 19
  to 19.5 MB. The web download is 17.97 MB (10.85 MB gzipped), inside
  its budget.
- ✅ Example: `examples/oberon/picture_house`, an intro with sound that
  hands over to a looping TV in a room, with keys to pause, rewind and
  replay the intro.
- Tests: container parsing and decoding of tiny committed clips (colours,
  timing, seeking, sound), playback (events, looping, skipping, pausing,
  the clock), scene round trips, the Python API, Oberon's Play mode and
  import, the CLI check, and the example played headless.

### F3. Custom shaders ✅ M
User WGSL for materials and post effects, with hot reload, behind a
safe interface (fixed inputs, validated on load). You write one function.
The engine owns the bindings, entry points, lighting and the web
translation. See [Custom shaders](docs/wiki/oberon/shaders.md).
- ✅ Material shaders: `fn material(in: MaterialInput) -> MaterialOutput`
  runs after the standard material is read and before lighting. It gets
  position, normal, view, uv, the standard surface, time and 8 numbers
  (`p0`, `p1`), and may `discard`. A `.mat.ron` names it with `shader:`
  and `shader_params:`.
- ✅ Post shaders: `fn post(in: PostInput) -> vec3<f32>` runs over the
  finished frame, before the HUD. It can read the image with `image(uv)`
  and `image_pixel(px)`. A `PostShader` component carries it.
- ✅ Safety: no bindings, entry points, attributes or globals, a 64 KB
  cap, then naga's validator and the WebGL2 translation. A broken shader
  keeps the standard look and reports `file:line:col: message` to the log
  and Oberon's Console. `shader reloaded` is reported when it's fixed.
- ✅ Hot reload: shader files are part of the material stamps, and post
  shaders are re-read when changed.
- ✅ Oberon:
  - WGSL highlighting and live diagnostics in the code editor.
  - **New Material/Post Shader…** from templates.
  - The material editor's Shader section (choose, edit, p0–p7), which
    shows errors.
  - The Post Shader inspector, and dropping a `.wgsl` onto an entity.
- ✅ Python: `at.PostShader`, and `at.check_shader(path)`, which checks a
  shader without a GPU.
- ✅ `automata check` and exports check material and post shaders.
- ✅ Example: the Shader Lab (`examples/oberon/shader_lab`), with
  hologram, dissolve and lava materials and CRT, ink and underwater post
  effects.
- Android size: the engine grew by about 0.14 MB compressed per processor
  type, so x86_64 is now 18.1 MB. The CI budget went from 18 to 19 MB,
  which is still well under the +20 MB goal.

Consoles aren't planned: they need platform-holder dev kits and NDAs.

---

## Track G: Animation and cutscenes

Planned after F1a: making animations and cutscenes in Oberon, not only
playing them. The decisions, reasons and open questions are in
[`NEXT_PLANS.md` #9](NEXT_PLANS.md#9-keyframe-animation-and-cutscenes--proposed).

### G1. Keyframe animation ✅ L
Clips made in Oberon that animate entity properties (transforms, colours,
lights, cameras, attributes, shader parameters) and play through the same
Animation component and graphs as model clips.

#### G1a. Keyframe clips ✅ M
`.clip.ron` files (tracks of keys by property path, eases, events),
evaluated in Rust for both runners. The Animation component's **Clip
Files** make their names usable in `Clip`, graph states, blend spaces,
`entity.animation.play` and events. `at.Clip` builds them in Python;
`automata check` validates them.

Done: `automata_assets::key_clip` reads, writes and samples clips. It
has 33 eases (step, linear, a monotone `smooth` and the 30 tween curves)
and checks clips with `KeyClip::problems`. Each clip becomes channels on
extra nodes of the entity's rig (or of a rig of its own, when the entity
has no model), so playing, crossfading, graphs, speed and events are the
model clips' code. The keyed values go through `KeyedValues` to the
properties: transforms (of the entity or of named targets), mesh colour
and emission, lights, cameras, `material.p0`/`p1`, `audio_source.volume`
(which changes sounds that are already playing) and `attributes.*` (which
keep their type, and show in Oberon's Inspector during Play). The editor
never writes them. Oberon has **Keyframes** rows on the Animation
(**Add Clip File…**, which creates a clip if needed, double-click to edit,
**×** to remove), and `.clip.ron` files in Files, which can be dragged onto
entities. `automata check` checks files, values, targets and what they key.
Python has `at.Clip` and `Animation(clip_files=)`. The `keyframes`
conformance scenario runs the same lift in both runners. Guide:
[Keyframe clips](docs/wiki/oberon/keyframe-clips.md).

#### G1b. Oberon Animation panel ✅ L
A dope sheet with a scrubbing playhead that previews in the scene view,
**Record** (changes become keys), key editing, a curve view, an events row,
undo and Edit as Text, and the live state during Play. Example: a door, a
lift and a pulsing light.

Done: **View → Animation** opens a bottom-dock tab that follows the
selected entity's clips. It has a track list, a ruler, a row of diamonds
for each track (coloured by ease) and an events row. Clicking, box select,
dragging with frame snapping (**Alt** for free), copy/cut/paste at the
playhead, **K** to key every track, double-click to key a row or add an
event, a right-click menu, and a side panel for a key's time, value and
ease, an event's name and the clip's length and loop. **Curves** draws a
track's parts over time and drags points in time and value. The panel
keeps the clip's text and its own undo (a drag is one step). It saves on
scene save, Play, switching clips or **Save**, and reloads when the file
changes on disk. **Edit as Text** opens the file in the code editor. The
playhead poses the scene through a pose layer on the document, which
shows values without changing the scene: saving, Play, snapshots and
undo use the entity's own values. **Record** turns gizmo and Inspector
changes to keyable properties into keys at the playhead and gives the
scene its own value back. A recorded edit leaves no scene undo step. In
Play the playhead follows the clip when the entity plays it. Example:
[Key Yard](examples/oberon/key_yard/README.md) (a gate on a hinge, a lift
and a pulsing lamp).

#### G1c. Bone posing ✅ M
Pose a rigged model's bones in the viewport and key them into a clip, with
mirror-pose and rest-pose, for short character clips without Blender.

Done: clips key a model's own bones with `bone.<name>.rotation` (Euler
degrees from the parent bone, like a Blender clip's channel) and
`bone.<name>.position`. Bone names may hold dots and colons. The runtime
binds these tracks to the real rig nodes and poses from the rest pose, so
they crossfade and fire events like any clip. `automata check` warns about
bone tracks with a target, on an entity without an animated model, or for a
bone the model lacks; `at.Clip` keys them too. In Oberon, the Animation
panel's rigged model shows its skeleton in the scene view. Clicking a dot,
or **Bone ▾** in the toolbar, picks a bone. The gizmo then sits on the
bone: Rotate turns it about its joint (with angle snapping) and Move moves
it, each drag keying the playhead as one undo step. **Mirror** flips the
pose left to right (bones pair by `.L`/`.R`, `_l`/`_r`, `L_`/`R_`,
`HandL`/`HandR` and `Left`/`Right` names), **Shift+Mirror** copies the
picked limb to the other side, and **Rest Pose** keys the keyed bones (or
the picked one) back to rest. The renderer shows the pose on the model, and
attached props follow. Example:
[Pose Studio](examples/oberon/pose_studio/README.md), two CC0 mannequins
(Quaternius' 53-bone Universal Animation Library rig) that wave and bow on
bone keys. Not yet: laying keyed bones over a playing clip, and keying IK
targets (left open in NEXT_PLANS #9).

### G2. Cutscenes ✅ L
A timeline of tracks bound to scene entities: camera shots, animations,
keyframes, sounds, video, show/hide, events, subtitles and fades.

#### G2a. Cutscene runtime ✅ M
`.cutscene.ron` with every track kind, a `Hidden` marker
(`entity.visible`), `ctx.cutscene.play/skip`, `cutscene:*` channels, a
Cutscene component with Play On Start, skipping to the end state, both
runners, `at.Cutscene`, `automata check`.

Done: a `.cutscene.ron` holds nine track kinds, each bound to scene
entities by name:

- **Camera**: shots with eye, target and FOV, or seen `through` an entity,
  with eased blends.
- **Animation**: clips or graph states, crossfaded.
- **Keyframes**: an inline keyframe clip, bones included.
- **Audio**: sounds, which stop at the end unless they're `keep`.
- **Video**: cues for a Video Player.
- **Visibility**, **Events** (`cutscene:<name>`), **Subtitles**
  (string-table keys or text) and **Fade**.

The scene crate plays them on the ECS world, so Oberon Play and `run_scene`
match.

- **Hidden**: a `Hidden` marker (the Inspector's **Hidden** row,
  `entity.visible`, `at.Hidden`) keeps an entity and everything under it
  out of the renderer and physics queries.
- **Cutscene Player**: a component (File, Play On Start, Skippable, Hold
  Input) plays one. Drop a `.cutscene.ron` into the scene view or onto an
  entity, or use the Files menu.
- **Scripts**: `ctx.cutscene.play/skip/stop`, `.playing`, `.time` and the
  `cutscene:started/<event>/skipped/stopped/finished` channels. Held input
  hides keys from scripts and rests the built-in controls.
- **Skipping**: Enter, Space, or a gamepad's Start or A jumps to the end
  state: last clips play on, final visibility and keyframe values, kept
  sounds. Events the cutscene hadn't reached don't fire.
- **Builder and checks**: `at.Cutscene` builds and saves files. `automata
  check` reports missing files, unknown entities, video cues without a
  Video Player, missing sounds, reserved event names and a second Play On
  Start.

Plain `at.Game` loops draw the fade and subtitle too.

Example: [Curtain Call](examples/oberon/curtain_call/README.md), an
eight-second opening on a stage (a fade in, the curtain rising, a
mannequin who appears and waves, a blend to a close-up, subtitles, a
thump and an applause event that a script answers). Press R for an
encore. Guide: [Cutscenes](docs/wiki/oberon/cutscenes.md).

#### G2b. Oberon Timeline ✅ L
The Timeline tab: tracks, bars and keys, drag, trim and snap, preview
through the cutscene camera, play without pressing Play, **Add Shot From
View**, Record. Example: an intro cutscene that hands over to the game.

Done: a **Timeline** tab in the bottom dock (Window → Timeline,
double-clicking a `.cutscene.ron` in Files or the Cutscene Player's File
row, or Files → **Edit in Timeline**; **Edit as Text** still opens the
code tab). A row per track under a time ruler: shots, clips, Keyframes
clips and sounds (with their waveform) are bars, other items diamonds,
and the Fade row draws its curve. Items select (click, Shift, box), move
by dragging as one undo step, snapping to frames, other items and the
playhead (Alt: free), and trim by a bar's handle (a shot's or clip's
blend, a sound's length). Double-click or right-click adds an item there;
copy, cut, paste at the playhead, delete, undo and redo work on items, and
the side panel edits the selection's fields (eases, the project's sounds,
video cues and text through ▾ menus). Scrubbing or ▶ (Space) poses the
scene view without Play (keyframed properties, visibility, characters'
clips), and leaving the tab gives entities back their saved values.
**Look Through** (L) sees the shot at the playhead with its fade and
subtitle; orbiting stops it. **+ Shot From View** (K) keys the camera where
the view is, and **Set From View** moves a shot there. **Record** turns
gizmo and Inspector edits of named entities into keys in a Keyframes track
at the playhead, and ticking Hidden into Visibility keys. Saves go with
the scene, on Play and with Ctrl+S in the panel, and during Play the
playhead follows the cutscene that's playing. Dropdown buttons now draw
their ▾ (the UI font lacks the glyph). Example:
[Lantern Gate](examples/oberon/lantern_gate/README.md), a 7.5-second intro
that shows the goal, raises a gate, lights a lantern and ends on the
follow camera's pose, so the player walks off without a cut (Hold Input
does the waiting). Its mannequin adds Walk and Jog from the same CC0
library, packed by `pose_studio/pack_mannequin.py`.

#### G2c. Cutscenes in cutscenes, and letterbox bars ✅ M
Asked for after K2b. A **Cutscene** track plays another `.cutscene.ron`
from a time, on the parent's clock: a shared ending, a reused camera
move, a long sequence split into scenes. Scrubbing the Timeline poses
what the inner cutscene would, skipping lands its end state too, and
`automata check` catches a cutscene that contains itself. A
**Letterbox** track brings cinema bars in and out (the bars' height,
eased between keys), drawn under the subtitles. Double-clicking an inner
cutscene in the Timeline opens it.

Decided with the user after K2b:
- Nested cutscenes: yes (this phase).
- Letterbox bars: a track of their own (this phase). Almost every
  cinematic wants them, and faking them with a Fade or a script's HUD is
  awkward.
- Keying IK targets (a hand reaching a lever): not now. Bone keys already
  pose characters. IK keys need IK solved while a cutscene plays, which
  is worth doing only once a game needs it.

Done: a `Cutscene` track (`start`, `file`) plays another `.cutscene.ron`
on the parent's clock. Inner cutscenes are expanded when loaded: their
tracks join the parent's, moved to the inner start (camera, fade and
letterbox keys merge into the parent's own track of that kind), so
playing, scrubbing, skipping to the end state and the Timeline preview all
behave as if the inner tracks were written in the parent. Nesting goes up
to 8 deep; `automata check` and the Timeline report a cutscene inside
itself (directly or through others) and an inner file that's missing.
In the Timeline an inner cutscene is a bar as long as it plays;
double-clicking it opens that file, and its File ▾ picks the project's
cutscenes. A `Letterbox` track eases the bars between keys of 0 (none) to
1 (the picture between them 2.39:1, so wider screens get no bars), drawn
under the subtitles in both runners, Oberon's Look Through and Python's
`Game` overlay; scripts read `ctx.cutscene.letterbox`, and `at.Cutscene`
gains `.letterbox()`, `.cutscene()`, `letterbox_at()` and
`expanded(folder)`. Example:
[Curtain Call](examples/oberon/curtain_call/README.md) brings bars in
after its intro and plays a reused 1.2-second applause cutscene (a
subtitle and a `bow` event) inside its opening.

## Track H: Physics

Asked for before release, and run first: the speed bug below affects every
game today, and F1i (competitive multiplayer) builds on H3. The decisions,
reasons and open questions are in
[`NEXT_PLANS.md` #10](NEXT_PLANS.md#10-physics-improvements--decided).

### H1. Fixes and game feel ✅ L
The fixed-step bug, smooth motion, and the everyday tools platformers,
shooters and puzzle games reach for.

#### H1a. Fixed step and smooth motion ✅ M
The core runner (exported games, web, Android, `run_scene`) forced a
physics step every frame, so a 144 Hz screen ran a 60 Hz game about 2.4×
too fast. Step only on accumulated time (with a capped catch-up, like
Oberon Play), and **interpolate** drawn transforms between the last two
steps so bodies don't stutter when frame and physics rates differ. A
**Physics Rate** setting (30/60/120 Hz), the same in both runners, with
tests at 30, 60, 144 and 240 fps.

Done:
- **The bug:** `automata-core` `step_physics` no longer adds a step when
  less than one has built up. It runs whole steps of accumulated time, at
  most 5 a frame (a longer stall drops the backlog, as Oberon Play does),
  with a hair of slack so a frame of exactly one timestep never rounds
  down to none. `PhysicsClock::RealTime` drives windowed, web and Android
  runs and paced or fixed-delta headless runs; headless runs going flat
  out (no `target_fps`, no `fixed_delta`) use `PhysicsClock::EveryFrame`,
  one step per frame as before, so tests that count frames still work.
- **Smooth Motion:** `automata_physics::MotionSmoothing`
  (`smoothing.rs`) remembers dynamic bodies' and character controllers'
  poses (whatever their body type; not `Remote` copies) before each step,
  and after the frame's steps writes the pose `accumulator / timestep` of
  the way from the previous to the current one into the `Transform`. So
  scripts, cameras and the 2D follow camera see what's drawn. Before the
  next step the true pose goes back, unless a script moved the entity in
  between (a teleport, kept unsmoothed). On in drawn frames (the windowed
  runtime and Oberon's view); off headless and in Oberon's tests.
- **Physics Settings** component (`rate` 10–240, default 60; `smooth`,
  default on), one per scene: scene file `physics_settings`,
  `at.PhysicsSettings(rate=, smooth=)`, Oberon Inspector (Rate: 30/60/120
  per second, Smooth Motion), Oberon Play's `timestep` and
  `set_smoothing`, and `automata check` warnings for two of them or a
  rate it clamps.
- **Tests:** the same simulated time at 30, 60, 144, 165 and 240 fps and
  a capped stall (core); one step per flat-out headless frame at the
  scene's rate; a falling ball drawn lower every 144 fps frame with
  smoothing and repeating heights without; teleports, despawns and which
  entities are smoothed (physics); the same in Oberon Play; the Inspector
  fields; scene file round trip; `automata check`; Python settings,
  saving, and game speed at rates 30/60/120.
- **Example:** Pixel Peaks has a "Physics" entity (60 per second, Smooth
  Motion), so its hero glides on fast screens.
- **Docs:** Physics guide (*Physics rate and smooth motion*), game loop,
  performance, 2D, Inspector, API reference.

#### H1b. Collision layers ✅ M
Up to 16 named layers in the project settings and a layer matrix (what
collides with what). Each collider gets **Layer** and **Collides With**;
rays, casts and overlaps take a layer mask. Tilemaps, terrain, characters
and joints respect them. Oberon Inspector and Project Settings, Python
(`at.Collider3D(layer=..)`), `automata check` for unknown layer names.

Done:
- **The table lives in the scene**, on the H1a **Physics Settings**
  component rather than in project settings, because `run_scene` and
  exported scenes don't read `build.ron`: `layers` (up to 15 names after
  the built-in **Default**) and `ignore` (pairs that pass through each
  other; the matrix is "everything touches" minus these). Scene file:
  `physics_settings: Some((layers: ["Player", "Enemies"], ignore: [("Enemies", "Enemies")]))`.
- **Engine** (`automata-physics` `layers.rs`): `CollisionLayers` resolves
  names to rapier `InteractionGroups`. Layers use bits 1–16 (ragdolls
  keep group 32), a collider's membership is its layer's bit, its filter
  is its layer's row of the matrix, narrowed by `collides_with`, so two
  colliders touch only if both agree. `Collider<S>` gains `layer` (empty
  or an unknown name: Default) and `collides_with: Option<Vec<String>>`;
  `Tilemap` and `Terrain` gain `collision_layer`. Both worlds re-apply the
  groups every sync, so changing a layer, a list or the table while
  running takes effect at once. Sensors report only what their layer
  touches, characters walk through what theirs ignores (their shape
  casts use the collider's groups), joined bodies keep their layers.
  `RayFilter::layers` limits rays and collider snapshots (what Oberon's
  scripts ray-cast against). Tests: `tests/layers.rs` (both worlds,
  `collides_with` both ways, rays and snapshots, characters, tilemaps,
  changes while running) and a terrain test.
- **Python:** `at.PhysicsSettings(layers=[...], ignore=[(a, b)])` with
  `.layers`, `.ignore`, `.collides(a, b)` and ValueErrors for Default,
  duplicates, more than 15, unknown names in `ignore` and names over 32
  characters; `Collider3D/2D.layer(name)` and `.collides_with(list|None)`;
  `Tilemap(..., collision_layer=)`, `Terrain(..., collision_layer=)`;
  `ctx.physics.raycast/cast_ray(..., layers=None)` and the script API's
  `ctx.physics.raycast(..., layers=)` (a name or a list), in Oberon's
  bridge too (Oberon sends the layer names and each collider's bit with
  the frame; the bridge skips shapes off the asked layers). Tests:
  `test_collision_layers.py` (3D and 2D) and a bridge grid test.
- **Oberon:** Physics Settings shows **Collision Layers**: Default, then a
  row per layer with its name (click to rename), a menu ticking the
  layers it collides with, and ✕; **+ Add Layer** picks the next free
  name (Player, Enemies, Pickups, Bullets, World, Triggers, then
  "Layer N"). Collider, Collider 2D, solid Tilemap and solid Terrain get a
  **Layer** row (a name that isn't a layer shows in warning colour), and
  colliders a **Collides With** menu once the scene has layers. Every
  edit is `Intent::EditLayers` → `Document::edit_layers`, one undo step;
  renaming a layer renames it everywhere in the scene, removing one sends
  its colliders to Default and drops it from `ignore` and Collides With
  lists (`oberon/src/layers.rs`, with tests). Oberon Play honours layers
  and gives scripts the names for `raycast(layers=)`.
- **`automata check`** warns about a collider, tilemap or terrain on a
  layer that isn't in the scene's Physics Settings, and about `ignore` or
  Collides With names that aren't layers.
- **Example:** `examples/oberon/sorting_yard`: red balls fall through a
  sieve, blue ones stay on it, ghost balls (`collides_with(["World"])`)
  drop through everything, and a Scanner looks through the sieve with
  `raycast(layers=["Red"])`. Docs: Physics guide **Collision layers**, API
  reference, Oberon interface and 2D pages.
- Script **overlap** queries and shape casts came in H1e, with the same
  `layers=`.

#### H1c. Locks, fast bodies, one-way platforms ✅ M
**Lock** position and rotation per axis (top-down games, 2.5D, upright
characters), **Fast** (continuous collision, so bullets don't pass through
walls), a **max speed**, and **one-way** colliders (jump up through a
platform, land on it, drop down with a script call) in 2D and 3D,
including tilemap tiles.

Done:
- **Body settings** (`RigidBody`): `lock_position` and `lock_rotation`
  (`[bool; 3]`), `fast` and `max_speed` (0 = no cap), skipped in scene
  files while default. Locks map to rapier's locked axes (in 2D, X/Y
  movement and Z turning) and also drop locked axes from velocities that
  scripts set. Fast turns on rapier CCD. Max Speed is clamped before and
  after every step, so gravity, impulses and scripts can't beat it. All
  change while running.
- **Fast, measured:** rapier already sweeps fast dynamic bodies against
  *fixed* ones, so a wall stops a 200 m/s ball either way. Against a
  moving 0.2-thick panel a plain ball ends at x≈46 (straight through) and
  a Fast one at x≈4.9. The docs say so: Fast is for things that move.
- **One-way colliders** (`automata-physics` `one_way.rs`, `motion3d.rs`,
  `motion2d.rs`): `Collider.one_way: Option<[f32; 3]>`, the solid side in
  the collider's own axes. A physics hook keeps a body contact only if its
  normal is within 60° of that side (`ALLOWED_COS` 0.5), and once refused
  a contact stays refused until the pair separates (state in the contact's
  `user_data`), so a body rising through a ledge doesn't snag halfway. The
  character controller skips a one-way collider unless the character's
  feet are at or above its top. Tilemaps gain `one_way: Vec<i32>` (cell
  values, auto-tiles negative): those cells become separate one-row boxes,
  solid from above.
- **Drop-through:** `DropThrough` asks a world to ignore one-way colliders
  for an entity for some seconds (the longer request wins; the body is
  woken). Each world takes only requests for its own entities, since 2D
  and 3D sync from the same scene. Scripts call
  `entity.drop_through(seconds=0.3)`, through the native view, the shared
  script API (`"drop"` write) and Oberon's bridge (`EntityWrite.drop`).
- **Python:** `at.RigidBody(..., lock_position="z", lock_rotation="xyz",
  fast=True, max_speed=12.0)` (letters or bool tuples; ValueErrors for
  other letters and negative speeds), `Collider3D/2D.one_way(direction |
  None)` and `.one_way_direction`, `Tilemap(..., one_way=[...])`,
  `.with_one_way()`, stubs. Tests: `test_motion_platforms.py` (settings,
  saving, falling with locks and caps, a script dropping a body through a
  ledge, one-way tiles).
- **Oberon:** Rigidbody **Lock Move** / **Lock Turn** X Y Z (2D: Lock Move
  X Y and **Lock Rotation**), **Fast**, **Max Speed**; Collider and
  Collider 2D **One-Way** and **Solid Side**; the tilemap palette's
  **One-Way Tile** box for the picked tile, with a list of one-way tiles.
  Each edit is one undo step (`ui/motion_ui.rs`, with tests). Play honours
  everything, including `drop_through` from scripts.
- **Engine tests:** `tests/motion.rs` (locks against pushes and while
  running, 2D locks, Fast against a moving panel, max speed falling and
  pushed, bodies and characters through one-way platforms in both worlds,
  a turned platform, one-way tiles, dropping through, each world's own
  drop requests).
- **Example:** `examples/oberon/cloud_tower`: a 2D tower of one-way planks
  (tiles) and clouds (colliders) with Down to drop through, a crate that
  hangs over a ledge without tipping (Lock Rotation), a crate that
  parachutes down (Max Speed 4), and two hoppers dropping 90 u/s pellets on
  a sliding gate: plain ones mostly pass through, Fast ones never.
  Docs: Physics guide **Body settings** and **One-way platforms**, API
  reference, Oberon interface, 2D and workflow pages.

#### H1d. More 2D shapes ✅ M
Convex polygons, segments and open/closed polylines in `Shape2D`, edited
with handles in Oberon's 2D view; tilemap colliders merged into outlines
(no ghost bumps between tiles); **Outline From Sprite** traces a sprite's
alpha into a polygon.

Shipped:

- **Shapes:** `Shape2D::Polygon { points }`, `Segment { a, b }` and
  `Polyline { points, closed }` (`closed` defaults to false in RON).
  `Shape2D` gained `label()`, `points()`, `is_hollow()`, `bounds()` and
  `problem()` (why a shape can't collide: too few or too many points (256
  at most), points all on a line, a zero-length segment). An invalid shape
  collides as a 0.05 ball and logs the problem instead of panicking.
- **Concave polygons:** `automata_physics::shapes2d` cleans the outline
  (drops repeated points and points on a straight line), then splits it into convex parts by ear clipping and Hertel–Mehlhorn
  merging; self-crossing outlines fall back to the convex hull. A convex
  polygon is one parry convex shape; a concave one a compound.
- **Tilemap outlines:** `grid_outlines` walks the edges between solid and
  empty cells into closed loops (holes included), merges straight runs and
  each loop becomes a closed polyline, replacing the per-row boxes. A probe
  of a ball rolling across a tiled floor: box ground made it hop (vy up to
  1.16) at the seams; the outline kept vy ≈ 0. One-way tiles stay boxes.
- **Outline From Sprite:** `outline_from_image(&Image, &ImageOutline)`
  takes one frame of a sheet (columns, rows, frame, flips), thresholds its
  alpha, traces the largest opaque region's border, simplifies it
  (Ramer–Douglas–Peucker, `tolerance` in pixels) and scales it to the
  sprite's size, centred.
- **Python:** `Collider2D.polygon(points)`, `.segment(a, b)`,
  `.polyline(points, closed=False)` (ValueError with the problem),
  `.outline(image, size=(1, 1), *, columns, rows, frame, flip_x, flip_y,
  alpha=0.5, tolerance=1.0)` (OSError for a missing file, ValueError for an
  empty frame), getters `shape`, `points`, `closed`; stubs. Tests:
  `test_shapes2d.py`.
- **Oberon:** Shape cycles Box → Circle → Capsule → Polygon → Segment →
  Polyline at about the same size; **Points** count, **Closed** tick,
  **Outline From Sprite** button (uses the sprite's frame, size, flips and
  the entity's scale) and the shape's problem in the Inspector. The 2D view
  draws the selected 2D collider (`ui/shape2d.rs`) with a handle per point:
  drag to move (snapping, Ctrl flips it), double-click an edge to add a
  point (a segment becomes a polyline), right-click to remove; each change
  is one undo step (`Intent::EditShape2D`, `ShapeEdit`). Tests in
  `fields2d.rs`, `ui/shape2d.rs` and a UI drag test.
- **Engine tests:** `tests/shapes2d.rs` (seamless tilemap outlines, concave
  polygons resting on segments, balls rolling down polyline hills, closed
  polylines as hollow walls, invalid shapes falling back, saving, loading
  and shape casts) plus unit tests in `shapes2d.rs`.
- **Example:** `examples/oberon/pebble_hills`: hills whose collider is
  traced from their picture, a polyline half-pipe with rolling pebbles, a
  segment ramp, a closed-polyline cage with a bouncing ball, a dropper of
  traced boulders and concave crescents, a tiled floor, and a character
  walking over it all. Docs: Physics guide **2D shapes**, API reference,
  Oberon 2D (**Collider shapes**) and workflow pages.

#### H1e. Seeing and asking physics ✅ M
**Show Colliders** in Oberon's view and Play, and in games
(`ctx.physics.debug = True`): shapes coloured by layer and body type,
contact points, sleeping bodies dimmed. Scripts get shape casts and
overlap queries (`ctx.physics.cast_sphere/box/circle`,
`overlap_sphere/box/circle`, `point`), with the same results in both
runners (conformance tests).

Shipped:
- **Snapshot queries** (`automata-physics` `snapshot.rs`, shared by both
  worlds through `#[path]`): `ColliderSnapshot` and the new
  `ColliderSnapshot2D` answer `cast_shape` (`QueryShape3D` sphere/box,
  `QueryShape2D` circle/box), `overlap` and `colliders_at` (nearest first,
  each entity once) with a `RayFilter` (layers, sensors, one excluded
  entity), using a BVH from 32 colliders. Directions are normalised; a zero
  or non-finite direction, a negative or NaN reach and bad sizes answer
  nothing; a shape already touching hits at distance 0. `QueryShape::from_parts`
  names shapes as scripts do (`"sphere"`, `"box"`, `"circle"`, `"box2d"`).
- **A GJK miss, worked around:** a thin box turned exactly a quarter turn
  swept flat into a ball came back empty in the ball's frame (1.5 rad hit,
  π/2 didn't). A miss is now asked again in the query shape's own frame
  (the collider moving back), and a hit either way counts
  (`quarter_turned_boxes_hit_balls`).
- **Show Colliders** (`debug.rs`): Rapier's `debug-render` pipeline feeds a
  collecting backend that recolours every line by layer (8 hues, Default
  green), body type (dynamic full, kinematic pale, fixed dark), sensor
  (faint) and sleep (dimmed). Contacts are the solver contacts mapped to
  manifold points (resting bodies sit 0.01 apart, so a distance filter
  found none). `record_debug_lines` projects the lines through the
  frame's 3D camera and 2D view and draws them as thin turned screen
  sprites under the HUD; an offscreen GPU test checks a diagonal lands the
  right way up (CI's GPU step).
- **Games:** `WorldState::physics_debug`, drawn by the windowed runtime
  after the scene is recorded. pyo3 `Physics` gets `cast_shape`,
  `overlap`, `point` (3D then 2D, over the frame's 3D and 2D snapshots)
  and a `debug` property carried through the physics queue.
- **Scripts** (`script_api.py`): `cast_sphere`, `cast_box` (3 sizes = 3D,
  2 = 2D, `rotation` XYZ radians or an angle), `cast_circle`,
  `overlap_sphere/box/circle`, `point` and `debug`, with full sizes,
  `ignore` and `layers` (a name or a list), entities standing for their
  position, and ValueError/TypeError for bad sizes and points.
- **Oberon Play:** the bridge runner asks mid-frame (`op: query`); the
  thread reading its output answers at once on stdin from `PlayQueries`
  (the simulation's own snapshots plus document ids), so Play and the game
  answer from the same code. Replies carry `physics_debug`.
  **View → Show Colliders** draws edit-time outlines (rebuilt when the
  document changes) and Play's live ones through the same GPU overlay.
- **Tests:** `tests/queries.rs` (8), `tests/script_conformance/shape_queries`
  (31 answers, both runners), `test_shape_queries.py`, an Oberon test of
  the answers, malformed questions, the reply flag and both outline sets.
- **Example:** Pebble Hills' dropper checks drop spots with
  `overlap_circle`, the player sweeps `cast_circle` overhead ("Look out
  above!") and C toggles Show Colliders; its HUD is now drawn every frame.
  Docs: Physics guide **Asking about shapes** and **Show Colliders**, API
  reference, Oberon interface and 2D pages.

### H2. More things that move ✅ L

#### H2a. Moving platforms, conveyors and currents ✅ M
Kinematic bodies **carry** characters and dynamic bodies standing on them
(lifts, ferries, spinning platforms); a collider **surface speed**
(conveyors, treadmills); **Force Zones** (wind, water currents, gravity
wells, jump pads) as sensor volumes with a direction and strength.

Shipped:
- **Carrying** (`automata-physics` `zones3d.rs` / `zones2d.rs`): each
  character remembers what it stands on (a short shape cast after its
  move). Before a step the world notes the poses of kinematic grounds; after
  it, a character on one moves by that body's pose change, and by the
  surface's speed × dt on a conveyor, as a collide-and-slide move. In 3D it
  also turns by the platform's yaw, so a turntable turns its rider. Rapier's
  own kinematic-friction carry is off (character queries get no body set),
  so motion isn't counted twice. Dynamic bodies ride by friction. Character
  moves now skip triggers (before this they treated them as solid).
- **Surface speed**: `Collider.surface_speed` (local axes, zero = none),
  applied as the contacts' tangent velocity in the shared contact hook (the
  one one-way colliders use), so it works for bodies and characters in 2D
  and 3D. Saved as `surface_speed`; Python `.surface_speed((x, y[, z]))`.
- **Force Zones**: a `ForceZone` component next to a trigger collider:
  `directional`, `radial` or `impulse`, with a strength, a local direction,
  a `falloff` (none, linear, smooth) and `enabled`. The trigger's layers
  choose what it pushes. Pushes are the same whatever a body weighs. Impulse
  zones launch once per entry, topping speed up. Zones skip fixed bodies,
  triggers and kinematic bodies that aren't characters. Characters aren't
  shoved: they read `zone_force(e)` (this step's push), `launch(e)` (kept
  until `begin_frame()`, called once per drawn frame by both runners) and
  `ground_of(e)`.
- **Scripts**: `entity.zone_force`, `entity.launched`, `entity.ground`
  and `entity.zone` (settable `enabled`, `strength`, `direction`; also
  `ctx.ref("Fan:zone:enabled")`), the same in both runners
  (`tests/script_conformance/force_zones`). `ctx.physics(2d).zone_force /
  launch / ground` in Python.
- **Oberon**: Add Component → Force Zone (makes the collider a trigger), its
  Inspector section, a Surface Speed row on both colliders, and the default
  Play controls feel zones (wind drifts the hero, pads throw it). Scenes
  save `force_zone`; `automata check` warns about zones without a trigger
  collider.
- Docs: [Physics → Moving platforms, conveyors and Force Zones](docs/wiki/guides/physics.md#moving-platforms-conveyors-and-force-zones),
  the API reference and Oberon's Scripting and Interface pages.

#### H2b. Vehicles ✅ L
A **Vehicle** component on Rapier's ray-cast vehicle: wheels (bound to
model nodes, so they spin and steer visibly), suspension, grip, engine,
brakes and steering, driven by `entity.vehicle` or the default
controls; 2D top-down cars as a simpler mode. Example: a kart track.

- `Vehicle` and `Wheel` (`automata-physics`): any number of wheels, each
  with suspension (rest length, travel, stiffness, damping per unit of
  mass), tyre grip, and whether it steers and drives;
  `Vehicle::four_wheels`. Accelerations in m/s², so settings suit any
  weight. Steering eases toward its input; top and reverse speeds; letting
  go coasts to a stop. A `VehicleState` after each step: speed, grounded,
  steering, and each wheel's contact, spin, steer and suspension.
- 2D top-down cars: thrust along the body's +Y, grip removes sideways
  sliding, turning follows speed and wheelbase; no gravity.
- Wheels you see: a wheel's `node` is a node of the chassis' model (the
  new **Movable Nodes** import setting keeps a static file's nodes apart)
  or an entity attached to the chassis (or its child). They spin, steer
  and ride the suspension, in Oberon's Play and the engine.
- Default controls (W/S, A/D, Space; triggers, left stick, south button)
  until a script sets an input. Scripts: `entity.vehicle` with
  `throttle` / `steer` / `brake` / `controls`, `drive()`, `speed`,
  `grounded`, `steering`, `wheels` — the same through Oberon's bridge
  (`tests/script_conformance/vehicles`).
- Python `at.Vehicle` / `at.Wheel` (`four_wheels`), scenes save
  `vehicle`; Oberon's Add Component → Vehicle, an Inspector section with
  every wheel and Add/Remove Wheel, the Movable Nodes checkbox;
  `automata check` warns about vehicles that can't drive.
- Example: [Kart Track](examples/oberon/kart_track/README.md), a
  generated kart model with wheel nodes, a scripted rival and lap timing.
- Docs: [Physics → Vehicles](docs/wiki/guides/physics.md#vehicles),
  Models → Import settings, the API reference and Oberon's Scripting and
  Interface pages.
- Not yet: tracked vehicles (tanks) and bikes.

### H3. The same on every machine ✅ L

#### H3a. Deterministic physics and snapshots ✅ L
Rapier's **enhanced determinism** so the same inputs give bit-identical
results on Windows, Linux, macOS, Android and the web (checked in CI by
hashing a long run on each). **Snapshots**: save and restore the whole
physics world in memory (`ctx.physics.snapshot()` / `restore()`), the base
for rollback in F1i and for replays.

Done:
- Enhanced determinism always on, 3D and 2D: the slowdown measured on the
  Lagoon, FPS and 1000/5000-body benchmarks is within noise (at most
  about 2 %), so it isn't a project setting. The physics wrapper's maps
  walk in insertion order and its trigonometry (and the water's waves)
  uses `libm`, so no platform library or hash seed changes the result.
- The check: `automata_physics::determinism` plays a long scene (stacks,
  thrown bodies, a chain, buoyancy, a fan, a kart, a walking and jumping
  character, a 2D stack, joints, spawns, despawns and impulses on set
  steps) and fingerprints it; `tests/determinism/expected.txt` holds the
  hash. CI compares it on Linux (ci.yml), Windows, macOS arm64 and Intel
  (each export template's shipped engine, export.yml), Android (the
  emulator smoke test) and the web (headless Chromium):
  `scripts/check_determinism.py`, `automata.determinism_check()`.
- Numbered steps: `steps()` on both worlds, `ctx.physics.step` and
  `ctx.physics.hash()`. A frame's physics changes land at one point,
  after its scripts and before the next step: snapshots, then a restore,
  then impulses and velocity changes — in `run_scene` and Oberon's Play.
- Snapshots: `save_state()` / `restore_state()` on both worlds (bodies,
  colliders, joints, contacts, characters, vehicles, zones, ripples;
  shared, copied on write), restoring bit for bit. Scripts:
  `ctx.physics.snapshot()` / `restore()`, also through Oberon's bridge
  (the reply's `snap`; Play keeps the worlds under the runner's tokens);
  `tests/script_conformance/snapshots`.
- Docs: [Physics → Deterministic physics and snapshots](docs/wiki/guides/physics.md#deterministic-physics-and-snapshots)
  and the API reference.

#### H3b. Replays ✅ M
Record a run's inputs per physics tick to a small `.replay` file and play
it back exactly (`ctx.replay.record/play/stop`), with a scrubbing
playback view in Oberon; replays from an older build of the game are
refused with a clear message.

Done:
- `.replay`: gzip JSON with the build (`automata.build_hash`, every game
  file in the project except `replays/`, caches and hidden folders), the
  runner and its version, the scene, the run's random seed and the saves
  and settings it started with, delta-encoded per-frame input (keys,
  mouse, touches, pads, screen, the runner's exact time step in ns and
  its controls) and a physics fingerprint every 60 frames. Replays of
  another build, runner or scene are refused with `ReplayError`; playback
  that stops matching reports the frame (`ctx.replay.drift`,
  `replay:drifted`).
- Scripts: `ctx.replay.record/save/play/stop`, `replay:ended`,
  `automata.replay_info`; `ctx.random` and `random` are seeded per run.
  `run_scene(record=, replay=)` and `AUTOMATA_RECORD`/`AUTOMATA_REPLAY`.
  The engine side is `ctx.run`: the exact `delta_ns`, `feed()` (the next
  frame's step and vehicle controls) and `restart()` (fresh physics
  worlds).
- Oberon: Play runs in lockstep with the script runner (the simulation
  steps with the values the runner answers with, the player's or the
  replay's). The toolbar's Record button, Edit → Record Replay / Save
  Replay Now, `.replay` files in the Project panel and File menu, and the
  Replay bar: restart, play/pause, step, scrub (start over and run ahead,
  exact, without drawing) and Take Over. Exports leave out `replays/`.
- Tests: `test_replays.py` (record/play identity, refusals, saves from
  the replay, drift, `ctx.run` also in stepped runs), Oberon's
  record-and-play-back test through the real runner,
  `tests/script_conformance/replays`.
- Docs: [Physics → Replays](docs/wiki/guides/physics.md#replays),
  [Oberon → Replays](docs/wiki/oberon/scripting.md#replays) and the API
  reference.

---

## Track I: Level editor

Asked for before release, after Track H. Oberon already places entities
and prefabs with snapping, paints tilemaps with a tile brush and
auto-tiles, and sculpts and paints terrain; this track adds the level
building tools on top. The decisions are in
[`NEXT_PLANS.md` #11](NEXT_PLANS.md#11-level-editor--decided).

### I1. 2D level painting ✅ L

#### I1a. Tile tools ✅ M
Rectangle, line and **fill** tools, a tile picker (Alt-click), select,
move, copy and paste a region, **stamps** (a saved selection painted as
one), and flipped and rotated tiles (stored in the cell, drawn and
collided correctly). One undo step per stroke.

Done:
- Cells: bits 28–30 of a positive cell are flip X, flip Y and a clockwise
  quarter turn (`TILE_FLIP_X/Y`, `TILE_ROTATE`, `TileOrientation`, which
  composes turns). Scene files write them as letters (`"5xr"`); plain
  numbers load as before. The tile is drawn turned, and one-way and solid
  tests use the tile itself, so a turned one-way tile stays one-way.
  Auto-tiles aren't turned.
- `Tilemap::region`, `stamp` (a `TilePattern`, where 0 leaves a cell),
  `flood_region` and `orientation_at`; `fill` is clamped. From Python:
  `set`/`fill(flip_x=, flip_y=, rotate=)`, `orientation_at`, `region`,
  `stamp`. `get` returns the cell without its turn.
- Oberon: while a tile is picked for the selected map, the toolbar holds
  Brush, Rect, Line, Fill and Select (B, R, L, F, S, also in the Tilemap
  section's **Tool** row), with outline previews. Alt-click picks a tile
  as it lies (Alt-drag still moves the view). Z, X and Y turn the tile or
  the whole pattern, and the palette marks a turned tile. Select copies,
  cuts and clears (Ctrl+C/X, Delete), drags to move, and Ctrl+V gives the
  Brush the copied cells as a seamless repeating pattern. **Stamp** saves
  a selection as `stamps/<tileset>-N.stamp.ron` (`TileStamp`), listed per
  tileset in the section. Every action is one undo step, and a pattern
  stroke is one step too.

#### I1b. Layers and rule tiles ✅ L
A **Layers** panel for a 2D level: tilemap and object layers with show,
lock, opacity, order and parallax (backgrounds). **Rule tiles**: pattern
rules beyond the 16-tile auto-tile (the 47-tile blob set, random variants,
animated tiles). Example: Pixel Peaks gets a second level painted only
with these tools.

Done:
- `Layers2D` (on one entity named "Layers"): a `Layer2D` per draw layer
  with a name, opacity, parallax (across and up) about an origin, Repeat X
  for endless backgrounds, and editor-only hidden and locked. Opacity
  applies everywhere. Parallax and repeats apply in the game (they follow
  the 2D camera) and are off in the editor so things show where they are.
  Parallax moves only what's drawn; colliders stay put.
- Rule tiles: `TileRules` in `.rules.ron` files, named by an `AutoTile`'s
  `rules`. A rule is an 8-neighbour pattern (`#` same, `.` other, `?`
  any) with tiles, weights (a stable per-cell hash), `fps` (animation),
  `turns` and `mirror`; the first match wins, with an optional fallback
  and `edges_join`. `TileRules::blob47` writes the 47-tile blob set.
  Files are cached and reloaded when they change; an unreadable one shows
  the first tile. The 16-tile auto-tile is unchanged.
- Python: `TileRule`, `TileRules` (`blob47`, `random`, `animated`,
  `load`/`save`, `resolve`), `AutoTile(rules=)`, `Layer2D`, `Layers2D`.
- Oberon: a **Layers** tab in the right dock (eye, lock, rename, count,
  up and down, + Layer, Set Up N Layers). Clicking a name shows the
  layer's opacity, parallax, origin and repeat in the Inspector. Hidden
  and locked layers can't be picked or painted. The tilemap section's
  **+ Rule Tile** writes a blob set (47+ tiles) or a commented starter
  next to the tileset. Each rule tile has a file menu, **Edit** (the code
  editor) and ✕, and the palette marks rule tiles with an R.
- Example: Pixel Peaks' `level2.ron`, a cave painted with three rule
  tiles (blob-set rock with weighted fill, animated water, random
  crystals) and seven layers, two of them parallax backdrops. `main.py
  --level 2` plays it. Moving from level 1 to level 2 in-game is still to
  come: behaviour scripts can't load another scene yet.

### I2. 3D level building ✅ L

#### I2a. Blockout shapes ✅ L
A **Block** component: boxes, wedges (ramps), stairs, cylinders and
arches with face handles to resize them in the viewport, grid snapping,
world-space UVs so materials tile evenly, automatic colliders, and
**subtract** blocks to cut doors and windows. Blocks bake to a mesh for
the game; **Convert to Mesh** keeps the result.

- automata-scene: `Block` (five parametric shapes filling a size box,
  per-face material, UV offset and scale) and a BSP CSG subtract with
  T-junction welding. Blocks bake once when the scene loads or an entity
  spawns: world-projected UVs (one repeat every `tile` metres), one draw
  per material through `MeshVisual.parts`. Scene files keep the settings,
  never the triangles.
- Physics: blocks are static scenery with an exact triangle collider, cuts
  included; their own `Collider3D` replaces that, and `collider=false`
  leaves them drawn only. A Mesh or Convex Hull collider with an empty
  model now means "the entity's own mesh".
- Python: `at.Block`, `at.BlockFace` (validated, saved and loaded,
  `triangle_count`).
- Oberon: Create Block, Ramp, Stairs, Pillar, Arch and Subtract Block, plus
  a Block Inspector section: shape, size, steps, sides, thickness,
  Subtract, Collides, tile, World UVs, and per-face (±X ±Y ±Z) material,
  UV offset and scale. Face handles in the scene view resize one side
  with the opposite face held, snapping the face to the grid (Ctrl flips
  it), one undo step per drag. Subtract blocks show as dashed outlines
  and pick through the wall they cut. **Convert to Mesh** freezes the
  baked result and gives it an own-mesh collider.
- Docs: a Blockout page, API reference, physics guide.

#### I2b. Prefab brush and scatter ✅ M
Paint prefabs onto terrain and meshes: density, spacing, random rotation
and scale, align to the surface, erase, and a per-brush palette of
prefabs; painted copies draw instanced.

- automata-scene: `PrefabBrush` (a weighted palette of `.prefab` files
  plus density, spacing, turn, scale range, align, offset and max slope)
  with the brush maths: `dab` lays seeded candidate rays over a disc,
  `place` turns a surface hit into a position, rotation and size
  (rejecting steep ground), `fits` keeps spacing, and `erase` picks
  copies to thin out. `raycast_surfaces_except` looks through chosen
  entities.
- Painted copies are linked prefab instances attached to the group by
  name with no bone (scene files stay flat). The game now resolves
  attachments when a scene loads, so they're in place from the first
  frame. Many-entity prefabs keep their parts together. Copies of one
  mesh draw instanced through the existing batching.
- Python: `at.PrefabBrush` (validated, saved and loaded).
- Oberon: Create Prefab Brush and Add Component → Prefab Brush. The
  Inspector section has Paint and Erase on the shared brush (size,
  strength, ring cursor), palette rows with weight and remove, and the
  rules. A `.prefab` dropped from Files onto the Inspector or the group's
  Hierarchy row joins the palette. Strokes land on terrain, meshes and
  blocks, never on the group's own copies, one undo step per stroke. The
  eraser removes copies with their parts; deleting the group deletes its
  copies.
- Docs: a Prefab brush page, API reference.

#### I2c. Modular snapping ✅ M
**Snap points** on prefabs (doorways, wall ends); a dragged piece snaps
its point to the nearest one. Vertex and surface snapping (drop to the
floor), rotation steps, and **Array** (repeat along a line or grid).
Example: a 3D level built only in Oberon from blocks, a modular kit and
the scatter brush.

- automata-scene: `SnapPoint { kind }` (kinds match ignoring case; an
  empty kind joins anything) and the `snap` maths. `snap_offset` finds the
  closest compatible pair within `SNAP_RADIUS` (0.5 m).
  `nearest_vertex_offset` puts the corner nearest the cursor on the
  nearest other corner on screen. `rest_offset` turns the hits under a
  footprint into a drop, and `footprint` gives the centre and corners.
- A snap point is an entity attached to its piece with no bone (a
  "rider"). Saving a prefab now saves the entity with its riders, linked
  part by part. Pasting and instancing keep riders on their own copy:
  renamed attach targets, offsets kept. Running games ignore snap points.
- Python: `at.SnapPoint(kind)` with `joins`, saved and loaded.
- Oberon:
  - GameObject → Snap Point attaches the new point to the selection.
    Diamonds in the scene view show the points. The Inspector has Kind
    and notes on what it joins and what it rides on.
  - Moving a piece with the gizmo snaps its points onto others; Shift
    skips this, and holding V snaps corner to corner instead.
  - Edit → Drop to Floor (End) raycasts down under each selected
    object's footprint, skipping its own riders, as one undo step.
  - Duplicate Along became Array: rows and a row offset make grids, and
    copies bring their riders.
- Example: [Modular Keep](examples/oberon/modular_keep/README.md),
  recorded edit by edit in `crates/oberon/tests/modular_keep.rs`. It uses
  blocks, a wall/doorway/pillar kit snapped round a courtyard, Array,
  crates landed with Drop to Floor, and rocks and bushes from the Prefab
  Brush. Python tests check the kit stays joined and the crates rest
  under physics.
- Docs: a Modular snapping page, API reference, shortcuts.

## Track J: AI game-making (MCP)

Asked for after H1c: an MCP server good enough to make whole games from
Claude Code, Cursor and other AI tools. The engine side (machine-readable
commands, headless pictures, a component schema, an editor link) lives in
this repository; the server itself goes in its own repository under its
own name. The plan is in [`NEXT_PLANS.md` #12](NEXT_PLANS.md#12-ai-game-making-through-mcp--done).

### J1. Engine side ✅ L

#### J1a. Machine-readable engine ✅ M
`--json` output for `check`, `test` and `export`; `automata schema` (every
component and field with types, ranges and defaults, as JSON Schema);
`automata run --headless` with scripted input, a JSON report (log, script
errors, entity positions and attributes) and a **screenshot**; `llms.txt`
docs for language models built with the site.

Done: every JSON answer carries `"protocol": 1`, which `oberon --version
--json` and `automata-cli --version --json` also print. `oberon schema` and
`automata-cli schema [COMPONENT] [--list]` print JSON Schema 2020-12 for all
45 entity fields of a scene file (`name`, `transform`, every component). The schema is traced from the engine's own serde types:
required fields, enums as `oneOf`, `additionalProperties: false`, defaults
from each type's `Default`, descriptions from its doc comments (collected by
`automata-cli/build.rs`) and ranges from integer types and documented
`a..b` spans. A test checks that every component and enum variant traces
with a default. `automata-cli check --json` names each problem's file and
entity; `build --json` (and `oberon export --json`) reports every target;
`oberon test --json` reports every test from pytest or, without it, from
Oberon's own runner. `oberon run --frames N --input moves.json --report
out.json --screenshot out.png [--size WxH] [--json]` runs headless at a fixed
step, plays scripted input (`down`, `up`, `tap`, `hold`, `move`, and
`screenshot` on any frame) through new `EngineConfig` input and capture
scripts in the core, and reports how the run ended, the first script error
with its project file, line and frame, the log, and every named entity's
transform, visibility, script and attributes. Pictures are drawn offscreen;
with no GPU each one says so and the run still passes. Python tests get the
same run as `automata.headless.run_report`. `scripts/build_site.py` now
writes `docs/site/llms.txt` and `llms-full.txt`, and the new wiki page
[Tools, JSON & headless runs](docs/wiki/oberon/tools-and-json.md) documents
all of it.

#### J1b. Oberon editor link ✅ L
A local, versioned JSON-RPC link (WebSocket, localhost, token, off by
default): read the scene tree, select, inspect, edit through the normal
undo, add and remove, paint tiles, Play and Stop, read the console, and get
a picture of the view.

Done: **Settings → AI Link** turns on a JSON-RPC 2.0 server (22 methods,
`hello` reports protocol 1) on `127.0.0.1:7850`. It is off by default, and
the port can be changed. A new `automata-net` layer, `LocalServer` /
`LocalClient`, reuses the game WebSockets' frames and handshake, with
handshake refusals that say why. It refuses web pages (any `Origin`),
non-loopback `Host` headers, missing or wrong tokens (compared in constant
time) and unknown subprotocols, and allows 8 MB messages.

While the link runs, `~/.config/oberon/link.json` (mode 600) gives tools
the port and token. Edits go through the editor's `Intent`s, including a
new `SetEntity` that applies a checked JSON merge patch of the entity's
scene data. Each call is one undo step, the scene is read-only during Play,
and link edits never fan out over the selection.

A new serde bridge in `automata-assets` (`to_json` / `from_json`) turns any
engine type into JSON and back, with errors that name the field
(`transform.scale[1]: …`). A test round-trips every Create menu entity.
Undo snapshots now keep entity ids, so an entity brought back by undo or
redo keeps its id. That matters for tools, and it keeps the editor's
selection too.

`view.picture` returns a PNG of the Scene view: GPU, or the wireframe
without one. `console.read` pages through the console by line number.
`view.camera` aims the view. A status-bar badge shows the link's state and
opens the settings. Tests drive every method in-process, plus a real
WebSocket client against the running editor. The wiki page
[The editor link](docs/wiki/oberon/editor-link.md) documents the protocol,
with a complete Python client.

### J2. The MCP server (Puck) ✅ L

#### J2a. Project tools ✅ L
The server in Python with the official MCP SDK: new projects, scenes,
prefabs, scripts, checking, headless runs with pictures, exports; the docs
and schema as resources; starting-point prompts. Works without Oberon.

Done: **Puck** (`puck-mcp`) is a self-contained package in
[`tools/puck`](tools/puck/README.md). It has its own `pyproject.toml`,
tests, README and CI jobs, so it can move to its own repository unchanged.
It is built on the official MCP Python SDK (2.x) and talks to the engine
only through `oberon`'s JSON. It checks the tool protocol first and
refuses a mismatch, saying which side to update.

It offers 31 tools:
- **Project:** `project_info`, `new_project`, `list_files`, `read_file`,
  `import_asset` (a `.gltf` brings its `.bin` and textures).
- **Scenes** (16 tools): `scene_tree`, `add_entity`, `edit_entity`,
  `paint_tiles`, `sculpt_terrain`, `make_prefab`, `instantiate_prefab`,
  the all-or-nothing `edit_scene`, and the rest.
- **Scripts:** `script_api`, `write_script`, `check_script`.
- **Checking:** `check_project`, `run_tests`.
- **Running:** `run_game`, `screenshot`.
- **Building:** `export_game`.
- **Docs:** `docs_search`, `docs_read`.

It also has six resources (the docs, the schema, the API, the project) and
four prompts (a 2D platformer, a 3D walk, a top-down shooter, fix my game).

New engine side:
- **`oberon scene FILE`** runs the editor link's calls on a scene file
  through the editor's own document: checked values, all or nothing, the
  same errors.
- **New link methods**, live and on files: `scene.kinds`,
  `terrain.sculpt` (the editor's brushes, one undo step per call),
  `prefab.instantiate` and `prefab.make`.
- **Names in place of ids** wherever a method takes an entity.

How Puck works:
- **Script checks.** `write_script` refuses syntax errors. It flags names
  that aren't in the engine's API (`at.Sprite2D`, with close matches) and
  hooks with the wrong parameters, and adds the project's own
  basedpyright errors. `script_api` reads the API from the project's own
  `automata` package (stubs, sources and `#:`-documented attributes), so
  it matches the engine in use.
- **Headless runs.** `run_game` plays a scene with scripted input and
  returns the report (script error with file and line, the log, the
  entities) plus pictures as image content when there's a GPU.
- **Safety.** Puck writes only inside its folder. `..`, absolute paths and
  symlinks pointing out are refused.
- **Docs.** They come from an engine checkout when one is found, and are
  otherwise downloaded once and cached.

Tests: 26 unit tests run anywhere. Five more drive Puck through a real MCP
client against the real engine, in-process and over stdio: they make a
2D game, edit it, play it with input, read its script error and run its
tests. CI runs them all, and also runs the units on Python 3.10 and 3.13.
The wiki page [AI assistants (Puck)](docs/wiki/oberon/puck.md) covers
setup and every tool.

#### J2b. Live editor tools ✅ M
The same assistant drives the open Oberon over J1b, so its changes appear
on screen and it sees the view.

Done:
- **16 `editor_*` tools in Puck** (47 in all) that work on the scene open
  in Oberon, live:
  - `editor_status`, `editor_scene_tree`, `editor_inspect`, `editor_select`
  - `editor_add_entity`, `editor_edit_entity`, `editor_remove_entity`
  - `editor_calls`: any link call, in order, stopping at the first failure
  - `editor_undo` (and redo), `editor_save`, `editor_open_scene`
  - `editor_play`, `editor_console`, `editor_view` (an MCP image)
  - `start_editor`, `stop_editor`

  Every change is a normal undo step in the editor.
- **Finding the editor.** Puck reads `link.json`: `--link`, then
  `$PUCK_LINK`, then where Oberon writes it. It connects with the token
  and the `oberon-link.1` subprotocol, and reconnects when the editor
  restarts. When it can't connect, the error says what to do: the link is
  off (Settings → AI Link), the file was left behind by an editor that
  quit (checked by `pid`), the token is wrong, or the server isn't Oberon.
  Error codes come with hints: "stop the game first" for -32002, "an older
  Oberon?" for -32601. `editor_status` warns when the editor has a
  different project open than Puck.
- **A stdlib WebSocket client** (`puck/link.py`), so Puck adds no
  dependency. It handles masked frames, fragments, pings, closes and
  messages up to 16 MB.
- **`oberon serve [SCENE|FOLDER] [--port N] [--link-file PATH]
  [--until-stdin-closes]`: the editor without a window**, with the link
  on. It runs the same step as a frame (scripts, builds, the link, Play)
  without drawing, prints one JSON ready line (logs go to stderr for this
  command), streams the console to stderr, and never saves preferences.
  `start_editor` runs it as Puck's child with a private `link.json`, so a
  user's editor keeps its own file, and stops it by closing stdin, which
  removes the file. If an editor is already running, `start_editor` uses
  it, and Puck never stops an editor it didn't start. Without a GPU,
  pictures are the wireframe, which made Puck's image path testable here
  for the first time.
- **Link additions:** `scene.open {path, discard?}`, which refuses while
  there are unsaved changes or the game plays (27 methods now).
  `scene.select` takes names, as every other id parameter already did.
  Link paths and `hello.project` are relative to the project folder (the
  nearest `pyproject.toml`, `.venv` or `build.ron`), not the scene's own
  folder.
- **Fix found by the new tests:** `run_game`, `screenshot` and
  `editor_view` returned images inside structured output, which the MCP
  SDK can't serialise. Each now returns plain content (text, then images).
- **Tests:**
  - Puck: 39 tests. The link client runs against a fake server on every
    Python. The editor tools drive a real `oberon serve`: one Puck
    started, and a "user's" editor it must use but never stop. The MCP
    tests check that images come back.
  - Rust: `a_tool_selects_by_name_and_opens_scenes`, plus `serve` parser
    cases.
- **Docs:** puck.md ("The open editor"), editor-link.md (`scene.open`,
  "Without a window: `oberon serve`"), command-line.md, the Puck README
  and the llms intro.

#### J2c. Setup, tests and publishing ✅ M
Guides for Claude Code, Cursor, Codex, VS Code and Claude Desktop;
game-making tasks run by a scripted client in CI; published to PyPI and
the MCP registry.

Done:
- **Setup:**
  - A new wiki page, [Setting up Puck](docs/wiki/oberon/puck-setup.md),
    has a section per client and a "when something's wrong" table.
  - `puck-mcp --client-config CLIENT` prints the snippet for
    `claude-code`, `cursor`, `vscode`, `codex` or `claude-desktop`, with
    this computer's paths filled in. Claude Desktop gets absolute paths,
    since it doesn't use the shell's PATH.
  - The Puck README has a table with one line per client. It used to put
    VS Code under `mcpServers`; VS Code's key is `servers`.
- **Game-making tasks** (`tools/puck/tests/test_tasks.py`): a scripted
  MCP client starts `puck-mcp` over stdio and builds three games from
  empty folders, the way an assistant would:
  - **A 2D platformer:** it paints the ground, places a coin, and writes
    a player script and a coin script. Holding D and jumping on frame 50
    must take the coin.
  - **A top-down shooter:** it makes a bullet prefab and writes a gun
    script that spawns bullets. Four shots must bring the enemy's health
    to 0 and score 1.
  - **A 3D walk:** it sculpts a hill into new terrain and holds W for 180
    frames. The walker must climb above y = 2, never fall through, and
    end up grounded. It also takes a screenshot.
  - The first two also play a run that must *not* score: standing still
    takes no coin, and moving out of line makes the shots miss.
  - Each task also runs `check_project` and its project's own tests. The CI `puck` job runs them with the real engine and fails
    if any are skipped.
- **A new script check,** found while writing the tasks: `write_script`
  and `check_script` now flag a member a hook's `entity` doesn't have.
  For example: `Entity has no position; did you mean
  entity.transform.position?`.
  - It skips classes that take any attribute (like `Context`) and
    parameters the script reassigns.
  - None of the 62 example scripts trip it.
- **Publishing:**
  - `tools/puck/server.json` is the MCP registry entry. Its name is
    `io.github.x017/puck`, published as the PyPI package `puck-mcp` run
    with `uvx`. It declares an optional `--project` argument and the
    `PUCK_OBERON` and `PUCK_LINK` variables.
  - The README carries the registry's `mcp-name` ownership line.
  - A unit test checks that `pyproject.toml`, `puck.__version__`,
    `server.json` and the README agree.
  - `.github/workflows/puck-release.yml` runs on a `puck-vX.Y.Z` tag:
    1. checks the tag against the version, tests, builds and runs
       `twine check`
    2. publishes to PyPI by trusted publishing (no token)
    3. waits for PyPI to list the version
    4. installs `mcp-publisher` v1.8.1 after verifying its signature with
       cosign
    5. logs in with GitHub OIDC, publishes, and checks the registry lists it
  - CI builds and checks the release files on every push.
- **To do by hand once:** add a pending trusted publisher on pypi.org
  (project `puck-mcp`, owner `x017`, repository `automata`, workflow
  `puck-release.yml`, environment `pypi`), then push the tag `puck-v0.1.0`.

## Track K: Effects

Asked for after G1a: a better particle system, weather (wind, sand, rain,
snow, fog) that stays fast, and a visual shader creator. They build on each
other, since weather uses the new particles and both gain from the shader
graph. Each one has to run on WebGL2 and Android as well as on desktop. The
plan is in [`NEXT_PLANS.md` #13](NEXT_PLANS.md#13-effects-particles-weather-shader-graph--done).

### K1. Particles 2.0 ✅ L

#### K1a. Richer particles ✅ L
Curves and gradients over life (size, colour, speed, opacity), flipbook
sprites, sub-emitters (on birth, death and collision: rain that splashes,
sparks that smoke), collisions with the ground and colliders (bounce, die,
stick), force fields (turbulence noise, vortex, attract, and Environment
wind), trails and ribbons, mesh particles, and sparks that light their
surroundings. Scene files, `at.ParticleEmitter`, the presets, and
`automata check` all cover it.

Done:
- **One component, extended.** `ParticleEmitter` went from 29 fields to
  52. The code moved from one file to `automata-scene/src/particles/`:
  - `mod.rs`: the component, presets and fields.
  - `curves.rs`: curve sampling and value noise.
  - `state.rs`: the simulation.
  - `effects.rs`: effect files.
  - `draw.rs`: drawing.
  - `tests.rs`.
- **Over life:**
  - `size_curve`, `opacity_curve` and `speed_curve` are lists of
    `(time, value)` keys, and `gradient` is a list of `(time, rgba)` keys.
    All of them blend smoothly between keys.
  - A curve has at most 32 keys. Keys are sorted by time on the way in.
  - Flipbooks: `sheet_fps` plays a sheet's frames in a loop, and
    `sheet_random` starts each particle on a random frame (or keeps one
    frame as a variant).
- **Forces:** `wind` follows the Environment's wind. Also `turbulence`
  (curl-like value noise, with `turbulence_scale`), `vortex` and
  `attract`.
- **Collisions:**
  - `collision` is none, bounce, die or stick, set with `bounce` and
    `friction`.
  - Particles hit a flat `floor` and the 3D physics world's colliders.
    The colliders are found by a ray cast along each step's motion,
    sensors excluded.
  - `automata_physics::simulate_particles` steps particles with the
    colliders, in the game loop (both runtimes) and in Oberon's Play. The
    editor preview uses only the floor.
  - Particles that follow the camera don't collide.
- **Sub-emitters:**
  - Up to 8 per emitter, each fired on birth, death or collision. A
    sub-emitter has a `chance` and a `count`, and `align` makes it fly
    along the particle's motion.
  - The effect is a preset or a `.particles` file: one emitter in RON,
    looked up from the scene's folder and read again when it changes.
  - Sub-effects run inside their emitter, not as new entities, with at
    most 64 bursts alive at once.
- **Trails and ribbons:**
  - `trail` gives each particle a trail that narrows and fades to its end.
    Points are spaced evenly at any frame rate, and the newest stretch
    always reaches the particle.
  - `ribbon` joins the particles into one strip. `trail_width` sets the
    width of both.
- **Mesh particles:**
  - `mesh` can be "cube", "sphere" or a model file. Mesh particles tumble
    by `spin`, take their colour from `color`, and shrink instead of
    fading.
  - Each emitter's look is built once, when it changes.
- **Lights:**
  - Up to `lights` particles (at most 16) light their surroundings through
    the frame's point lights. Their colour comes from the particle's
    colour and opacity, set with `light_intensity` and `light_range`.
  - They share the quality tier's point-light budget.
- **Presets:** `embers`, `fireworks` (rockets with trails that burst into
  a `starburst` sub-emitter), `starburst`, `debris` (tumbling cubes that
  bounce) and `swirl` bring the total to 12.
- **Everywhere:**
  - Scene files save the new fields only when they differ from the
    defaults, so files written before K1a are unchanged when saved again.
    A hand-written file may set just a few fields; the rest take their
    defaults.
  - `ParticleEmitter::field(name)` reads any field the way
    `set_field` takes it. A test reads and sets back all 52 on every
    preset.
  - Python's `at.ParticleEmitter` reads every field through it. It takes
    lists for curves and dicts for sub-emitters, and so do
    `ctx.particles.burst` and the editor bridge.
  - `_core.pyi` lists the new fields.
  - The Oberon Inspector gained Wind, Turbulence, Swirl Size, Vortex,
    Attract, Collision, Bounce, Friction, Trail, Ribbon, Trail Width,
    Lights, Light Power and Light Range. Sheet FPS and Random Frame show
    for a texture with a sheet. A line under the rows names what the
    Inspector doesn't show yet.
- **`automata check`** reports:
  - missing or outside-the-project particle textures and mesh models;
  - curves and gradients with keys out of order;
  - sub-emitter effects that are neither a preset nor a readable
    `.particles` file, following those files up to four levels deep;
  - a ribbon whose mesh goes unused.
- **Docs:** the [Particles guide](docs/wiki/guides/rendering-and-lights.md#particles)
  has new sections on curves, forces, collisions, sub-emitters and effect
  files, trails, meshes and lights. The API reference is updated too.
- **Tests:**
  - automata-scene: 32 particle tests, up from 13.
  - Physics: particles stick on a collider, and without one they fall
    through.
  - Core: scene-file round trips.
  - CLI: the particle check.
  - Oberon: the Inspector fields and the extras line.
  - Python: fields, curves, sub-emitters and errors.

K1b added the Particle editor, the GPU path, and budgets and LOD.

#### K1b. Big effects and the Particle editor ✅ L
Big emitters run on the GPU, every emitter is culled and thinned with
distance, and `.particles` effect files open in a Particle editor.

- **GPU simulation** (`automata-renderer/src/gpu_particles.rs`):
  - Each emitter's particles live in a pair of `Rgba32Float` textures
    (position and age, velocity and lifetime), with a second pair written
    each step (ping-pong).
  - A full-screen render pass moves them, not a compute shader, so it
    runs on WebGL2 and GLES as well as Vulkan, Metal and DX12. The draw
    reads each particle back by instance index.
  - Gravity, drag, wind, turbulence, vortex, attract, the speed curve and
    the emitter's shape all run in the shader. Size, opacity and colour
    over life come from 32-sample tables.
  - The scene tells the renderer how long an emitter has run and how many
    particles it has made, so drawing a frame twice moves nothing.
  - At most 65,536 particles per GPU emitter. `AUTOMATA_GPU_PARTICLES=0`
    turns it off.
- **Where it runs:** a new `simulation` field (`Auto`, `Cpu`, `Gpu`).
  - Auto picks the GPU from 2,048 `max_particles` up.
  - Collisions, sub-emitters, trails, ribbons, meshes, lights and
    `follow_camera` keep an emitter on the CPU
    (`ParticleEmitter::can_simulate_on_gpu`).
  - A device without float render targets keeps every emitter on the CPU,
    where it looks the same. The scene marks GPU emitters only when the
    renderer says it can (`Renderer::supports_gpu_particles`).
- **Distance and budgets:**
  - `lod_distance` thins an emitter past it (half the rate at twice the
    distance, down to a tenth). `cull_distance` stops it making and
    drawing anything.
  - Batches whose bounds are out of view aren't drawn, on the CPU or the
    GPU.
  - Each graphics quality has a particle budget: 8,192 on Low, 16,384 on
    Medium, 32,768 on High and 65,536 on Ultra and Beautiful. Past it,
    every emitter is thinned by the same share.
- **Presets:** `waterfall` (2,400 particles a second, on the GPU, LOD 30 m
  and cull 150 m) and `spell` (stars circling in on a vortex) bring the
  total to 14. There are now 55 fields.
- **The Particle editor** (`oberon/src/ui/particle_editor.rs`):
  - `.particles` files open in it instead of as text. The Files panel
    shows them with their own icon, with **Edit Effect** and **Edit as
    Text** in their menu.
  - **File → New Particle Effect…** and the Files panel's create menu make
    one in `effects/`, starting from the Fire preset.
  - **Preview:** a live preview that loops, using the engine's own
    simulation in a world of its own (`oberon/src/particle_preview.rs`).
    One-off effects replay after a short pause. Play, Pause and Restart
    control it, and a gallery under it applies any preset.
  - **Debug overlay:** the emitter's shape, the box its particles fill,
    its floor, and counts of live particles and bursts.
  - **Settings:** every setting, in groups. There are curve editors for
    size, opacity and speed (click to add a key, drag, double-click to
    remove), a gradient editor, and sub-emitter rows.
  - Every edit rewrites the tab's text, so undo, save and Edit as Text
    work on the real file. Dragged keys preview live and commit once.
  - The Inspector gained Simulation, LOD Distance and Cull Distance rows.
- **Scripts:**
  - `ctx.particles.burst` and `ctx.scene.burst` take a `.particles` file
    (from the scene's folder) as well as a preset. So does the editor
    bridge.
  - `at.ParticleEmitter.load(path)`, `.effect(name)` and `emitter.save(path)`
    read and write effect files.
- **`automata check`** warns about a `simulation: Gpu` emitter that can't
  use the GPU, and about an `lod_distance` at or past its `cull_distance`.
- **Example:** [`examples/oberon/waterfall_shrine`](examples/oberon/waterfall_shrine)
  has a waterfall on the GPU with mist and spray, a brazier, and a ward
  whose script casts flares from `effects/flare.particles`. The campfire
  is still `examples/oberon/campfire`.
- **Docs:** the [Particles guide](docs/wiki/guides/rendering-and-lights.md#particles)
  has new sections on big effects and the Particle editor. The API
  reference and the scripting page are updated too.
- **Tests:**
  - Scene: 7 new tests (where an emitter simulates, the GPU clock, LOD and
    cull).
  - Renderer: the GPU emitter's uniforms, state textures, thinning, step
    and CPU fallback, and frustum culling.
  - Oberon: the preview, the editor (opening, edits, curves, gradients,
    sub-emitters, new effects) and bridge bursts from effect files.
  - Python: the new fields and effect files.
  - CLI: the two new warnings.
  - Example: three tests.

Not checked here: GPU particles and the editor's preview on a real GPU
(there's none in CI). Without one the preview draws its particles as dots.

### K2. Weather ✅ L

#### K2a. Weather runtime ✅ L
One `weather` block on the Environment drives rain, snow, dust, wind,
wet surfaces, snow cover, haze, fog banks and lightning. Scripts fade it
with `ctx.weather.set("storm", fade=10)`, and `FogVolume` boxes add fog
anywhere.

- **The setting** (`automata-renderer/src/weather.rs`):
  - 13 fields, each 0..1: `rain`, `snow`, `dust`, `wetness`,
    `snow_cover`, `wind`, `gusts`, `clouds`, `haze`, `haze_color` (RGB),
    `fog_noise`, `dim` and `lightning`.
  - Presets: clear, rain, storm, snow, sandstorm, fog and windy.
  - Saved in scene files only when it isn't clear, so existing levels
    don't change.
  - `Environment::weathered()` folds it into the look: clouds, haze that
    follows the scene's brightness, a dimmer sky and sun, and the
    lightning flash.
- **Blending** (`automata-scene/src/weather.rs`): a `WeatherState` on the
  Environment entity fades between two weathers with a smoothstep. Edits
  to the Environment from outside snap it. `set_weather` adds an
  Environment when a scene has none.
- **Precipitation** (`precipitation.rs`, `shaders/weather.wgsl`):
  - Drops, flakes and dust motes are placed in the vertex shader from a
    seed and the time, in a box around the camera. Nothing is simulated.
  - Per quality: rain 500 (as screen streaks on Low) / 6,000 / 12,000 /
    20,000, in a box 12 / 15 / 18 / 20 m across each way from the camera.
  - A lightning bolt of 20 segments is drawn during flashes.
- **Occlusion:** a top-down depth map of what's overhead, in a spare sun
  shadow layer (80 m square, 160 m tall). It's redrawn only after the
  camera moves 10 m sideways or 20 m up or down, after 2 s, or when time
  goes back. Low has none. Rain, wetness and snow cover all stop under
  roofs.
- **Wind:** `Environment::wind_strength()` is the stronger of the
  Environment's wind and the weather's, times the current gust (0.2..1.8).
  Grass, water waves and spray, spring bones and particles all use it.
- **Surfaces** (`mesh.wgsl`): wetness darkens and smooths materials,
  scatters puddles over flat ground, and rain rings ripple on them.
  Snow cover whitens what faces up. Both fade out under cover.
- **Fog:** haze thickens the height fog and drifts as noisy banks
  (`fog_noise`). `FogVolume` boxes (size, density, colour, falloff) are
  shaded per pixel, up to 8 of them.
- **Lightning:** strikes land 60–400 m from the camera, at a mean interval
  of 25 − 21 × `lightning` seconds. Each flashes three times and lights the
  sky and the scene.
- **Sound** (`automata-core/src/weather.rs`): rain and wind loops and
  thunder are synthesized on first need (nothing ships). The loops follow
  the weather. Thunder arrives after distance ÷ 343 m/s, quieter the
  farther it is. This works in `run_scene`, headless runs and Oberon's
  Play, which also pauses and stops them.
- **Scripts:**
  - `ctx.weather` in a game's update and in behaviour scripts:
    `set(preset, fade, **fields)`, `clear`, `current` (with `flash` and
    `gust`), `target`, `preset`, `fade_left`, `fading` and `strikes`.
  - `Environment(weather=...)`, `with_weather`, `weather`,
    `weather_preset`, `weather_presets()` and `weather_fields()`.
  - `at.FogVolume`.
  - Oberon's script bridge carries the weather each frame (`wx`) and the
    requests back.
- **Docs:** a [Weather section](docs/wiki/guides/rendering-and-lights.md#weather)
  in the rendering guide, and the API reference.
- **Tests:**
  - Renderer: presets, `weathered`, sky-map refresh rules, budgets and
    shader names.
  - Scene: blending, strikes, gusts, flashes, fog volumes and building a
    weather from a preset and fields.
  - Core: the sounds, and scene-file round trips.
  - Oberon: the bridge both ways, and Play applying requests.
  - Python: 9 tests, from the Environment to `run_scene` scripts.

Not checked here: how any of it looks on a real GPU (there's none in CI).


#### K2b. Weather in Oberon ✅ M
Weather rows in the Environment section, with a preview of every preset
in the scene view without pressing Play. Weather keys in keyframe clips
and cutscenes, `at.Weather`, a performance check on the Lagoon and FPS
views, and an example: a storm rolling over the island.

- **Oberon, Inspector and Graphics tab:** the Environment's **Weather**
  rows have a button for each of the 7 presets (the matching one is lit)
  and a slider for each of the 12 amounts, plus Haze Color once there's
  haze. They're ordinary fields, with undo and drag-scrubbing
  (`fields_weather.rs`). The Graphics tab's looks keep the weather.
- **Edit preview:** the scene view steps the weather every frame while you
  edit (`Viewport::tick_weather`, which calls the new
  `automata_scene::step_weather_around` around the editor's eye). Rain and
  snow fall around the view, gusts reach grass and water, and lightning
  strikes and flashes. Gusts and the strike clock carry over when the scene is
  rebuilt after an edit. A clear sky costs nothing.
- **Cutscenes:** a `Weather` track of cues (`time`, `preset`, `fade`).
  Play fades to each one with `set_weather`. Skipping lands on the last
  cue at once. `Cutscene::weather_at(base, t)` chains the fades from the
  scene's own weather. The Timeline poses the weather with it when
  scrubbing, so the scene view shows what Play would. In the Timeline:
  **+ Track ▾ ▸ Weather**, double-click to add a cue (cycling rain, storm
  and clear), **Preset ▾** on a cue, drag the end to set the fade.
- **Keyframe clips:** `weather.<field>` on an Environment (12 numbers and
  `weather.haze_color`), in `KEYABLE`, the Animation panel's property list
  and `automata check` ("keys weather.rain but Lamp has no Environment").
  A field set from outside (a key, a script, the editor) now holds while
  the rest of a fade carries on. Before, any outside change cancelled the
  whole fade.
- **Python:** `at.Weather` is an immutable value (preset, dict or another
  Weather, plus fields), with `replace`, `lerp`, `to_dict`, `is_clear`,
  `presets()` and `fields()`. The Environment, `with_weather` and
  `ctx.weather.set` all take it. `Cutscene.weather(time, preset, fade)`
  and `weather_at(time, base)`.
- **Example:** [Storm Island](examples/oberon/storm_island/README.md), the
  Island level with a 74-second storm cutscene (windy → rain → storm →
  rain → clear). A keyframed lamp comes on as the rain sets in, a
  `weather.wetness` clip dries the ground afterwards, Cove Mist is a fog
  volume, and a script logs the storm through `ctx.weather`. It's in CI.
- **Performance:**
  - An offscreen test renders clear and storm frames on Low, High and
    Beautiful. It checks that the storm darkens the scene and that a frame
    costs at most 4× the clear one plus 30 ms. It runs on CI's software GPU.
  - CPU, headless, median frame over 600 frames: Lagoon 1.83 → 2.08 ms
    and FPS 0.72 → 0.76 ms with the storm. All of the difference is the
    wind's spray off Lagoon's water (`windy` costs the same, a storm with
    still air costs nothing extra). Rain, lightning and the fades
    themselves don't show up.
- **Tests:**
  - Assets: weather cues round trip, fades and problems.
  - Scene: cutscenes play and skip the weather, weather keys, one field
    holding through a fade, and strikes around the editor's eye.
  - CLI: weather key targets.
  - Oberon: the weather fields, the Graphics tab presets, Timeline cues
    and scrubbing, and keyable weather.
  - Python: 5 new tests.
  - The Storm Island tests.

Not checked here: how the preview looks on a real GPU.

#### K2c. Weather in multiplayer ✅ S
Decided with the user after K2b: the server decides the weather.

- Two new replication messages: `Weather` (the fade: from, to, length,
  progress and the gust clock, as numbers in the engine's field order) and
  `Strike` (bearing, distance, bolt seed). Both are reliable. The server
  sends a fade when it changes (checked at the 30 Hz send rate), to each
  player who joins, and every strike as it happens.
- On clients the weather is **remote** (`set_weather_remote`).
  `set_weather` returns `false` and changes nothing, so `ctx.weather.set`,
  cutscene cues and edits to the Environment's weather don't take.
  Lightning strikes only when the server's does, placed at the same
  bearing and distance from the player's own camera, so the flash and
  thunder delay agree. `ctx.weather.set` on a client says so once in the
  log or Console. Leaving the game hands the weather back.
- It works the same in Python games, Oberon's Play and Oberon's network
  test, since all three go through `Replicator::update`.
- Tests: wire round trips, a scene test of remote weather, and a
  two-to-three machine replication test. That test covers the same fade
  and gusts, client changes ignored, every strike once at the same bearing,
  a late joiner mid-fade, and leaving.
- Docs: Multiplayer → The weather, and a pointer from the rendering guide.

Also decided after K2b: GPU particles stay off the depth buffer. An
emitter with collisions keeps simulating on the CPU, where it hits every
collider, on screen or not. Depth-buffer collisions would only make such
emitters faster, at the cost of particles falling through whatever is off
screen or hidden. Revisit if a scene needs more colliding particles than
the CPU budget allows.

### K3. Shader graph ✅ L

#### K3a. Graph shaders ✅ M
`.shader.ron` node graphs that compile to the WGSL a material shader
already accepts (`fn material`), and to post shaders (`fn post`). That
means they get the same validation, hot reload, `file:line` errors and
export to web and Android. The nodes are maths, texture, time, UV,
noise, fresnel, panner, mix, remap and the scene inputs. Exposed parameters
show on the material and can be keyed. `automata check` reports graph
errors by node.

Done: a `.shader.ron` file holds `kind` (material or post), `nodes` (an
`id`, an `op`, `inputs` linking to other nodes, parts of them like
`"tex.a"`, or numbers; `at` for the canvas) and `output`. 39 operations
(40 since K3b added `random`):
values (`number`, `param`, `input`, `time`, `uv`, `combine`), maths (add to
`modulo`, `one_minus`, `saturate`, `clamp`, `step`, `smoothstep`, `mix`,
`remap`), vectors (`length` to `normalize`, `luminance`) and `texture`,
`noise`, `fresnel` and `panner`. Values are 1 to 4 numbers wide, and maths
widens narrower inputs to the widest. The graph compiles to one `let` per
node inside `fn material` / `fn post`, then goes through the same checks
(naga, the WebGL2 translation) and the shader cache as a `.wgsl`, so it
hot-reloads and ships to the web and Android unchanged. A problem in the
generated code is traced back to its node, and every message gives the
node's line in the file: the Console, the material editor's red Shader row,
the code editor's underline as you type, and `automata check`. `param`
nodes take the shader numbers in order. Numbers a material or Post Shader
leaves out take the params' defaults. Choosing a graph in the material
editor starts from them, its rows show the params' names (with a colour
swatch and the slots they key as), and typing one keeps the others. Python
gets `at.ShaderGraph` (build, load, save, `problems()`, `wgsl()`, `ops()`),
`at.check_shader` and `at.PostShader` take graphs, and naming a new shader
`*.shader.ron` in Oberon starts it from a working graph template. Example:
the [Shader Lab](examples/oberon/shader_lab/README.md) adds a Force Field
(a fresnel rim and flowing noise bands, see-through) and a Night Vision
post effect, both built as graphs by `build_level.py`.

#### K3b. Oberon Shader Graph editor ✅ L
A node canvas (add, connect, group and comment nodes) with a live preview
on a sphere, cube or the selected mesh, and per-node previews. It has
**View Code**, which shows the generated WGSL and can turn it into a normal
shader, plus undo and Edit as Text. Example: the Shader Lab's hologram,
dissolve and lava materials rebuilt as graphs.

Done: a `.shader.ron` opens in a Shader Graph tab. The canvas has nodes
with their inputs, links and a small picture of each node's result; the
Add menu (also right-click or double-click) sorted by category; dragging
links onto inputs or Output rows; box select, move, pan and zoom;
duplicate, delete, groups (Ctrl+G, drag by the title) and comments; and
**Tidy**, which lays the graph out in columns. Graph files gain optional
`output_at`, `groups` and `comments`, ignored by the shader. The right
panel edits the selection (operation, inputs and widths, param names and
defaults) and lists the params and outputs. The big preview draws the
finished material on the GPU on a sphere, cube, plane or the selected
object's mesh, keeps animated graphs moving, and shows post graphs over a
small scene. The node pictures are worked out on the CPU, so they also
work without a GPU. Edits show on every object using the graph before
saving (an unsaved-preview layer in the shader cache), and closing
unsaved puts them back. **View Code** shows the WGSL with each node's
lines linked to it both ways. **Convert to Code** writes a `.wgsl` beside
the graph, switches its materials over (keeping their numbers) and opens
it. Every edit is one undo step of the file's text, and **Edit as Text**
shows that text. New op `random` (a repeatable random number per input).
Python gains `.group`, `.comment`, `.tidy`, `.groups` and `.comments`.
Example: the Shader Lab's Hologram, Dissolving Crate and Lava Ball now
wear graphs with the same params in the same slots, and the hand-written
`.wgsl` versions stay beside them to compare.

## Track L: Building blocks for bigger games

Asked about after G1b, while the user was planning a smaller open-world
action game of their own. **The engine stays general-purpose.** This track
only adds building blocks that many kinds of games need. Genre mechanics
(combos, companions, bosses, bullet patterns, quests, inventories) belong in
a game's own scripts, built with these blocks. The plan is in
[`NEXT_PLANS.md` #14](NEXT_PLANS.md#14-building-blocks-for-bigger-games--proposed).

### L1. Gameplay building blocks ⬜ M

#### L1a. Hit volumes ✅ M
Shapes on an entity or a bone (through Attach To Bone) that are only
**active** for part of an animation. Animation events and keyframe clips
switch them on and off. While one is active, it sweeps from its last pose
to its new one each step, so fast movement doesn't skip past anything. It
reports each thing it touches once per activation through
`on_hit(entity, ctx, hit)`: the other entity, the point, the direction, and
the volume's name. Collision layers decide what can touch what. This
covers attacks in any genre, a kick in a sports game, a stomp in a
platformer, and a hazard that switches on and off. Oberon draws the
volumes in the scene view, brighter while they're active.

Done: a `HitVolume` component (sphere, box or capsule, with an offset, a
name, a layer and Collides With, and whether it also touches triggers).
Each physics step, the 3D and 2D worlds sweep every active volume from its
last pose to its new one in moves no longer than its thinnest part (at
most 24 a step), so a fast swing still hits a thin pole. The hit point is
where the sweep first touched. Each thing is reported once per activation,
never the volume's own character (what it's attached to or parented
under, and everything else on it), and hidden volumes rest. It switches
from its `active` flag (scripts, and a new keyable `hit_volume.active`
flag in keyframe clips), from `on_event` / `off_event` animation events of
the nearest animated model, and off by itself when the clip that switched
it on stops early. Scripts get `on_hit(entity, ctx, hit)` on the volume's
script and on its owner's, plus the channel `<name>:hit:<volume>`;
`entity.hit_volume` has `active`, `restart()` (the next swing of a
combo), `activations` and the latest hits. Rust games read `HitEvent`s
from the event queue. Python has `at.HitVolume.sphere` / `box` / `capsule`,
saved in scene files. Oberon has a Hit Volume section (with its own Layer
and Collides With), draws the volumes in the scene view (bright when
active, faint when waiting, white when selected) and adds them to Show
Colliders, where they light up while active. `automata check` reports bad
sizes, events with nothing animated to send them, and unknown layers. A
script conformance scenario holds Oberon's Play and `run_scene` to the
same results.

#### L1b. Time control and input buffering ✅ S
A world **time scale** that slows or freezes the game, with entities that
can be left out (`ctx.time.scale = 0.2`, `entity.time_scale = 1`). Short
freezes (`ctx.time.freeze(0.05)`) are for impacts, photo modes and
dramatic moments. Timers, tweens, animation, particles and physics all
follow the scale. **Input buffering**: `ctx.input.buffered("jump", 0.15)`
says whether the action was pressed in the last 0.15 seconds (and uses
the press up). `ctx.input.held_for("fire")` gives how long an action has
been held, for charge-ups. This is jump buffering in platformers and
queued moves in action games.

Done: the engine keeps one game clock (`GameClock`): a scale from 0 to 20
and freezes measured in real seconds (a second freeze keeps the longer
one). It ticks once a frame, and physics, keyframe and model animation,
sprite animation, particles, cutscenes and weather run on its game
seconds, in the engine and in Oberon's Play. Sound, video, drawing and
input stay on real time. A `TimeScale` component gives an entity its own
pace of real time for its animation, sprites and particles; physics bodies
always follow the world. Behaviour scripts get `ctx.time.scale`,
`freeze`, `unfreeze`, `frozen`, `frozen_for` and `real_delta`;
`ctx.time.delta` is game seconds, and timers and tweens follow it.
`entity.time_scale` sets an entity's own pace for its script's delta,
timers, tweens, animation and particles. Changes apply from the next
frame. `ctx.input.buffered(name, seconds, use=True)` and
`ctx.input.held_for(name)` work on real time, for bound actions and plain
keys. The engine's Python API has `ctx.time.scale`, `freeze`,
`unfreeze`, `frozen_for`, `game_delta` and `view.time_scale`. Oberon's
code completion lists them all. Replays still record real time steps;
scripts set the scale again as a replay plays. A script conformance scenario holds
Oberon's Play and `run_scene` to the same results.

#### L1c. Projectiles ✅ M
Thousands of fast movers simulated in Rust, with swept collision so they
never pass through thin walls: speed, gravity, drag, lifetime, range,
optional homing, and bounce, stop, stick or vanish on contact.
`ctx.projectiles.fire(prefab, position, velocity)` spawns them from a pool.
They report contacts through the same `on_hit` as hit volumes. They're for
bullets, arrows, thrown objects, sports balls, and patterns of many shots.

Done: a `Projectile` component on a prefab's first entity says how its
shots fly: speed, radius, a share of gravity, drag, lifetime (up to 600
s), range, homing in degrees a second, what happens on contact (vanish,
stop, stick, or bounce with a count and restitution), facing the flight,
a push for dynamic bodies, and a collision layer. Shots aren't rigid
bodies: each physics step every flying shot is turned, pulled and slowed,
then its radius is swept along the whole move (up to four contacts a
step), so a 1200 m/s bullet still stops at a 4 cm wall; 3,000 shots take
about 2.6 ms a step in a release build. Shots never strike their owner,
what belongs to it, other shots or hidden things. A stuck shot moves with
what it struck. Finished shots are hidden and parked, and the next shot
from the same prefab reuses one. Shots on a sprite or 2D collider fly in
the 2D world. Each contact is a `ProjectileHit` event (point, normal,
direction, velocity, outcome). Behaviour scripts get
`ctx.projectiles.fire`, `steer`, `clear`, `count` and `hits`; contacts
come to `on_hit` on the owner and the shot as a `ShotHit`, and to the
channel `<owner>:hit:<name>`, in the engine and in Oberon's Play. The
engine's Python API has `at.Projectile` and `ctx.projectiles`. Oberon has
Add Component → Projectile with its own Inspector section and layers, and
code completion for `ctx.projectiles`. `automata check` checks the
Projectiles in every prefab. A script conformance scenario holds Oberon's
Play and `run_scene` to the same results.

#### L1d. Camera targeting ✅ S
A camera that keeps a **target group** in frame, for two players, a
player and a target, or a race pack. `ctx.camera.pick(candidates)` finds
what's nearest the centre of the screen and in sight, and can step to the
next one left or right. It also smooths the switch between targets. This
is a general third-person, racing and sports camera, and lock-on is one
thing a game can build with it.

Done: `Camera3D` gains `to_view` (where a point shows, -1 to 1 across
the screen), `frame_group` (looks at a group's weighted centre from just
far enough back that every member and its margin fit, times a padding,
within distance limits; an orthographic camera widens instead),
`pick_target` (nearest the middle, or the next left or right of the
current one, within a distance or angle, with a line-of-sight test the
caller passes) and `ease_towards` (frame-rate independent smoothing).
Plain Python has them as `Camera3D.to_screen` (pixels), `frame_group`,
`pick` and `eased`. Behaviour scripts get `ctx.camera.frame`, `pick`,
`can_see` and `to_screen`, plus a `smooth` for `look_at`; they check line
of sight with the physics world's raycasts and can ignore what may stand
in the way (the player). Adding or dropping a target glides rather than
cuts. The script sums match the engine's in tests, Oberon's code
completion lists them, and a script conformance scenario holds Oberon's
Play and `run_scene` to the same results. The Oberon cameras page has a
lock-on recipe built from them.

### L2. Big worlds ✅ L

#### L2a. World streaming ✅ L
A `.world.ron` divides a world into a grid of cells, each one a scene
file. Cells around the camera load on a background thread and unload
behind it, with no hitch. Terrain tiles join up seamlessly, with heights
and paint matching across their edges. Far cells show as cheap stand-in
meshes (baked automatically), so the skyline is always there. Each cell
remembers what changed in it through the save game. The performance target
is steady frame times while moving fast across the world on the bench.

Done: a `.world.ron` (`WorldFile`) names the cell size, the load, unload
and stand-in distances, a per-frame budget for placing entities, and the
cells; cell `(x, z)` is `<folder>/<x>_<z>.cell.ron`, a normal scene file
in world positions. A World Streamer on one entity of the main scene
loads cells around an entity it names, or what's on screen (a playing
cutscene's camera, else the first camera); `ctx.world.focus_on` points it
at an entity or a spot. Cells are read on a background thread, nearest
first and two at a time, and placed within the budget; cells unload once
past the unload distance. A terrain coming in takes its neighbours' edge
heights, slopes and paint, so seams vanish. `automata-cli world bake`
(and `at.bake_world`) writes each cell's stand-in, a low-detail terrain
plus merged, simplified meshes in flat colours, shown out to the far
distance. What the player changed in a cell (destroyed, moved, hidden,
attributes) is kept when it unloads, and goes in saves through
`ctx.world.save()` / `load()` (game callbacks: `request_save()` /
`memory()`). Saving the live scene leaves the cells out. It works in
`run_scene`, `at.Game` and Oberon's Play (where cell entities join the
scripts' view while loaded). `examples/bench/stream.py` flies across a
grid at 60 m/s: frame times match standing still (6 × 6 cells, 13 in at
once: median 15.6 ms against 15.5, 99th percentile 33.0 against 30.8,
mostly the script layer). No origin shifting; positions stay f32.

#### L2b. The World view in Oberon ✅ M
A grid of the world's cells. You open cells, edit neighbours side by side,
sculpt and paint terrain across cell edges, move entities from one cell to
another, and bake the far stand-ins. `automata check` and exports cover
worlds.

Done: Oberon's right dock has a **World** tab. Without a world, *Make a
World* writes `<scene>.world.ron` next to the scene and adds a "World"
entity streaming it. With one, the tab shows the grid around the cells
(open cells light, closed ones grey, a dot on cells with unsaved
changes, a ring where the view looks): click a cell to open or close it,
an empty square to add a cell (with a flat ground the size of the cell
whose edges match the neighbours', or empty), right-click for open with
neighbours, look at it, or take it off the grid. *Open Around View* and
*Close All* work on many at once. Rows set how near cells load, how far
stand-ins show, and the per-frame placing budget (and the cell size
while the grid is empty); *Bake Changed* / *Bake All* save, then bake
the stand-ins. The scene view outlines open cells and their neighbours.
Open cells' entities sit in the document beside the main scene's, so
everything (gizmos, brushes, prefabs, scripts' names) works across them;
the Inspector says which cell an entity is in, with *Move to Main Scene*
/ *Move Into World*. An entity dragged into another open cell moves
there; saving moves one dragged into a closed or new cell there too
(adding and opening it), and new entities join the open cell under them.
Terrain brushes reach every flat terrain under the brush and join their
shared edges, so sculpting or painting across a cell edge leaves no
seam. Opening, closing and adding cells are undo steps; a closed cell
keeps its changes until saving. Saving writes the main scene (without
the cells), the world file, and only the cells whose text changed. Play
streams the world as edited, saved or not. `automata-cli check` reads
the start scene's world: the world file and each cell read and ship,
cells' entities are checked like the scene's (missing scripts, models,
sounds…), and cells without a file or a far stand-in get a warning.
Exports already copy the cells and stand-ins with the project.

### L3. Example: a streamed world ✅ M
A small example that uses every block: a third-person character crossing
two streamed zones (ruins and a forest), switching targets with the camera,
throwing and firing projectiles, and hitting training dummies with hit
volumes, with a slow-motion moment. The models are semi-realistic, not
cartoony low-poly, and redistributable (CC0 or CC-BY, credited in the
example). Guide: **Bigger games**, which covers each block and how a game
builds its own mechanics with them.

Done: `examples/oberon/old_road`, **The Old Road**. A 256 × 128 m world
in eight 64 m cells, the Ruins (a Poly Haven modular fort, a statue, a
fire pit) and the Burnt Wood (dead trees, stumps, mossy rocks), with far
stand-ins on the skyline. The Wayfarer is the CC0 Universal Animation
Library mannequin (14 clips, foot IK); Poly Haven scenery and ground
textures are fetched from CC0 mirrors, checked against SHA-256 and shrunk
by `pack_assets.py` (4.7 MB in all). Four scripts make the game from
general blocks: `wayfarer.py` (controller movement, jab → cross through
buffered input, fists as hit volumes on hand bones switched by animation
events, lobbed stones and homing bolts, hit-stop), `camera.py`
(over-the-shoulder camera kept out of walls, lock-on from `pick`/`frame`),
`dummy.py` (flinch, fall, get up; remembered across unloads) and
`game.py` (place names, slow motion when a group is cleared). Eight
headless tests play it. Guide: `docs/wiki/guides/bigger-games.md`.

Engine fixes it turned up: a script that moves a 3D character's
Transform (a respawn) now takes its body along, where it used to snap
back to where it was;
the far stand-in's terrain takes its colour from the layer's texture, not
just its tint; homing shots steer for the middle of the target's collider
instead of its feet. New: `entity.solid` switches an entity's collider off
and on from a script (a door that opened, a foe that fell). Changing a
`Collider3D`/`Collider2D`'s `enabled` while playing now takes effect too.

## Run order

The order "proceed" follows. It finishes the graphics request first (as
agreed: sky → materials → shadows → water → styles), then the two "later"
projects the user asked for (spring bones, grass), then the rest by value
per effort. Before release, the user asked for physics (Track H) and a
level editor (Track I) too, and for the whole roadmap to be finished
first; physics runs next, then the level editor, multiplayer and
animation. The MCP server (Track J) was added last, after animation. Then
effects (Track K) went at the bottom, followed by building blocks for
bigger games (Track L), which the user asked to come after everything else.
The engine stays general-purpose: Track L holds no genre mechanics.
Reorder any time by telling me.

| # | Phase | Size | Status |
|---|---|---|---|
| 1 | A0 Sky, sun, flare, endless water | – | ✅ |
| 2 | A0b Materials | – | ✅ |
| 3 | A0c Glowing objects light surroundings | – | ✅ |
| 4 | A4 Point light shadows (glowing objects) | M | ✅ |
| 5 | A1 Crisp shadows on High/Ultra | M | ✅ |
| 6 | A2 Contact-hardening shadows + AO | M | ✅ |
| 7 | A3 Point lights and spotlights (+ spot shadows) | S | ✅ |
| 8 | A5 Water ripples and wakes | M | ✅ |
| 9 | A6 Particles | L | ✅ |
| 10 | A7 Splashes, underwater, caustics | M | ✅ |
| 11 | A8 Post chain + colour grading | M | ✅ |
| 12 | A9 Height fog, god rays, DoF, dust | M | ✅ |
| 13 | A10 Style presets | L | ✅ |
| 14 | B1 Animation playback | L | ✅ |
| 15 | B2 Spring bones | M | ✅ |
| 16 | B2b Clips from other files | S | ✅ |
| 17 | B3 Animation events, root motion | M | ✅ |
| 18 | B3b Key store for scripts | M | ✅ |
| 19 | A11 Culling, instancing, LOD | M | ✅ |
| 20 | D0 The oberon command, new projects, bundled Python | M | ✅ |
| 21 | A12 Grass and foliage | L | ✅ |
| 22 | C2 Tweens and timers | S | ✅ |
| 23 | C3 Save games and settings | S | ✅ |
| 24 | C1 Physics joints | M | ✅ |
| 25 | D1 UI widgets | M | ✅ |
| 26 | D2 Custom fonts | S | ✅ |
| 27 | D3 UI layout, focus, screens | M | ✅ |
| 28 | B4 Animation state machine | L | ✅ |
| 29 | B5 Attachments and IK | M | ✅ |
| 30 | C4 Navigation | L | ✅ |
| 31 | C5 AI helpers | S | ✅ |
| 32 | D5 Material assets and editor | M | ✅ |
| 33 | A13 Terrain | L | ✅ |
| 34 | B6 Ragdolls | M | ✅ |
| 35 | C6 2D toolkit | L | ✅ |
| 36 | D6 Editor workflow | M | ✅ |
| 37 | D4 UI editor | L | ✅ |
| 38 | D7 Localization | S | ✅ |
| 39 | E1 Android export | L | ✅ |
| 40 | E2 macOS export | M | ✅ |
| 41 | E3 Web export | L | ✅ |
| 42 | E4 Steam integration | M | ✅ |
| 43 | F3 Custom shaders | M | ✅ |
| 44 | F2 Video playback | M | ✅ |
| 45 | F1a Spawning from scripts | M | ✅ |
| 46 | F1b Connections | M | ✅ |
| 47 | F1c Replication | L | ✅ |
| 48 | H1a Fixed step and smooth motion | M | ✅ |
| 49 | H1b Collision layers | M | ✅ |
| 50 | H1c Locks, fast bodies, one-way platforms | M | ✅ |
| 51 | H1d More 2D shapes | M | ✅ |
| 52 | H1e Seeing and asking physics | M | ✅ |
| 53 | H2a Moving platforms, conveyors, currents | M | ✅ |
| 54 | H2b Vehicles | L | ✅ |
| 55 | H3a Deterministic physics and snapshots | L | ✅ |
| 56 | H3b Replays | M | ✅ |
| 57 | I1a Tile tools | M | ✅ |
| 58 | I1b Layers and rule tiles | L | ✅ |
| 59 | I2a Blockout shapes | L | ✅ |
| 60 | I2b Prefab brush and scatter | M | ✅ |
| 61 | I2c Modular snapping | M | ✅ |
| 62 | F1d Oberon and a co-op example | M | ✅ |
| 63 | F1e LAN and dedicated servers | M | ✅ |
| 64 | F1f Browser players | M | ✅ |
| 65 | F1g Join-code relay | M | ✅ |
| 66 | F1h Steam | M | ✅ |
| 67 | F1i Competitive: server-checked movement | L | ✅ |
| 68 | G1a Keyframe clips | M | ✅ |
| 69 | G1b Oberon Animation panel | L | ✅ |
| 70 | G1c Bone posing | M | ✅ |
| 71 | G2a Cutscene runtime | M | ✅ |
| 72 | G2b Oberon Timeline | L | ✅ |
| 73 | J1a Machine-readable engine | M | ✅ |
| 74 | J1b Oberon editor link | L | ✅ |
| 75 | J2a MCP project tools | L | ✅ |
| 76 | J2b MCP live editor tools | M | ✅ |
| 77 | J2c MCP setup, tests and publishing | M | ✅ |
| 78 | K1a Richer particles | L | ✅ |
| 79 | K1b Big effects and the Particle editor | L | ✅ |
| 80 | K2a Weather runtime | L | ✅ |
| 81 | K2b Weather in Oberon | M | ✅ |
| 82 | K2c Weather in multiplayer | S | ✅ |
| 83 | G2c Cutscenes in cutscenes, and letterbox bars | M | ✅ |
| 84 | K3a Graph shaders | M | ✅ |
| 85 | K3b Oberon Shader Graph editor | L | ✅ |
| 86 | L1a Hit volumes | M | ✅ |
| 87 | L1b Time control and input buffering | S | ✅ |
| 88 | L1c Projectiles | M | ✅ |
| 89 | L1d Camera targeting | S | ✅ |
| 90 | L2a World streaming | L | ✅ |
| 91 | L2b The World view in Oberon | M | ✅ |
| 92 | L3 Example: a streamed world | M | ✅ |

Large phases may span several "proceed"s. Each one ends with a pushed,
working step and a report on what's left in that phase.
