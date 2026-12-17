# Guide: Physics

Rapier-powered rigid bodies in 3D and 2D, a character controller, and
raycasts — stepped at a fixed rate (60 a second by default) so gameplay is
identical at any frame rate, and drawn smoothly between steps.

## Bodies

```python
at.RigidBody.dynamic()              # gravity, forces, collisions — crates, balls
at.RigidBody.fixed()                # never moves — floors, walls, platforms
at.RigidBody.kinematic_velocity()   # you set velocity; physics resolves collisions
at.RigidBody.kinematic_position()   # you set position; it pushes dynamic bodies
```

Fine-tuning: `at.RigidBody(body_type="dynamic", gravity_scale=1.0,
linear_damping=0.0, angular_damping=0.0, enabled=True)`, plus the
[body settings](#body-settings) below.

### Body settings

```python
at.RigidBody("dynamic", lock_rotation="z")         # slides, never tips over
at.RigidBody("dynamic", lock_position="z")         # stays on a 2D-style plane
at.RigidBody("dynamic", lock_rotation="xyz")       # never turns at all
at.RigidBody("dynamic", fast=True)                 # bullets, pellets, thrown spears
at.RigidBody("dynamic", max_speed=4.0)             # floats down, never runs away
```

- **Locks** freeze movement or turning along the named axes (letters
  `"x"`, `"y"`, `"z"`, or a tuple of three booleans). A locked axis
  ignores gravity, hits and impulses alike. In 2D only `lock_rotation="z"`
  means anything for turning.
- **Fast** (continuous collision) sweeps the body along its whole path
  every step, so it can't skip past something thin between two steps.
  Fixed walls and floors already stop every dynamic body this way, Fast or
  not. Fast is for hitting things that **move**: kinematic doors and
  platforms, and other bodies. It costs a little time per body, so tick
  it only on small fast things.
- **Max Speed** caps the body's speed in units a second (0, the default,
  means no cap). A crate with `max_speed=4` falls at 4 a second whatever
  the gravity.

In Oberon the Rigidbody section has **Lock Move** and **Lock Turn** rows
(X, Y, Z boxes; in 2D, Lock Move X Y and **Lock Rotation**), a **Fast**
box and **Max Speed**. [Cloud Tower](../../../examples/oberon/cloud_tower/README.md)
shows all three: crates that never tip and float down, and a hopper of
Fast pellets that never skip past a sliding gate.

## Colliders

```python
at.Collider3D.cuboid(x, y, z)   # full sizes, in the entity's own units
at.Collider3D.ball(radius)
at.Collider3D.capsule(half_height, radius)
at.Collider3D.mesh("models/platform.glb")         # the model's own triangles
at.Collider3D.convex_hull("models/crate.glb")     # shrink-wrapped around it

at.Collider2D.cuboid(x, y)
at.Collider2D.ball(radius)
at.Collider2D.capsule(half_height, radius)
at.Collider2D.polygon(points) / .segment(a, b) / .polyline(points, closed=False)
at.Collider2D.outline("sprites/rock.png", size=(1, 1))   # traced from a picture
```

2D also has polygons, segments and polylines; see [2D shapes](#2d-shapes).

Chainable material modifiers: `.friction(0.8)`, `.restitution(0.3)`
(bounciness), `.density(2.0)`, `.sensor(True)` (detect overlap without
blocking movement — pickups, triggers).

> **Colliders scale with their entity, like its mesh.** Sizes are full
> sizes (not halves) in the entity's own units: a unit cube mesh scaled by
> `Transform(scale=(40, 1, 40))` pairs with `Collider3D.cuboid(1, 1, 1)`,
> and both come out 40 × 1 × 40 m. A box stretches along each axis; a ball
> takes the largest axis; a capsule takes its length from Y and its radius
> from the larger of X and Z. The offset is scaled too. Change the scale
> while the game runs (a script, a clip) and the collider follows.
>
> Before 0.1.1, boxes, balls and capsules ignored the scale and were given
> in metres. Scene files saved then (version 1) are converted when they
> load, so they collide as they did; scripts that build scenes in Python
> need `cuboid(1, 1, 1)` where they wrote the scale out again.

### Colliders from models

`mesh` and `convex_hull` take a model file (relative to the scene, like
`MeshRenderer.model`) and build the shape from it when the scene starts,
after the model's import settings and at the entity's scale. The scene
stores only the path.

- **Mesh** is exact: rays and characters hit the real triangles, so
  ramps, arches and bevelled platforms behave as they look. Use it for
  static scenery (no rigid body, or a static or kinematic one). A triangle
  mesh has no inside, so it can't give a dynamic body mass: on a dynamic
  body it plays as its convex hull, and Oberon and **Build Game** flag it.
- **Convex hull** wraps the model like shrink-film: no dents or holes. Use
  it for dynamic bodies a box or capsule fits badly.
- Boxes, balls and capsules are still the cheapest. Prefer them when they
  fit.

An empty path, `Collider3D.mesh("")`, means the entity's own mesh: the
triangles its `MeshRenderer` draws (a custom mesh, or a model). Oberon's
**Convert to Mesh** sets this up for converted blocks.

[Blocks](../oberon/blockout.md) need no collider at all: they're static
scenery with their exact shape, holes from subtract blocks included. A
block with its own `Collider3D` collides with that collider instead.

> **2D and 3D are separate worlds.** A `Collider2D` never touches a
> `Collider3D`. Pick one per game; per entity, use the matching family.

## Physics rate and smooth motion

Physics runs in fixed steps, 60 a second unless the scene says otherwise,
whatever the screen's refresh rate. A frame runs as many steps as the
time since the last one holds (at most five; after a long stall the
backlog is dropped). So a 30 FPS phone and a 240 Hz monitor run the game
at the same speed.

A scene can set its own rate and smoothing with one **Physics Settings**
component (in Oberon: add it to any entity, usually an empty one called
"Physics"):

```python
scene.add(at.Entity("Physics").add(at.PhysicsSettings(rate=60, smooth=True)))
```

| Setting | What it does |
|---|---|
| `rate` | Steps per second, 10 to 240 (Oberon offers 30, 60 and 120). **30** halves the physics cost (phones, hundreds of bodies). **120** is steadier for fast objects and tall stacks. |
| `smooth` | **Smooth Motion** (on by default): each drawn frame shows dynamic bodies and characters part-way between their last two steps, so they move as smoothly as the screen draws instead of stuttering between 60 positions a second. It costs one step of delay (17 ms at 60). Off shows each step as it is. |

With smoothing on, an entity's `transform` holds the smoothed pose during
the frame, so cameras and labels that follow it don't jitter against it.
Physics itself always uses the true pose. Setting a position from a script
still teleports the body there at once, unsmoothed. Kinematic and fixed
bodies move when your script moves them, so they aren't smoothed.

Headless runs (`headless=True` with no `target_fps` and no `fixed_delta`)
take exactly one step per frame, since there's no real time to follow, so
tests can count frames. Give them `fixed_delta=1/60` to follow game time
instead.

## Collision layers

By default everything collides with everything. **Collision layers** let a
scene say otherwise: bullets that pass through their shooter, coins that
only the player touches, a ghost that walks through walls, or a ray that
only looks for enemies.

A scene names up to 15 layers after **Default** in its Physics Settings,
and lists the pairs that pass through each other:

```python
scene.add(at.Entity("Physics").add(at.PhysicsSettings(
    layers=["Player", "Enemies", "Bullets", "World"],
    ignore=[("Bullets", "Bullets"), ("Enemies", "Enemies")],
)))
```

Every collider is on one layer (Default unless it says otherwise), and
tilemaps and terrain have one too:

```python
at.Collider3D.ball(0.2).layer("Bullets")
at.Collider2D.cuboid(0.6, 0.9).layer("Player")
at.Tilemap.from_rows(rows, legend, collision_layer="World")
at.Terrain(size=64, collision_layer="World")
```

Two colliders touch when their layers aren't an ignored pair. A collider
can narrow that further with `collides_with`: it then only touches the
layers it lists (and only those whose own layer lets it):

```python
at.Collider3D.ball(0.35).collides_with(["World"])   # only the level
at.Collider3D.ball(0.35).collides_with(None)        # back to its layer's say
```

Layers apply to everything physical: bodies, triggers (a sensor only
reports what its layer touches), characters (a character walks through
what its layer ignores), joints' bodies, tilemaps and terrain. Rays take
`layers=` to see only those layers, Default included by name:

```python
hit = ctx.physics.raycast(eye, forward, 30, ignore=entity, layers=["Enemies", "World"])
key = ctx.physics.cast_ray(origin, direction, layers=["World"])
```

Layer names match exactly ("Default" in any case). A name that isn't in
the scene's Physics Settings counts as Default, and `automata check`
warns about it. Renaming or removing a layer in Oberon updates every
collider, tilemap and terrain in the scene.

In Oberon, the **Physics Settings** section has a **Collision Layers**
list. Click a name to rename it; the menu beside it ticks the layers it
collides with; **✕** removes it (whatever was on it goes to Default) and
**+ Add Layer** adds one. Colliders, solid tilemaps and solid terrain get
a **Layer** row, and colliders a **Collides With** row once the scene has
layers. [Sorting Yard](../../../examples/oberon/sorting_yard/README.md)
sorts falling balls with layers.

## One-way platforms

A one-way collider is solid from one side only: jump up through a ledge
from below and land on it from above.

```python
at.Collider2D.cuboid(4, 0.25).one_way()            # solid from above (0, 1)
at.Collider2D.cuboid(0.25, 4).one_way((1, 0))      # solid from the right
at.Collider3D.cuboid(4, 0.25, 4).one_way()         # solid from above (0, 1, 0)
at.Collider3D.cuboid(4, 0.25, 4).one_way(None)     # solid all round again

at.Tilemap("sprites/props.png", 16, 16, cells, one_way=[1])  # cell value 1 is one-way
```

The direction is the **solid side**, in the collider's own axes (turn the
entity and the platform turns with it). Things moving into the platform
from that side land on it; things coming from anywhere else pass through,
until they're clear of it. On a tilemap, `one_way` lists cell values whose
tiles are one-way from above (`-n` for auto-tile n-1, as in the cells); the
rest of the map stays solid.

