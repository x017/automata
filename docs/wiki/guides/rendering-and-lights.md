# Guide: Rendering & Lights

How things get on screen: primitives, cameras, the sun, the
environment (ambient, fog, tone mapping), and quality presets.

## Drawing primitives

```python
entity.add(at.MeshRenderer.cube(size=1.0, color=(r, g, b, a)))
entity.add(at.MeshRenderer.sphere(size=1.0, color=(r, g, b, a)))
entity.add(at.MeshRenderer.quad(size=1.0, color=(r, g, b, a)))
```

- `size` sets the primitive's base size (a sphere's diameter); the entity's
  `Transform.scale` multiplies it. A floor is a unit cube with
  `scale=(40, 1, 40)`.
- `quad` lies in the XY plane facing +Z — billboards, cards, flat details.
- Colors are linear-space floats in `0.0..=1.0`.
- Primitives are **plain data**: safe to stage before a window exists and
  inert in headless mode. The windowed driver uploads them to the GPU on
  the first frame automatically.

> Python has no texture or custom-mesh API yet. For textured, detailed
> objects, load a model (`MeshRenderer.model`), see [Models](../oberon/models.md).

## Surfaces

Colour says *what* a thing is; the surface says what it's *made of*. Every
`MeshRenderer` constructor takes four keyword-only surface arguments:

```python
gold = at.MeshRenderer.sphere(color=(1.0, 0.77, 0.34, 1), metallic=1.0, roughness=0.3)
tile = at.MeshRenderer.cube(color=(0.9, 0.9, 0.9, 1), roughness=0.15)  # glossy
felt = at.MeshRenderer.cube(color=(0.2, 0.5, 0.3, 1), roughness=0.95)  # matte
lamp = at.MeshRenderer.quad(emissive=(1.0, 0.8, 0.5), emissive_strength=4.0)
```

| Argument | Range | Effect |
|---|---|---|
| `roughness` | 0..1 | 0 is a mirror-like gloss with a tight, bright highlight; 1 is chalky with no visible highlight. Default 0.6 |
| `metallic` | 0 or 1 (in between for dusty / painted metal) | Metals have no diffuse colour: they reflect the sky and sun tinted by `color`. Default 0 |
| `emissive` | (r, g, b), ≥ 0 | Light the surface gives off itself, unaffected by sun, shadow or fog darkness |
| `emissive_strength` | ≥ 0 | Multiplies `emissive`. Above about 1 it blooms on Ultra and Beautiful |
| `glow_light` | ≥ 0 | How much the glow lights nearby surfaces (see below). 1 by default, 0 turns it off |
| `glow_shadows` | `True` / `False` | Whether objects block that light and cast shadows from it (High and up). `True` by default |

Tips:

- Metals look best with a bright, saturated base colour: gold
  `(1.0, 0.77, 0.34)`, copper `(0.95, 0.64, 0.54)`, silver `(0.95, 0.95, 0.95)`.
  They need a sky to reflect, so pair them with an Environment.
- Shiny surfaces show their shape best on round things. A glossy cube
  only lights up when a face catches the sun.
- Models keep their own materials: glTF base colour, roughness, metallic,
  normal maps, emission (`KHR_materials_emissive_strength` too) and texture
  maps are all imported. Passing `roughness` / `metallic` / `emissive`
  overrides every part of the model.

Every quality level shades surfaces; Beautiful uses the full physically
based model, Low to Ultra a cheaper approximation that looks close.

### Glowing objects light their surroundings

Anything that glows also lights the things around it, in its own colour:
a lamp sphere throws a warm pool on the floor and the wall behind it,
glowing coins light the ground under them, a neon sign tints the street.
Nothing to set up: the engine turns every glowing mesh into a light at its
center.

```python
lamp = at.MeshRenderer.sphere(0.4, color=(0.1, 0.1, 0.1, 1),
                              emissive=(1.0, 0.55, 0.2), emissive_strength=5.0)
```

- **How bright:** as bright as a real glowing object of that size and
  brightness. A bigger or brighter glow lights more, and farther. The light
  fades with the square of the distance and stops where it's too dim to see.
- **`glow_light`** scales it: `0` glows without lighting anything (screens,
  UI-like signs, distant windows), `2`–`5` for small things that should
  still throw a visible pool, like the coins in Coin Run.
- **Night and dusk** show it best. In daylight the sun outshines all but the
  brightest glows.
- **Models:** glowing parts of a model light too. An emissive texture lights
  in proportion to how much of it is lit (a few windows light less than a
  whole glowing wall).
- **Shadows:** on High and up, objects block glow light: crates around a
  lantern throw long shadows outward across the floor, and a pillar
  between a lamp and a wall leaves its outline on the wall. The glowing
  mesh itself never blocks its own light. `glow_shadows=False` (Oberon:
  untick **Glow Shadows**) lets a glow's light pass through everything,
  which is cheaper; use it for small or unimportant glows.
- **Limits:** a frame shades at most 4 (Low), 8 (Medium), 16 (High) or 32
  (Ultra, Beautiful) glow lights (placed lights, below, count too); with more, the ones nearest the camera
  win. Of those, the nearest 2 (High) or 4 (Ultra, Beautiful) that have
  `glow_shadows` on cast shadows. The rest light through walls, and so
  does every glow on Low and Medium.

## Cameras

```python
at.Camera3D(position=(0, 3.5, 9), target=(0, 1, 0), fov=60.0)
at.Camera2D(center=(0, 0), half_height=100.0)
```

- The **first entity** with a camera component is the frame's camera
  (3D for meshes, 2D for sprites).
- No camera → meshes fall back to `(0, 0, 5)` looking at the origin;
  sprites fall back to screen-space pixels, origin top-left, +Y down.

**Follow camera** — cameras are writable per frame, so tracking a player is
three lines (smooth exponential follow):

```python
def on_update(self, ctx):
    px, py, _ = ctx.scene["player"].transform.position
    blend = min(1.0, 8.0 * ctx.time.delta)        # frame-rate independent
    self.cam_x += (px - self.cam_x) * blend
    self.cam_y += (max(py + 1.6, 2.6) - self.cam_y) * blend
    ctx.scene["camera"].camera_3d = at.Camera3D(
        position=(self.cam_x, self.cam_y, 10.0),
        target=(self.cam_x, self.cam_y - 1.4, 0.0),
    )
```

## The sun

```python
scene.add(
    at.Entity("sun").add(
        at.DirectionalLight(
            direction=(-0.45, -1.0, -0.3),  # where the light travels
            color=(1.0, 0.96, 0.88),        # warm afternoon
            ambient=0.35,                   # fill on shadowed faces
            shadows=True,                   # shadow mapping on
            shadow_distance=120.0,          # metres of shadows (shorter = sharper)
            shadow_softness=1.0,            # 0 sharpest .. 8 very soft
        )
    )
)
```

- The first `DirectionalLight` entity lights the frame. No light entity →
  a neutral shadowless default (the scene is still visible).
- Meshes are Blinn-Phong shaded: `ambient * color` everywhere, plus
  sun-colored diffuse and a subtle specular highlight where lit.
