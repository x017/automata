# API Reference

Every public name in the `automata` package. Conventions: angles are
radians (`Transform`) or degrees (`Camera3D.fov`); colors are float tuples
in `0.0..=1.0`; `Vec3 = tuple[float, float, float]`.

```python
import automata as at
at.__version__          # engine version string
at.Error                # engine runtime failure exception
```

## Game

```python
at.Game(
    title="AUTOMATA",
    resolution=(1280, 720),
    headless=False,                     # no window/GPU; for tests and CI
    resizable=True,
    vsync=True,
    log_filter=None,                    # e.g. "debug"; RUST_LOG overrides
    target_fps=None,                    # int fps cap; None = engine default 60
    clear_color=None,                   # (r, g, b, a) window background
    graphics=None,                      # at.GraphicsQuality.HIGH etc.
    fixed_delta=None,                   # headless: every frame advances exactly this many seconds
    save_dir=None,                      # where ctx.save/ctx.settings live; None = the user-data folder named after title
    render_scale=None,                  # 0.5 to 1: draw the scene smaller than the window, then stretch it back
)
```

| Member | Type | Notes |
|---|---|---|
| `run(update=None, max_frames=None) -> int` | method | drives the loop; returns frames run; a Game runs once |
| `load_scene(scene)` | method | replaces the world: at once before `run`, at the end of the frame inside `update` or a handler |
| `quit()` | method | requests shutdown |
| `stepping` | property | `True` while the browser drives the game frame by frame (web builds: `run` returns at once) |
| `on_finish(fn)` | method | calls `fn()` when a web game ends (at once elsewhere): cleanup that would follow `run` |
| `state` | property | `"created"` / `"running"` / `"shutdown"` |
| `update(fn)` | decorator | registers the per-frame callback |
| `on_event(name)` | decorator | registers a handler for events named `name` |
| `headless_script(input=None, screenshots=None, size=(1280, 720))` | method | before `run`, headless only: `input` is `(frame, "down"\|"up"\|"move", key, x, y)` events (frames from 1), `screenshots` are `(frame, path)` PNGs drawn offscreen at `size` |
| `captures` | property | after `run`: `(frame, path, error)` for each screenshot; `error` is `None` when saved, else why (`"no GPU for screenshots"`) |
| `save` | property | the game's save slot — the same object frames get as `ctx.save`; set `save.version` and `@save.on_migrate(n)` in `on_start` |
| `settings` | property | the player's settings, the same object frames get as `ctx.settings` |

