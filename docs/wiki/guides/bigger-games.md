# Bigger Games: Putting the Pieces Together

A small game fits in one scene and a script or two. A bigger one, a
third-person game with a world to cross and things to fight, uses the same
pieces, just more of them at once. This guide walks through
[The Old Road](../../../examples/oberon/old_road/README.md), an example
game that uses most of them, and shows where each piece comes from.

![The Old Road: the fort's training yard](../../assets/old_road.png)

The rule the engine follows: **it gives you general building blocks, and the
game's rules live in your scripts.** There's no "melee system", no health
component and no lock-on mode. There are hit volumes, attributes, camera
tools, projectiles and a time scale, and The Old Road builds a small
action game out of them in four scripts. The same blocks make a
platformer, a sports game or a puzzle game.

| What the game does | Engine block | Where to read more |
|---|---|---|
| A world bigger than one scene, loaded around the player | World streaming | [Big Worlds](world-streaming.md) |
| A character that walks on slopes and steps up kerbs | Character controller, foot IK | [Physics](physics.md#the-character-controller), [Attachments & IK](../oberon/attachments-and-ik.md#feet-on-ground) |
| Fists that strike only while the arm is out | Hit volumes, animation events, attach to bone | [Physics](physics.md#hit-volumes), [Models](../oberon/models.md#animation-events), [Attachments & IK](../oberon/attachments-and-ik.md#attach-to-bone) |
| A second press during a jab becomes a cross | Buffered input | [Input](input.md#buffered-presses-and-holds) |
| Thrown stones and homing bolts | Projectiles and prefabs | [Physics](physics.md#projectiles) |
| Locking on to a target and keeping both in shot | Camera target groups and picking | [Cameras](cameras.md#target-groups-and-picking-targets) |
| A hit that feels solid; a slow-motion finish | Time control | [Scripting](../oberon/scripting.md#time-control) |
| Health, groups, "3 of 3 standing" | Attributes, messages, the HUD | [Scripting](../oberon/scripting.md) |

## The world: cells and the main scene

The Old Road is 256 by 128 metres, cut into eight cells of 64 m. Each cell
is an ordinary scene: a terrain, grass, the props on it, and any training
dummies. `level.ron`, the main scene, holds only what is always there:
the sky, the sun, the player, her fists, the camera, the **World Streamer**
and the game's rules. As she walks, the cells ahead load in the background
and the cells behind unload. The far ones show baked stand-ins on the
skyline.

Two habits keep this simple:

- **Wait for the ground.** The player script does nothing until
  `ctx.world.ready` says the cells round her are in, so she never falls
  through ground that isn't there yet. After a respawn it waits again.
- **Give changeable things unique names.** The streamer remembers what
  changed in a cell when it unloads (matched by name), so a dummy you
  knocked down is still down when you come back.

`build_level.py` writes the whole world from one height function, so the
terrain in each cell joins its neighbours and the road runs straight across
cell edges. Building the world in Oberon's **World** tab works just as well.

## The character: controller, animation, feet

The Wayfarer is the mannequin model with an **Animation** (foot IK on), a
kinematic **Rigid Body**, a capsule **Collider** and a **Character
Controller**. `scripts/wayfarer.py` sets `entity.character_velocity` every
frame. That velocity is relative to the camera, with acceleration, a turn
towards where she's going, gravity and a jump. The script then picks the
clip from her speed: idle, walk, jog or sprint.

Nothing here is specific to action games. A platformer or a walking
simulator uses the same controller.

## Strikes: hit volumes that follow the animation

Each fist is its own entity with a **Hit Volume** (a small sphere) that is
**attached** to the hand bone. The volume isn't live all the time.
`on_event` and `off_event` name **animation events** in the model's import
settings (`models/mannequin.glb.import.ron`):

```ron
(clip: "Punch_Jab", time: 0.12, name: "jab_on"),
(clip: "Punch_Jab", time: 0.42, name: "jab_off"),
```

So the left fist strikes only while the jab's arm is out. When it touches
something solid, `on_hit(entity, ctx, hit)` runs in the player's script
with `hit.volume` ("jab"), `hit.other` (what was struck) and `hit.point`.

What a hit *means* is up to the game. The Old Road lowers the struck
thing's `health` attribute and freezes time for a few hundredths of a
second (`ctx.time.freeze`), a "hit stop" that makes a blow feel solid. A
sports game would kick a ball with the same volume instead.

**Combos are input buffering.** `ctx.input.buffered("punch", 0.35)` is
true if punch was pressed in the last 0.35 s, and spends the press. Ask
it once the jab is far enough along, and a press made early in the jab
becomes the cross.

## Shots: projectiles from prefabs

A throw plays the throwing clip, and its `release` event fires the shot:

```python
ctx.projectiles.fire("prefabs/stone.prefab", hand, velocity=v, owner=entity)
ctx.projectiles.fire("prefabs/bolt.prefab", hand, direction=aim, owner=entity, target=foe)
```

The prefab's **Projectile** says how it flies. The stone falls under
gravity and bounces. The bolt glows (a sphere and a point light in the
prefab), flies straight and **homes** in on its `target`: it turns towards
the middle of the target's collider, so it strikes a character in the body,
not at the feet. Shots that hit come to the same `on_hit`, with
`hit.volume` set to the projectile's name. Fired shots are pooled, so
throwing a hundred stones doesn't make a hundred entities.

The stone is aimed by the script, not the engine: `lob()` in
`wayfarer.py` works out the throw that lands on the target. Aiming is a
rule of the game.

## Lock-on: camera tools

`scripts/camera.py` is a third-person orbit camera. The mouse turns it, and
a ray cast from her head keeps it out of walls. Tab locks on, using three
general camera tools:

```python
foe = cam.pick(dummies, max_distance=22, ignore=player)          # nearest the middle of the screen
cam.frame([player, (foe, 0.6)], min_distance=5.5)               # keep both in shot
ctx.hud.image("builtin:ring", *cam.to_screen(foe_chest), size=(44, 44))
```

`cam.pick(..., current=foe, step="right")` finds the next one along for
**Q** and **E**. The camera stores its target's name in an attribute, where
the player script reads it to face the target, step in to punch, lob
stones and aim bolts. The same tools keep two co-op players in one shot,
or put a marker over a quest giver.

## Moments: time control

`ctx.time.scale` is how fast the game runs. When the last dummy of a group
falls, `scripts/game.py` sets it to `0.25` for a moment and puts up "You
cleared the training yard". Cameras and HUD timers that use
`ctx.time.real_delta` keep real time while everything else slows down. An
entity with `entity.time_scale = 1.0` is left out of slow motion (a
player who moves at full speed through bullet time).

## Rules: attributes and messages

The game's state is plain data:

- Each dummy has `health` and `group` **attributes**, set in the cell and
  shown in the Inspector.
- `wayfarer.py` lowers `health`. `dummy.py` notices the drop and reacts:
  it flinches, or falls and publishes `dummy:down`. While it's down,
  `entity.solid = False` switches its collider off, so she can step over
  it and her shots fly on. After a while it gets back up.
- `game.py` subscribes to `dummy:down`, counts who's still standing (for
  the HUD) and decides when it's time for slow motion.

No script calls another. Each one reads attributes and listens for
messages, so you can swap one out, say a dummy for a foe that fights back,
without touching the rest.

## Testing a bigger game

`examples/oberon/old_road/tests` runs the level headless with scripted
input. Tab locks on, and a jab and a cross knock a dummy down. Bolts home
in. The last dummy falling slows time. A streamed level needs one extra
habit in tests: frames run much faster than real time, so the test's
update callback waits a few milliseconds while `ctx.world.ready` is false,
and the cells stream in as they would in a real game. See
[Testing](testing.md).

## See also

- [The Old Road](../../../examples/oberon/old_road/README.md): the example
- [Big Worlds](world-streaming.md), [Physics](physics.md),
  [Cameras](cameras.md), [Input](input.md)
- [Scripting in Oberon](../oberon/scripting.md)