- **Shadows** are shadow-mapped automatically, so any level size works.
  On High and up the view is split into cascades (2 on High, 3 on Ultra,
  4 on Beautiful): the first covers the few metres around the camera at
  full resolution, so shadows under the player are sharp, and each next
  one covers farther, coarser. Cascade edges blend, and shadows fade out
  at `shadow_distance`. A small level is covered only as far as it
  reaches, so it gets even sharper shadows. Medium uses one map around
  the whole scene (or the view, if that's smaller). Shadowed regions keep
  the ambient term.
- **`shadow_distance`** (metres, default 120): how far shadows reach.
  Shorter is sharper: a tight indoor or top-down game can use 30–50.
- **`shadow_softness`** (default 1): how soft shadow edges are. 0 is as
  sharp as the shadow map allows, higher values blur the edge (Beautiful
  shows the most difference; High and Ultra stay crisp). On Beautiful,
  shadows are sharp where an object touches the ground and soften with
  the distance to it, as much as the sun's size (`sun_size`) times the
  softness says: a pole's shadow starts crisp at its foot and blurs
  toward its tip.

## Point lights and spotlights

Place lights anywhere: a torch on a wall, a lamp post, a car's headlights,
a flashlight. A **`PointLight`** shines every way from its entity's
position. A **`SpotLight`** shines in a cone along its entity's forward
direction (local −Z, turned by the entity's rotation).

```python
# A torch on a wall: warm, reaching about 10 m.
scene.add(at.Entity("torch")
          .add(at.Transform(position=(-2.2, 2.5, -3.45)))
          .add(at.PointLight(color=(1.0, 0.58, 0.28), intensity=3.5, range=10.0)))

# A headlight: a 26° cone tipped 9° down toward the road.
scene.add(at.Entity("headlight")
          .add(at.Transform(position=(2.0, 0.72, 0.55),
                            rotation_euler=(math.radians(-9), 0, 0)))
          .add(at.SpotLight(intensity=18.0, outer_angle=26.0, inner_angle=12.0,
                            range=22.0)))
```

| Setting | Values | What it does |
|---|---|---|
| `color` | RGB 0..1 | The light's colour |
| `intensity` | ≥ 0 | Brightness. 1 lights a surface 1 m away, facing the light, as brightly as a white sun overhead; at 2 m it's a quarter of that. Torches and lamps: 2–6. Headlights and stage lights: 10–30 |
| `range` | m, 0 = auto | Where the light ends. 0 works it out from the brightness, ending where the light is too dim to see. Set a range to keep a light inside a room |
| `outer_angle` | degrees, ≤ 80 | (Spot) the cone's edge, measured from its axis. A 30° spot is 60° across |
| `inner_angle` | degrees | (Spot) full strength inside this angle, fading out toward the edge. Defaults to ¾ of `outer_angle`; closer to it gives a harder edge |
| `radius` | m | The size of the glowing source (default 0.05). Bigger looks softer up close |
| `shadows` | `True` / `False` | Whether objects block it and cast shadows (High and up). `True` by default |

- **Shadows:** placed lights share the shadow budget with glowing meshes.
  High shadows the 2 nearest point lights and Ultra and Beautiful the 4
  nearest. A spotlight costs a sixth of a point light, because its shadow
  is one view down the cone rather than six around it. So one point
  light's room shadows six spots, and a pair of headlights is cheap.
- **Fixtures don't block their own light:** a light inside a small mesh
  (up to about half a metre across: a bulb, a flame, a headlight lens)
  leaves that mesh out of its shadow. Give the mesh `glow_light=0` so it
  glows for the look without adding a second light.
- **Limits:** placed lights count toward the same per-frame cap as glows
  (4, 8, 16 or 64 lights from Low to Beautiful); the nearest and brightest
  win.
- **Lights cluster:** each frame bins the lights into a grid of screen
  tiles by depth slices, and a pixel shades only its cell's lights (at most
  eight). A light therefore costs per-pixel work only in the cells it
  reaches, and a cell that holds more than eight lights loses its dimmest.
- **Oberon:** **Create → Point Light** or **Spot Light**. Selecting a
  light shows its reach in the viewport: three rings for a point light's
  range, or a spot's cone out to its range (the core is the fainter
  circle). Aim a spot with the Rotate tool.
- **Example:** `examples/oberon/night_lights` has a torch on a wall and a
  car with two headlights, all shadowed, with no light coming from a
  glowing mesh.

## Environment

The `Environment` component sets the look of the whole frame:
- hemisphere ambient light (sky above, ground below)
- the background colour
- exposure and tone mapping
- distance fog

The first entity that carries one wins.

```python
scene.add(at.Entity("look").add(at.Environment.preset("dusk")))
```

or spelled out:

```python
scene.add(
    at.Entity("look").add(
        at.Environment(
            sky_color=(0.75, 0.85, 1.0),     # ambient from above
            ground_color=(0.45, 0.4, 0.35),  # ambient from below (bounce)
            background=(0.55, 0.68, 0.85),   # replaces Game.clear_color
            exposure=1.1,
            tonemapping="aces",              # "none" | "reinhard" | "aces" | "agx"
            fog=True,
            fog_color=(0.55, 0.68, 0.85),    # match the background
            fog_density=0.012,               # per metre; 0.05 is thick
            fog_start=10.0,                  # metres of clear air first
            sky=True,                        # a sky dome with a sun and clouds
            zenith_color=(0.16, 0.34, 0.78), # sky colour straight up
            sun_size=2.0,                    # sun disk diameter, degrees
            sun_glow=1.0,                    # halo around the sun
            clouds=0.35,                     # 0 clear .. 1 overcast
            lens_flare=1.0,                  # Beautiful only
            ambient_occlusion=1.0,           # Beautiful only: 0 off .. 2
            global_illumination=1.0,         # Beautiful only: bounce light
            fog_height=2.0,                  # height fog: full below 2 m ..
            fog_falloff=0.15,                # .. thinning above (0 = even)
            fog_sun=0.5,                     # fog glows toward the sun
            god_rays=0.5,                    # Beautiful only: sun shafts
            depth_of_field=0.0,              # Beautiful only: 0 off .. 4
            wind=0.4,                        # 0 still .. 1 a gale
            wind_direction=30.0,             # degrees around +Y, 0 = toward +X
        )
    )
)
```

| Preset | Look |
|---|---|
| `"neutral"` | The default: white ambient, no fog, no tone mapping |
| `"daylight"` | Blue sky dome with sun and clouds, warm bounce, light haze lying low, soft god rays, ACES |
| `"dusk"` | Violet sky with a big warm sun, dark red ground, dense warm fog pooling low and glowing toward the sun, strong god rays, AgX |
| `"night"` | Near-black sky, cold dark ambient, black fog close to the camera and thickest low down, ACES |

How it combines with the sun:

- **The sky** (`sky=True`) replaces the flat background with a dome: a
  gradient from `background` at the horizon to `zenith_color` overhead,
  the sun's disk exactly where the `DirectionalLight` shines from, a halo
  that turns warm as the sun gets low, and two layers of drifting clouds.
  Water reflects it and distant fog fades into it, so the horizon has no
  seam. Move the sun (or drag **Time of Day** in Oberon) and the sky
  follows.