To fall through the platform you stand on, call `drop_through` from a
script:

```python
if entity.grounded and ctx.input.just_pressed("s"):
    entity.drop_through(0.25)   # ignore every one-way platform for 0.25 s
```

It works for character controllers and for dynamic bodies. Solid colliders
stay solid. Calling it again while dropping keeps the longer time.

In Oberon, a collider has a **One-Way** box and a **Solid Side** row. For
a tilemap, pick a tile (or auto-tile) in its palette and tick **One-Way
Tile**; the list under it names every one-way tile.
[Cloud Tower](../../../examples/oberon/cloud_tower/README.md) is a tower
of one-way planks and clouds.

## 2D shapes

Besides boxes, circles and capsules, a 2D collider can be any outline:

```python
at.Collider2D.polygon([(0, 0), (2, 0), (2, 1), (1, 0.4), (0, 1)])  # solid; concave is fine
at.Collider2D.segment((0, 0), (4, 2))                              # one thin line
at.Collider2D.polyline([(0, 0), (3, 1), (6, 0)])                   # thin lines through points
at.Collider2D.polyline(corners, closed=True)                      # ...joined back to the first

# A polygon traced round a picture's opaque pixels, sized like a sprite:
at.Collider2D.outline("sprites/props.png", size=(1, 1), columns=8, frame=1,
                      flip_x=False, alpha=0.5, tolerance=1.0)
```

Points are in the collider's own axes (it turns with the entity and its
**Offset** moves it), at most 256 of them.

| Shape | Inside | Use it for |
|---|---|---|
| **Polygon** | Solid | Rocks, crates, anything that falls and tumbles |
| **Segment** | A line | Ramps, slopes, thin walls |
| **Polyline** | Lines only | Ground, tracks, hills, walls that stay put |

A **concave** polygon (one with dents) is split into convex parts for you,
so it falls and rests like any other body. A polyline is hollow: it is
solid from either side, and something inside a closed polyline stays
inside (a cage) instead of being pushed out. Give moving bodies polygons,
not polylines.

`outline` traces round the pixels whose alpha is at least `alpha` (0 to
1) in one frame of a sprite sheet (`columns`, `rows`, `frame`), keeping the
biggest opaque shape if there are several, then simplifies
the outline so no point is more than `tolerance` pixels off. It raises
`OSError` for a missing file and `ValueError` for a frame with nothing
opaque in it.

A shape that can't collide (a polygon with fewer than 3 points or with all
of them on a line, a zero-length segment) collides as a small ball and logs
a warning saying why; the `polygon`/`segment`/`polyline` builders raise
`ValueError` instead. `collider.shape` names the shape (`"Polygon"`, ...),
`collider.points` lists its points and `collider.closed` says whether a
polyline is closed.

**Tilemaps** collide as outlines too: the solid cells' edges are joined
into closed polylines round each solid area. Bodies slide and roll across
the cells without catching on the seams between them. (One-way tiles stay
one box per row, as above.)

