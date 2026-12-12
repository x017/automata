# Guide: Cameras

How the engine picks a view, the two camera types, and the patterns
almost every game needs: follow, orbit, rails, shake, and zoom.

If you build scenes in Oberon, read [Oberon: Cameras](../oberon/cameras.md)
as well. It covers the editor tools (frustums, preview, Look Through) and
the `entity.camera` scripting helper.

## The rules

- A camera is a **component**. Put `at.Camera3D` or `at.Camera2D` on any
  entity.
- The **first entity** with a `Camera3D` is the view for meshes. The first
  with a `Camera2D` is the view for sprites.
- No `Camera3D` means meshes are seen from `(0, 0, 5)` looking at the
  origin. No `Camera2D` means sprites use screen pixels.
- Cameras are plain values. To move one, **assign a new camera** every
  frame. It applies after your update, like every other write.

## Camera3D

```python
at.Camera3D(position=(0, 3.5, 9), target=(0, 1, 0), fov=60.0)
```

| Argument | Meaning |
|---|---|
| `position` | Where the eye is |
| `target` | The point it looks at. "Up" is always world +Y |
| `fov` | Vertical field of view in **degrees** |

The aspect ratio follows the window automatically. Near and far clip are
0.1 and 1000 when built from Python; Oberon lets you edit them.

## Camera2D

```python
at.Camera2D(center=(0, 0), half_height=100.0)
```

`half_height` is how many world units fit between the screen centre and
its top edge. Halve it to zoom in 2×.

## Follow camera

The basic pattern stores the camera state on your game object, eases it
toward a goal every frame, and assigns a new camera.

```python
import math
import automata as at


class Game(at.Game):
    def on_start(self):
        self.cam = [0.0, 4.0, 10.0]
        self.load_scene(build_level())

    def on_update(self, ctx):
        px, py, pz = ctx.scene["player"].transform.position
        goal = (px, py + 3.0, pz + 8.0)
        k = 1.0 - math.exp(-8.0 * ctx.time.delta)   # frame-rate independent
        self.cam = [c + (g - c) * k for c, g in zip(self.cam, goal)]
        ctx.scene["camera"].camera_3d = at.Camera3D(
            position=tuple(self.cam), target=(px, py + 0.6, pz)
        )
```

Why `1 - exp(-rate * dt)` and not `rate * dt`? It gives the same feel at
30 fps and at 240 fps, and it can never overshoot.

## Orbit camera

```python
def on_update(self, ctx):
    turn = float(ctx.input.pressed("e")) - float(ctx.input.pressed("q"))
    self.yaw += turn * 2.0 * ctx.time.delta
    px, py, pz = ctx.scene["player"].transform.position
    ctx.scene["camera"].camera_3d = at.Camera3D(
        position=(px + 9 * math.sin(self.yaw), py + 3.5, pz + 9 * math.cos(self.yaw)),
        target=(px, py + 0.6, pz),
    )
```

To make movement camera-relative, rotate the input by the yaw:

```python
f = float(ctx.input.pressed("w")) - float(ctx.input.pressed("s"))
r = float(ctx.input.pressed("d")) - float(ctx.input.pressed("a"))
s, c = math.sin(self.yaw), math.cos(self.yaw)
vx, vz = r * c - f * s, -r * s - f * c
```

## Camera rail (cutscenes)

Move along a list of keyframes with smooth easing:

```python
SHOTS = [  # (time, position, target)
    (0.0, (-8, 2, 8), (0, 1, 0)),
    (3.0, (8, 3, 6), (0, 1, 0)),
    (6.0, (0, 12, 0.1), (0, 0, 0)),
]

def lerp(a, b, t):
    return tuple(x + (y - x) * t for x, y in zip(a, b))

def smooth(t):
    return t * t * (3 - 2 * t)

def rail(time):
    for (t0, p0, a0), (t1, p1, a1) in zip(SHOTS, SHOTS[1:]):
        if time <= t1:
            k = smooth((time - t0) / (t1 - t0))
            return lerp(p0, p1, k), lerp(a0, a1, k)
    return SHOTS[-1][1], SHOTS[-1][2]

def on_update(self, ctx):
    position, target = rail(ctx.time.elapsed)
    ctx.scene["camera"].camera_3d = at.Camera3D(position=position, target=target)
```