- **Lens flare** (`BEAUTIFUL` only): looking toward the sun adds glare,
  a starburst, a row of coloured ghosts and a faint halo ring. It fades
  out when the sun leaves the screen, and anything in front of the sun,
  scenery or clouds, hides it.
- **Ambient occlusion** (`BEAUTIFUL` only): nearby geometry blocks part
  of the sky's light, so creases, inside corners and the ground around
  and under objects get darker. It only dims ambient light, so it shows
  most in shade. `ambient_occlusion` sets the strength: 0 off, 1 default,
  2 strong.
- **Bounce light** (`BEAUTIFUL` only): what the scene's own surfaces throw
  onto each other. A red wall tints the floor in front of it, a white one
  lifts the whole room. `global_illumination` sets the strength: 0 off, 1
  default, up to 2. It is gathered from the screen, so a surface you can't
  see can't bounce onto one you can, and the light lands on every surface
  alike — the frame keeps no material buffer to tell them apart. One
  bounce, diffuse only.

- Ambient is `DirectionalLight.ambient × mix(ground, sky)`, picked by how
  much a surface faces up. Keep the sky and ground colours near 1.0 in
  brightness and control strength with `ambient`.
- **Sky-tinted shade:** with the sky dome on, the ambient from above leans
  a little toward `zenith_color` at the same brightness. Shade is lit by
  the sky alone, so shadows and shaded sides turn faintly blue on a clear
  day (or violet at dusk) instead of grey.