OOP subclass hooks: `on_start()`, `on_update(ctx)`, `on_<event>(payload)`.
The `ctx` an update callback gets also carries `ctx.save` and `ctx.settings`
([Save games](oberon/scripting.md#save-games)).
Class attributes mirror every constructor option; kwargs win over them.

## Scene & Entity (staging)

```text
scene = at.Scene().add(entity)     # chainable
len(scene)  scene.entity_count

scene.to_ron() -> str              # staged scene -> RON text
scene.save(path)                   # write the RON scene file
at.Scene.from_ron(text) -> Scene   # ValueError on bad/newer files
at.Scene.load(path) -> Scene       # IOError on missing files

game.scene_to_ron() -> str         # the LIVE world (post-physics) -> RON
game.save_scene(path)              # same, straight to disk

entity = at.Entity(name=None)      # name optional, used for ctx.scene lookup and keys; no ":"
entity.add(component)              # chainable; TypeError for unknown types
entity.name                        # get/set
```

See [Guide: Scene Files](guides/scene-files.md) for the format and its
durability rules.

`at.Component` — the union of everything `add` accepts (for annotations).

### Transform

```text
at.Transform(position=(0, 0, 0), rotation_euler=(0, 0, 0), scale=(1, 1, 1))
t.position / t.rotation_euler / t.scale      # get/set (radians, XYZ order)
t.copy() -> Transform
```

### Cameras

```python
at.Camera3D(position=(0, 0, 0), target=(0, 0, -1), fov=60.0)   # fov in degrees
at.Camera2D(center=(0.0, 0.0), half_height=100.0)
```

Read-only properties: `position`, `target`, `fov` / `center`,
`half_height`. The first camera entity in the scene wins each frame;
replace per frame via `EntityView.camera_3d`.

Targeting helpers on `Camera3D` (see [Cameras → Target groups](guides/cameras.md#target-groups-and-picking-targets)):

```python
cam.to_screen(point, size=(1280, 720)) -> (x, y) | None   # pixels from top-left; None behind
cam.frame_group(targets, direction=None, padding=1.2, min_distance=3.0,
                max_distance=60.0, size=(1280, 720)) -> Camera3D
# targets: points, entities, or (target, weight) / (target, weight, radius)
cam.pick(candidates, current=None, step=None, max_distance=None, max_angle=None,
         size=(1280, 720)) -> int | None     # step: "left" | "right" | None
cam.eased(goal, rate, dt) -> Camera3D        # 1 - e^(-rate*dt) of the way; rate 0 snaps
```

### 2D: sprites, tilemaps, follow camera

```text
at.SpriteClip(name, first=0, last=None, fps=10.0, looping=True)   # last None: = first
at.Sprite(image="", size=(1, 1), color=(1, 1, 1, 1), flip_x=False, flip_y=False,
          pixelated=True, layer=0, columns=1, rows=1, frame=0, clips=[], play="")

at.AutoTile(name, first=0, rules="")   # 16 tiles from `first`, picked by neighbours;
                                       # rules: a .rules.ron file (a rule tile)
at.TileRule(pattern, tiles, weights=[], fps=0.0, turns=False, mirror=False)
                                   # pattern: 3 rows of 3, top first: # same, . not, ? either
at.TileRules(name, rules=[], fallback=None, edges_join=False)   # first match wins
at.TileRules.blob47(name, first=0) / .blob47_masks() -> [int]   # the 47-tile blob set
at.TileRules.random(name, tiles, weights=[]) / .animated(name, tiles, fps=6.0)
at.TileRules.load(path) / rules.save(path) / rules.tiles()
rules.resolve(neighbours, at=(0, 0), time=0.0) -> (tile, flip_x, flip_y, rotate) | None
                                   # neighbours: 8 bools, top row, middle left/right, bottom row
at.Layer2D(name, order=0, opacity=1.0, parallax=(1, 1), origin=(0, 0), repeat_x=False,
           hidden=False, locked=False)   # draw layer `order`; hidden/locked: editor only
at.Layers2D(layers=[]); layers.get(name) -> Layer2D | None; len(layers)
at.Tilemap(width=16, height=9, tileset="", columns=1, rows=1, tile_size=1.0,
           autotiles=[], color=(1, 1, 1, 1), pixelated=True, layer=0, collide=True)
at.Tilemap.from_rows(rows_text, legend, **same options)   # top row first
tm.get(x, y) -> int                # 0 empty, n tile n-1, -n auto-tile n-1
tm.tile_at(x, y) -> int | None     # the tile shown, auto-tiles resolved
tm.set(x, y, value) / tm.fill((x0, y0), (x1, y1), value) / tm.resize(w, h)
# set/fill(..., flip_x=False, flip_y=False, rotate=False): a turned tile
# (flips, then a quarter turn clockwise; auto-tiles aren't turned)
tm.orientation_at(x, y) -> (flip_x, flip_y, rotate)
tm.region((x0, y0), (x1, y1)) -> [[int]]   # rows, top first; turns kept
tm.stamp((x, y), rows)             # bottom-left at (x, y); 0 leaves a cell
# Tilemap(..., one_way=[1, -1]): cell values whose tiles are one-way from
# above (n tile n-1, -n auto-tile n-1; ValueError for 0);
# tm.one_way (sorted), tm.with_one_way([...])
                                   # each returns a changed copy
tm.cell_at(x, y) -> (cx, cy)       # the cell under a local point
tm.width, tm.height, tm.filled     # filled: painted cells

at.CameraFollow2D(target="Player", offset=(0, 1), smoothing=0.15,
                  dead_zone=(0.5, 0.5), bounds=None)   # bounds: (left, bottom, right, top)
```

Cell (0, 0) is the tilemap's bottom-left, at its entity's position. A
`collide=True` map is solid in 2D physics. Put `CameraFollow2D` on the
entity with the `Camera2D`; it moves that entity's Transform. Scripts
drive sprites through `entity.sprite` (`play(clip, restart=False)`,
`stop()`, `clip`, `clips`, `finished`, `frame`, `flip_x`, `flip_y`,
`color`, `layer`). See [2D games](oberon/2d.md).

### Visuals

```python
at.MeshRenderer.cube(size=1.0, color=(1, 1, 1, 1))
at.MeshRenderer.sphere(size=1.0, color=(1, 1, 1, 1))  # size = diameter
at.MeshRenderer.capsule(radius=0.5, height=2.0, color=(1, 1, 1, 1))  # a bean
at.MeshRenderer.quad(size=1.0, color=(1, 1, 1, 1))
at.MeshRenderer.model(path, color=(1, 1, 1, 1))   # .glb / .gltf / .obj
# every constructor also takes the keyword-only surface arguments:
#   roughness=None, metallic=None, emissive=(0, 0, 0), emissive_strength=1.0,
#   glow_light=1.0, glow_shadows=True
# and draw_distance=0.0 (metres; 0 = drawn at any distance)
# and material=None: a shared .mat.ron file that sets colour, surface and
#   textures (cube(material="materials/brick.mat.ron"))
m.kind                      # "cube", "sphere", "capsule", "quad" or "model"
m.color                     # (r, g, b, a); tints a model
m.roughness                 # 0 = mirror .. 1 = chalk, or None (default)
m.metallic                  # 0 = plastic/wood/stone, 1 = metal, or None
m.emissive                  # (r, g, b) glow colour, (0, 0, 0) = none
m.emissive_strength         # glow multiplier
m.glow_light                # how much the glow lights its surroundings
m.glow_shadows              # whether objects block that light (HIGH and up)
m.draw_distance             # hidden past this camera distance, 0 = never
m.material                  # the material file's path, or None (own colour)
m.path                      # the model file, or None
m.bounds                    # ((min x, y, z), (max x, y, z)) or None

at.set_asset_root(path)     # where relative model paths resolve (None resets)
at.asset_root()             # the current root, or None
at.check_shader(path)       # a .wgsl or .shader.ron by the engine's rules: None, or "file:line:col: message"
at.check_video(path)        # a video by the engine's rules: None (plays), or what's wrong
```

Plain data; materialized on the GPU by the windowed driver, inert headless.
`Transform.scale` sizes the primitive.

Surface arguments: `None` roughness / metallic means "default", which is
0.6 / 0 for primitives and the file's own material values for models.
Setting them overrides every part of a model. Roughness and metallic must be
in `0..=1`, and emissive values must not be negative, or `ValueError` is
raised. A glowing mesh also lights the surfaces around it like a real
glowing object of its size; `glow_light` scales that (0 = off). On HIGH and
up, objects in the way block that light and cast shadows from it, unless
`glow_shadows=False`.
`draw_distance` hides the mesh, shadow included, when the camera is farther
away than that many metres; it dithers out over the last tenth instead of
popping. It must not be negative. Model files can also carry simpler levels
of detail ([Models](oberon/models.md#levels-of-detail)).
The glow added is `emissive × emissive_strength`; above 1 it blooms
on Ultra and Beautiful. Guide: [Rendering & Lights](guides/rendering-and-lights.md#surfaces).

`material=` names a [material file](oberon/materials.md) (relative to the
asset root, like model paths). It replaces the colour and surface arguments
(and a model's own materials) and is read right away: a missing file raises
`FileNotFoundError`; a broken one, or a path not ending in `.mat.ron`,
raises `ValueError`.

`model` loads the file right away, so a missing file raises
`FileNotFoundError` and a broken one raises `ValueError` where you create the
component. Relative paths resolve against the asset root.
`Scene.load` / `run_scene` set the root to the scene's folder. If no root is
set, the folder of the running script is used, then the working directory.
The file is cached, so a thousand trees load it once. Guide:
[Models](oberon/models.md).

### DirectionalLight

```python
at.DirectionalLight(direction=(-0.5, -1.0, -0.35),
                    color=(1.0, 1.0, 1.0), ambient=0.3, shadows=True,
                    *, shadow_distance=120.0, shadow_softness=1.0)
```

The scene's sun; the first entity carrying one lights the frame. Getters:
`direction`, `color`, `ambient`, `shadows`, `shadow_distance`,
`shadow_softness`. Without one, a neutral shadowless default is used.
`shadow_distance` (metres, above 0) is how far shadows reach; shorter is
sharper. `shadow_softness` (0..8, default 1) is how soft their edges are.
Out-of-range values raise `ValueError`. Guide:
[Rendering & Lights](guides/rendering-and-lights.md#the-sun).

### PointLight / SpotLight

```python
at.PointLight(color=(1.0, 0.85, 0.65), intensity=3.0, range=0.0,
              *, radius=0.05, shadows=True)
at.SpotLight(color=(1.0, 1.0, 1.0), intensity=8.0, outer_angle=30.0,
             inner_angle=None, range=0.0, *, radius=0.05, shadows=True)
```

Placed lights. A `PointLight` shines every way from its entity's position.
A `SpotLight` shines along its entity's forward axis (local −Z, turned by
the entity's rotation). `intensity` 1 lights a surface 1 m away like a
white sun overhead, falling off with the square of the distance. `range`
(metres) ends the light; 0 works it out from the brightness.
`outer_angle` is the cone's edge in degrees from its axis (0–80), and
`inner_angle` is the full-strength core (default ¾ of `outer_angle`).
`radius` is the size of the glowing source. `shadows` lets objects block
the light (High and up, nearest first). Getters have the same names.
Negative values, a zero radius, or angles out of range raise `ValueError`.
Saved as `point_light` / `spot_light` in scene files. Guide:
[Rendering & Lights](guides/rendering-and-lights.md#point-lights-and-spotlights).

### PostShader

```python
at.PostShader("shaders/crt.wgsl", params=[0.08, 0.35, 1.5, 0.6])
```

A whole-screen effect from your own WGSL (`fn post(in: PostInput) ->
vec3<f32>`) or a `.shader.ron` graph of kind `post`, run after the
Environment's grading and before the HUD. The first entity with one draws
it. `params` (up to 8 numbers) reach the shader as `p0` and `p1`; a graph's
params fill in the ones left out. A path that isn't `.wgsl` or
`.shader.ron`, or more than 8 numbers, raises `ValueError`. A shader that breaks the rules leaves the frame
unchanged, and its error goes to the log. Getters: `shader`, `params`.
Saved as `post_shader` in scene files. Guide: [Custom
shaders](oberon/shaders.md).

### ShaderGraph

```python
g = (at.ShaderGraph("material")              # or "post"
     .param("tint", (0.3, 0.8, 1.0), name="Colour")
     .input("n", "normal")
     .number("half", 0.5)
     .node("rim", "fresnel", power=2.5, normal="n")
     .node("glow", "multiply", a="tint", b="rim")
     .output("emissive", "glow"))
g.save("shaders/shield.shader.ron")
at.ShaderGraph.load(path); at.ShaderGraph.template("post")
at.ShaderGraph.ops(kind=None); at.ShaderGraph.describe("mix")
```

A shader graph: nodes that compile to a material shader or a post effect.
Use its file where a `.wgsl` goes (a material's `shader`, a `PostShader`).
Methods return the graph, so calls chain. `node(id, op, at=None,
**inputs)`: an input is a node's id (or parts of one: `"tex.a"`), a
number, or 1 to 4 numbers. `param(id, default, name="")` adds a tunable
number (a material's `p0`, `p1` in the order added), `number(id, value)` a
constant, `input(id, name)` a scene input. `output(name, value)` sets
`color`, `alpha`, `normal`, `roughness`, `metallic`, `emissive` or `cutout`
(post graphs: `color`). Unknown ops, inputs, outputs or ids raise
`ValueError`.

`problems()` lists what's wrong by node, the engine's checks on the
generated code included. `wgsl(name="graph")` returns the code, or raises
`ValueError` with the problems. `params` is `(name, slots, default)` per
param (`slots` like `"p0.xyz"`). `defaults()` gives the eight numbers a
material setting none runs with. Also `kind`, `nodes`, `to_ron()`.
Guide: [Shader graphs](oberon/shaders.md#shader-graphs).

### Environment

```python
at.Environment(sky_color=(1, 1, 1), ground_color=(1, 1, 1),
               background=(0.012, 0.012, 0.012), exposure=1.0,
               tonemapping="none", fog=False, fog_color=(0.5, 0.55, 0.6),
               fog_density=0.02, fog_start=0.0, sky=False,
               zenith_color=(0.16, 0.34, 0.78), sun_size=2.0, sun_glow=1.0,
               clouds=0.0, lens_flare=1.0, ambient_occlusion=1.0,
               global_illumination=1.0,
               fog_height=0.0, fog_falloff=0.0, fog_sun=0.0, god_rays=0.0,
               depth_of_field=0.0, focus_distance=0.0, focus_range=1.0,
               toon_bands=0, toon_softness=0.15, shadow_tint=(1, 1, 1),
               rim_light=0.0, painted_sky=False, outline=0.0,
               outline_color=(0.05, 0.04, 0.06), pixelate=0.0, palette=0,
               post=None, bloom=None, contrast=None, saturation=None,
               temperature=None, tint=None, lift=None, gamma=None, gain=None,
               vignette=None, grain=None, chromatic_aberration=None)
at.Environment.preset("neutral" | "daylight" | "dusk" | "night")
env.with_post(post=None, *, bloom=None, ...)   # same post keywords
at.Environment.post_presets()  # ["neutral", "bleached", "vivid", "film", "noir"]
at.Environment.style(name, base=None)   # "realistic", "semi-realistic", "botw", "a short hike", "nier"
env.with_style(name)
at.Environment.styles()        # the five names, in the editor's order
env.style_name                 # the style it is exactly, or "Custom"
```

The scene look. The first entity carrying one wins. It sets hemisphere
ambient (sky above, ground below, scaled by the sun's `ambient`), the
background clear colour (overriding `Game.clear_color`), exposure, tone
mapping (`"none"`, `"reinhard"`, `"aces"`, `"agx"`), and exponential
distance fog. `sky=True` draws a sky dome instead of the flat background:
a gradient from `background` (the horizon) to `zenith_color`, a sun disk
`sun_size` degrees wide where the scene's `DirectionalLight` shines from,
a halo (`sun_glow`), `clouds` cover from 0 to 1, and on `BEAUTIFUL` a lens
flare (`lens_flare` strength) when the camera looks toward the sun. Also
on `BEAUTIFUL`, `ambient_occlusion` (0 off, 1 default, up to 2) darkens
the ambient light in creases, corners and on the ground around objects,
and `global_illumination` (0 off, 1 default) adds the light the scene's
own surfaces bounce onto each other — gathered on screen, so only what
the camera sees bounces.
The non-neutral presets turn the sky on.

Height fog: with `fog_falloff` above 0 the fog has full density below
`fog_height` and thins by e every `1 / fog_falloff` metres above it, so it
lies in valleys. `fog_sun` (0..4) makes it glow toward the sun. On
`BEAUTIFUL`, `god_rays` (0..2) draws sun shafts blocked by geometry, and
`depth_of_field` (0..4) blurs what's nearer or farther than
`focus_distance` ± `focus_range` metres (`focus_distance=0` follows the
camera's target). The `"daylight"` and `"dusk"` presets turn on height fog
and god rays. See
[Atmosphere](guides/rendering-and-lights.md#atmosphere-height-fog-god-rays-depth-of-field-dust).

Post effects grade the finished frame on `MEDIUM` and up: `post` starts
from a named look, and the other post keywords change single fields on
top of it (unset ones keep the look's value, or the neutral default
without one). Fields are `bloom` (0..4, `HIGH` and up), `contrast`,
`saturation` (0..3), `temperature` and `tint` (-1..1), `lift`, `gamma` and
`gain` (RGB tuples), and `vignette`, `grain` and `chromatic_aberration`
(0..1). `with_post` returns a copy with the post effects changed and
everything else kept.

Styles: `Environment.style(name, base=None)` applies a whole look to
`base` (the default environment if omitted). It sets tone mapping,
exposure, the lens, the height fog's shape, shading, outlines, pixels
and post effects, and keeps the scene's colours, fog colour and density,
sky and clouds. `with_style` does the same to a copy, and `style_name`
reads back which style an environment is, or `"Custom"`. The style's own
fields: `toon_bands` (0..4 flat light steps, 0 = smooth) with
`toon_softness` (0..1); `shadow_tint`, the colour of shade (RGB, white =
none); `rim_light` (0..2); `painted_sky` (bool); and three screen effects
for `MEDIUM` and up: `outline` (pixels on a 720 px screen, 0 = none) in
`outline_color`, `pixelate` (pixel size on a 720 px screen, 0 = off) and
`palette` (dithered levels per channel, 0 = full colour). See
[Styles](guides/rendering-and-lights.md#styles-from-realistic-to-toon-and-pixel-art).

All arguments are readable as properties. Unknown tone mapping, preset,
look or style names raise `ValueError`. It's saved in scene files.
Guide: [Rendering & Lights](guides/rendering-and-lights.md#environment).

### Water

```python
at.Water(size=(20, 20), deep_color=(0.01, 0.07, 0.11),
         shallow_color=(0.1, 0.42, 0.44), clarity=2.5, wave_height=0.12,
         wave_length=5.0, wave_speed=1.0, wave_direction=30.0, foam=0.6,
         density=2.0, drag=1.0, endless=False, caustics=1.0, wind=0.0)
at.Water.preset("pond" | "lake" | "ocean" | "sea" | "default")
```

A rectangle of animated water on the entity's local XZ plane, `size`
metres wide, centred on its `Transform`. Waves are Gerstner waves
(`wave_height` crest to rest, `wave_length` of the main wave, travelling
toward `wave_direction` degrees around +Y). Every quality preset draws it;
`BEAUTIFUL` adds refraction of what's underneath, depth-based absorption
(`clarity` is how many metres you can see down) and shoreline `foam`.
`endless=True` (on the ocean and sea presets) continues the surface,
flat and calm, out to the horizon; waves, foam and physics stay within
`size`. `caustics` (0 to 2) is the strength of the light the waves focus on
what's under them (Medium and up). `wind` (0 to 1) blows spray off the
crests from 0.5 up (the Environment's `wind` too, whichever is stronger). With the camera under the surface the view fogs
blue-green and the sound is muffled. It's also a volume of water for physics. Dynamic bodies in it float by
buoyancy (`density` against their colliders' density, which defaults to
1.0, so a default box floats half under) and are slowed by `drag`.
All arguments are readable as properties, and it's saved in scene files.
Guides: [Rendering & Lights](guides/rendering-and-lights.md#water),
[Physics](guides/physics.md#water).

### Terrain

```python
at.Terrain(size=64.0, resolution=129, layers=None, roughness=0.9, collide=True)
t.shape(lambda x, z: height) -> Terrain       # every height from a function
t.sculpt(tool, (x, z), radius=4.0, amount=1.0, height=None) -> Terrain
t.paint(layer, (x, z), radius=4.0, strength=1.0) -> Terrain
t.auto_paint(water_level=0.0, beach=1.5, cliff=38.0) -> Terrain
t.load_heightmap(path, low=0.0, high=10.0) -> Terrain
t.with_resolution(resolution) -> Terrain     # resampled, same shape
t.height_at(x, z) -> float
t.normal_at(x, z) -> (x, y, z)
t.weights_at(x, z) -> (grass, rock, sand, dirt)
t.size, t.resolution, t.spacing, t.heights, t.height_range, t.layers,
t.roughness, t.collide

at.TerrainLayer(color=(1, 1, 1), texture="", tile=4.0)
```

Heightmap ground over a square `size` metres a side, centred on the
entity, with `resolution` heights a side (3 to 1025). Positions are
`(x, z)` in the entity's space. `sculpt` tools: `"raise"` and `"lower"`
(by `amount` metres at the centre), `"smooth"` (`amount` 0..1),
`"flatten"` (toward `height`, by default the ground's height at the
centre) and `"noise"`. `layer` is 0..3 or `"grass"`, `"rock"`, `"sand"`,
`"dirt"`. `auto_paint` puts sand up to `beach` metres above
`water_level`, rock on slopes steeper than `cliff` degrees, dirt just
below that and grass elsewhere. Every method returns a changed copy.
With `collide` it's a fixed heightfield collider: bodies, characters and
ray casts meet it. `Grass` and `Scatter` over it stand on it. Saved in
scene files as two base64 PNGs.
Guide: [Terrain](oberon/terrain.md#from-python).

### Block

```python
at.Block(kind="box", size=None, *, steps=6, sides=16, thickness=0.5,
         subtract=False, collider=True, tile=1.0, world_uv=True, faces=None)
b.with_face(side, face) -> Block              # a copy with that side's look
b.face(side) -> BlockFace
b.triangle_count() -> int                     # its own shape, before cuts
b.kind, b.size, b.steps, b.sides, b.thickness, b.subtract, b.collider,
b.tile, b.world_uv, b.faces                   # faces: only the sides with a look

at.BlockFace(material="", offset=(0.0, 0.0), scale=1.0)
```

A blockout shape filling the `size` box centred on its entity: `"box"`,
`"wedge"` (a ramp, high at the back, −Z), `"stairs"` (climbing toward −Z,
`steps` 1..64), `"cylinder"` (`sides` 3..64) or `"arch"` (an opening
along Z, `sides` 4..64 round its top, walls `thickness` metres). Without
`size` each shape has its own default. It draws with the entity's
`MeshRenderer` colour and material (blockout grey without one) and
collides as static scenery with its exact shape, unless `collider=False`
or the entity has its own `Collider3D`. A `subtract=True` block draws
nothing and doesn't collide: it cuts its shape out of every block it
overlaps (doors, windows). Textures repeat every `tile` metres, placed
in the world with `world_uv` so they line up across blocks. `faces`
maps sides (`"right"`, `"left"`, `"top"`, `"bottom"`, `"front"`,
`"back"`) to a `BlockFace`: its own material file, an `offset` in
repeats and a `scale`. A face's side is the axis its surface faces most
(slopes up to 45° are tops). Blocks are baked to triangles when the
scene loads or the entity spawns. Scene files keep the settings only.
Bad settings raise `ValueError`.
Guide: [Blockout](oberon/blockout.md).

### Grass

```python
at.Grass(area=(0, 0), density=60.0, height=0.6, height_variation=0.45,
         width=0.07, base_color=(...), tip_color=(...), color_variation=0.3,
         draw_distance=60.0, seed=0, follow_terrain=True)
grass.paint(position, radius=2.0, normal=(0, 1, 0), strength=1.0) -> Grass
grass.erase(position, radius=2.0, strength=1.0) -> Grass
grass.blade_count() -> int
grass.strokes  # how many brush strokes
```

A field of blades over `area` (metres along the entity's X and Z,
centred on it) plus brush strokes in the entity's space. `paint` and
`erase` return changed copies. The blades sway in the Environment's
`wind`, bend away from characters and moving bodies, and thin out toward
`draw_distance`. With `follow_terrain` (the default) blades stand on a
`Terrain` under them. Saved in scene files with its strokes.
Guide: [Grass & Foliage](guides/grass-and-foliage.md).

### Scatter

```python
at.Scatter(area=(0, 0), density=0.2, scale=(0.7, 1.3), align=0.3, seed=0,
           follow_terrain=True)
scatter.paint(...) / scatter.erase(...)  # as Grass
scatter.count() -> int
```

Draws the entity's `MeshRenderer` at many spots on the ground instead of
once (rocks, flowers, trees), each copy turned and sized at random
between `scale`'s ends and tilted toward the slope by `align`. Copies
aren't solid. Guide: [Grass & Foliage](guides/grass-and-foliage.md#scatter).

### PrefabBrush

```python
at.PrefabBrush(palette=None, *, density=0.25, spacing=1.5, turn=360.0,
               scale=(0.8, 1.2), align=0.0, offset=0.0, max_slope=90.0)
brush.palette   # [(path, weight), ...]
brush.density, brush.spacing, brush.turn, brush.scale, brush.align,
brush.offset, brush.max_slope
```

The settings of an Oberon Prefab Brush on a group entity. `palette` items
are a `.prefab` path (weight 1) or a `(path, weight)` pair, and
backslashes become `/`. Copies are painted at `density` per square metre,
at least `spacing` metres apart, turned up to `turn` degrees about up,
sized `scale` (min, max) times the prefab, tilted with the surface by
`align` (0..1), lifted `offset` metres, and only on ground up to
`max_slope` degrees. Painted copies are linked prefab instances with an
`Attach` to the group (no bone), so they move with it. A bad palette item
raises `TypeError`; empty paths, weights ≤ 0 and out-of-range settings
raise `ValueError`.
Guide: [Prefab brush](oberon/prefab-brush.md).

### SnapPoint

```python
at.SnapPoint(kind="")
point.kind              # "door", "wall", … ("" joins anything)
point.joins(other)      # True when the kinds match (ignoring case) or either is ""
```

A spot on a modular kit piece where other pieces join, such as a wall's
end or a doorway's edge. Put it on an entity attached to the piece (no
bone) so it rides on it, and save the piece as a prefab: the prefab keeps
its riders. In Oberon, a dragged piece snaps so its point meets the
closest compatible point within half a metre. `kind` is trimmed. A
running game ignores snap points.

```python
end = (at.Entity("Wall End")
       .add(at.Transform(position=(2.0, -1.5, 0.0)))
       .add(at.SnapPoint("wall"))
       .add(at.Attach("Wall")))
```

Guide: [Modular snapping](oberon/modular-snapping.md).

### ParticleEmitter

```python
at.ParticleEmitter(**fields)                 # any field below by keyword
at.ParticleEmitter.preset("fire" | "smoke" | "sparks" | "dust" | "splash" | "magic" | "motes"
                          | "embers" | "fireworks" | "starburst" | "debris" | "swirl"
                          | "waterfall" | "spell", **fields)
at.ParticleEmitter.presets() -> list[str]
at.ParticleEmitter.load("effects/glint.particles", **fields)  # an effect file
at.ParticleEmitter.effect(name, **fields)    # a preset name or a .particles file
emitter.save("effects/glint.particles")     # write an effect file
emitter.replace(**fields) -> ParticleEmitter # a changed copy
emitter.preset_name                          # "fire" … or None once changed
```

Fields (all readable as properties): `emitting`, `rate`, `burst`,
`duration`, `one_shot`, `max_particles`, `lifetime` (min, max),
`shape` (`"point"`, `"sphere"`, `"box"`, `"cone"`), `shape_size`,
`cone_angle`, `speed` (min, max), `gravity`, `drag`, `size` (birth, death),
`size_spread`, `color`, `color_end` (RGBA, over 1 glows), `fade_in`,
`fade_out`, `spin`, `stretch`, `blend` (`"alpha"`, `"additive"`), `lit`,
`soft`, `sprite` (`"dot"`, `"spark"`, `"star"`, `"flame"`, `"puff"`),
`texture`, `sheet` (columns, rows), `world_space`, `follow_camera` (fill a box of `shape_size` around the camera, wrapping particles round as it moves).

Over life: `size_curve`, `opacity_curve` and `speed_curve` (lists of
`(time, value)` keys, time 0..1), `gradient` (`(time, (r, g, b, a))` keys),
`sheet_fps`, `sheet_random`. Forces: `wind`, `turbulence`,
`turbulence_scale`, `vortex`, `attract`. Collisions: `collision`
(`"none"`, `"bounce"`, `"die"`, `"stick"`), `bounce`, `friction`, `floor`
(world Y or `None`). `sub_emitters`: a list of dicts with `on`
(`"birth"`, `"death"`, `"collision"`), `effect` (a preset or a
`.particles` file), `count`, `chance` and `align`. Trails and meshes:
`trail`, `trail_width`, `ribbon`, `mesh` (`"cube"`, `"sphere"` or a model
file). Light: `lights`, `light_intensity`, `light_range`. Big effects:
`simulation` (`"auto"`, `"cpu"`, `"gpu"`: where its particles move; Auto
uses the GPU from 2,048 `max_particles`), `lod_distance` (m; fewer
particles past it) and `cull_distance` (m; none past it).

Pairs also take one number for both, and colours take RGB or RGBA. A bad name raises `KeyError`. A bad value raises `ValueError`. Saved in scene
files. Guide: [Rendering & Lights](guides/rendering-and-lights.md#particles).

### Animation

```python
at.Animation(clip="", speed=1.0, looping=True, play_on_start=True, root_motion=False,
             graph="", foot_ik=False, clip_files=[])
```

Plays a clip of the entity's animated model (a glTF with a skeleton or
animated nodes on its `MeshRenderer.model`). `clip` is the clip played on
start; `""` shows the rest pose. `speed` is the playback rate (negative plays
backwards). A clip with `looping=False` plays once and holds its last frame.
`root_motion=True` lets the clip's travel across the ground move the entity
(through its Character Controller if it has one) instead of sliding the
model away from it. All five are readable properties. Saved in scene files. While the game runs,
`view.animation` controls it (below). Guide:
[Models → Animation](oberon/models.md#animation).

Spring bones (hair, skirts and tails that swing on their own) aren't a
component: they're set up in the model's import settings
(`<model>.import.ron`), so every entity showing the model gets them.
`view.animation.springs` says whether it has any, and
`view.animation.reset_springs()` puts them back at rest. Guide:
[Models → Spring bones](oberon/models.md#spring-bones).

Clips can also come from other glTF files made for the same skeleton,
listed under `clips` in the model's import settings. A file with one clip
names it after the file (`anims/Run Fast.glb` gives `"Run Fast"`); a file with
several gives `"file:Clip"` (`"sword:Slash"`). They're in `anim.clips` and play
like the model's own. Guide:
[Models → Clips from other files](oberon/models.md#clips-from-other-files).

Animation events are named moments in clips, set under `events` in the
import settings (`(clip: "Run", time: 0.18, name: "footstep")`). A clip
played once also fires `"end"`. `view.animation.recent_events` lists the
latest as `(seq, clip, name)`, with `seq` counting up per entity. Behaviour
scripts get them as `on_animation_event` calls and channel messages
(below). Guide: [Models → Animation events](oberon/models.md#animation-events).

`foot_ik=True` plants each foot on what's under it (slopes, stairs). It
stands on colliders while the game runs, and on meshes in a game without
physics.

`clip_files` lists keyframe clips (`.clip.ron`) that play beside the
model's clips, by their file names (`anims/door_open.clip.ron` plays as
`"door_open"`). They animate properties by path, so an entity without a
model can have an Animation with only clip files. A clip file named like a
model clip replaces it. Guide: [Keyframe clips](oberon/keyframe-clips.md).

```python
at.Clip(length=0.0, looping=True)
clip.key(prop, time, value, ease="linear", target="")   # returns the clip
clip.event(time, name)                                  # returns the clip
clip.save(path)        # a .clip.ron file;  at.Clip.load(path) reads one
clip.sample(prop, time, target="")   # the value played then, or None
clip.keys(prop, target="")           # [(time, value, ease)]
clip.tracks, clip.events, clip.length, clip.looping, clip.duration
clip.problems()        # what `automata check` would say; [] when fine
clip.to_ron(); at.Clip.eases()
```

A keyframe clip. `prop` is a property path: `transform.position` /
`rotation` (degrees) / `scale`, `mesh_visual.color` / `emissive`,
`point_light.*` and `spot_light.*` (`color`, `intensity`, `range`),
`directional_light.color` / `ambient`, `camera.position` / `target` /
`fov`, `audio_source.volume`, `hit_volume.active`, `attributes.<name>`, or `material.p0` /
`p1` (and their `.x` … `.w`). `value` is a number, `True`/`False`,
`(x, y, z)` or `(r, g, b, a)`. A path that can't be keyed or an unknown ease
raises `ValueError`, and a value of the wrong kind raises `TypeError`. A key
at a time that's already keyed replaces the old key. `ease` is how the
value travels to the next key: `"linear"`, `"step"`, `"smooth"` or any
`ctx.tween` curve. `looping=False` makes the clip play once and hold, whatever
the Animation says. `target` names another entity (a descendant first, then
any entity), and empty means the entity playing the clip.

```python
at.Attach(to, bone="")
```

Makes the entity follow `bone` of the entity named `to` (no bone: that
entity's origin). Its `Transform` becomes its offset in the bone's space,
and it keeps its own size. `to` and `bone` are readable. Saved in scene
files. Guide: [Attachments & IK](oberon/attachments-and-ik.md).

### Navigation

```text
at.Navigation(file="", agent_radius=0.35, agent_height=1.8, max_climb=0.4,
              max_slope=45.0, jump_distance=2.5, jump_height=1.2,
              drop_height=3.0, cell_size=0.2, min_area=0.5)
at.NavAgent(speed=3.5, acceleration=12.0, radius=0.4, hover=0.0,
            stop_distance=0.1, avoid=True, turn=True)
at.NavLink(to, two_way=True)
```

`Navigation` (one per scene) says how the navigation mesh is baked from
the static colliders and, in `file`, where it was saved (relative to the
scene; empty: baked when the game starts). `NavAgent` makes an entity walk
the mesh by itself: a character through its controller, anything else
`hover` metres above the mesh. `NavLink` is a hand-placed jump from this
entity to the one named `to`. All are saved in scene files and readable.
Guide: [Navigation](oberon/navigation.md).

```text
ctx.physics.nav_ready -> bool
ctx.physics.nav_path(start, end, partial=False) -> [(x, y, z, is_link)] | None
ctx.physics.nav_nearest(point, max_distance=5.0) -> (x, y, z) | None
view.nav_state           # dict | None: the agent's speed, target, path, ...
view.nav_edit(go=..., speed=..., stop_distance=..., hover=...)
```

Scripts use the friendlier `entity.nav` and `ctx.nav` (below).

### Ragdoll

```text
at.Ragdoll(active=False, mass=70.0, stiffness=0.0, blend_time=0.5)
r.active, r.mass, r.stiffness, r.blend_time
```

Lets an entity with an animated model go limp: capsules and limited
joints are built from its skeleton, and physics moves every bone. `mass`
(kg, 1 to 10000) is shared out by the capsules' sizes. `stiffness` (0 to 1)
is how hard the joints hold the pose it went limp in. `blend_time`
(seconds, 0 to 10) is how long the animation takes to take over again.
`active=True` starts it limp. Saved in scene files.
Guide: [Ragdolls](oberon/ragdolls.md).

```text
view.ragdoll_state        # dict | None: on, mass, stiff, blend, limp, w, rest, hips
view.ragdoll_edit(on=..., mass=..., stiffness=..., blend_time=...,
                  push=((x, y, z), bone_or_None))
```

Scripts use the friendlier `entity.ragdoll`: `.on(push=None, bone=None)`,
`.off()`, `.push(impulse, bone=None)`, `.limp`, `.resting`, `.blending`,
`.weight`, `.hips`, and settable `.active`, `.mass`, `.stiffness`,
`.blend_time`.

### Physics components

```text
at.RigidBody(body_type="dynamic", *, gravity_scale=1.0,
             linear_damping=0.0, angular_damping=0.0, enabled=True,
             lock_position="", lock_rotation="", fast=False, max_speed=0.0)
at.RigidBody.dynamic() / .fixed() / .kinematic_velocity() / .kinematic_position()
body.body_type
# lock_position / lock_rotation: axis letters ("z", "xy") or (bool, bool, bool);
#   getters return letters. In 2D only lock_rotation="z" turns anything off.
# fast: continuous collision against moving things (fixed ones always).
# max_speed: units a second, 0 = no cap (ValueError if negative).
# See guides/physics.md#body-settings.

at.Collider3D.cuboid(x, y, z)      # full sizes, scaled with the entity
at.Collider3D.ball(radius)
at.Collider3D.capsule(half_height, radius)
at.Collider3D.mesh(model)          # a model's triangles (static scenery)
at.Collider3D.convex_hull(model)   # a model's convex hull (moving bodies)
# modifiers chain: .sensor(bool) .density(d) .friction(f) .restitution(r)
#                  .offset(x, y, z)   shape centre relative to the entity
#                  .layer(name)       collision layer ("" / "Default": Default)
#                  .collides_with(["World", ...] | None)  only touch these layers

#                  .one_way(direction=(0, 1, 0) | None)  solid from that side only
at.Collider2D.cuboid(x, y) / .ball(radius) / .capsule(half_height, radius)
at.Collider2D.polygon(points)                  # solid, 3..256 points; concave is split
at.Collider2D.segment(a, b)                    # one line
at.Collider2D.polyline(points, closed=False)   # lines through 2..256 points (hollow)
at.Collider2D.outline(image, size=(1, 1), *, columns=1, rows=1, frame=0,
                      flip_x=False, flip_y=False, alpha=0.5, tolerance=1.0)
# same modifiers (.offset(x, y), .one_way((0, 1)))
# collider.shape -> "Box" | "Circle" | "Capsule" | "Polygon" | "Segment" | "Polyline"
# collider.points -> [(x, y), ...] | None     collider.closed -> bool
# collider.one_way_direction -> list | None. See guides/physics.md#one-way-platforms
# and guides/physics.md#2d-shapes.
# Both kinds: .surface_speed((x, y[, z])) carries what touches it (a conveyor,
# m/s in the collider's axes); collider.conveyor_speed reads it back.

at.ForceZone.directional(direction=(0, 1, 0), strength=10.0, *, falloff="none",
                         enabled=True)    # steady push (m/s²): wind, currents
at.ForceZone.radial(strength=10.0, *, falloff="none", enabled=True)
                                          # pull to the centre; negative: away
at.ForceZone.impulse(direction=(0, 1, 0), strength=10.0, *, falloff="none",
                     enabled=True)        # launch (m/s) on entering: jump pads
# Pushes what's inside the trigger collider on the same entity; its layers
# choose what. direction: 2 or 3 numbers, local axes (ValueError if zero).
# falloff: "none" | "linear" | "smooth". Getters: kind, direction, strength,
# falloff, enabled. See guides/physics.md#moving-platforms-conveyors-and-force-zones.

at.HitVolume.sphere(radius=0.3, **opts)    # a shape that reports what it touches
at.HitVolume.box(size=(1, 1, 1), **opts)   #   while it's active (size: 2 or 3 numbers)
at.HitVolume.capsule(half_height=0.5, radius=0.1, **opts)   # along local Y
# opts (keyword only): name="", offset=None, active=False, on_event="",
# off_event="", layer="", collides_with=None, sensors=False. Each thing it
# touches is reported once per activation to on_hit(entity, ctx, hit); fast
# moves are swept. A size not above 0 raises ValueError. Getters: shape,
# size, name, offset, active, on_event, off_event, layer, collides_with,
# sensors. Saved as hit_volume in scene files. See guides/physics.md#hit-volumes.

at.Projectile(speed=20.0, *, radius=0.05, gravity=0.0, drag=0.0, lifetime=5.0,
              range=0.0, homing=0.0, on_contact="vanish", bounces=3,
              restitution=0.6, align=True, push=0.0, name="", layer="",
              collides_with=None, sensors=False)
# On a prefab's first entity: how shots fired from it fly (swept each step,
# so they never pass through thin walls). on_contact: "vanish" | "stop" |
# "stick" | "bounce". Settings out of range raise ValueError (lifetime above
# 0 and at most 600). Getters for each. Saved as projectile in scene and
# prefab files. See guides/physics.md#projectiles.

at.Wheel(position=(0, 0, 0), radius=0.35, *, suspension=0.3, travel=0.2,
         stiffness=40.0, damping=4.0, grip=2.0, steers=False, drives=True,
         node="")            # one wheel of a 3D Vehicle; position: chassis axes
at.Vehicle(wheels=[], *, acceleration=12.0, braking=25.0, top_speed=20.0,
           reverse_speed=6.0, steer_angle=30.0, grip=30.0, wheelbase=2.0,
           controls=True)    # drives the dynamic body like a car
at.Vehicle.four_wheels(track=1.6, length=2.6, drop=0.3, radius=0.35, **settings)
# Front pair (toward -Z) steers, rear pair drives; nodes wheel_fl/fr/rl/rr.
# 2D cars need no wheels (grip, wheelbase). Negative or non-finite numbers
# raise ValueError. Getters for every setting. Saved as vehicle in scene
# files. See guides/physics.md#vehicles.

at.CharacterController(mode="normal", max_slope_climb_angle=0.7853982,
                       min_slope_slide_angle=0.5235988, autostep=None,
                       snap_to_ground=None, offset=0.05, slide=True)

at.CharacterVelocity(velocity=(0, 0, 0))   # .velocity get/set

at.Joint(kind="hinge", *, connected=None, anchor=(0, 0, 0),
         connected_anchor=None, axis=(0, 1, 0), limits=None, length=0.0,
         stiffness=30.0, damping=2.0, motor=None, collide_connected=False,
         break_force=0.0, enabled=True)
at.Joint.hinge(axis=(0, 1, 0), **opts) / .ball(**opts) / .slider(axis=(1, 0, 0), **opts)
at.Joint.fixed(**opts) / .rope(length=0.0, **opts)
at.Joint.spring(length=0.0, stiffness=30.0, damping=2.0, **opts)
joint.replace(**opts)              # a copy with some options changed
# connected: an entity name, None = the world. anchor: local to this entity.
# limits: radians (hinge, ball) or metres (slider). length 0 = starting distance.
# break_force: newtons, 0 = never. An unknown option raises TypeError.

at.JointMotor(speed=0.0, *, target=None, stiffness=400.0, damping=80.0,
              max_force=0.0)       # target set: pull to it; else turn at speed

at.PhysicsSettings(rate=60, smooth=True, layers=[], ignore=[])
                                   # one per scene (an entity "Physics")
# rate: physics steps per second, 10 to 240 (ValueError outside); 30 is
#       cheaper, 120 steadier. Game speed is the same at any rate.
# smooth: draw bodies and characters between steps (smooth on 120/144 Hz
#       screens, one step of delay). Getters: rate, smooth, timestep.
# layers: up to 15 collision layer names after "Default" (ValueError for
#       Default, duplicates, more than 15 or names over 32 characters).
# ignore: pairs of layers that pass through each other, e.g.
#       [("Bullets", "Bullets")]. Getters: layers, ignore; .collides(a, b).
#       Saved as physics_settings in scene files.
# Tilemap(..., collision_layer="") and Terrain(..., collision_layer="") put
# their colliders on a layer. See guides/physics.md#collision-layers.

view.zone_state -> dict | None     # {"kind", "dir", "str", "fall", "on"}
view.zone_edit(on=, strength=, direction=)   # applied after the callback
view.vehicle_state -> dict | None  # {"t", "s", "b", "ctl", "n", "speed", "gnd",
                                   #  "steering", "wheels": [{"on", "spin", "steer", "susp"}]}
view.vehicle_edit(throttle=, steer=, brake=, controls=)   # an input turns controls off
view.hit_volume_state -> dict | None   # {"name", "shape", "on", "n", "own",
                                       #  "hits": [[seq, other id, point, direction, volume]]}
view.hit_volume_edit(active=None, restart=False)   # applied after the callback
ctx.physics.zone_force(entity) / ctx.physics2d.zone_force(entity) -> (x, y, z)
ctx.physics.launch(entity) -> (x, y, z) | None   # a jump pad's, this frame
ctx.physics.ground(entity) -> int | None         # id of what it stands on

view.joint -> JointRef | None      # kind, component, value, angle, attached,
                                   # broken, force (N); settable: connected,
                                   # enabled, motor_speed, motor_target,
                                   # limits, break_force
```

## FrameContext (`ctx`)

Passed to every update callback. Reads are start-of-frame snapshots
(reading an entity you just wrote returns your pending write); writes apply
after the callback.

| Member | Contents |
|---|---|
| `ctx.time` | `FrameTime`: `delta` (real s), `game_delta` (s after the time scale and freezes), `elapsed` (s), `frame` (1-based); settable `scale`, `freeze(seconds)`, `unfreeze()`, `frozen_for` ([Time control](oberon/scripting.md#time-control)) |
| `ctx.input` | `Input` snapshot (below) |
| `ctx.scene` | `SceneView` (below) |
| `ctx.events` | `Events`: `send(name, payload=None)`, `read(name) -> list` |
| `ctx.resources` | `Resources`: `set/get/remove/clear/names`, `in`, `len` |
| `ctx.physics` | 3D physics queries (below) |
| `ctx.physics2d` | 2D physics queries |
| `ctx.audio` | `Audio`: play and control sounds (below) |
| `ctx.video` | `Video`: control entities' Video Players (below) |
| `ctx.run` | `RunControl`: the engine's side of [replays](guides/physics.md#replays) (below) |
| `ctx.quit()` | ends the loop |

### SceneView / EntityView

```text
ctx.scene.entity_count
ctx.scene.names() -> list[str]
ctx.scene.find(name) -> EntityView | None
ctx.scene["name"]                    # KeyError when missing
for view in ctx.scene: ...
ctx.scene.spawn(entity_or_prefab, position=None, rotation=None, scale=None,
                name=None, attributes=None) -> int
                                     # appears next frame; returns a ticket
ctx.scene.spawned[ticket]            # next frame: the id of the root it made
ctx.scene.despawn(id)
ctx.scene.load(scene)                # switch levels; the next frame sees only `scene`
ctx.scene.burst(effect, position, direction=None, count=None)
                                     # a one-off particle effect (a preset name, a
                                     # .particles file or a ParticleEmitter) that
                                     # cleans up after itself
ctx.scene.burst_emitter(id, count)   # extra particles from an entity's own emitter
```

```text
view.id                  # stable while alive
view.name
view.transform           # TransformRef; assign a Transform to replace
view.transform.position / .rotation_euler / .scale    # get/set
view.transform.set(transform); view.transform.copy()
view.character_velocity  # (vx, vy, vz) | None; assign to drive characters
view.camera_3d           # Camera3D copy | None; assign to move the camera
view.animation           # AnimationRef | None (entities with an Animation and an animated model)
view.attach(to, bone="", offset=None)   # follow a bone from next frame (offset: Transform)
view.detach()            # stop following, staying put
view.attached_to         # (name, bone) | None
view.despawn()           # queues removal (children too)
view.drop_through(seconds=0.3)  # fall through one-way platforms for a while
```

```text
anim.play(clip, loop=True, fade=0.0, speed=None, restart=False)
                         # blend to `clip` over `fade` seconds; KeyError for an unknown clip.
                         # Asking for the clip that's playing keeps it going (unless restart)
anim.stop(fade=0.0)      # blend back to the rest pose
anim.clip                # the clip playing (or held), or None
anim.time                # seconds into the clip; assign to jump
anim.duration            # the clip's length; anim.length("Jump") for any clip
anim.playing             # False once a one-shot ends or after stop()
anim.speed               # get/set; anim.looping
anim.clips               # every clip in the model, in file order, then borrowed ones
anim.look_at(target, weight=1.0)        # turn the head: a name, an EntityView or (x, y, z);
                                        # None eases back
anim.reach(bone, target, weight=1.0)    # bend the limb ending at `bone` to reach target
anim.foot_ik             # get/set: feet on the ground
anim.looking; anim.reaching             # whether looking; the bones reaching
```

Reads show the start of the frame. `play`, `stop` and setting `time` or
`speed` apply after your update.

### Input

```python
ctx.input.pressed(key) / just_pressed(key) / just_released(key)
ctx.input.mouse_pressed(btn) / mouse_just_pressed(btn) / mouse_just_released(btn)
ctx.input.cursor        # (x, y) | None
ctx.input.scroll        # (dx, dy)
ctx.input.modifiers     # .shift .ctrl .alt .super_key
ctx.input.gamepads      # Gamepads (below)
ctx.input.touches       # [Touch]: fingers, oldest first (below)
```

`Touch`: `finger` (0 for the first; kept while down), `position`, `start`
(pixels), `moved`, `just_started`, `just_ended`, `primary` (the finger
driving the left mouse button). Without a touch screen the held left mouse
button is finger 0.

`Gamepads`: `ids()`, `get(id)`, `primary()`, `any_connected()`,
`pressed(id, button)`, `pressed_any(button)`, `axis(id, axis)`,
`axis_any(axis)`, `events`, `len`, iteration.
`Gamepad`: `id`, `name`, `pressed(button)`, `axis(axis)`,
`left_stick()`, `right_stick()`.
`GamepadEvent`: `kind` ("connected"/"disconnected"/"button"/"axis"),
`id`, `name`, `button`, `pressed`, `axis`, `value`.

### Physics (ctx.physics)

```text
ctx.physics.grounded(entity) -> bool
ctx.physics.velocity(entity) -> Vec3
ctx.physics.set_velocity(entity, (vx, vy, vz))
ctx.physics.apply_impulse(entity, (ix, iy, iz))
ctx.physics.apply_force(entity, (fx, fy, fz))
ctx.physics.gravity() -> Vec3
ctx.physics.set_gravity((gx, gy, gz))
ctx.physics.body_count() -> int
ctx.physics.raycast(origin, direction, max_distance=1000.0, exclude=None,
                    layers=None, at=None) -> (entity_id, point, normal, distance) | None
                    # at: a player id; on a network game's server, network objects
                    # are where that player saw them (lag compensation)
key = ctx.physics.cast_ray(origin, direction, max_distance=1000.0, exclude=None,
                           layers=None)   # layers: collision layer names to see
ctx.physics.ray_result(key) -> (entity_id, point, normal, distance) | None
ctx.physics.water_height(x, z) -> float | None   # surface height, waves included
ctx.physics.splash((x, y, z), strength=1.0)      # rings and foam, from the next step
ctx.physics.cast_shape(shape, size, origin, direction, max_distance=1000.0,
                       exclude=None, layers=None, rotation=(0, 0, 0))
    -> (entity_id, point, normal, distance) | None
    # shape: "sphere" [r], "box" [hx, hy, hz] (XYZ Euler rotation, radians),
    #        "circle" [r] or "box2d" [hx, hy] (rotation's Z) -- half sizes
ctx.physics.overlap(shape, size, center, exclude=None, layers=None,
                    rotation=(0, 0, 0)) -> [entity_id, ...]   # nearest first
ctx.physics.point((x, y, z), exclude=None, layers=None) -> [entity_id, ...]
ctx.physics.debug = True   # Show Colliders: outlines over every frame
ctx.physics.step -> int     # physics steps taken (a restore rewinds it)
ctx.physics.hash() -> str   # both worlds' fingerprint, 16 hex digits
snap = ctx.physics.snapshot()   # saves both worlds where this frame's changes land
snap.step -> int | None         # the step it holds (None until the frame ends)
ctx.physics.restore(snap)       # rewinds both worlds (this frame's changes apply on top)
automata.determinism_check(steps=600) -> str   # the cross-platform check's hash
```

See [Deterministic physics and snapshots](guides/physics.md#deterministic-physics-and-snapshots).

### Run control (ctx.run)

What a runner needs to record and replay a run exactly
([Replays](guides/physics.md#replays)):

```text
ctx.run.delta_ns -> int        # this frame's time step, exactly (ctx.time.delta is it in seconds)
ctx.run.drive -> (throttle, steer, brake) | None   # the controls vehicles were driven with
ctx.run.windowed -> bool       # a window (live input) or headless
ctx.run.skipped -> bool        # whether the last frame skipped a skippable video
ctx.run.feed(delta_ns=None, drive=None, feed_drive=False)
    # the next frame's time step (None: the clock's); with feed_drive, the
    # controls that drive the vehicles (None: none) instead of the keyboard
ctx.run.skip_video(skip)       # whether a skippable video is skipped (None: the input decides)
ctx.run.restart()              # once this frame ends: the simulation starts over
                               # (load the scene again in the same frame)
```

`ctx.physics2d`: `apply_impulse(entity, (x, y))`, `grounded(entity)`,
`body_count()`. Entities are `EntityView`s or integer ids.

### Audio (ctx.audio)

Plays and controls sounds. Unlike scene/physics writes, audio operations apply
**immediately** and queries observe live state — including within the frame
that issued them. `play` returns an integer sound id used by the other
methods. Volume is a linear amplitude (`1.0` = full, `0.0` = silent).

```python
sid = ctx.audio.play("assets/jump.wav")          # -> sound id (int)
ctx.audio.play("assets/music.ogg", volume=0.6, loop_=True)
ctx.audio.play("assets/beep.wav", playback_rate=1.5, panning=-0.3)

ctx.audio.stop(sid, fade_out=0.2)                # fade out over 0.2 s, then stop
ctx.audio.stop_all(fade_out=0.0)                 # stop every sound
ctx.audio.pause(sid) / ctx.audio.resume(sid)
ctx.audio.seek_to(sid, 1.5)                      # seconds
ctx.audio.set_volume(sid, 0.8, fade=0.1)
ctx.audio.set_playback_rate(sid, 0.9)
ctx.audio.set_panning(sid, 0.5)                  # -1.0 left .. 1.0 right
ctx.audio.set_master_volume(0.7, fade=0.5)
ctx.audio.set_low_pass(800.0, fade=0.2)          # muffle everything (Hz)
ctx.audio.set_low_pass(None, fade=0.2)           # ... and clear it again

ctx.audio.is_playing(sid) -> bool
ctx.audio.position(sid) -> float | None          # seconds; None if unknown
ctx.audio.sound_count() -> int
ctx.audio.low_pass -> float | None               # the cutoff, or None if clear
ctx.audio.underwater -> bool                     # the camera's under water
```

### Video (ctx.video)

Entities' `VideoPlayer` components (see [Video](oberon/video.md)):

```python
at.VideoPlayer("videos/intro.webm", target="screen", play_on_start=False,
               looping=False, volume=1.0, skippable=True, fit="contain")
# target: "screen" | "mesh"; fit: "contain" | "cover" | "stretch"

ctx.video.play(e) / pause(e) / resume(e) / stop(e) / skip(e)
ctx.video.seek(e, 2.5)                           # seconds
ctx.video.playing(e) -> bool
ctx.video.state(e) -> dict | None                # playing, paused, finished, skipped, time, duration
ctx.video.covering -> bool                       # a full-screen video is on
```

`e` is an entity id or `EntityView`. Requests apply after the frame's
update. AV1 in WebM, MKV or IVF; a WebM's Vorbis sound track plays with it.

Supported formats: WAV, OGG/Vorbis, MP3, FLAC, PCM. A missing or undecodable
file raises `ValueError`; an unknown sound id raises `KeyError`.

**Backend:** the default build runs a *silent* backend — no audio device is
touched, no sound is produced, but playback positions and states still advance
deterministically, so headless runs and CI exercise identical code paths. Real
device output requires the `audio-cpal` build feature (`scripts/build.py`
enables it automatically when ALSA headers are present). If a device build
finds no output device, it falls back to silent rather than failing.

### Cutscenes (ctx.cutscene)

Cutscene files, the `CutscenePlayer` and `Hidden` components, and the one
playing (see [Cutscenes](oberon/cutscenes.md)):

```python
cut = (at.Cutscene(length=0.0)                   # 0: up to its last item
    .shot(time, eye=(0, 0, 0), target=(0, 0, -1), fov=60, through="", blend=0, ease="linear")
    .play(time, entity, clip="", state="", layer="", fade=0, speed=1, looping=False)
    .keyframes(clip, entity="", start=0)         # an at.Clip, inline
    .sound(time, sound, volume=1, pitch=1, fade_in=0, fade_out=0, duration=0, looping=False, keep=False)
    .video(time, entity, op="play")              # play | pause | resume | stop
    .show(time, entity).hide(time, entity)
    .event(time, name)                           # scripts hear cutscene:<name>
    .subtitle(time, text, duration)              # text or a string-table key
    .fade(time, (r, g, b, a), ease="linear")
    .weather(time, preset, fade=0)               # a weather cue (see Weather)
    .letterbox(time, amount, ease="linear")      # cinema bars, 0 to 1 of the way in
    .cutscene(start, file))                      # another cutscene, from start
cut.save("cutscenes/intro.cutscene.ron");  at.Cutscene.load(path)
cut.problems(); cut.fade_at(t); cut.subtitle_at(t); cut.weather_at(t, base=None)
cut.letterbox_at(t); cut.expanded(folder=None) -> (Cutscene, [problem])
cut.length; cut.duration; cut.tracks; cut.entities

at.CutscenePlayer("cutscenes/intro.cutscene.ron", play_on_start=False, skippable=True, hold_input=True)
at.Hidden()                                      # starts hidden; view.visible = True shows it

ctx.cutscene.play(path, skippable=True, hold_input=True)   # ValueError if it doesn't load
ctx.cutscene.skip() / stop()
ctx.cutscene.playing / path / time / length / skippable / holds_input
ctx.cutscene.fade -> (r, g, b, a) | None;  ctx.cutscene.subtitle -> str | None
ctx.cutscene.letterbox -> float                  # the bars, 0 to 1
ctx.cutscene.news -> [(seq, path, what)]         # started, <event>, skipped, stopped, finished
view.visible                                     # read; assign to show or hide
```

### Time control

```python
ctx.time.scale = 0.2            # slow motion from the next frame (0 to 20; 0 stops)
ctx.time.freeze(0.05)           # stop game time for 0.05 real seconds (hit-stop)
ctx.time.unfreeze(); ctx.time.frozen_for
ctx.time.game_delta             # this frame's game seconds; ctx.time.delta stays real
view.time_scale = 1.0           # its own pace for animation, sprites and particles
view.time_scale = None          # back on the world's clock
```

Game seconds drive physics, animation, sprites, particles, cutscenes and
weather; sound, video and drawing stay on real time.

Requests apply after the frame's update. The engine draws the letterbox
bars, fade and subtitle over the game. While a cutscene that holds input plays, the
built-in player and vehicle controls rest; Enter, Space, or a gamepad's
Start or A skips a skippable one.

### Projectiles (ctx.projectiles)

```python
ctx.projectiles.fire(prefab, position, velocity=None, direction=None,
                     owner=None, target=None, rotation=None)  # applied after the callback
ctx.projectiles.steer(shot, velocity=None, target=None, vanish=False, *, stop_homing=False)
ctx.projectiles.clear(prefab=None)
ctx.projectiles.count(prefab=None) -> int        # shots out as the frame began
ctx.projectiles.counts -> {prefab: int}
ctx.projectiles.hits -> list[ProjectileHit]      # since the last frame, each once
# ProjectileHit: projectile, owner, other (entity ids), point, normal,
# direction, velocity, name, seq, outcome ("flying" | "resting" | "stuck" | "parked")
```

`velocity` (m/s) sets how a shot leaves, else `direction` at its speed,
else the prefab's facing. `owner` is never struck; `target` is what a
homing shot turns towards; `rotation` is Euler radians. Finished shots
are hidden and reused. See [Physics → Projectiles](guides/physics.md#projectiles).

### Weather (ctx.weather)

The Environment's weather and fog volumes (see
[Weather](guides/rendering-and-lights.md#weather)):

```python
at.Environment(weather="rain")                   # a preset, or a dict of fields
env.with_weather("storm", wetness=0.5)           # a copy; None keeps the current
env.weather -> {field: value};  env.weather_preset -> str | None
at.Environment.weather_presets()                 # clear rain storm snow sandstorm fog windy
at.Environment.weather_fields()                  # rain snow dust wetness snow_cover wind gusts
                                                 # clouds haze haze_color fog_noise dim lightning
at.FogVolume(size=(10, 3, 10), density=0.15, color=(0.75, 0.78, 0.82), falloff=0.5, enabled=True)

ctx.weather.set(preset=None, fade=0.0, **fields) # no preset: over where it's heading
ctx.weather.clear(fade=0.0)
ctx.weather.current -> dict                      # + flash, gust
ctx.weather.target -> dict;  ctx.weather.preset -> str | None
ctx.weather.fade_left / fading / strikes

at.Weather(preset=None, **fields)                # or a dict / another Weather; immutable
w.rain, w.haze_color, ...;  w.preset -> str | None;  w.is_clear
w.replace(**fields);  w.lerp(other, t);  w.to_dict()
at.Weather.presets();  at.Weather.fields()
# taken by at.Environment(weather=...), env.with_weather(...), ctx.weather.set(...)

at.Cutscene().weather(time, preset, fade=0.0)    # a Weather track cue
cutscene.weather_at(time, base=None) -> dict | None  # base: preset / dict / Weather
# keyframe clips on the Environment key weather.<field> (e.g. "weather.rain")
```

Changes apply after the frame's update. A scene without an Environment
gets one.

### World streaming (ctx.world)

A world split into cells that load around the player (see
[Big Worlds](guides/world-streaming.md)):

```python
at.WorldFile(cell_size=128.0, cells=[], load_distance=0.0, unload_distance=0.0,
             far_distance=1000.0, spawn_budget_ms=2.0, folder="")
wf.save(path);  at.WorldFile.load(path);  wf.cells;  wf.load_distance / unload_distance
wf.cell_scene(world_path, (x, z)) -> str          # where a cell's scene file goes
wf.far_mesh(world_path, (x, z)) -> str            # its baked stand-in
wf.cell_at(point) -> (x, z);  wf.cell_bounds(c);  wf.cell_centre(c)
at.WorldStreamer(file, focus="")                  # on one entity of the main scene
at.bake_world(path, force=False) -> {"written", "up_to_date", "problems"}

ctx.world.active / file / cell_size / loaded / just_loaded / just_unloaded
ctx.world.ready / pending / stand_ins / focus
ctx.world.focus_on(entity | (x, y, z) | None)     # from the next frame
# behaviour scripts:
ctx.world.cell_at(point);  ctx.world.is_loaded(cell)
ctx.world.save(key="world")                       # memory into ctx.save[key], next frame
ctx.world.load(key="world") -> bool;  ctx.world.forget()
# at.Game callbacks:
ctx.world.request_save();  ctx.world.memory() -> {file: text} | None  # the next frame
ctx.world.load(memory);  ctx.world.forget()
```

## Input mapping

```text
controls = at.ActionMap()
controls.bind(action, binding)        # stacks
controls.bind_axis(name, axis)        # stacks; values sum, clamp -1..1
controls.rebind(action, bindings)     # replace
controls.unbind(action)  /  controls.unbind_axis(name)
controls.bindings(action)  /  controls.actions()  /  controls.axis_names()
controls.pressed(action, ctx.input)
controls.just_pressed(action, ctx.input)
controls.axis(name, ctx.input) -> float
controls.axis_pair(x, y, ctx.input) -> (float, float)
action in controls  /  len(controls)
```

```text
at.Binding.key(key) / .mouse(button) / .gamepad_button(button)
at.Binding.gamepad_axis_positive(axis) / .gamepad_axis_negative(axis)
at.AxisBinding.key_pair(neg_key, pos_key)
at.AxisBinding.button_pair(neg_binding, pos_binding)
at.AxisBinding.gamepad_axis(axis, scale=1.0)
```

Unknown key/button/axis names raise `KeyError` at bind time.

## Enums

All are `str` enums — members work anywhere the plain string does.

| Enum | Members (sample) | Full set |
|---|---|---|
| `at.Key` | `A`–`Z`, `DIGIT_0`–`9`, `SPACE`, `ENTER`, `ESCAPE`, `TAB`, arrows, `F1`–`F12`, modifiers, punctuation | 80 |
| `at.MouseButton` | `LEFT`, `RIGHT`, `MIDDLE`, `BACK`, `FORWARD` | 5 |
| `at.GamepadButton` | `SOUTH`, `EAST`, `NORTH`, `WEST`, triggers, thumbs, d-pad, `START`, `SELECT`… | 19 |
| `at.GamepadAxis` | `LEFT_STICK_X/Y`, `RIGHT_STICK_X/Y`, `LEFT_Z`, `RIGHT_Z`, `DPAD_X/Y` | 8 |
| `at.GraphicsQuality` | `LOW` (no shadows), `MEDIUM` (1 × 1024), `HIGH` (2 cascades × 2048), `ULTRA` (3 cascades × 2048), `BEAUTIFUL` (contact-hardening shadows, ambient occlusion, PBR, bloom, refractive water) | 5 |

## Behaviour scripts (`automata.run_scene`)

```python
at.run_scene(path, *, max_frames=None, update=None, save_dir=None, record=None,
             replay=None, before_run=None, **game_options) -> int
at.replay_info(path) -> dict   # frames, seconds, scene, build, runner, made, windowed
at.build_hash(folder) -> str   # the build a replay must match (16 hex digits)
```

`before_run(game)` is called just before the game runs.

```python
from automata.headless import run_report, load_input, summary, InputError
run_report(path, *, frames, input=None, report=None, screenshot=None,
           size=(1280, 720), echo="same", **run_options) -> dict
```

`run_report` plays a scene headless at 1/60 s per frame with scripted
input (a list of events, or the path of a JSON file of them) and returns
the [run report](oberon/tools-and-json.md#the-report): how it ended, the
first script error with its file and line, the log, and every named
entity's transform and attributes. `report` also writes it as JSON. A bad
input event raises `InputError`; a script error doesn't raise, it goes in
the report. `summary(report)` is the same in a few lines of text.

`record` saves the run as a [replay](guides/physics.md#replays) when it
ends (a path, or `True` for `replays/<scene>-<date>-<time>.replay`).
`replay` plays one back from the start, and raises `at.ReplayError` if it
comes from another build. `AUTOMATA_RECORD` and `AUTOMATA_REPLAY` in the
environment do the same.

Plays an Oberon scene file with its behaviour scripts:
`start(entity, ctx)`, `update(entity, ctx)`, `stop(entity, ctx)`, and
`on_animation_event(entity, ctx, name)` for the entity's own animation
events, `on_joint_broken(entity, ctx)` when its joint snaps, and
`on_hit(entity, ctx, hit)` for what its [hit volume](guides/physics.md#hit-volumes)
(or one attached to it) touches. `hit` is a `VolumeHit`: `volume` (the name),
`entity` (the one with the volume), `other`, `point`, `direction`, `seq`.
What a [projectile](guides/physics.md#projectiles) it fired strikes comes to
`on_hit` too (and to the shot's own script) as a `ShotHit`, a `VolumeHit`
that adds `projectile` (the shot), `owner`, `normal`, `velocity` and
`outcome`. It returns the number of frames run.

| `entity` | |
|---|---|
| `name`, `id`, `state` (dict), `grounded`, `script` | |
| `transform` | `position`, `rotation_euler` (radians), `scale`; `translate(d)`, `rotate(d)`. Read, or assign |
| `character_velocity` | Set to move a character |
| `attributes` | Dict-like, saved in the scene |
| `camera` | `ScriptCamera` or `None` |
| `audio` | `play()`, `stop()`, `playing`, `source` |
| `animation` | `play(clip, loop=True, fade=0.0, speed=None, restart=False)`, `stop(fade=0.0)`, `clip`, `time` (settable), `duration`, `length(clip)`, `playing`, `speed` (settable), `looping`, `clips`, `springs`, `reset_springs()`, `root_motion` (settable), or `None` without an Animation. Reads include this frame's requests |
| `nav` | `go(target)` (a point, an entity or a name; `None` stops), `stop()`, `target`, `arrived`, `moving`, `jumping`, `velocity`, `path`, `remaining_distance`, and settable `speed`, `stop_distance`, `hover`; or `None` without a Nav Agent ([Navigation](oberon/navigation.md#nav-agents)) |
| `joint` | `kind`, `connected` (settable), `value`, `angle`, `attached`, `broken`, `force`, and settable `enabled`, `motor_speed`, `motor_target`, `limits`, `break_force`; or `None` without a Joint ([Physics → Joints](guides/physics.md#joints)) |
| `zone` | A Force Zone's `kind`, `falloff`, and settable `enabled`, `strength`, `direction`; or `None` without one ([Physics → Force Zones](guides/physics.md#moving-platforms-conveyors-and-force-zones)) |
| `zone_force` | The push (m/s²) Force Zones give this character now; `(0, 0, 0)` outside them |
| `hit_volume` | The Hit Volume (`EntityHitVolume`): settable `active`, `restart()`, `name`, `shape`, `activations`, `hits` (the latest 16 `VolumeHit`s); or `None` without one ([Physics → Hit volumes](guides/physics.md#hit-volumes)) |
| `vehicle` | The Vehicle (`EntityVehicle`): settable `throttle`, `steer`, `brake`, `controls`; `drive(throttle, steer, brake)`; `speed`, `grounded`, `steering`, `wheels` (`VehicleWheel`: `grounded`, `spin`, `steer`, `suspension`); or `None` without one ([Physics → Vehicles](guides/physics.md#vehicles)) |
| `launched` | The take-off velocity a jump pad gave this character this frame, or `None` |
| `ground` | The entity a character stands on (a lift, a conveyor), or `None` in the air |
| `camera_3d` | The camera as a `Camera3D` (get/set) |
| `net` | Its place in a network game (`EntityNet`): `mine` (this machine simulates it; always True offline), `id` (the same on every machine), `owner` (a player id), `authority` (`"server"` / `"owner"` / `"predicted"`), `velocity`, `relevant` (False while out of the Network Object's range), `networked`; `None` fields offline ([Multiplayer → Shared objects](oberon/multiplayer.md#shared-objects)) |
| `view` | The engine's `EntityView` for this frame |
| `time_scale` | Its own pace (settable; `1` is real time, kept through slow motion and freezes) or `None` on the world's clock: its script's `ctx.time.delta`, timers, tweens, animation, sprites and particles |
| `despawn()` | At the end of the frame |
| `drop_through(seconds=0.3)` | Ignore [one-way platforms](guides/physics.md#one-way-platforms) for that long (the longer time wins) |

| `ctx` | |
|---|---|
| `time` | `delta` (game seconds), `real_delta`, `elapsed`, `frame` (from 1); `scale` (settable), `freeze(seconds)`, `unfreeze()`, `frozen`, `frozen_for` ([Time control](oberon/scripting.md#time-control)) |
| `scene` | Script entities: `["Name"]`, `find`, `by_id`, `in`, iteration; `spawn(prefab, position=None, rotation=None, scale=None, name=None, attributes=None, owner=None)` (`owner`: a player or id, for the server's network spawns) |
| `input` | Keys with the aliases `"shift"`, `"ctrl"`, `"alt"` (either side) and `"left"`/`"right"`/`"up"`/`"down"`, or actions bound with `settings.bind`; `axis(neg, pos)`; `buffered(name, seconds=0.15, use=True)` (pressed in the last moment and not used yet; True uses it up) and `held_for(name)` (real seconds held), see [Buffered presses](oberon/scripting.md#buffered-presses-and-held-buttons); `any_just_pressed()` (the new key's name, for rebinding); `prompt(name, device=None)` (the key's or action's label on the device in use: `"Space"`, `"A"`, `"×"`), `device` (`"keyboard"`, `"gamepad"`, `"touch"`), `controller` (`"xbox"`, `"playstation"`, `"switch"`, `"steam_deck"`, `"generic"` or `None`; see [Button prompts](oberon/scripting.md#button-prompts)); mouse buttons, `mouse_delta`, `lock_mouse`; `touches` (fingers, or the left mouse button as finger 0); `touch_controls` (on-screen sticks and buttons: `set(sticks, buttons, look, show)`, `visible`, `stick(side)`, `configured`; see [Touch controls](guides/touch-controls.md)) |
| `physics` | `grounded`, `raycast(origin, direction, max_distance=100.0, ignore=None, layers=None, at=None)` (`layers`: only those [collision layers](guides/physics.md#collision-layers); `at`: a player, their id or an entity they own, to check against where that player saw things, on a network game's server, [lag compensation](oberon/multiplayer.md#fair-hit-checks)), [shape questions](guides/physics.md#asking-about-shapes) `cast_sphere(origin, radius, direction, max_distance=100.0, ignore=None, layers=None)`, `cast_box(origin, size, direction, ..., rotation=None)`, `cast_circle(...)` (each a `Hit` or None), `overlap_sphere(center, radius, ignore=None, layers=None)`, `overlap_box(center, size, ..., rotation=None)`, `overlap_circle(...)`, `point(point, ignore=None, layers=None)` (lists of entities, nearest first), `debug` ([Show Colliders](guides/physics.md#show-colliders)), `step`, `hash()`, `snapshot()`, `restore(snap)` ([determinism](guides/physics.md#deterministic-physics-and-snapshots)), `water_height(x, z)`, bodies `velocity(entity)`, `set_velocity(entity, v)`, `apply_impulse(entity, impulse)`, `apply_force(entity, force)` (one step), the world `gravity()`, `set_gravity(g)`, `body_count()`, characters `zone_force(entity)`, `launch(entity)`, `ground(entity)`, the engine's `cast_ray`/`ray_result`, `cast_shape`, `overlap` and `splash`: all the same in Oberon's Play, `run_scene` and exports |
| `physics2d` | `apply_impulse(entity, (x, y))`, `grounded`, `zone_force`, `launch`, `ground`, `body_count()` |
| `nav` | `ready`, `path(start, end, partial=False)` (corner points, or `None`), `path_length(start, end)`, `nearest(point, max_distance=5.0)`, `reachable(start, end)`; points may be entities ([Navigation](oberon/navigation.md#paths-from-scripts)) |
| `ai` | State machines (`state_machine(states, initial)`), behaviour-tree nodes (`sequence`, `selector`, `parallel`, `action`, `condition`, `wait`, `invert`, `succeed`, `repeat`, `cooldown`; `SUCCESS`, `FAILURE`, `RUNNING`), sight (`can_see(viewer, target, fov=120, distance=20, eye=1.6, aim=1.0, forward=(0, 0, -1), walls=True)`, `visible(viewer, targets=None, ...)`) and hearing (`noise(position_or_entity, radius=10, kind="noise")`, `hear(listener, hearing=1.0, kinds=None)`, `noises`). See [AI helpers](#ai-helpers-ctxai-automataai) |
| `replay` | Record and play [replays](guides/physics.md#replays): `record(path=None)`, `save(path=None)`, `play(path)`, `stop()`, `recording`, `playing`, `frame`, `length`, `path`, `drift`. Refusals raise `ReplayError` |
| `random` | A `random.Random` seeded per run (and from the replay), for chance a replay can repeat |
| `water` | `height(x, z)` (same as `physics.water_height`), `splash(position_or_entity, strength=1.0)`: rings and foam at that point (strength 0–10; 1 is about a crate dropped from a couple of metres) |
| `particles` | `burst(effect, position_or_entity, direction=None, count=None, **fields)`: a one-off effect (a preset name, a `.particles` file from the scene's folder or an `at.ParticleEmitter`, with fields changed) that cleans up after itself; `emit(entity, count)`: extra particles from the entity's own emitter |
| `audio`, `hud` | One-shot sounds; HUD images (`"builtin:circle"` and `"builtin:ring"` are built in), rectangles and text (`hud.text(text, x, y, size=24, color, align, shadow, outline)`) |
| `camera` | The first `Camera3D` in the scene as a `ScriptCamera` |
| `events`, `resources`, `screen`, `raw`, `quit()` | Engine extras (`run_scene` only). `screen.measure_text(text, size)` gives text's pixel size |
| `subscribe(pattern, fn)` | Calls `fn(msg)` for each message on a matching channel: an exact name, or `*` and `?` wildcards. Animation events arrive as `"<entity>:animation:<event>"`. `msg` has `channel`, `data`, `ctx`, and for animation events `entity`, `event` and `clip`. Subscribing the same function again does nothing; the subscription ends with the subscribing entity. Returns a `Subscription` (`cancel()`) |
| `unsubscribe(pattern, fn=None)` | Ends this script's subscriptions to `pattern` (or the `Subscription` passed); returns how many |
| `publish(channel, data=None)` | Delivers to every subscriber now; returns how many got it |
| `tween(entity, field, to, duration, ease="out_cubic", *, start=None, delay=0, loop=False, yoyo=False, on_update=None, on_done=None)` | Moves `"position"`, `"rotation"`, `"scale"`, an attribute, or a key's `component:field` to `to` along an easing curve. `loop=True` repeats forever, `loop=n` plays n times; `yoyo` runs every other play backwards. A new tween on the same entity and field replaces the old. Returns a `Tween`: `value`, `progress`, `done`, `cancel()`, `finish()`, `pause()`, `resume()` |
| `tween_value(start, end, duration, on_update=None, ease="out_cubic", *, delay, loop, yoyo, on_done)` | A tween of your own value: read `.value` |
| `after(seconds, fn, *args)`, `every(seconds, fn, *args, times=None)` | Calls `fn(*args)` once later, or every `seconds`. Returns a `Timer`: `remaining`, `count`, `done`, `cancel()`, `pause()`, `resume()`. Timers and tweens move before `update`, and end with the entity whose script made them |
| `save` | A dict kept between runs as JSON (`save["coins"] = 12`): numbers, strings, booleans, `None`, lists and dicts. Written at the end of the frame if changed. Slots: `use(slot)`, `slot`, `slots()` (`SaveSlot`: `name`, `saved_at`, `keys`), `exists(slot)`, `delete(slot)`, `clear()`, `flush()`, `saved_at`, `path`. Lives in `.oberon/save` while developing and in the user-data folder once exported (`automata.script_api.user_data_dir(game)`; `$AUTOMATA_SAVE_DIR` overrides it). `run_scene(save_dir=...)` picks the folder |
| `settings` | The player's settings, saved and applied at start: `volume` (0–1, master volume), `graphics` (preset name), `[name]` for your own, `reset()`. Key bindings: `bind(action, *keys)` (defaults), `rebind(action, *keys)` (saved), `keys(action)`, `bindings()`, `reset_keys(action=None)` |
| `steam` | Steam, safe offline: `available`, `status`, `app_id`, `user_name`, `language`, `steam_deck`, `big_picture`, `cloud`; achievements `unlock(name)`, `unlocked`, `progress(name, current, maximum)`, `clear`, `achievements`; stats `stat(name, default=0)`, `set_stat`, `add_stat(name, amount=1)`, `store()`, `reset(achievements=True)`; the overlay `open_overlay(dialog="achievements")`, `open_store(app_id=None, add_to_cart=False)`, `open_url(url, modal=False)`, `overlay_open`, `overlay_enabled`, `on_overlay(fn)`. The same object as `automata.steam.client()`; code-first games call `automata.steam.init(app_id)` before the window opens ([Steam](oberon/steam.md)) |
| `net` | Multiplayer: `host(port=7777, max_players=4, name=None, *, memory=False)`, `join(address, name=None)`, `leave()`, `kick(player)` (host), `send(name, data=None, to="all", reliable=True)` (`to`: `"all"`, `"others"`, `"server"` or a player; arrives on `net:<name>` with `msg.sender`), `simulate(latency=0, jitter=0, loss=0, duplicate=0)`; `mode` (`"offline"`, `"hosting"`, `"connecting"`, `"client"`), `offline`, `hosting`, `connecting`, `connected`, `server`, `client`, `me`, `players` (`NetPlayer`: `id`, `name`, `rtt`, `me`, `host`), `player(id)`, `rtt`, `port`, `bandwidth`, `game`. Events `net:connected`, `net:player_joined`, `net:player_left`, `net:disconnected` ([Multiplayer](oberon/multiplayer.md)) |
| `ease(name, t)` | `t` through a curve: `"linear"`, or `in_`/`out_`/`in_out_` + `sine`, `quad`, `cubic`, `quart`, `quint`, `expo`, `circ`, `back`, `elastic`, `bounce` (`automata.script_api.EASINGS`) |
| `get(key)`, `set(key, value)` | One exact key, `entity:component:field`. Components: `animation` (`clip` (setting it plays), `time`, `speed`, `root_motion`; read-only `playing`, `looping`, `duration`, `clips`, `springs`), `transform` (`position`, `rotation`, `scale`), `attr` (attributes by name). `"Name:animation"` gives the component, `"Name"` the entity. A shared name, a wildcard or a wrong key raises `KeyError` with a suggestion; read-only fields raise `AttributeError` |
| `scan(pattern)`, `keys(pattern="*")` | Every value / key matching a `*` / `?` pattern, in scene order, skipping entities without that component or field |
| `ref(key)` | A `ComponentRef` (used like the handle) or a `FieldRef` (`.value`, `get()`, `set(v)`) that looks the key up on each use; keep it from `start` |
| `log(...)`, `warn(...)` | |

**`at.NetSession()`**: the connection under `ctx.net`, for tools and
tests: `host(port=7777, max_players=4, name="", game="", version="",
memory=False)`, `join(address, name="", game="", version="")`, `leave()`,
`kick(id)`, `send(name, data: bytes, to=None, reliable=True)` (`None` is
everyone), `update(delta)` (returns event tuples: `("connected", me)`,
`("player_joined", id, name)`, `("player_left", id, name, reason)`,
`("disconnected", reason)`, `("message", sender, name, data)`), `flush()`,
`simulate(...)`, `set_timeout(seconds)`; `mode`, `me`, `players`, `port`,
`bandwidth`, `rtt(player=None)`.

**`at.NetworkObject(authority="server", transform=True, velocity=False,
animation=True, attributes=[], max_speed=0.0, range=0.0)`**: the component
that copies an entity to every machine (Oberon's Network Object).
`authority` is `"server"`, `"owner"` or `"predicted"` (the server moves it
from its owner's inputs, through its Character Controller, and the owner
predicts it: [Competitive games](oberon/multiplayer.md#competitive-games));
`attributes` names the attributes copied with it; `max_speed` (metres per
second, 0 = none) is the fastest the server believes an owner moves it;
`range` (metres, 0 = everywhere) only sends it to players with something
of theirs that close. A bad authority or a negative speed or range raises
`ValueError`. `EntityView.network_object` reads it back, and
`EntityView.net` gives `(id, owner, authority, mine, velocity, relevant)`
once it's copied. Under `run_scene` the engine replicates over `ctx.net`'s session
by itself; an update callback with its own `at.NetSession` calls
`ctx.scene.replicate(session)` once, and spawns with
`ctx.scene.spawn(prefab, owner=id)`.

Reads see every write made earlier in the frame; writes apply after all
scripts have run. That's the same model as Oberon's Play mode, from the same
module (`automata.script_api`).

**`ScriptCamera`**: `position`, `target`, `fov` (read/assign),
`look_at(point_or_entity, smooth=0.0)`,
`follow(entity, offset=(0, 3, 8), smooth=8.0, look_height=0.6)`,
`frame(targets, direction=None, padding=1.2, min_distance=3.0, max_distance=60.0, smooth=6.0)`,
`pick(candidates, current=None, step=None, max_distance=None, max_angle=None, in_sight=True, ignore=())`,
`can_see(target, ignore=())` and `to_screen(point_or_entity)` (HUD pixels,
or `None` behind it). Targets and candidates are entities, names or
points. Several writes in one frame accumulate. The same API exists in Oberon's Play mode.
See [Oberon: Cameras](oberon/cameras.md).

### AI helpers (`ctx.ai`, `automata.ai`)

Plain Python, in `automata.script_api` (re-exported as `automata.ai`).
The manual page is [AI](oberon/ai.md).

**`StateMachine(states=None, initial=None, on_change=None)`**: one state
at a time. A state is a function (its update) or a dict/object with
`enter`, `update`, `exit`; each is called with `(entity, ctx)` or
`(entity, ctx, machine)`. `update(entity, ctx)` runs the `when` rules,
then the state's update; a returned state name switches (`exit`,
`on_change(entity, ctx, old, new)`, `enter`). `add(name, spec, enter=,
update=, exit=)`, `when(source_or_"*", target, condition)`, `go(name)`,
`is_in(*names)`, `state`, `previous`, `time` (seconds in the state),
`states`, `history` (last 16). Unknown names raise `KeyError`.

**Behaviour trees**: nodes have `tick(entity, ctx)` (returns `SUCCESS`,
`FAILURE` or `RUNNING`, the strings `"success"`, `"failure"`,
`"running"`), `status`, `reset()`, `describe()`. Functions passed as
children become `Action`s: `True`/`None` is success, `False` failure,
other statuses pass through, anything else raises `ValueError`.

| Node | |
|---|---|
| `Action(fn, name=None)` | `fn(entity, ctx)` |
| `Condition(fn, name=None)` | Success if true, else failure |
| `Sequence(*children)` | In order until one fails; resumes at a running child |
| `Selector(*children)` | In order until one succeeds; re-checks from the first child every tick |
| `Parallel(*children, need="all")` | All every tick; `need="one"` succeeds on the first success |
| `Invert(child)`, `Succeed(child)` | Swap success/failure; always succeed once done |
| `Repeat(child, times=None)` | One repeat per tick; fails if the child fails |
| `Wait(seconds)` | Running until `ctx.time.elapsed` has moved on that much |
| `Cooldown(seconds, child)` | Fails for `seconds` after the child succeeds |

**Senses** (`ctx.ai`, or `AI(ctx)` around any context with `physics.raycast`,
`scene.find` and `time`): `can_see(viewer, target, fov=120, distance=20,
eye=1.6, aim=1.0, forward=(0, 0, -1), walls=True)` (target: an entity, a
name or a point; forward is turned by the viewer's `rotation_euler`; the
line-of-sight ray ignores the viewer); `visible(viewer, targets=None,
...)` (seen entities, nearest first); `noise(position_or_entity,
radius=10, kind="noise", source=None)` returns a `Noise` (`position`,
`radius`, `kind`, `source`, `time`, `distance`) that lasts this frame and
the next; `hear(listener, hearing=1.0, kinds=None)` (noises within
`radius × hearing` not yet heard by this listener, excluding its own);
`noises`.

### Gameplay blocks (`ctx.gameplay`, `automata.gameplay`)

Plain Python, in `automata.script_api` (re-exported as
`automata.gameplay`). The guide is [Gameplay blocks](guides/gameplay.md).

**`Waves(waves, spawn, remaining, gap=2.0, intro=1.0, on_wave=None,
on_done=None)`**: spawn each wave, wait until `remaining(ctx)` reaches
0, count `gap` down, move on; `intro` counts down before the first.
`spawn(index, spec, ctx)` starts `waves[index]` (`spec` is passed
through); `on_wave(index, spec, ctx)` follows each spawn,
`on_done(ctx)` runs once when the last is cleared. `update(ctx)` per
frame; `restart()` starts over. Read `index` (−1 before the first),
`number` (1-based on screen), `current`, `finished`.

**`Phases(phases, gauge, on_change=None)`**: `(name, floor, update)`
entries with descending floors — the phase runs while
`gauge(ctx) >= floor`, and dropping below moves on (`exit`, `enter`,
`on_change(name, ctx)`), never back. `update` is a function of `ctx`
or a dict/object with `enter`/`update`/`exit`. The first `update(ctx)`
picks the starting phase from the gauge; a drop can cross several
phases in one frame. Read `name`, `total`. Empty or ascending floors
raise `ValueError`.

**`GameStack()`**: a stack of game states, the top one running.
`push(name, enter=, update=, exit=)`, `pop()` (returns the name,
`None` when empty), `replace(name, ...)`. Their hooks run at the next
`update(ctx)` — in the order the stack changed — then the top state's
`update(ctx)`, whose return value passes through; changes made during
an update take effect on the next one. Read `top`, `depth`, `names`,
`has(name)`.

**`Gameplay`** is `ctx.gameplay`: factories `waves(...)`,
`phases(...)`, `stack()`, plus the classes as attributes.

<!-- generated:bound-name-index:start -->
## Index of every bound name

Generated from the PyO3 signatures by
`scripts/gen_core_stub.py` — every name `automata._core` binds,
so a bound API can never go undocumented. The prose above stays
hand-written; this table is the completeness floor.

### Classes

| Name | Summary |
|---|---|
| `ActionMap` | Named actions and axes bound to physical controls. |
| `Animation` | Which clip an animated model plays: what Oberon's Inspector calls an |
| `AnimationRef` | A running entity's animation (`view.animation`). Reads show the start |
| `Attach` | Follows a bone of another entity's animated model: a sword in a hand, |
| `Attributes` | An entity's custom attributes, used like a dict: |
| `Audio` | Per-frame audio control, obtained via `ctx.audio`. |
| `AudioSource` | A sound attached to an entity: what Oberon's Inspector calls an Audio |
| `AutoTile` | 16 tiles of a tileset painted as one: each cell picks its tile from |
| `AxisBinding` | An analog axis source for [`PyActionMap::axis`]. |
| `Binding` | A physical input that can trigger an action. |
| `Block` | A blockout shape centred on its entity: ``"box"``, ``"wedge"`` (a ramp, |
| `BlockFace` | How one side of a block looks: its own material and where its texture |
| `Camera2D` | An orthographic 2D camera. The first entity carrying one becomes the |
| `Camera3D` | A perspective 3D camera. The first entity carrying one becomes the |
| `CameraFollow2D` | Makes the entity's ``Camera2D`` follow the entity named ``target``: |
| `CharacterController` | A kinematic character controller component. |
| `CharacterMotor` | Walks and jumps the character on the same entity (it needs a |
| `CharacterVelocity` | Velocity for a character controller: `CharacterVelocity((vx, vy, vz))`. |
| `Clip` | A keyframe clip: tracks of keys that animate an entity's properties by |
| `Collider2D` | A 2D collider: `Collider2D.ball(r)`, `.cuboid(x, y)`, `.capsule(hh, r)`, |
| `Collider3D` | A 3D collider: `Collider3D.ball(r)`, `.cuboid(x, y, z)`, `.capsule(hh, r)`. |
| `Cutscene` | A cutscene: tracks of camera shots, animation clips, keyframes, |
| `CutscenePlayer` | Plays a cutscene file: with the scene (`play_on_start=True`) or when a |
| `DirectionalLight` | The scene's directional sun: parallel light rays plus ambient fill. |
| `Entity` |  |
| `EntityView` | A handle to one entity inside [`SceneView`]. |
| `Environment` | Scene-wide look: sky/ground ambient, background, exposure, tone mapping, |
| `Error` | An error raised by the AUTOMATA engine runtime. |
| `Events` | Event access during the update callback. |
| `FogVolume` | A box of fog placed in the scene (a misty hollow, steam over a pool, a |
| `ForceZone` | Pushes what's inside the sensor collider on the same entity: a steady |
| `FrameContext` | The per-frame update context: timing, input, scene, events, resources, |
| `FrameCutscene` | `ctx.cutscene` in the update callback: the cutscene playing (as of the |
| `FrameProjectiles` | `ctx.projectiles`: fire shots from prefabs that have a `Projectile`, |
| `FrameTime` | Frame timing information, and the world's time scale. |
| `FrameWeather` | `ctx.weather`: the scene's weather now (as of the start of the frame) |
| `FrameWorld` | `ctx.world`: the big world streaming (if the scene has a World |
| `Game` |  |
| `Gamepad` | One connected gamepad's state at the start of the frame. |
| `GamepadEvent` | A gamepad event: connection, disconnection, or a button/axis change. |
| `Gamepads` | Gamepad state at the start of the frame. |
| `Grass` | A field of grass: blades that sway in the ``Environment``'s wind and |
| `Hidden` | Keeps an entity (and what's attached under it) out of the picture and |
| `HitVolume` | A shape that reports what it touches while it's **active**: a fist |
| `Input` | Keyboard, mouse, and gamepad state at the start of the frame. |
| `Joint` | A joint holding this entity's body to another entity's (named by |
| `JointMotor` | A joint motor: `JointMotor(speed=2.0)` turns at a speed, |
| `JointRef` | `entity.joint` in a game's update: the entity's joint and how it's |
| `Layer2D` | One 2D layer of a ``Layers2D``: a name and look for draw layer |
| `Layers2D` | A scene's 2D layers, kept on one entity (Oberon calls it "Layers"): |
| `MeshRenderer` | A mesh rendered in 3D: a built-in primitive with a flat color, or a |
| `Modifiers` | Modifier key state at the start of the frame. |
| `NavAgent` | An entity that finds its own way around the navigation mesh (what |
| `NavLink` | A hand-placed shortcut for nav agents: from this entity to the entity |
| `Navigation` | The scene's navigation mesh settings, on one entity (Oberon names it |
| `NetRelay` | A relay for join codes (`automata-cli relay` in Python): hosts get a |
| `NetSession` | One machine's side of a network game: offline, hosting, connecting or |
| `NetworkObject` | Marks an entity as part of the network game, copied to every player: |
| `ParticleEmitter` | Makes particles: fire, smoke, sparks, dust, splashes, magic, motes. |
| `Physics` | Per-frame 3D physics view: queries against the stepped world plus queued |
| `Physics2D` | Per-frame 2D physics view. Obtained via `ctx.physics2d`. |
| `PhysicsSettings` | Scene-wide physics settings (one per scene, usually on an entity called |
| `PhysicsSnapshot` | A saved physics world (`ctx.physics.snapshot()`): give it to |
| `PointLight` | A light placed in the scene shining every way from its entity's |
| `PostShader` | A post effect: your WGSL ``fn post(in: PostInput) -> vec3<f32>`` run on |
| `Prefab` | A reusable entity template (Oberon's `.prefab` files). |
| `PrefabBrush` | A prefab brush: what Oberon paints copies of prefabs with. Put it on |
| `Projectile` | How a prefab's shots fly: put it on a prefab's first entity (its model |
| `ProjectileHit` | One thing a shot struck (`ctx.projectiles.hits`). |
| `Ragdoll` | An animated model that can go limp (what Oberon's Inspector calls a |
| `Resources` | Named, game-owned storage for arbitrary Python objects. |
| `RigidBody` | A rigid body: `RigidBody("dynamic" \| "static" \| "kinematic_velocity" \| "kinematic_position")`. |
| `RunControl` | `ctx.run`: the frame's exact clock and controls, and the levers a replay |
| `Scatter` | Foliage scatter: draws the entity's model (its ``MeshRenderer``) at many |
| `Scene` | A collection of entities, ready to load into a game. |
| `SceneView` | Read access to the scene during the update callback. |
| `Screen` | The screen: size, HUD drawing and the cursor (`ctx.screen`). |
| `ShaderGraph` | A shader graph: nodes wired together that compile to a material shader |
| `SnapPoint` | A spot on a modular kit piece where other pieces join: a doorway's |
| `SpotLight` | A light placed in the scene shining in a cone along its entity's |
| `Sprite` | A 2D image on the entity: centred on its position, turned by its Z |
| `SpriteClip` | A named run of sprite-sheet frames, ``first`` to ``last`` (inclusive), |
| `Terrain` | A heightmap ground: hills, valleys and cliffs over a square ``size`` |
| `TerrainLayer` | One of a terrain's four ground materials: a colour, optionally an image |
| `TileRule` | One rule of a ``TileRules``: a ``pattern`` over a cell's 8 neighbours, |
| `TileRules` | A rule tile's rules, saved as a ``.rules.ron`` file next to the |
| `Tilemap` | A grid of tiles cut from one ``tileset`` image (``columns × rows`` |
| `Touch` | One finger on the screen, from `ctx.input.touches`. |
| `Transform` | Position, rotation, and scale of an entity, relative to its parent. |
| `TransformRef` | A live handle to an entity's local transform. |
| `Vehicle` | Drives the entity's dynamic body like a car. In 3D it rides on its |
| `Video` | Plays entities' Video Players (`ctx.video`). States are from the start |
| `VideoPlayer` | A video attached to an entity: what Oberon's Inspector calls a Video |
| `Water` | An animated water surface, centred on its entity's transform: Gerstner |
| `Weather` | A weather: how much rain, snow, dust, wetness, snow cover, wind, |
| `Wheel` | One wheel of a 3D `Vehicle`: where its suspension hangs from (the |
| `WorldFile` | A world file (`.world.ron`): the grid of cells a big world is made of |
| `WorldStreamer` | Streams a big world around the camera: a grid of cells, each its own |

### Functions

| Name | Summary |
|---|---|
| `asset_root` | The folder relative model paths resolve against, or `None`. |
| `bake_world` | Bakes the far stand-ins of the world file at `path`: each cell's |
| `check_shader` | Checks a shader file by the engine's rules (no GPU needed): ``None`` |
| `check_video` | Checks a video file by the engine's rules: ``None`` when it plays, |
| `determinism_check` | Runs the cross-platform physics determinism check for `steps` fixed |
| `set_asset_root` | Sets the folder relative model paths resolve against. `None` clears it |
| `step_running_game` | Runs one frame of the game in a stepped run. Returns whether a game is |

### Type aliases

| Name | Summary |
|---|---|
| `AttributeValue` |  |
| `ParticleCollision` |  |
| `ParticlePreset` |  |
| `ParticleShape` |  |
| `ParticleSimulation` |  |
| `ParticleSprite` |  |
| `Vec2` |  |
| `Vec3` |  |

<!-- generated:bound-name-index:end -->