## Screen shake

Shake the *target* a little, not the position. It reads as impact without
making the player feel ill.

```python
import random

def on_update(self, ctx):
    self.trauma = max(0.0, self.trauma - ctx.time.delta * 1.5)
    amount = self.trauma ** 2 * 0.3
    jitter = tuple(random.uniform(-amount, amount) for _ in range(3))
    tx, ty, tz = self.look
    ctx.scene["camera"].camera_3d = at.Camera3D(
        position=self.eye, target=(tx + jitter[0], ty + jitter[1], tz + jitter[2])
    )

# on a hit:  self.trauma = min(1.0, self.trauma + 0.6)
```

## Zoom

Animate `fov`: about 60 normally, 30–40 when aiming, 75+ while sprinting
for a sense of speed.

```python
goal = 35.0 if ctx.input.pressed("z") else 60.0
self.fov += (goal - self.fov) * min(1.0, 10 * ctx.time.delta)
```

## Target groups and picking targets

Two helpers that third-person, racing and sports cameras share. Lock-on is
one thing you can build with them.

- **A target group** keeps several things in frame at once: two players
  on one screen, a player and what they're fighting, the front of a race.
  The camera looks at the group's centre and backs off just far enough
  that everyone fits. A member with more **weight** pulls the centre
  towards itself, so `(player, 1)` and `(enemy, 0.5)` keeps the player
  nearer the middle.
- **Picking** chooses what's nearest the middle of the screen, in front of
  the camera and on screen. It can also step to the next one left or
  right of the current one, for flicking between targets.

Every `Camera3D` has them in plain Python games:

```python
def on_update(self, ctx):
    view = ctx.scene["camera"].camera_3d
    p1 = ctx.scene["p1"].transform.position
    p2 = ctx.scene["p2"].transform.position
    goal = view.frame_group([p1, p2], direction=(0, -0.6, -1), min_distance=6)
    ctx.scene["camera"].camera_3d = view.eased(goal, 5.0, ctx.time.delta)   # glides

    foes = [e.transform.position for e in ctx.scene if e.name.startswith("drone")]
    nearest = view.pick(foes, max_distance=30)              # an index, or None
    if nearest is not None:
        x, y = view.to_screen(foes[nearest], size=(1280, 720))
        ctx.screen.image("sprites/reticle.png", x, y)
```

`frame_group` and `pick` take the screen `size` (1280×720 unless you say),
because a wide screen fits more side to side. `pick` doesn't check walls;
leave out what a raycast says is hidden before asking. `eased` moves part
of the way each frame, the same at any frame rate.

A Rust game has the same: `Camera3D::frame_group`, `pick_target` (with a
line-of-sight test you pass in), `to_view` and `ease_towards` in
`automata_renderer::camera_aim`.

Behaviour scripts get `ctx.camera.frame`, `pick`, `can_see` and
`to_screen`, which also check line of sight through the physics world.
See [Oberon: Cameras](../oberon/cameras.md#target-groups-and-lock-on).

## Several cameras

Only the first camera renders. To cut between views, mark each shot with
an empty entity: its position is the eye, and a Vec3 attribute `look`
holds the target. Then copy the shot you want into the main camera:

```python
shot = ctx.scene["shot_door"]
ctx.scene["camera"].camera_3d = at.Camera3D(
    position=shot.transform.position, target=shot.attributes["look"]
)
```

## Behaviour scripts

Scripts attached in Oberon (and run with `at.run_scene`) get a helper that
does the bookkeeping for you:

```python
def update(entity, ctx):
    ctx.camera.follow(ctx.scene["Player"], offset=(0, 3, 8), smooth=8)
    ctx.camera.fov = 70 if ctx.input.pressed("shift") else 60
```

See [Oberon: Cameras](../oberon/cameras.md#driving-a-camera-from-a-script).