- **Fog** fades lit colour toward `fog_color` as
  `1 − exp(−density × (distance − start))`. See
  [Atmosphere](#atmosphere-height-fog-god-rays-depth-of-field-dust) for
  fog that lies low, sun shafts, depth of field and dust.
- **Tone mapping** runs last. ACES and AgX roll off highlights smoothly,
  so you can use brighter suns and colours without clipping. Raise
  `exposure` a little to compensate for their darker mid-tones.
- **Wind** (`wind`, `wind_direction`) blows through the whole scene:
  [grass](grass-and-foliage.md#wind) sways, spring bones stream out, and
  water throws spray off its crests from 0.5 up.
- An Environment is staged data like any other component. It's saved in
  scene files and edited in [Oberon's Graphics tab](../oberon/graphics.md).

### Atmosphere: height fog, god rays, depth of field, dust

Four effects give a scene air. Height fog works on every preset. God rays
and depth of field are `BEAUTIFUL` only.

```python
at.Environment.preset("daylight")    # height fog and god rays already on

at.Environment(
    fog=True, fog_color=(0.62, 0.78, 0.95), fog_density=0.01,
    fog_height=1.0,       # full density below 1 m ..
    fog_falloff=0.25,     # .. and e times thinner every 4 m above it
    fog_sun=0.8,          # the fog glows warm toward the sun
    god_rays=0.6,         # sun shafts, 0 off .. 2
    depth_of_field=0.5,   # blur away from the focus, 0 off .. 4
    focus_distance=0.0,   # metres kept sharp; 0 = the camera's target
    focus_range=6.0,      # metres either side that stay sharp too
)
scene.add(at.Entity("Motes").add(at.Transform()).add(at.ParticleEmitter.preset("motes")))
```

- **Height fog.** Below `fog_height` the fog has its full `fog_density`.
  Above it, it thins by a factor of e every `1 / fog_falloff` metres. So
  valleys and the sea fill with haze, and hilltops and the sky above
  stay clear. Each pixel adds up the fog along its own line of sight,
  so looking down into a valley goes through more of it than looking
  across a ridge. `fog_falloff=0` gives the old even fog. `fog_sun` makes
  fog toward the sun glow in its colour. It works on every preset; on
  `BEAUTIFUL` the glow is stronger and lit by the sun's real brightness.
- **God rays** (`BEAUTIFUL` only). Light from the sun and the bright sky
  around it streams out across the screen. Anything in front of the sun
  blocks it, so trees, pillars and ridges cast visible shafts through
  the air. The rays fade when the sun leaves the screen or sinks below
  the horizon. They're computed at quarter resolution from the depth
  buffer, so they're cheap. They need `sky=True` and a sun.
- **Depth of field** (`BEAUTIFUL` only). Things nearer or farther than
  the focus blur in proportion to how far out of focus they are, and
  bright points open into soft discs (bokeh). By default the focus
  follows the camera's target, so whatever the camera looks at stays
  sharp. Set `focus_distance` to fix it at a distance instead. A sharp
  object in front of a blurred background keeps a clean edge.
- **Dust motes.** The `"motes"` particle preset fills a box of air around
  the camera with lit specks (`follow_camera=True`). Particles that fall
  behind wrap around to the far side, so the air stays full wherever
  the camera goes. In sunlight they glint; in shade they go dark. Lit
  particles now take the sun's shadow (`MEDIUM` and up).

![The lagoon before (top) and after (bottom): sea haze, depth of field, a film grade, grain and dust motes](../../assets/rendering/atmosphere.jpg)

With the [film look](#post-effects-and-colour-grading) on top (soft
bloom, grade, grain, chromatic aberration, vignette), that's the full
soft, washed-out, hazy console look. `examples/oberon/lagoon` uses all of
it.

### Post effects and colour grading

After tone mapping, the Environment grades the finished frame like a
colourist would. It runs on `MEDIUM` and up (`LOW` stays untouched and as
cheap as before), and adds bloom from `HIGH` up:

```python
look = at.Environment.preset("daylight").with_post(
    "vivid",            # start from a named look (or None to keep the current one)
    saturation=1.4,     # ...then change single fields
    vignette=0.2,
)
```

The same keywords work in the constructor:
`at.Environment(..., post="bleached", grain=0.0)`.
`at.Environment.post_presets()` lists the looks:

| Look | What it does |
|---|---|
| `"neutral"` | The default: no grade, normal bloom |
| `"bleached"` | Overexposed and washed out: half the saturation, raised blacks, strong soft bloom, a little grain and colour fringing |
| `"vivid"` | Warm and saturated sunshine: rich greens and blues, golden highlights |
| `"film"` | A touch of contrast and warmth, lifted blue shadows, grain and a vignette |
| `"noir"` | Black and white, hard contrast, heavy vignette and grain |

![The Lagoon on High: before, then the Neutral, Bleached, Vivid, Film and Noir looks](../../assets/rendering/post_looks.jpg)

| Field | Range | Meaning |
|---|---|---|
| `bloom` | 0..4 (1) | Glow around bright things. `HIGH` and `ULTRA` get a cheap quarter-resolution bloom; `BEAUTIFUL` keeps its HDR bloom, scaled by this |
| `temperature` | -1..1 (0) | White balance: cool blue to warm orange |
| `tint` | -1..1 (0) | White balance: green to magenta |
| `lift` | per channel (0, 0, 0) | Added to the shadows. Positive values wash blacks out; a little blue gives cool shadows |
| `gamma` | per channel (1, 1, 1) | Midtone power: above 1 brightens the midtones |
| `gain` | per channel (1, 1, 1) | Highlight multiplier: above 1 overexposes |
| `contrast` | 0.25..3 (1) | Spread around mid grey |
| `saturation` | 0..3 (1) | 0 is black and white |
| `vignette` | 0..1 (0) | Darkens the corners |
| `grain` | 0..1 (0) | Animated film grain |
| `chromatic_aberration` | 0..1 (0) | Red and blue fringes toward the edges of the frame |

They apply in that order: white balance, then lift, gamma and gain, then
contrast and saturation, then the vignette and grain. Two recipes:

- **Bleached, overexposed sun:** `gain` around 1.2, `saturation` 0.5,
  `lift` 0.05, `contrast` 0.9, `bloom` 2. Pair it with a bright sun and
  a pale sky.
- **Warm, saturated adventure:** `temperature` 0.15, `saturation` 1.35,
  `contrast` 1.1, a slightly warm `gain` like `(1.04, 1.02, 0.98)`.

A neutral grade with no bloom costs nothing: the frame is drawn straight
to the screen as before. Otherwise the grade is one extra full-screen
pass.

### Styles: from realistic to toon and pixel art

A style sets a whole look in one go. It covers tone mapping, exposure,
the lens (flare, god rays, depth of field), the shape of the height fog,
how surfaces are shaded, outlines, pixels and the post effects. It
keeps what belongs to the scene: its colours, the fog's colour and
density, the sky and the clouds. So the same level can switch styles
without being repainted:

```python
env = at.Environment.style("nier")                  # from the default environment
env = at.Environment.preset("dusk").with_style("botw")   # or from any other
at.Environment.style("a short hike", base=env)      # same as base.with_style(...)
at.Environment.styles()   # ["Realistic", "Semi-realistic", "BotW", "A Short Hike", "NieR"]
env.style_name            # "NieR", or "Custom" once any of its knobs changed
```

Names ignore case, spaces and dashes. `"semi"`, `"toon"` and
`"storybook"`, `"pixel"` and `"short hike"`, and `"hazy"` work too.

| Style | The look |
|---|---|
| **Realistic** | ACES, full ambient occlusion and lens flare, light haze and sun shafts, smooth shading, no grade |
| **Semi-realistic** | AgX, a little brighter; cool shade, a soft rim light, gentle depth of field, a warm, slightly saturated grade with a light vignette |
| **BotW** | Toon shading in one soft-edged step with blue shade, a strong sky-coloured rim light, a painted sky, a saturated warm grade with blooming highlights |
| **A Short Hike** | Two crisp toon steps, blue shade, dark outlines and chunky pixels: 3 px on a 720 px screen, scaled to the window. No lens effects |
| **NieR** | Bleached and hazy: thick sunlit height fog, strong god rays, depth of field, low saturation, raised blacks, heavy bloom, vignette, grain and colour fringes |

![The Lagoon on Beautiful: as authored, then Realistic, Semi-realistic, BotW, A Short Hike and NieR](../../assets/rendering/styles.jpg)

Styles mix with everything else: pick one, then set any field. The
style's name turns to `"Custom"`, and picking the style again resets
its knobs. The style fields:

| Field | Range | Meaning |
|---|---|---|
| `toon_bands` | 0..4 (0) | Toon shading: sunlight in this many flat steps (0 = smooth). Highlights turn into flat spots too |
| `toon_softness` | 0..1 (0.15) | How soft the edges between steps are |
| `shadow_tint` | per channel (1, 1, 1) | The colour of shade: ambient light out of the sun is multiplied by it. Bluish values give the cool shade of illustrated games |
| `rim_light` | 0..2 (0) | Light along objects' edges, from the sky and a sun behind them. Floors don't get it |
| `painted_sky` | bool (False) | With the sky on: a banded gradient brushed with streaks, flat two-tone clouds, a flat sun disk |
| `outline` | 0..4 (0) | Dark lines on silhouettes and creases, this many pixels wide on a 720 px screen. Detected from depth, so they fade out far away and stay under water |
| `outline_color` | RGB (0.05, 0.04, 0.06) | The lines' colour |
| `pixelate` | 0..16 (0) | Pixel art: pixels this big on a 720 px screen (0 or 1 = off), no anti-aliasing. Outlines widen with them |
| `palette` | 0..32 (0) | Levels per colour channel, with an ordered dither (0 = full colour). 4 to 8 gives a retro palette |

Toon shading, shade tint, rim light and the painted sky work on every
preset. Outlines, pixels and the palette are screen effects, so like the
grade they need `MEDIUM` and up. Each is one more cheap full-screen pass
(the palette and pixels share the grade's pass).

## Weather

The Environment carries the scene's weather. Pick a preset, or set the
fields yourself, and fade between them while the game runs:

```python
env = at.Environment.preset("daylight").with_weather("rain")
env = at.Environment(weather={"snow": 0.5, "snow_cover": 1.0})

def update(ctx):                       # a game's update, or any behaviour script
    if ctx.input.key_pressed("t"):
        ctx.weather.set("storm", fade=10)        # darkens over ten seconds
    if ctx.weather.current["rain"] > 0.5:
        ...
    ctx.weather.set(wind=1.0)          # no preset: change where it's heading
```

| Preset | What you get |
|---|---|
| `clear` | nothing: the Environment as it is |
| `rain` | steady rain, wet shiny ground with puddles and ripples, low cloud |
| `storm` | heavy rain, a dark sky, strong gusts, lightning with thunder |
| `snow` | falling snow that settles on upward-facing surfaces |
| `sandstorm` | blowing dust, drifting banks of sandy haze, a gale |
| `fog` | thick haze with slowly moving fog banks |
| `windy` | gusty wind: grass, water, spring bones and particles feel it |

Every field is 0..1 (`haze_color` is an RGB): `rain`, `snow`, `dust`,
`wetness`, `snow_cover`, `wind`, `gusts`, `clouds`, `haze`, `haze_color`,
`fog_noise`, `dim` and `lightning`. `ctx.weather.current` also has `flash`
(lightning lighting the scene right now) and `gust` (the wind's current
gust, around 1). `ctx.weather.target`, `.preset`, `.fade_left`, `.fading`
and `.strikes` say where it's heading.

What it does:

- **Rain, snow and dust** fall in a box around the camera, a few thousand
  drops to tens of thousands depending on the graphics preset. They stop
  under roofs and trees: a top-down depth map of what's overhead is
  redrawn only after the camera moves several metres. `LOW` draws cheap
  streaks on the screen instead.
- **Wind.** The weather's wind (or the Environment's `wind`, whichever is
  stronger) gusts. Grass, water waves, spring bones and particles all
  follow the same gusts.
- **Wet surfaces.** `wetness` darkens and polishes the ground, scatters
  puddles over flat ground, and rain rings ripple on them. `snow_cover` whitens
  surfaces that face up.
- **Haze and fog banks.** `haze` thickens the fog, tinted by `haze_color`
  but as bright as the scene (so a night fog stays dark); `fog_noise` makes
  it drift in banks.
- **Lightning** flashes the sky and the scene, draws a bolt, and plays
  thunder after the delay the distance gives (sound travels 343 m/s).
  Rain and wind are heard as loops that follow their strength.

`at.Weather` is a weather as a value. Make one from a preset, a dict or
another weather, with fields on top, and pass it anywhere a weather is
taken:

```python
squall = at.Weather("storm", lightning=0.2, haze=0.3)
squall.rain, squall.preset           # 1.0, None (it's no longer a preset)
calmer = squall.replace(wind=0.2)    # weathers don't change; replace copies
half = at.Weather().lerp(at.Weather("rain"), 0.5)
env = at.Environment(weather=squall)
ctx.weather.set(squall, fade=8)      # exactly these fields
```

In a network game the server decides the weather for everyone. See
[Multiplayer → The weather](../oberon/multiplayer.md#the-weather).

### Weather in Oberon

Select the **Environment**. Its **Weather** rows in the Inspector (and in
the Graphics tab's Environment group) start with a button for each preset,
then a slider for every field (and **Haze Color** once there's haze). A
preset fills the sliders, and its button stays lit until you move one. The scene view shows
the weather while you edit: rain falls, gusts blow the grass, and a storm
flashes. The Graphics tab's looks leave the weather alone.

The weather is saved with the scene and is what the game starts with. To
change it while the game runs, use `ctx.weather` in a script or a cutscene.

### Weather in cutscenes

A cutscene's **Weather** track holds cues. Each cue is a preset and the
seconds it takes to fade to it:

```python
storm = (
    at.Cutscene()
    .weather(0.0, "windy", fade=6)
    .weather(10.0, "rain", fade=10)
    .weather(22.0, "storm", fade=8)
    .weather(60.0, "clear", fade=14)
)
storm.weather_at(15.0)               # the weather 15 s in (from clear)
storm.weather_at(15.0, base="fog")   # ... from a foggy scene
```

In Oberon's Timeline, **+ Track ▾ ▸ Weather** adds the track. Double-click
on the track to add a cue at that time. Each new cue moves on through rain,
storm and clear. Click a cue to pick its **Preset ▾**, and drag its right
edge to set the fade. Scrubbing shows
the weather at the playhead, the same one Play would show. Skipping a
cutscene lands on its last cue at once.

For one field on its own, key it in a keyframe clip on the Environment.
The paths are `weather.rain`, `weather.wetness` and so on (`weather.haze_color` is an RGB). In the
Timeline they're the Environment's **Weather ...** properties. A key
moves that field and leaves the rest of the weather fading as it was.
[Storm Island](../../../examples/oberon/storm_island/) has a storm cutscene
that uses both.

### Fog volumes

A `FogVolume` component is a box of fog: a misty hollow, steam over a hot
pool, a smoky room. It needs no weather.

```python
at.Entity("Hollow mist").add(at.Transform(position=(0, 1, 0))).add(
    at.FogVolume(size=(20, 3, 20), density=0.2, color=(0.75, 0.78, 0.82), falloff=0.5))
```

`size` is in metres around the entity (its scale applies too; rotation
doesn't), `density` is fog per metre inside, and `falloff` thins it toward
the top (0 even, 1 gone at the top). Up to 8 nearby volumes are drawn.

## Sky and quality

```python
class MyGame(at.Game):
    clear_color = (0.55, 0.78, 0.95, 1.0)   # the "sky" each frame clears to
    graphics = at.GraphicsQuality.HIGH
```

| Preset | Shadows | Shadow maps | Glow lights with shadows | Post effects |
|---|---|---|---|---|
| `GraphicsQuality.LOW` | off | — | none | — |
| `GraphicsQuality.MEDIUM` | on | 1 × 1024px | none | grading |
| `GraphicsQuality.HIGH` (default) | crisp | 2 cascades × 2048px | 2 (384px) | grading, bloom |
| `GraphicsQuality.ULTRA` | crisp | 3 cascades × 2048px | 4 (512px) | grading, bloom |
| `GraphicsQuality.BEAUTIFUL` | soft | 4 cascades × 2048px | 4 (512px, soft) | grading, HDR bloom, temporal AA |

`LOW` is also a *style*: pure flat-color faces with no shadow shading reads
as clean minimalism. Finer-grained knobs (MSAA) build on this same setting
as the renderer grows; the render scale is its own knob, since it applies
to Beautiful's offscreen scene only (`ctx.settings.render_scale`).

### Beautiful

`BEAUTIFUL` is the showcase preset. On top of what `HIGH` does it adds:

- **Contact-hardening shadows.** Four cascades split the view so shadows
  stay sharp up close and still reach the horizon. Each shadow is sharp
  where the object touches the ground and softens with the distance to
  it, scaled by the sun's size.
- **Ambient occlusion and contact shadows.** A half-resolution
  screen-space pass darkens creases and the ground around objects
  (ambient light only; `Environment.ambient_occlusion` sets how much), and
  a short ray toward the sun catches small gaps the shadow map is too
  coarse for, like a coin resting on the ground.
- **Bounce light.** Another half-resolution pass marches short rays from
  each pixel through the depth buffer and takes the colour of what they
  run into: the light those surfaces throw back, added to the scene
  before tone mapping (`Environment.global_illumination`, 0 off). A ray
  that finds nothing adds nothing, so a small bright patch throws less
  than a large lit wall. One bounce, diffuse, and only what is on screen.
- **Physically based light** (GGX specular) and fog that glows toward the
  sun.
- **God rays and depth of field** when the Environment turns them on (see
  [Atmosphere](#atmosphere-height-fog-god-rays-depth-of-field-dust)).
- **HDR with bloom**: bright highlights (sun glints on water, white
  surfaces in full sun) bleed softly. Then the tone mapper runs, the
  [colour grade](#post-effects-and-colour-grading) is applied, and FXAA
  smooths the edges.
- **Temporal anti-aliasing.** Each frame is drawn a fraction of a pixel off
  centre and mixed with the frames before it, so a still edge settles
  between two pixels instead of stepping across them. FXAA stays on top of
  it, for what moves. Each mesh writes where its pixels were last frame
  (its motion vector: the model matrix now against the one it had last
  frame), so a walking character, a spinning pickup or a camera pan all
  reproject exactly; the sky, water, particles and skinned meshes fall
  back to the depth buffer, and whatever survives that is caught by the
  depth test and a neighbourhood clamp — a little lost history rather than
  a smear. There is nothing to switch on — it comes with the preset.
- **Render scale.** `ctx.settings.render_scale` (0.5 to 1, native by
  default) draws the scene into a smaller image and lets the last pass
  stretch it back, so a GPU that can't fill the window keeps its frame
  rate at a softer image. Two things pay part of the sharpness back:
  temporal AA, which resolves what the missing pixels cost over a few
  frames, and a contrast-limited sharpen in the last pass, which scales
  with how far below native the frame is drawn (none at native, half
  strength at 0.75, full at 0.5). In Oberon, **Graphics ▸ Render Scale**
  previews it.
- **Refractive water** (see below).
- **Lens flare** when the camera looks toward the sun (with `sky=True`).

It's built to stay cheap. Each pixel filters only one shadow cascade (with
dithering where cascades meet), and sunlit pixels skip shadow filtering
after a quick search finds nothing between them and the sun. Ambient
occlusion and bloom run at half resolution and below. Nothing on the other
presets got slower. It
still costs more than `HIGH`. Offer it as a setting rather than the
default for games that should run on low-end laptops.

## Water

```python
scene.add(
    at.Entity("lake")
    .add(at.Transform(position=(0, -0.5, 0)))
    .add(at.Water.preset("lake"))          # or at.Water(size=(60, 40), ...)
)
```

A `Water` component draws an animated surface `size` metres wide on the
entity's XZ plane: rolling waves plus scrolling ripples, sky reflection
that strengthens at grazing angles (Fresnel), a sun glint, and light
glowing through wave crests. It receives shadows.

- On every preset below `BEAUTIFUL` it's alpha-blended over the scene.
- On `BEAUTIFUL` it refracts what's underneath. It fades to `deep_color`
  with depth (`clarity` is how many metres you can see down), and draws
  `foam` where it meets the shore or objects.

| Preset | Look |
|---|---|
| `"pond"` / `"lake"` | Low, short waves and clear water |
| `"ocean"` / `"sea"` | 200 m wide, tall long waves, deep blue, endless |
| `"default"` | 20 m, gentle waves |

![Water on High: blended over the scene, waves, sky reflection, sun glint and shadows](../../assets/rendering/water_high.jpg)

![The same scene on Beautiful: refraction, depth absorption, soft cascaded shadows and bloom](../../assets/rendering/water_beautiful.jpg)

`endless=True` carries the surface past its `size`, flat and calm, all
the way to the horizon, so a sea doesn't end in a visible edge. Waves,
foam and buoyancy stay within `size`; put the action there.

Things that cross the surface leave rings and wakes in it, with foam on
their crests, on every preset (see
[Physics → Ripples and wakes](physics.md#ripples-and-wakes)). Hit it hard
and it **splashes**: a burst of droplets as big as the impact. Set `wind`
above 0.5 and **spray** blows off the wave crests near the camera, more
the stronger it is (see [Physics → Splashes and spray](physics.md#splashes-and-spray)).

### Under the surface

Dive the camera under the water and the view changes, on every preset:

- **Fog and colour absorption.** Everything fades into the water's
  `shallow_color`, darkening toward `deep_color` with depth. Red goes
  first and blue-green lasts, so the deep turns blue-green. `clarity` is
  how far you can see.
- **The surface from below** shimmers with the sky through it. Seen at a
  low angle, it turns into a mirror (total internal reflection).
- **A wobbling waterline** when the camera sits right at the surface:
  the frame splits at the waves, with air above and water below.
- **Muffled sound.** Everything you hear goes through a low-pass filter
  (650 Hz) while the camera is under, and clears again when it comes up.
  The engine and Oberon's Play mode do this themselves.

**Caustics** are the moving net of light that waves focus onto whatever is
under them: the sea floor, a reef, the posts of a pier. They're drawn on
Medium graphics and up, on the nearest four waters, and they're there
whether the camera is above the water or below it. `caustics` sets their
strength from 0 (none) to 2 (default 1). They fade out with depth.

![Diving off the pier in the Lagoon: blue-green fog, caustics on the reef and the pier posts, and the splash seen from below](../../assets/rendering/water_underwater.jpg)

Water is also physics: dynamic bodies float in it and ride its waves (see
[Physics → Water](physics.md#water)). The surface isn't a solid collider,
so give the water a floor if sinking things should stop.

## Particles

Fire, smoke, sparks, dust, splashes, magic, drifting motes, fireworks,
flying debris, waterfalls and spells come from a **`ParticleEmitter`**. Start from a preset and change what you like:

```python
scene.add(at.Entity("campfire")
          .add(at.Transform(position=(0, 0.1, 0)))
          .add(at.ParticleEmitter.preset("fire")))
scene.add(at.Entity("smoke")
          .add(at.Transform(position=(0, 1.1, 0)))
          .add(at.ParticleEmitter.preset("smoke", rate=10)))
# From scratch: any field by keyword, the rest default.
mist = at.ParticleEmitter(rate=4, sprite="puff", lit=True, size=(1, 3),
                          color=(1, 1, 1, 0.3), color_end=(1, 1, 1, 0))
```

| Preset | Look |
|---|---|
| `"fire"` | Glowing flames rising from a small disc, 45 a second |
| `"smoke"` | Lit grey puffs that rise, spread and fade over about 5 s |
| `"sparks"` | A one-off burst of 24 glowing streaks that fall. It removes its entity when it's done |
| `"dust"` | Motes drifting slowly in an 8 × 3 × 8 m box, lit |
| `"splash"` | A one-off burst of 40 water droplets thrown up and out |
| `"magic"` | Purple-blue stars swirling up, glowing |
| `"motes"` | Lit specks of dust hanging in the air all around the camera (`follow_camera`) |
| `"embers"` | Glowing sparks that wander up on the turbulence and the wind. Two of them light what's near |
| `"fireworks"` | Rockets with trails, under one a second, that each burst into a `"starburst"` where they die |
| `"starburst"` | A one-off ball of 70 glowing sparks with short trails that fall and fade. Three of them light the area |
| `"debris"` | A one-off burst of 24 tumbling lit cubes that bounce off colliders (add `floor=0` to bounce on flat ground without them) |
| `"swirl"` | Motes spiralling up around the emitter on a vortex, with trails |
| `"waterfall"` | A curtain of falling water, 2,400 particles a second, from a 2.4 m wide lip. It runs on the GPU and thins out past 30 m |
| `"spell"` | Glowing stars circling in toward the emitter, blue turning violet: a ward or a charging spell |

Particles leave the entity within `cone_angle` of its up (+Y) axis, so
rotate the entity to aim them. Over each particle's life its size goes from
`size[0]` to `size[1]` and its colour from `color` to `color_end`.

| Setting | Values | What it does |
|---|---|---|
| `rate` | per second | New particles every second |
| `burst` | count | Particles made all at once when it starts |
| `duration` | s, 0 = forever | How long it makes particles |
| `one_shot` | `True` / `False` | Removes the entity once it's done and the last particle is gone |
| `lifetime` | (min, max) s | How long each particle lives (picked at random between the two) |
| `shape`, `shape_size` | `"point"`, `"sphere"`, `"box"`, `"cone"`; m | Where particles start. `shape_size` is a sphere's or cone's radius (x), or a box's half extents. Sphere particles fly outward |
| `cone_angle` | degrees | How far from straight up they may leave (180 = any way) |
| `speed` | (min, max) m/s | Starting speed |
| `gravity`, `drag` | m/s², per second | Gravity pulls them down (negative rises, like smoke or flames). Drag slows them |
| `size` | (birth, death) m | Size over life. A single number sets both |
| `color`, `color_end` | RGBA | Colour at birth and death. Over 1 glows: fire and sparks bloom on Beautiful |
| `fade_in`, `fade_out` | share of life | Fades at the start and end of each life |
| `spin` | rad/s | Spins the sprite |
| `stretch` | s | Streaks particles back along their motion (sparks, rain) |
| `blend` | `"alpha"` / `"additive"` | Additive adds light, for fire, sparks and magic. Alpha covers what's behind, for smoke and dust |
| `lit` | `True` / `False` | Lit by the sun and placed lights, like smoke a fire colours. Unlit particles show their colour as-is |
| `soft` | m | Fades particles out where they meet the scene, so smoke doesn't show a hard line on the ground. Ignored in web builds (WebGL2 can't read the depth buffer while drawing with it), where particles draw hard |
| `sprite` | `"dot"`, `"spark"`, `"star"`, `"flame"`, `"puff"` | The built-in picture |
| `texture`, `sheet` | image path; (columns, rows) | Your own image instead. A sprite sheet's frames play over each particle's life |
| `world_space` | `True` / `False` | On by default: particles stay where they were made when the entity moves, so a moving torch leaves a trail. Off, they move with the entity |
| `follow_camera` | `True` / `False` | Fills a box of `shape_size` around the camera instead of the entity. Particles that drift out wrap round to the far side (dust in the air) |
| `max_particles` | count | Most alive at once (default 500). Thousands are fine |

### Over a particle's life

Curves change a particle's size, opacity and speed as it ages. Each curve
is a list of `(time, value)` keys, where time runs from 0 (birth) to 1
(death). Values in between are blended smoothly. A gradient does the same
for colour:

```python
puff = at.ParticleEmitter.preset(
    "smoke",
    size_curve=[(0, 0), (0.2, 1), (1, 0.6)],          # swell fast, then shrink a bit
    gradient=[(0, (1, 0.6, 0.2, 1)), (0.3, (0.3, 0.3, 0.3, 0.8)), (1, (0.2, 0.2, 0.2, 0))],
    opacity_curve=[(0, 0), (0.1, 1), (1, 1)],
    speed_curve=[(0, 1), (0.3, 0.1), (1, 0.1)],       # burst out, then hang
)
```

| Setting | Values | What it does |
|---|---|---|
| `size_curve` | `(time, blend)` keys | Blend 0 is `size[0]` and 1 is `size[1]`, so `[(0, 0), (0.5, 1), (1, 0)]` grows then shrinks. Empty is a straight line |
| `gradient` | `(time, (r, g, b, a))` keys | Colours over life. Replaces `color` and `color_end` when it has keys |
| `opacity_curve` | `(time, opacity)` keys | Multiplies opacity, on top of `fade_in` and `fade_out` |
| `speed_curve` | `(time, factor)` keys | Multiplies how fast they move |
| `sheet_fps` | frames a second | Plays a `texture` sheet's frames at this rate, looping. 0 plays them once over each life (a flipbook) |
| `sheet_random` | `True` / `False` | Starts each particle on a random frame. With `sheet_fps` 0 each keeps its frame: one sheet of leaves or rocks gives you variants |

A curve has at most 32 keys. Keys are sorted by time on the way in.
`automata check` reports curves in scene files with keys out of order.

### Forces

| Setting | Values | What it does |
|---|---|---|
| `wind` | 0 = none, 1 = full | How much the Environment's `wind` blows them along its `wind_direction`. A gale at 1 pushes at 6 m/s². Negative blows them upwind |
| `turbulence`, `turbulence_scale` | m/s², m | A swirling, noisy push: smoke that curls, embers that wander. The scale is the size of the swirls |
| `vortex` | m/s² | Spins them around the emitter's up axis (negative spins the other way) |
| `attract` | m/s² | Pulls them toward the emitter. Negative pushes them away |

### Collisions

```python
rain = at.ParticleEmitter(rate=300, shape="box", shape_size=(10, 0, 10), gravity=9.81,
                          stretch=0.03, collision="die",
                          sub_emitters=[{"on": "collision", "effect": "splash", "count": 3,
                                         "chance": 0.3}])
```

| Setting | Values | What it does |
|---|---|---|
| `collision` | `"none"`, `"bounce"`, `"die"`, `"stick"` | What a particle does when it hits a collider or the `floor` |
| `bounce`, `friction` | 0..1 | How much speed a bounce keeps, and how much sliding speed it loses |
| `floor` | world Y, or `None` | A flat floor they hit as well as the colliders |

Particles hit any collider in the 3D physics world except sensors, in a
running game and in Oberon's Play. In the editor's scene view they only hit
their `floor`. Particles that `follow_camera` never collide.

### Sub-emitters and effect files

A sub-emitter sets off another effect where a particle is born, dies or
hits something. Fireworks use one: each rocket that dies bursts into a
`"starburst"`.

```python
sparks = at.ParticleEmitter.preset("sparks", collision="bounce", sub_emitters=[
    {"on": "collision", "effect": "smoke", "count": 2, "chance": 0.2},
    {"on": "death", "effect": "effects/glint.particles"},
])
```

Each sub-emitter is a dict:

- `on` is `"birth"`, `"death"` or `"collision"`.
- `effect` is a preset name or a `.particles` file.
- `count` is the number of particles per burst. 0 uses the effect's own `burst`, or a second's worth of a continuous effect.
- `chance` is the chance (0..1) that each event fires it.
- `align` turns a birth or death burst to fly along the particle's motion. Collision bursts always fly away from the surface.

An emitter has at most 8 sub-emitters. Its sub-effects' particles are part
of the emitter itself, not new entities, and they count toward a cap of 64
bursts alive at once.

A **`.particles` file** holds one emitter in RON, written the same way as a
scene file's `particle_emitter`. Fields you leave out take their defaults:

```ron
// effects/glint.particles
(burst: 6, rate: 0.0, one_shot: true, sprite: Star, blend: Additive,
 size: (0.15, 0.0), color: (2.0, 1.8, 1.0, 1.0), lifetime: (0.2, 0.4))
```

Files are looked up from the scene's folder and are read again when they
change. `automata check` reports effect names that are neither a preset nor
a readable file in the project. It follows sub-emitters inside those files
as well.

### Trails, ribbons and meshes

| Setting | Values | What it does |
|---|---|---|
| `trail` | s | Each particle leaves a trail this many seconds long, narrowing and fading to nothing at the end |
| `trail_width` | × size | A trail's width where it leaves the particle. Also a ribbon's width |
| `ribbon` | `True` / `False` | Joins the particles into one strip, oldest to newest: a sword swish, a comet's tail from a moving emitter |
| `mesh` | `"cube"`, `"sphere"` or a model file | Draws each particle as a small mesh instead of a sprite (debris, leaves, coins). Meshes tumble by `spin`, take their colour from `color`, and shrink away instead of fading |

A ribbon always draws as a strip, so its `mesh` isn't used.

### Particles that light

| Setting | Values | What it does |
|---|---|---|
| `lights` | count, at most 16 | This many of the live particles light their surroundings, spread across them: sparks, embers, a fire's flicker |
| `light_intensity` | × colour | Their brightness. Each light takes its particle's colour and opacity |
| `light_range` | m | How far their light reaches |

Particle lights count toward the frame's point lights, and each graphics
quality shades only so many of those (all 32 on Ultra and Beautiful). Keep
`lights` small. The lights that are brightest near the camera win.

### Big effects: the GPU, distance and budgets

A big emitter (a waterfall, a blizzard, a swarm) can be simulated on the
**GPU** instead of the CPU. The GPU moves every particle in a render pass,
so tens of thousands cost almost nothing on the CPU.

```python
falls = at.ParticleEmitter.preset("waterfall")            # Auto picks the GPU
snow = at.ParticleEmitter(rate=3000, max_particles=12000, simulation="gpu",
                          shape="box", shape_size=(20, 0, 20), gravity=1.2,
                          lod_distance=40, cull_distance=200)
```

| Setting | Values | What it does |
|---|---|---|
| `simulation` | `"auto"`, `"cpu"`, `"gpu"` | Where its particles move. `"auto"` (the default) picks the GPU for emitters of 2,048 `max_particles` or more. `"gpu"` uses it for any size. `"cpu"` never does |
| `lod_distance` | m, 0 = never | Past this distance from the camera it makes fewer particles: half at twice the distance, down to a tenth at ten times it |
| `cull_distance` | m, 0 = never | Past this distance it makes and draws nothing |

The GPU is used only when the device and the emitter both allow it:

- **The device must render into float textures.** Most desktop GPUs can,
  and many phones and browsers (WebGL2) can too. Where the device can't,
  the emitter quietly runs on the CPU and looks the same.
- **The emitter must not need the CPU.** Collisions, sub-emitters, trails,
  ribbons, meshes, particle lights and `follow_camera` all keep it on the
  CPU. `automata check` warns about a `simulation: Gpu` emitter that can't
  use the GPU, and about an `lod_distance` at or past its `cull_distance`.
- **Scripts can't see GPU particles one by one.** Use `"cpu"` if a script
  reads them.

An emitter has at most 65,536 particles on the GPU. `AUTOMATA_GPU_PARTICLES=0`
in the environment turns GPU simulation off everywhere, for testing.

Every emitter, on the CPU or the GPU, is also kept cheap in two more ways:

- **Out of view, not drawn.** An emitter whose particles are all off
  screen isn't drawn.
- **A budget per graphics quality.** Each frame draws at most 8,192
  particles on Low, 16,384 on Medium, 32,768 on High and 65,536 on Ultra
  and Beautiful. Past that, every emitter is thinned by the same share, so
  nothing vanishes outright.

### The Particle editor

Effect files open in Oberon's **Particle editor** instead of as text.
Double-click a `.particles` file in the Files panel, or make a new one with
**File → New Particle Effect…** (it starts as a fire, in `effects/`).

- **The preview** on the left plays the effect on a loop, using the engine's
  own simulation. One-off effects replay after a short pause. **Play** /
  **Pause** and **Restart** control it. Click a preset in the gallery under
  it to replace the whole effect with that look.
- **Debug** draws the emitter's shape, the box its particles fill and its
  floor over the preview, and counts what's alive.
- **Every setting** is on the right, in groups: Emission, Shape, Motion,
  Look, Collisions, Trails, Meshes and Lights, and Performance (where it
  runs and how far it reaches).
- **Curve editors** for size, opacity and speed over life. Click to add a
  key, drag to move it, double-click to remove it.
- **A gradient editor** for colour over life. Click the bar to add a key,
  drag keys along it, double-click one to remove it, and pick a key to set
  its colour.
- **Sub-emitters**: add, change and remove them, with an event, an effect,
  a count, a chance and alignment each.

Every edit rewrites the file's text, so **Ctrl+Z**, **Ctrl+S** and **Edit as
Text** (in the Files panel's menu) all work on the real file.

**One-off effects from scripts.** `ctx.particles.burst` plays an effect
once at a point and cleans up after itself. The effect is a preset name, a
`.particles` file (from the scene's folder) or an `at.ParticleEmitter`. `ctx.particles.emit` adds
particles to an entity's own emitter:

```python
hit = ctx.physics.raycast(eye, forward, 100, ignore=entity)
if hit:
    # Sparks off the wall, flying back along its normal.
    ctx.particles.burst("sparks", hit.point, hit.normal)
ctx.particles.burst("dust", entity, count=20, color=(0.6, 0.5, 0.4, 0.8))
ctx.particles.burst("effects/flare.particles", entity)
ctx.particles.emit(ctx.scene["Embers"], 15)   # the fire pops
```

![Sparks off a drone hit in the FPS example](../../assets/rendering/particles_sparks.jpg)

![The campfire example on Beautiful: fire, lit smoke and embers](../../assets/rendering/particles_campfire.jpg)

- **Every preset draws particles.** Particles are drawn after the scene
  (and water), each emitter in one instanced draw. Small emitters are
  simulated on the CPU and big ones on the GPU (see
  [Big effects](#big-effects-the-gpu-distance-and-budgets)).
- **Light from particles is a handful of point lights** (`lights`), not
  one per particle. A big fire still looks best with its own Point Light,
  as in the campfire example. `lights=2` on its embers adds the flicker.
- **Oberon:** **Create → Particles** adds a fire. Pick another look from
  the Inspector's **Preset** menu. The scene view plays the particles while
  you edit: one-off effects replay every couple of seconds. **Start Glow**
  and **End Glow** set how far over 1 the colours go. The Inspector also
  has wind, turbulence, vortex, attract, collision, trail, ribbon and light
  rows. A line under them names what it doesn't show: curves, gradients,
  sub-emitters, a mesh and a floor. Set those in scripts, in scene files or
  in `.particles` files (the [Particle editor](#the-particle-editor) edits
  them all). They're kept when you edit the other rows. **Simulation**,
  **LOD Distance** and **Cull Distance** rows set where it runs and how far
  it reaches.
- **Examples:** `examples/oberon/campfire` has a fire that burns, smokes and
  crackles. `examples/oberon/waterfall_shrine` has a waterfall on the GPU, a
  brazier and a ward that casts flares from an effect file. In
  `examples/oberon/fps`, shots throw sparks where they hit.

## Mood recipes

Without an Environment, these recipes use the plain look. Add a preset on
top to get fog and tone mapping too.

| Look | clear_color | sun color | ambient |
|---|---|---|---|
| Noon | `(0.55, 0.78, 0.95, 1)` | `(1.0, 1.0, 1.0)` | 0.35 |
| Golden hour | `(0.98, 0.75, 0.55, 1)` | `(1.0, 0.8, 0.6)` | 0.25 |
| Night | `(0.05, 0.07, 0.15, 1)` | `(0.6, 0.7, 1.0)` | 0.15 |
| Noir | `(0.02, 0.02, 0.03, 1)` | `(1.0, 1.0, 1.0)` | 0.05 |

## See also

- [The Game Loop](game-loop.md) — when frames render
- [Scenes & Entities](scenes-and-entities.md) — transforms and the scale trick
- [Models](../oberon/models.md) — imported materials and textures
- [Cameras](cameras.md) — follow, orbit, rails, shake, zoom
- [Cookbook](../cookbook.md#cameras) — orbit cams, screen shake
- [Oberon: Graphics](../oberon/graphics.md) — tune all of this visually
- [Grass & Foliage](grass-and-foliage.md) — grass, scattered models, wind