In Oberon, the 2D view draws the selected entity's 2D collider. For a
polygon, segment or polyline, drag a point's handle to move it, double-click
a line to add a point and right-click a handle to remove one. **Outline From
Sprite** in the Collider 2D section traces the entity's sprite. See
[Oberon's 2D page](../oberon/2d.md#collider-shapes).
[Pebble Hills](../../../examples/oberon/pebble_hills/README.md) uses every
shape.

## The per-frame toolbox

```python
ctx.physics.grounded(player)                       # standing on something?
ctx.physics.velocity(entity)                       # current (vx, vy, vz)
ctx.physics.set_velocity(entity, (0, 5, 0))
ctx.physics.apply_impulse(entity, (0, 300, 0))     # one-shot kick
ctx.physics.apply_force(entity, (10, 0, 0))        # a push for one step (call it each frame)
ctx.physics.gravity() / ctx.physics.set_gravity((0, -9.81, 0))
ctx.physics.body_count()

key = ctx.physics.cast_ray(origin, direction, max_distance=100.0, exclude=player,
                           layers=None)     # layers=["World"]: only those layers
hit = ctx.physics.ray_result(key)   # (entity_id, point, normal, distance) or None
ctx.physics.water_height(x, z)      # water surface height there, or None
ctx.water.splash(entity, 2.0)       # rings and foam (scene scripts; see Water)
```

`ctx.physics2d` mirrors the essentials for the 2D world (`apply_impulse`,
`grounded`, `body_count`).

`grounded` is what the last physics step found, except that a character
whose `character_velocity` points up never counts as grounded. Physics
steps 60 times a second, but scripts run every frame. On a faster screen,
the frame after a jump can come before any step has moved the character,
and without that rule its `if grounded: vy = -2` would cancel the jump.

That `vy = -2` costs no speed: a grounded character walks level at the
speed its script gives it, on one floor or tiles, and is put back on the
ground after each move (since 0.1.1).

All of these work in Oberon's Play as well as in `run_scene` and exported
games (since 0.1.1). One difference to know: in Play a script's changes
(a velocity set, an impulse, gravity) reach the physics at the start of
the next frame, and a ray's answer comes back the frame after
`cast_ray`, as it does everywhere. So write scripts that don't depend on
a change showing up within the same frame.

## Asking about shapes

A ray is a thin line. To ask "would something this big fit there?" or
"what's around me?", sweep or place a whole shape. Behaviour scripts
(`update(entity, ctx)`) get these on `ctx.physics`, the same in Oberon's
Play and in the game:

```python
# Sweeps: the first collider the shape would touch, or None.
hit = ctx.physics.cast_sphere(origin, 0.5, direction, 20, ignore=entity)
hit = ctx.physics.cast_box(origin, (1, 2, 1), direction, 20, rotation=(0, 0.5, 0))
hit = ctx.physics.cast_circle((x, y), 0.3, (0, 1), 16, ignore=entity)   # 2D
hit = ctx.physics.cast_box((x, y), (2, 1), (0, -1), 10, rotation=0.3)  # 2D (two sizes)
if hit:
    hit.entity, hit.point, hit.normal, hit.distance

# Overlaps: every entity whose collider overlaps the shape, nearest first.
near = ctx.physics.overlap_sphere(entity, 3.0)          # an entity stands for its position
inside = ctx.physics.overlap_box((0, 1, 0), (4, 2, 4), layers=["Enemies"])
ctx.physics.overlap_circle((x, y), 0.7)                 # 2D

# Points: every entity whose collider contains the point (3D, then 2D).
ctx.physics.point((x, y, z))
```

- **Sizes are full sizes**, like colliders: `cast_box(origin, (1, 2, 1), ...)`
  sweeps a box 1 wide, 2 tall and 1 deep. Spheres and circles take a radius.
- **3D or 2D:** spheres and boxes with three sizes ask the 3D world;
  circles and boxes with two sizes ask the 2D one (its X and Y; hits have
  z = 0).
- **`rotation`** turns a box: XYZ Euler angles in radians in 3D, one
  angle in radians in 2D.
- **`distance`** is how far the shape moved before touching. A shape that
  starts out touching something hits it at distance 0, with the normal
  pointing out of it. `point` is where the two touch, on the collider hit.
- **`ignore`** skips one entity (usually the asker), **`layers`** only sees
  colliders on those [collision layers](#collision-layers) (a name or a
  list; `"Default"` included). Sensors are never seen.
- **Every question sees the colliders as they were at the start of the
  frame**, like `raycast`: things moved earlier in the same frame haven't
  moved yet as far as the questions know.
- Mesh colliders, open polylines and segments are only their surface:
  `point` inside a mesh room finds nothing, a sweep through its wall stops
  at the wall.

The engine's lower-level form, in `Game` callbacks, is
`ctx.physics.cast_shape(shape, size, origin, direction, ...)`,
`ctx.physics.overlap(shape, size, center, ...)` and
`ctx.physics.point(point, ...)` with shapes named `"sphere"`, `"box"`,
`"circle"` and `"box2d"` and half sizes; they return entity ids.

## Show Colliders

Turn on **View → Show Colliders** in Oberon, or set
`ctx.physics.debug = True` in a script (a debug key is handy), to see
every collider drawn over the game:

- **Colour = collision layer.** Default is green; each layer you add in
  Physics Settings gets its own colour, in order.
- **Shade = body type:** full colour for dynamic bodies, pale (washed
  towards white) for kinematic ones, dark for fixed ones and colliders
  without a Rigidbody.
- **Faint = sensor.** **Dimmed = asleep:** a body at rest that the physics
  has stopped simulating until something touches it.
- **Red dots = contacts:** where colliders touch this step.
- **Orange = [hit volumes](#hit-volumes):** bright while active, faint
  while resting.

```python
def update(entity, ctx):
    if ctx.input.just_pressed("c"):
        ctx.physics.debug = not ctx.physics.debug
```

It works in Play, in `run_scene` and in exported games, and while editing
(Oberon shows the colliders where they stand). The outlines are drawn
under the HUD and aren't part of the game, so turn it off before
shipping, or leave the key in as a cheat.

## Water

Every entity with a [`Water`](rendering-and-lights.md#water) component is
also a volume of water. Dynamic bodies in it get two things each step:

- **Buoyancy**: an upward push of `water density × gravity × submerged
  volume`, applied where the body is under, so a body settles at the depth
  its density gives and tilts with the waves. A body floats when its
  collider `density` is below the water's, with that fraction under.
- **Drag**: it loses speed and spin in proportion to how much of it is
  under (`drag`, default 1.0; 0 turns it off).

```python
scene.add(at.Entity("sea").add(at.Transform()).add(
    at.Water(size=(80, 80), wave_height=0.4, wave_length=20.0)))  # density=2.0
scene.add(at.Entity("crate")
    .add(at.Transform(position=(0, 2, 0)))
    .add(at.MeshRenderer.cube(size=1.0))
    .add(at.RigidBody.dynamic())
    .add(at.Collider3D.cuboid(1, 1, 1)))              # density 1.0: half under
scene.add(at.Entity("anchor")
    .add(at.Transform(position=(3, 2, 0)))
    .add(at.MeshRenderer.cube(size=0.5))
    .add(at.RigidBody.dynamic())
    .add(at.Collider3D.cuboid(0.5, 0.5, 0.5).density(6.0)))  # sinks, slowly
```

Bodies ride exactly the waves that are drawn: physics samples the same
Gerstner waves on the CPU, on the same clock. A long wave over a large
surface moves the geometry. Waves shorter than about four of the surface's
128 grid cells only ripple the shading, so they don't move bodies either.
In Oberon, set **Density** and **Drag** in the Water section of the
Inspector.

It's built to be cheap:

- Without water it costs nothing.
- Sleeping bodies are skipped, and bodies that settle on calm water fall
  asleep.
- Awake bodies away from the water cost a couple of comparisons.
- A body in the water is sampled at 1 point if small, or 8 if not (so long
  hulls pitch and roll). About 0.25 µs per floating body per step on waves,
  measured on one core.

The surface isn't solid: give the water a floor if sinking things should
stop. The [Lagoon example](../../../examples/oberon/lagoon/README.md)
floats crates and buoys, and runs a boat round the island.

### Ripples and wakes

On top of the waves, a small wave simulation runs around the camera: a
256 × 256 grid, a quarter metre per cell (64 m across), that follows the
view. Anything crossing the surface pushes it about, dynamic and kinematic
bodies alike:

- A body that **drops in** splashes: rings spread out from it, and foam.
  The harder and bigger, the bigger the splash.
- A body that **bobs** sends out small rings as it bobs.
- A body that **moves** pushes ripples ahead and leaves a V-shaped
  **wake** behind it, with a trail of foam. Ripples spread at 1.6 m/s, so
  anything faster than that (a boat) gets a proper V.
- Scripts make their own: `ctx.water.splash(position, strength)` (scene
  scripts, Oberon included) or `ctx.physics.splash((x, y, z), strength)`
  (engine scripts). `position` can be an entity; `strength` runs from 0 to
  10, and 1 is about a crate dropped from a couple of metres.

```python
def update(entity, ctx):
    if ctx.input.just_pressed("space"):
        ctx.water.splash(entity, 3.0)   # a cannonball lands here
```

Ripples are only drawn; they don't move bodies (those ride the waves).
They fade over about ten seconds. Beyond the 64 m around the view there are
none, and the field fades out toward its edges so it never ends in a seam.

### Splashes and spray

A body that hits the water faster than 1.5 m/s also throws up a **splash**:
a burst of droplets (the `"splash"` particle preset) where it went in.
Its size follows the entry speed. A crate dropped from a metre makes a
few droplets; a dive off a pier sends up a white crown. Characters splash
too, although they're moved by teleporting rather than by velocity.

On a `Water` with `wind` above 0.5, **spray** blows off the wave crests
within 25 m of the camera, carried downwind (`wave_direction`). It gets
more frequent and denser as `wind` goes up to 1. Calm water never sprays.

Both are ordinary particle entities that remove themselves once they're
done. In Rust, `PhysicsTick::splashes` lists each step's splashes (where,
how fast and how big), and `set_water_particles(false)` stops the
particles but keeps the rings.

It costs nothing until something disturbs the water and nothing again once
it calms down. While it runs, about 0.25 ms per physics step in a release
build. The engine and Oberon point it at the camera that draws the frame;
with your own `PhysicsWorld3D` in Rust, call `set_ripple_view(eye,
target)` each frame and hand `ripples()` to `DrawList::set_ripples`.

## Joints

![A door on a hinge, a rope bridge of hinged planks, and a chain of ball joints swinging a wrecking ball through a sign](../../assets/physics/joint_yard.jpg)

A **Joint** holds an entity's body to another entity's (`connected`, by
name) or to the world (`connected=None`). Both need a rigid body. An entity
has at most one joint, so a chain is each link joined to the one before it.

```python
door.add(at.Joint.hinge(axis=(0, 1, 0), connected="Door Frame",
                        anchor=(-0.54, 0, 0),            # the hinge edge, in the door's space
                        limits=(-1.7, 1.7),              # radians
                        motor=at.JointMotor(target=0.0)))  # pulls shut
link.add(at.Joint.ball(connected="Link 3", anchor=(0.2, 0, 0)))
sign.add(at.Joint.fixed(connected="Post", break_force=120.0))  # snaps past 120 N
lamp.add(at.Joint.spring(1.2, stiffness=30.0, damping=1.0, connected="Beam"))
crate.add(at.Joint.rope(3.0))                             # hangs from the world
```

| Kind | Moves | Limits | Motor | Use |
|---|---|---|---|---|
| `hinge` | turns around `axis` | angle (rad) | ✓ | doors, wheels, bridge planks |
| `ball` | swivels freely | cone (rad) | | chain links, ragdoll shoulders |
| `slider` | slides along `axis` | position (m) | ✓ | drawers, lifts, pistons |
| `fixed` | nothing | | | welds — give it a `break_force` |
| `rope` | up to `length` apart, slack closer | | | ropes, leashes |
| `spring` | pulled towards `length` apart | | | bouncy lamps, suspension |

- **`anchor`** is where the joint sits, in this entity's local space;
  `connected_anchor` is the same point in the other's. Leave that out and
  the joint holds the bodies as they were placed; a rope or spring is then
  tied to the other's centre (joined to the world: to a point above it).
- **`length=0`** (ropes and springs) means "the distance they start at".
- **`JointMotor(speed)`** turns (or slides) at `speed` rad/s (m/s);
  **`JointMotor(target=1.2)`** pulls to an angle and holds it.
  `stiffness=400, damping=80` settle in about half a second with no
  overshoot; `max_force=0` means as strong as needed.
- **`break_force`** (newtons, 0 = never) snaps the joint when it's pulled
  harder. **`collide_connected`** lets the two bodies bump each other
  (off by default, so a hinge's door and frame can overlap).
- 2D works the same with `Collider2D` bodies: hinges and balls turn around Z.

### Joints in scripts

A running joint is `entity.joint` (or `view.joint`), and `None` without one:

```python
def update(entity, ctx):
    j = entity.joint
    j.angle          # hinge angle from where it started (radians); .value for any kind
    j.force          # newtons pulling on it at the last step
    j.attached, j.broken
    j.motor_target = 1.4 if ctx.input.pressed("e") else 0.0   # or motor_speed
    j.limits = (-0.5, 0.5)      # None to free it
    j.enabled = False           # let go; True joins again
    j.connected = "Hook"        # join something else

def on_joint_broken(entity, ctx):          # once, when break_force snaps it
    print("snapped at", entity.joint.force, "N")
```

The key store reaches other entities' joints — `ctx.get("Door:joint:angle")`
— and a break also publishes `"<name>:joint:broken"` with the force.

### Joints in Oberon

**Add Component → Joint** adds a hinge, and a Rigidbody and Collider if the
entity has none. The Inspector's Joint section picks the **Type**, what it's
**Connected To** (World or any named entity), the **Anchor**, and only the
settings that type uses: hinge and ball angles in degrees, slider distances
in metres. Renaming an entity keeps joints pointed at it. The
`examples/oberon/joint_yard` example has a door, a rope bridge and a chain
to take apart.

## Moving platforms, conveyors and Force Zones

**Platforms carry what stands on them.** Give a lift, a ferry or a
turntable a kinematic Rigidbody and move it (a script, an animation, a
slider joint's motor): characters standing on it go along with it, turning
with a spinning platform, and dynamic crates ride it by friction. Nothing
to switch on.

**Conveyors** are colliders with a **surface speed**: what touches them is
carried along it, in the collider's own axes (so a belt turned 90° carries
the other way). The collider itself doesn't move.

```python
belt = at.Entity("Belt").add(at.Collider3D.cuboid(8, 0.5, 2).surface_speed((2, 0, 0)))
treadmill = at.Entity("Treadmill").add(at.Collider2D.cuboid(6, 0.5).surface_speed((-3, 0)))
```

**Force Zones** push what's inside a trigger collider on the same entity:

| Kind | Does | Strength |
|---|---|---|
| `ForceZone.directional(direction, strength)` | Steady push along the direction: wind, a current, an updraft | m/s² |
| `ForceZone.radial(strength)` | Pull toward the zone's centre (a gravity well); negative pushes away | m/s² |
| `ForceZone.impulse(direction, strength)` | Launch on entering: a jump pad. Tops speed up to `strength`, doesn't add to it | m/s |

```python
updraft = (
    at.Entity("Updraft")
    .add(at.Transform(position=(0, 3, 0)))
    .add(at.Collider3D.cuboid(2, 6, 2).sensor(True))       # the zone's shape
    .add(at.ForceZone.directional((0, 1, 0), 15.0, falloff="linear"))
)
pad = (
    at.Entity("Pad")
    .add(at.Collider2D.cuboid(1, 0.2).sensor(True))
    .add(at.ForceZone.impulse((0, 1), 12.0))
)
```

Directions are in the entity's own axes. `falloff` (`"none"`, `"linear"`,
`"smooth"`) fades the push toward the zone's edge. The trigger collider's
[layers](#collision-layers) choose what a zone affects. A push is the same
whatever a body weighs. Zones leave fixed bodies and other triggers alone.

**Characters** move as their script says, so they *read* zones rather than
being shoved:

```python
def update(entity, ctx):
    s = entity.state
    fx, fy, _ = entity.zone_force          # m/s² from the zones it's in
    s["vx"] += fx * ctx.time.delta
    s["vy"] += (fy - GRAVITY) * ctx.time.delta
    if entity.launched:                    # a jump pad, this frame only
        s["vx"], s["vy"] = entity.launched[0], entity.launched[1]
    if entity.ground is not None and entity.ground.name == "Lift":
        ...                                # what it stands on
    entity.character_velocity = (s["vx"], s["vy"], 0)
```

The engine's own controls in Oberon's Play (characters without a script)
do this for you: wind drifts the hero, pads throw it. So does a
[Character Motor](#the-character-motor).

### Force Zones in scripts

`entity.zone` is a zone's settings while the game runs: `kind`, `falloff`,
and settable `enabled`, `strength` and `direction`. Switch a fan off with
`ctx.scene["Fan"].zone.enabled = False`, or turn a current round with
`zone.direction = (-1, 0, 0)`. The key store reaches them too:
`ctx.get("Fan:zone:enabled")`.

### Force Zones in Oberon

**Add Component → Force Zone** makes the entity's collider a trigger (and
adds one if it has none) with an updraft. The Force Zone section picks the
**Type**, **Direction** (not for radial zones), **Strength**, **Falloff** and
**Enabled**, with a line saying what the strength means. Colliders (3D and
2D) have a **Surface Speed** row for conveyors. `automata check` warns about
a zone without a collider, or whose collider isn't a trigger.

## Hit volumes

A **Hit Volume** is a shape that is only **active** for part of an
animation, or while something is switched on: a fist mid-punch, a boot
mid-kick, a stomp, spikes that pop up. It isn't a collider. Nothing bumps
into it and it weighs nothing. It only reports what it touches.

- **Each thing once per activation.** One swing hits each target once,
  however long the fist stays inside it. Switch it off and on again (or
  call `restart()`) and the same things can be hit again.
- **Fast swings don't miss.** Every physics step it sweeps from where it
  was to where it is now, in steps no longer than its own thinnest part,
  so a blade moving 50 m/s still hits a thin pole it jumps right over.
- **The engine says what was touched; the game says what it means.**
  There's no health or damage built in. A hit can hurt an enemy, kick a
  ball, press a switch or break a crate. Your script decides.

```python
fist = (
    at.Entity("Fist")
    .add(at.Transform())
    .add(at.Attach("Hero", bone="hand_r"))               # swings with the hand
    .add(at.HitVolume.sphere(0.12, name="jab", on_event="jab_on", off_event="jab_off",
                             layer="PlayerHits", collides_with=["Enemies"]))
)
spikes = (
    at.Entity("Spikes")
    .add(at.Transform(position=(4, 0, 0)))
    .add(at.HitVolume.box((2, 0.3, 2), active=True))     # live from the start
)
boot = at.HitVolume.capsule(0.25, 0.08, offset=(0, -0.2, 0))  # along the bone
```

| Shape | Size |
|---|---|
| `HitVolume.sphere(radius=0.3)` | A ball |
| `HitVolume.box(size=(1, 1, 1))` | Full size along each axis (2 numbers for 2D) |
| `HitVolume.capsule(half_height=0.5, radius=0.1)` | Along the entity's Y axis: a limb, a blade |

Options on every shape: `name` (what hits carry; empty means the entity's
name), `offset` (where the centre sits, in the entity's axes), `active`,
`on_event` / `off_event`, `layer`, `collides_with` and `sensors` (also
touch trigger colliders). A size that isn't above 0 raises `ValueError`.

**What switches it.** Three things can switch a volume, and you can mix them:

1. **Animation events.** `on_event` switches it on and `off_event` off.
   The events come from the nearest animated model: the entity's own, or
   else the one it's attached to (or its parent's). If the clip that
   switched it on stops before `off_event` (another animation cut the swing
   short), it switches off by itself.
2. **Keyframe clips.** Key `hit_volume.active` on and off (see
   [Keyframe clips](../oberon/keyframe-clips.md)).
3. **Scripts.** Set `entity.hit_volume.active`.

**What it can touch.** It sits on a [collision layer](#collision-layers)
and touches what that layer touches, narrowed by `collides_with`. It never
touches the character it belongs to: the entity it's attached to or
parented under, up to the top, and anything else attached to that. So a
hero's sword can't hit the hero's own shield. Trigger colliders are
skipped unless `sensors` is on. Hidden volumes do nothing.

**2D.** A volume plays in the 2D world when its entity, or the one it
belongs to, has a 2D collider or is a sprite. That covers a platformer's
stomp under the feet, or a 2D fighter's kick.

### Hit volumes in scripts

What a volume touches comes to `on_hit(entity, ctx, hit)`. Both the
volume's own script and the script of the entity it belongs to get it, so
a hero's script hears its fist's hits:

```python
def on_hit(entity, ctx, hit):
    # hit.volume: "jab"   hit.entity: the Fist   hit.other: what it touched
    # hit.point: where (world)   hit.direction: which way the fist moved
    if hit.other is not None and "hp" in hit.other.attributes:
        hit.other.attributes["hp"] -= 10        # the game's rule, not the engine's
```

Each hit is also published on the channel `<entity>:hit:<volume>`
(`ctx.subscribe("Fist:hit:jab", ...)`, the data is the hit).

`entity.hit_volume` has settable `active`, plus `restart()` (start a new
activation: on, and what it already hit can be hit again, for a combo's
next swing), `name`, `shape`, `activations` (how many times it has
switched on) and `hits` (the latest 16, oldest first). The key store
reaches it too: `ctx.get("Spikes:hit_volume:active")`.

```python
def update(entity, ctx):                 # spikes that pulse every 2 seconds
    entity.hit_volume.active = int(ctx.time.elapsed) % 2 == 0
```

A Rust game reads the hits as events in its update:
`ctx.events().read::<automata_physics::HitEvent>()`. Like every engine
event, a hit stays readable for two frames, so keep each volume's last
`hit.seq` and skip the ones you've seen.

### Hit volumes in Oberon

**Add Component → Hit Volume** adds a ball. The Hit Volume section has the
**Name**, **Shape** (Sphere, Box, Capsule) and its size, **Offset**,
**Active**, **On Event** / **Off Event** (type the animation event names),
**Layer** and **Collides With**, and **Hits Triggers**. A line under them
says how it gets switched. To swing it with a hand or a foot, add
**Attach To Bone** as well.

The scene view draws every hit volume: bright orange when Active is on,
faint when it waits for an event, white when selected. With **Show
Colliders** on in Play, the outlines light up at the moment each volume
is active, which is the quickest way to check a swing's timing.

`automata check` reports a shape whose size isn't above 0. It also warns
about a volume that waits for animation events when neither it nor what it's
attached to is animated, and about a layer that isn't in Physics Settings.

## Projectiles

A **projectile** is anything fast that's fired or thrown and flies on its
own: a bullet, an arrow, a thrown rock, a sports ball, a fireball, or a
pattern of hundreds of shots. The engine moves them all itself, so
thousands at once are fine.

- **They never pass through thin walls.** Each physics step a shot
  sweeps along its whole move, so a bullet going 300 m/s still stops at
  a 2 cm board it would otherwise jump right over.
- **They aren't rigid bodies.** A shot has no collider and doesn't
  bounce around in the physics simulation. It follows its own simple
  flight: speed, a share of gravity, air drag, and optional homing.
- **Finished shots are reused.** A shot that ends is hidden and the next
  one fired from the same prefab takes its place, so firing a lot
  doesn't keep making new entities.
- **The engine says what was struck; the game says what it means.**
  There's no damage built in. Hits come to the same `on_hit` that
  [hit volumes](#hit-volumes) use.

A projectile is a **prefab** whose first entity has a **Projectile**. Its
model, sprite, particles or light fly with it.

```python
arrow = at.Entity("Arrow").add(at.Transform()).add(at.MeshRenderer.cube(0.05))
arrow.add(at.Projectile(60, gravity=1, on_contact="stick", name="arrow",
                        layer="PlayerShots", collides_with=["World", "Enemies"]))
at.Prefab(arrow).save("prefabs/arrow.prefab")

ball = at.Entity("Ball").add(at.Transform()).add(at.MeshRenderer.sphere(0.22))
ball.add(at.Projectile(15, radius=0.11, gravity=1, drag=0.1, on_contact="bounce",
                       bounces=8, restitution=0.7, lifetime=20, push=2))
at.Prefab(ball).save("prefabs/ball.prefab")
```

| Setting | What it does | Default |
|---|---|---|
| `speed` | Launch speed (m/s) when fired with a direction | 20 |
| `radius` | Its size as it sweeps (0: a thin line) | 0.05 |
| `gravity` | Share of the world's gravity: 0 flies straight, 1 arcs like a thrown thing | 0 |
| `drag` | How fast air slows it, per second | 0 |
| `lifetime` | Seconds before it disappears, whatever it's doing (up to 600) | 5 |
| `range` | Metres it can travel before it disappears (0: no limit) | 0 |
| `homing` | Degrees a second it turns towards its target: the middle of the target's collider, so a character is struck in the body, not at its feet (0: none) | 0 |
| `on_contact` | `"vanish"`, `"stop"`, `"stick"` or `"bounce"` | `"vanish"` |
| `bounces`, `restitution` | With bounce: how many bounces, and how much speed each keeps (0 to 1) | 3, 0.6 |
| `align` | Turns it to face where it's going (its -Z in 3D, +X in 2D) | on |
| `push` | A shove (N·s) it gives a moving physics body it strikes | 0 |
| `name` | What hits carry (empty: the entity's name) | |
| `layer`, `collides_with`, `sensors` | What it can strike, as for [collision layers](#collision-layers); `sensors` also counts trigger colliders | |

**What happens on contact.** *Vanish* ends it (a bullet). *Stop* leaves
it lying where it touched until its lifetime runs out (a thrown rock).
*Stick* leaves it stuck in what it struck, moving with it (an arrow in a
moving target). *Bounce* bounces it off the surface up to `bounces`
times, and the contact after that ends it; once it's slow enough it
comes to rest instead (a grenade, a ball).

**What it can strike.** A shot never strikes the entity that fired it,
or anything belonging to the same character (what it's attached to or
parented under), and never other shots. Hidden things are skipped.
Collision layers decide the rest.

**2D.** A shot whose prefab has a sprite or a 2D collider flies in the 2D
world, on X and Y.

### Projectiles in scripts

`ctx.projectiles.fire(prefab, position, ...)` fires a shot. Give it a
`velocity`, or a `direction` to fly at the Projectile's speed (neither:
the way the prefab faces).

```python
import math

def update(entity, ctx):
    if ctx.input.just_pressed("f"):
        ctx.projectiles.fire("prefabs/arrow.prefab", entity.transform.position,
                             direction=(0, 0, -1), owner=entity)
    if ctx.input.just_pressed("g"):                     # a ring of 24 shots
        for i in range(24):
            a = i / 24 * math.tau
            ctx.projectiles.fire("prefabs/spark.prefab", entity.transform.position,
                                 velocity=(math.cos(a) * 8, 0, math.sin(a) * 8),
                                 owner=entity)

def on_hit(entity, ctx, hit):                           # on the shooter
    # hit.volume: "arrow"   hit.projectile: the shot   hit.other: what it struck
    # hit.point, hit.normal (the surface's), hit.direction, hit.velocity
    # hit.outcome: "flying" (bounced), "resting", "stuck" or "parked" (gone)
    if hit.other is not None and "hp" in hit.other.attributes:
        hit.other.attributes["hp"] -= 10        # the game's rule, not the engine's
```

| Call | What it does |
|---|---|
| `fire(prefab, position, velocity=None, direction=None, owner=None, target=None, rotation=None)` | Fires a shot. `owner` is never struck and hears its hits; `target` is what a homing shot turns towards |
| `steer(shot, velocity=None, target=None, vanish=False, stop_homing=False)` | Changes a shot in flight (e.g. `hit.projectile`), or ends it |
| `clear(prefab=None)` | Ends every shot, or only one prefab's |
| `count(prefab=None)` | How many shots are out |
| `hits` | What shots struck since the last frame |

The owner's script gets `on_hit`, and so does the shot's own script if
its prefab has one. Each hit is also published on the channel
`<owner>:hit:<name>` (`ctx.subscribe("Hero:hit:arrow", ...)`). To tell a
shot's hit from a hit volume's, check `hit.projectile is not None`.

Requests apply after the frame's scripts, so a shot fired now flies from
the next frame. A prefab file that doesn't exist raises
`FileNotFoundError`.

A Rust game fires with `automata_core::projectiles::fire_from_prefabs`
(or `automata_physics::fire_projectiles` with its own spawner) and reads
the hits as events: `ctx.events().read::<automata_physics::ProjectileHit>()`.
Like every engine event, a hit stays readable for two frames, so skip the
ones you've seen (by shot and `seq`).

### Projectiles in Oberon

Make the shot (a small model, a sprite, a glowing particle), then
**Add Component → Projectile**, and save it as a prefab. The Projectile
section has the **Name**, **Speed**, **Radius**, **Gravity**, **Drag**,
**Lifetime**, **Range**, **Homing** and **On Contact** (with **Bounces**
and **Restitution** when it bounces), then **Push**, **Face Flight**,
**Layer** and **Collides With**, and **Hits Triggers**. A line under them
says what it does when it hits.

`automata check` looks at every prefab in the project: it reports
Projectile settings out of range, and warns about a Projectile that also
has a Rigid Body or Collider (a shot doesn't need them, and they'd get in
its way).

## Vehicles

A **Vehicle** drives the entity's dynamic Rigidbody like a car. Its
collider is the chassis (its size and density give the weight). Every
physics step the Vehicle turns three inputs into forces: `throttle`
(-1 to 1, negative brakes and then reverses), `steer` (-1 to 1, positive
turns right) and `brake` (0 to 1).

- **In 3D** it rides on its **wheels**. Each wheel casts a ray down from
  its place on the chassis. A spring and damper hold the chassis up, and
  the tyre's grip drives, brakes and corners. The chassis faces -Z with
  +Y up, as cameras and nav agents do.
- **In 2D** it's a top-down car with no wheels to simulate. The engine
  pushes along the body's +Y (the top of its sprite), **grip** stops
  sideways sliding (lower grip drifts), and it turns faster the faster it
  goes (a shorter **wheelbase** turns tighter). Seen from above, the car
  ignores gravity.

```python
kart = (
    at.Entity("Kart")
    .add(at.Transform(position=(0, 0.6, 0)))
    .add(at.MeshRenderer.model("models/kart.glb"))
    .add(at.RigidBody.dynamic())
    .add(at.Collider3D.cuboid(1.2, 0.4, 2.0))
    # Four wheels at the corners of a 1.3 x 1.6 m rectangle, their centres
    # 0.25 m below the chassis' centre: the front pair steers, the rear drives.
    .add(at.Vehicle.four_wheels(track=1.3, length=1.6, drop=0.25, radius=0.3,
                                acceleration=11, top_speed=17))
)
car = at.Entity("Car").add(at.RigidBody.dynamic()).add(at.Collider2D.cuboid(1, 2)) \
    .add(at.Vehicle(top_speed=10, grip=20))   # a top-down 2D car
```

| Setting | Means |
|---|---|
| `acceleration` | The engine's pull at full throttle (m/s²). Accelerations don't depend on weight, so a light kart and a heavy truck with the same settings drive alike |
| `braking` | Full brakes (m/s²), as far as the tyres grip |
| `top_speed`, `reverse_speed` | Fastest forward and backward (m/s; 0 means no limit, or no reverse) |
| `steer_angle` | How far the steering wheels turn at full lock (degrees). Steering eases toward its input instead of snapping |
| `grip`, `wheelbase` | 2D only: how quickly sideways sliding stops, and the distance between the axles |
| `controls` | Whether the default keys and gamepad drive it (below) |

Each `Wheel(position, radius, ...)` hangs from `position` (the top of its
suspension, in the chassis' axes) by `suspension` metres at rest, moving
`travel` either way. `stiffness` and `damping` are the spring and damper
(per unit of chassis mass, so they suit any weight), `grip` is the tyre's
friction, and `steers` / `drives` say whether it turns with the steering
and whether the engine turns it. Use as many wheels as you like: three
for a trike, six for a truck. Tanks and bikes aren't covered yet.

**Wheels you can see.** A wheel's `node` names what it turns. That's
either a node of the chassis' own model (`four_wheels` names them
`wheel_fl`, `wheel_fr`, `wheel_rl` and `wheel_rr`), or another entity with
that name that's [attached](../oberon/attachments-and-ik.md) to the chassis
or is its child. Wheels spin as they roll, turn as they steer and ride up
and down with the suspension. A static model needs **Movable Nodes** in its
[import settings](../oberon/models.md#import-settings) to keep its wheels
apart; animated models have it anyway.

**Default controls.** With `controls` on (the default), the game's keys
and gamepad drive the car: W/S or ↑/↓ (the right and left triggers, or the
left stick) for the throttle, A/D or ←/→ (the stick) to steer, Space (the
south button) to brake. Every Vehicle with controls on listens, so turn
them off on cars a script drives. A script setting any input takes the car
over: its controls switch off until it sets `controls = True`.

### Vehicles in scripts

`entity.vehicle` is the car while the game runs:

```python
def update(entity, ctx):
    car = entity.vehicle
    car.throttle = 1.0                   # stays as set until changed
    car.steer = -0.5                     # left
    if car.speed > 15:                   # m/s along its forward
        car.drive(throttle=0.0, steer=-0.5, brake=0.6)   # all three at once
    if not car.grounded:                 # every wheel off the ground
        ...
    for wheel in car.wheels:             # .grounded, .spin, .steer (degrees), .suspension
        ...
```

`car.steering` is where the steering is now (-1 to 1), easing toward
`steer`. Inputs are clamped to their ranges. The
[Kart Track](../../../examples/oberon/kart_track/README.md) example's
rival is a racing line followed this way.

### Vehicles in Oberon

**Add Component → Vehicle** gives the entity a dynamic Rigidbody and a
collider if it lacks them, and in 3D four wheels under a 1.6 × 2.6 m
chassis. The Vehicle section edits the engine, brakes, speeds and steering
(and grip and wheelbase for 2D cars), **Default Controls**, and each
wheel's **Position**, **Radius**, **Suspension**, **Travel**,
**Stiffness**, **Damping**, **Grip**, **Steers** and **Drives**. **Add
Wheel** copies the last wheel mirrored across the chassis, for quick
pairs; **Remove Wheel** drops the last. A line under the settings says
what's missing (a dynamic body, a collider, wheels, a driven wheel) or how
it's driven. In Play the keys and a gamepad drive cars with Default
Controls on. `automata check` warns about a vehicle without a dynamic body
or collider, or a 3D one with no wheels or none driven.

## Deterministic physics and snapshots

The physics is **deterministic**: the same scene fed the same inputs ends
in bit-for-bit the same state on every platform the engine runs on —
Windows, Linux, macOS (Intel and Apple Silicon), Android and the web.
Rapier's enhanced-determinism mode is always on, the engine's own physics
code avoids the platform's maths library and hash-map ordering, and every
CI run plays the same long scene (a crate pyramid, thrown balls, a chain,
floating crates, a fan, a kart, a walking character and a 2D stack, with
bodies spawned and despawned along the way) on each platform and checks the
fingerprint against the committed one (`tests/determinism/expected.txt`).
It costs nothing you can measure (within 2 % on the Lagoon, FPS and
1000/5000-body benchmarks), so there is no switch for it.

What scripts get, on `ctx.physics`:

| | |
|---|---|
| `ctx.physics.step` | The physics step number: how many fixed steps the world has taken. A restore rewinds it. |
| `ctx.physics.hash()` | A 16-hex-digit fingerprint of the world as the frame starts: the step number and every body's pose and velocity, bit for bit. Two machines (or a replay and the run it recorded) that agree on it are in the same state. |
| `ctx.physics.snapshot()` | Saves the whole physics world in memory — bodies, colliders, joints, contacts, characters, vehicles, water ripples — 3D and 2D. |
| `ctx.physics.restore(snap)` | Rewinds the physics world to a snapshot. |

```python
def update(entity, ctx):
    s = entity.state
    if ctx.input.pressed("f5"):
        s["save"] = ctx.physics.snapshot()        # opaque, in memory
    if ctx.input.pressed("f9") and "save" in s:
        ctx.physics.restore(s["save"])            # everything jumps back
    ctx.hud.text(f"step {ctx.physics.step}  {ctx.physics.hash()}", (10, 10))
```

**Step order.** Everything a frame's scripts change in the physics lands
at one point: after the scripts run and before the next step. Snapshots
are taken there first, then a restore, then the frame's impulses, forces
and velocity changes — so a snapshot taken this frame doesn't contain this
frame's changes, and changes made in the same frame as a restore apply to
the restored world. `snap.step` is the step a snapshot holds; it reads
`None` until the end of the frame that took it.

**What a restore doesn't touch.** A snapshot is the physics world, not the
game: your scripts' variables, a character's own velocity
(`character_velocity`), animation and particles carry on — save what you
need next to the snapshot. Entities despawned since the snapshot stay gone;
ones spawned since stay and keep their bodies where they are now. Colliders
without a body (walls, the floor) don't move by themselves, so they go
back where the scene has them. Snapshots live in memory only and only for
the run that made them (they're the base for rollback netcode and
replays, not a save-game format; use [save games](../oberon/scripting.md#save-games)
for that).

From Rust, both worlds have `steps()`, `state_hash()`, `save_state()` and
`restore_state(&state, &mut scene)`; `automata_physics::determinism::run`
is the check CI runs, and `automata.determinism_check()` runs it from
Python on any platform.

## Replays

Because the physics is deterministic, a run can be kept as just its
**input** and played again exactly. `ctx.replay` records every frame's
keys, mouse, touches, pads and screen size, plus the runner's own time
step and controls, to a small `.replay` file (frames that repeat the one
before take almost no room), and plays it back:

```python
def update(entity, ctx):
    if ctx.input.just_pressed("f5"):
        ctx.replay.save("replays/best.replay")   # this run, from its first frame
    if ctx.input.just_pressed("f9"):
        ctx.replay.play("replays/best.replay")   # starts the run over and replays it
```

| | |
|---|---|
| `ctx.replay.record(path=None)` | Save this run when it ends (or on `stop()`). A run is always kept from its first frame, so this can be called at any time. Returns the path |
| `ctx.replay.save(path=None)` | Write the run so far now, and keep going |
| `ctx.replay.play(path)` | Once this frame ends, start the run over and drive it with the replay's input. The player's input comes back when the replay ends (`"replay:ended"` is published with its path) or on `stop()` |
| `ctx.replay.stop()` | End recording (writing the file) and playback (the player takes over where the replay is) |
| `recording`, `playing`, `frame`, `length`, `path`, `drift` | Where things stand. `frame` counts from 1 in the run and the replay alike |
| `automata.replay_info(path)` | What a file holds without playing it: `frames`, `seconds`, `scene`, `build`, `runner`, `made`, `windowed` |

Paths are relative to the scene's folder. Without one, a replay is
`replays/<scene>-<date>-<time>.replay`. The `replays/` folder isn't part
of the game, so it never changes the build and is never exported.

**What a replay holds.** It holds the input, not the state. It also keeps
the run's random seed and the saves and settings the run started with.
Playback reads those, not the player's current saves, and doesn't write
any. Every 60 frames it stores the physics fingerprint
(`ctx.physics.hash()`). If playback stops matching, `ctx.replay.drift` gives
the frame where it went wrong, `"replay:drifted"` is published and a warning
explains why.

**Only on the build that made it.** A replay stores the game's build: a
fingerprint of every scene, script, prefab and asset in the project
(`automata.build_hash(folder)`). Change any of them and old replays are
refused with a `ReplayError` that explains it: *"best.replay was recorded
with another build of the game (…). A replay holds input, not the game
itself, so it only plays on the build that made it"*. They're refused the
same way when made in another runner (Oberon's Play, `run_scene`, an
exported game) or of another scene.

**Keeping a game replayable.** The physics already is. In scripts:

- Use `ctx.random` (or the `random` module, which each run seeds from the
  replay) for anything left to chance. Don't use the clock, `time.time()`
  or `os.urandom`.
- Use `ctx.time.delta` and `ctx.time.elapsed` for time. They come from the
  replay as recorded.
- Iterate lists and dicts, not sets of strings: string hashing changes
  from one Python process to the next.

A script edited and hot-reloaded in the middle of a run gives a replay that
may not play back the same, and saving one warns about it.

**Running replays outside a script.**
`run_scene(path, record="run.replay")` saves a run, and `replay="run.replay"`
plays one from the start (`True` for `record` picks the default name). The
`AUTOMATA_RECORD` and `AUTOMATA_REPLAY` environment variables do the same
for exported games, which is handy for bug reports. For runners, `ctx.run`
is the engine's side: the frame's exact time step (`delta_ns`), `feed()` to
supply the next frame's step and vehicle controls, and `restart()` to start
the simulation over.

**In Oberon,** the toolbar's **●** button plays and records. The **Replay
bar** plays replays back and scrubs through them: drop the knob anywhere and
the run starts over and runs ahead to that frame, exactly as recorded,
scripts included. **Take Over** gives you the controls from that point. See
[Replays in Play](../oberon/scripting.md#replays).

## The character controller

The platformer recipe — tight movement that still collides and climbs
slopes:

```python
player = (
    at.Entity("player")
    .add(at.Transform(position=(0, 1.4, 0)))
    .add(at.MeshRenderer.cube(size=0.9, color=ORANGE))
    .add(at.RigidBody.kinematic_velocity())       # 1. we own the velocity
    .add(at.Collider3D.capsule(0.5, 0.4))         # 2. capsule slides over edges
    .add(at.CharacterController(snap_to_ground=0.5))  # 3. kinematic solver
    .add(at.CharacterVelocity())                  # 4. per-frame drive input
)
```

```python
def on_update(self, ctx):
    player = ctx.scene["player"]
    dx = self.controls.axis("move_x", ctx.input)
    if ctx.physics.grounded(player):
        self.vy = -1.0                             # stay snapped to ground
        if self.controls.just_pressed("jump", ctx.input):
            self.vy = JUMP_SPEED
    else:
        self.vy -= GRAVITY * ctx.time.delta
    player.character_velocity = (dx * WALK_SPEED, self.vy, 0.0)
```

`CharacterController` options (all keyword-only):

| Option | Default | What it does |
|---|---|---|
| `snap_to_ground` | `None` | Pulls a walking character down onto ground up to this many metres below, so it stays on slopes and steps it walks down. `None`: it comes down only as fast as it moves down |
| `autostep` | `None` | Climbs ledges up to this high while walking into them (`None`: off) |
| `max_slope_climb_angle` | `0.785` (45°) | Steepest slope it can walk up, in radians |
| `min_slope_slide_angle` | `0.524` (30°) | Slopes steeper than this slide it down when it stands still |
| `offset` | `0.05` | The gap kept between the character and what it touches, in metres |
| `slide` | `True` | Slides along walls it walks into, instead of stopping |
| `mode` | `"normal"` | `"normal"`, `"no_events"` (collides without reporting it) or `"ghost"` (walks through everything) |

**How a standing character moves.** While it's on the ground and not
jumping, each step lifts it by its `offset`, walks it level, then puts it
back down onto the ground: by as far as it rose plus the move's own drop,
or by `snap_to_ground` when that's more. So bumps and the seams between
floor tiles never stop it, while walls still do and slopes lift it. Ground
steeper than `max_slope_climb_angle` isn't ground: it slides down it.

## The character motor

Most games want the same walk: ease up to speed and back down, steer less
in the air, turn to face where it walks, forgive a jump pressed a moment
late (coyote time) or early (a jump buffer), fall under gravity. A
**Character Motor** does all of that in the engine, every physics step,
so a character moves the same in Oberon's Play, `run_scene`, exported
games and web builds, at any frame rate. Its script only says where to go:

```python
hero = (
    at.Entity("Hero")
    .add(at.Transform(position=(0, 1, 0)))
    .add(at.RigidBody.kinematic_position())
    .add(at.Collider3D.capsule(0.4, 0.3))
    .add(at.CharacterController(snap_to_ground=0.2))
    .add(at.CharacterMotor(speed=6.0))   # or CharacterMotor.platformer() side-on
)
```

```python
def update(entity, ctx):
    keys = ctx.input
    entity.motor.move(keys.axis("a", "d"), keys.axis("w", "s"))  # forward is -z
    if keys.just_pressed("space"):
        entity.motor.jump()
```

- `move(x, z)` walks along +X and +Z (each -1 to 1; longer is shortened
  to 1, so diagonals aren't faster) until asked otherwise; `stop()` is
  `move(0, 0)`. A side-on (2D) character uses `x` only: `move(x)`.
- `jump()` jumps at once when it stands (or walked off a ledge less than
  `coyote_time` ago), else as soon as it lands within `jump_buffer`.
- `grounded`, `velocity` and `moving` tell how it's going. Setting
  `velocity` is a knockback, a dash or a launch: it eases back to walking.
- Its settings can change as it runs (`entity.motor.speed = 9` to
  sprint): `speed`, `acceleration`, `deceleration`, `air_control` (0 to
  1), `turn_speed` (0: never turns; 3D only), `jump_speed`, `gravity`,
  `max_fall_speed`, `coyote_time`, `jump_buffer`.
- Force Zones push it and jump pads throw it by themselves.

`CharacterMotor()` has the `3d` new-project template's feel and
`CharacterMotor.platformer()` the `2d` one's (quicker, higher jumps, harder
falls, no turning). The motor sets the character's velocity every step, so
it replaces writing `character_velocity` by hand; without a motor that
still works as before. The key store reaches its settings too:
`ctx.get("Hero:motor:speed")`.

In Oberon, **Add Component → Character Motor** adds it (and a Character
Controller, a body and a collider when they're missing); a 2D entity gets
the platformer feel. Its section has a row per setting. `automata check`
warns about a motor without a Character Controller.

## Common pitfalls

- **Bodies stutter on a fast screen:** check the scene's Physics Settings
  haven't turned Smooth Motion off.
- **Something passes through what it should hit:** check the two layers
  aren't an ignored pair in Physics Settings, that the collider's
  Collides With lists the other's layer, and that `automata check`
  doesn't warn about a misspelt layer name.
- **A bullet skips past a moving door:** tick **Fast** on the bullet's
  Rigidbody (or make the door thicker).
- **Can't jump up through a ledge:** its collider isn't One-Way, or the
  Solid Side points the wrong way; for tiles, check the tile is ticked
  **One-Way Tile**.
- **Player falls through the floor:** the collider doesn't match the mesh
  (both scale with the entity: a unit cube wants `cuboid(1, 1, 1)`), or
  the floor lacks `RigidBody.fixed()`.
- **Kinematic character never moves:** you set `Transform.position` instead
  of `character_velocity` — the solver only sees the velocity component.
- **A shape cast hits the asker:** pass `ignore=entity`; the sweep starts
  inside your own collider otherwise, and hits it at distance 0.
- **Not sure what's colliding with what:** turn on **Show Colliders**
  (View menu, or `ctx.physics.debug = True`): outlines show each
  collider's real shape and layer, and red dots where things touch.
- **A Force Zone does nothing:** its collider must be a trigger (Is
  Trigger), its layers must reach what it should push, and characters only
  feel it through `entity.zone_force` / `entity.launched` in their script.
- **A joint drifts apart or explodes:** the bodies are very different in
  mass (a 1 kg link holding a 1000 kg ball). Raise the light ones' collider
  `density`, or lower the heavy one's.
- **A joined pair pushes itself apart:** they overlap and you turned on
  `collide_connected`; leave it off.
- **Two runs drift apart:** something outside the physics differs — a
  random number without a fixed seed, real time (`time.time()`) in game
  logic, or input read at a different frame. Compare
  `ctx.physics.hash()` frame by frame to find the first step that differs.
- **Dynamic body jitters against a wall:** that's restitution/friction;
  try `friction(0.2)` on the wall or clamp velocity yourself.

## See also

- [Scenes & Entities](scenes-and-entities.md) — component basics
- [Cookbook](../cookbook.md#movement) — coyote time, jump buffering
- [API Reference](../api-reference.md#physics-ctxphysics)
