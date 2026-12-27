# Scripting in Oberon

You write gameplay as **behaviour scripts**. A behaviour script is a Python
file with up to three functions, and you attach it to an entity. Oberon
calls those functions while the scene plays.

```python
# scripts/spinner.py
SPEED = 1.5  # radians per second


def start(entity, ctx):
    entity.state["turns"] = 0
    print(f"{entity.name} is spinning")


def update(entity, ctx):
    x, y, z = entity.transform.rotation_euler
    entity.transform.rotation_euler = (x, y + SPEED * ctx.time.delta, z)


def stop(entity, ctx):
    print("stopped")
```

All three functions are optional.
- `start(entity, ctx)` runs once, on the entity's first Play frame.
- `update(entity, ctx)` runs every frame.
- `stop(entity, ctx)` runs when you press Stop.

## Types and completion

Add type hints, and your editor knows the whole API. Typing `ctx.` lists
everything with its documentation, and a misspelt `entity.animaton` is
underlined before you press Play:

```python
from __future__ import annotations

from typing import TYPE_CHECKING

if TYPE_CHECKING:  # types for your editor; nothing is imported when it runs
    from automata.script_api import Context, Entity


def update(entity: Entity, ctx: Context) -> None:
    entity.character_velocity = (ctx.input.axis("a", "d") * 5.0, 0.0, 0.0)
```

New scripts from Oberon, and projects from
[`oberon new`](command-line.md), start like this. The types come from
`automata.script_api`, which ships with the engine. Projects made by
`oberon new` have it in `.venv`, together with the basedpyright language
server, so VS Code, PyCharm and Oberon's [code editor](code-editor.md)
complete and check scripts with no setup.

Members that can be missing are typed `Optional`. For example,
`entity.animation` is `None` without an Animator:

```python
if entity.animation is not None:
    entity.animation.play("Run")
```

`pyrightconfig.json` in new projects reports unguarded uses as warnings.

## Attach a script

- **Inspector → Script → Add Script** makes `scripts/<name>.py`, named
  after the entity (`Red Crate` → `scripts/red_crate.py`), and attaches it
  in one click. If that file already exists, the button reads **Attach
  Script** and attaches it.
- **Choose…** beside it (or **Add Component → Script…**, or right-click
  an entity → **Attach Script…**) picks an existing `.py` file or takes a
  new name.
- A new file starts from a template: a small character controller with a
  cheat-sheet docstring.
- The script path is saved **relative to the scene file**. You can move the
  project folder and the link still works.

Several entities can share one script. Each entity gets its own `entity`
handle and its own `entity.state`.

### Which scripts touch this entity?

Select a model, by clicking its mesh in the Scene view or its row in the
Hierarchy. The Inspector's **Script** section lists every script behind it,
each with an **Edit** button:
- **its own script**, with **Edit Script** and **Detach**;
- **On its parents**: the scripts on the entities it's attached to
  (**Attach To**), nearest first, up the whole chain;
- **Used by name**: lines of project scripts that look it up by name,
  such as `ctx.scene["Crate"]` or `ctx.scene.find('Crate')`. **Edit** opens
  the script at that line. Commented-out lines don't count. After five
  lines, a button opens the rest in [Search in Scripts](code-editor.md#find-a-script).

To open the script as soon as you select something, set **Settings →
Script Editor → Open script on select**:
- **Tab** opens it in a tab and keeps the Scene in front. If a script is
  already in front, the selected entity's script replaces it there.
- **Switch** opens it and shows it.

Either way, Oberon opens the entity's own script first, then its nearest
parent's, then the first script that uses its name.

## The frame model

Every frame, Oberon sends the scene state to the Python runner. The runner
calls every script, and the scripts' changes come back and apply before the
frame renders. Two rules follow from this:

1. **Reads see the start of the frame**, plus every write made earlier in
   the same frame, by any script. All scripts share one handle per entity.
2. **Writes reach the simulation after all scripts have run.** Physics,
   rendering and sound see the frame's final values. If two scripts set the
   same value, the last one wins.

So when four drones each run
`ctx.scene["Player"].attributes["health"] -= 5` in one frame, the player
loses 20 health, not 5. A despawn also lands at the end of the frame:
other scripts can still find the entity until then.

`run_scene` follows the same rules, because both runners use the same code
for `entity` and `ctx`.

## `entity`

| Member | Meaning |
|---|---|
| `entity.name`, `entity.id` | Name from the hierarchy; stable numeric id |
| `entity.transform.position` | `(x, y, z)`. Read it, or assign a tuple |
| `entity.transform.rotation_euler` | `(x, y, z)` in **radians** (the Inspector shows degrees) |
| `entity.transform.scale` | `(x, y, z)` |
| `entity.transform.translate(d)` / `.rotate(d)` | Add a delta to the position / rotation |
| `entity.character_velocity` | Set it to move a Character Controller |
| `entity.grounded` | True when a character is standing on something |
| `entity.attributes["key"]` | Custom values from the Inspector; read and write like a dict |
| `entity.camera` | The entity's camera, or `None` ([Cameras](cameras.md)) |
| `entity.audio.play()` / `.stop()` | Start (or restart) / stop the entity's Audio Source ([Audio](audio.md)) |
| `entity.audio.playing` | Whether the Audio Source was playing at the start of the frame |
| `entity.video.play()` / `.pause()` / `.resume()` / `.stop()` / `.skip()` / `.seek(t)` | Control the entity's Video Player ([Video](video.md)); `None` without one |
| `entity.video.playing` / `.paused` / `.finished` / `.skipped` / `.time` / `.duration` | Where the video is, at the start of the frame |
| `entity.animation.play("Running", loop=True, fade=0.2)` | Blend to a clip of the entity's animated model over `fade` seconds. An unknown clip raises `KeyError`. Asking for the clip that's already playing does nothing, so it's safe every frame ([Animation](models.md#animation)) |
| `entity.animation.stop(fade=0)` | Blend back to the rest pose |
| `entity.animation.clip` / `.time` / `.playing` / `.clips` | The current clip, seconds into it (assign to jump), whether it's playing (False once a one-shot ends), and every clip name. `.speed` and `.root_motion` can be set too |
| `entity.animation.set("speed", 3.0)` / `.trigger("jump")` | Steer the entity's [animation graph](animation-graphs.md): set a parameter, or fire a trigger. Unknown names raise `KeyError`, the wrong kind `TypeError` |
| `entity.animation.state` / `.layer_state("Arms")` / `.get("speed")` | Where the graph is (its first layer's state, or another layer's) and a parameter's value. Also `.parameters`, `.layers`, `.in_transition`, `.state_time`, `.graph` (assign a path to switch graphs) and `.play_state("Dance", layer=None, fade=0.2)` |
| `entity.animation.look_at(target)` / `.reach("Palm2.R", target)` | Turn the head towards, or reach a hand for, an entity, a name or a point; `None` stops. `.foot_ik` plants the feet on the ground ([Attachments & IK](attachments-and-ik.md)) |
| `entity.attach("Robot", "Head", position=…)` / `.detach()` / `.attached_to` | Follow a bone of another entity (a sword picked up into a hand), or let go ([Attachments & IK](attachments-and-ik.md#picking-things-up-from-a-script)) |
| `entity.nav.go("Player")` / `.stop()` / `.arrived` / `.path` | Send a Nav Agent somewhere (a point, an entity or a name); it finds the way round walls and takes the jumps ([Navigation](navigation.md#nav-agents)) |
| `entity.ragdoll.on(push=(0, 50, -300))` / `.off()` / `.resting` / `.hips` | Make a character go limp (with a shove), and stand it back up where it fell once it has come to rest ([Ragdolls](ragdolls.md)) |
| `ctx.nav.path(a, b)` / `.nearest(p)` / `.reachable(a, b)` | Ask the navigation mesh for the shortest walkable way ([Navigation](navigation.md#paths-from-scripts)) |
| `ctx.ai.can_see(entity, "Player")` / `ctx.ai.hear(entity)` | Sight (a cone, blocked by walls) and hearing (noises made with `ctx.ai.noise`) ([AI](ai.md#sight)) |
| `ctx.ai.state_machine({...})` / `ctx.ai.selector(...)` | State machines and behaviour trees for enemy brains ([AI](ai.md)) |
| `entity.joint` | The entity's Joint while it runs, or `None`: `.angle`, `.value`, `.force`, `.attached`, `.broken`; set `.motor_target`, `.motor_speed`, `.limits`, `.enabled`, `.connected`. `on_joint_broken(entity, ctx)` runs when it snaps ([Physics → Joints](../guides/physics.md#joints)) |
| `entity.hit_volume` | The entity's Hit Volume, or `None`: set `.active`, call `.restart()`; read `.name`, `.shape`, `.activations`, `.hits`. What it touches comes to `on_hit(entity, ctx, hit)` on its script and on the script of what it's attached to ([Physics → Hit volumes](../guides/physics.md#hit-volumes)) |
| `entity.zone` | The entity's Force Zone, or `None`: `.kind`, `.falloff`; set `.enabled`, `.strength`, `.direction` ([Physics → Force Zones](../guides/physics.md#moving-platforms-conveyors-and-force-zones)) |
| `entity.motor` | The entity's Character Motor, or `None`: `.move(x, z)`, `.jump()`, `.stop()`; read `.grounded`, `.moving`; read or set `.velocity` and its settings (`.speed`, `.jump_speed`, `.gravity` …) ([Physics → The character motor](../guides/physics.md#the-character-motor)) |
| `entity.vehicle` | The entity's Vehicle, or `None`: set `.throttle`, `.steer`, `.brake` (or `.drive(t, s, b)`), read `.speed`, `.grounded`, `.steering`, `.wheels`. Setting an input turns its default controls off ([Physics → Vehicles](../guides/physics.md#vehicles)) |
| `entity.zone_force`, `entity.launched`, `entity.ground` | What a character feels: the zones' push (m/s²), a jump pad's take-off velocity this frame (or `None`), and what it stands on (or `None`) |
| `entity.visible` | Whether it's drawn and seen by raycasts; assign `False` to hide it and what's attached under it (its colliders still block). Cutscenes show and hide entities too ([Cutscenes](cutscenes.md#hidden-entities)) |
| `entity.solid` | Whether its collider is on: it blocks, is struck by shots and hit volumes, and is seen by rays. Assign `False` to let everything through (a door that swung open, a foe that fell) and `True` to switch it back. `True` for an entity with no collider |
| `entity.time_scale` | Its own pace, kept through slow motion and freezes (`1` is real time), or `None` to follow the world ([Time control](#time-control)) |
| `entity.despawn()` | Remove the entity until Play stops |
| `entity.state` | A dict of your own that persists between frames (not saved) |

## `ctx`

| Member | Meaning |
|---|---|
| `ctx.time.delta` | Game seconds since the last frame (multiply speeds by it). Slow motion and freezes shrink it ([Time control](#time-control)) |
| `ctx.time.real_delta` | Real seconds since the last frame, whatever the time scale (menus, pause screens) |
| `ctx.time.scale`, `ctx.time.freeze(0.05)` | How fast the game runs (assign `0.2` for slow motion), and a short stop for a big hit ([Time control](#time-control)) |
| `ctx.time.elapsed`, `ctx.time.frame` | Seconds since Play started; frame number, starting at 1 |
| `ctx.input.pressed("w")` | Key held down |
| `ctx.input.just_pressed("space")` | Pressed this frame |
| `ctx.input.just_released("e")` | Released this frame |
| `ctx.input.axis("a", "d")` | −1, 0, or 1 from two keys; in between when a touch stick holds them |
| `ctx.input.pressed("jump")` | All of the above also take an action bound with `ctx.settings.bind` ([Settings](#player-settings)) |
| `ctx.input.buffered("jump", 0.15)` | Pressed in the last 0.15 seconds and not used yet; saying True uses the press up ([Buffered presses](#buffered-presses-and-held-buttons)) |
| `ctx.input.held_for("fire")` | Seconds it has been held (0 when up), for charge-ups |
| `ctx.input.any_just_pressed()` | The key that went down this frame (`"k"`, `"mouse_left"`), or `None`. Use it for "press a key" screens |
| `ctx.input.mouse_delta` | `(dx, dy)` mouse movement in pixels since last frame; +y is down |
| `ctx.input.mouse_pressed("left")` | Mouse button held (`"left"`, `"right"`, `"middle"`); also `mouse_just_pressed` and `mouse_just_released` |
| `ctx.input.lock_mouse(True)` | Hide and capture the cursor for mouse look. `False` frees it, and Stop always frees it |
| `ctx.input.touch_controls` | On-screen sticks and buttons that hold keys on phones ([Touch controls](../guides/touch-controls.md)) |
| `ctx.input.mouse_locked` | Whether the cursor is captured |
| `ctx.input.mouse_position` | `(x, y)` cursor position in screen pixels from the top-left, or `None` when the cursor is outside the game view or captured. `ctx.hud.mouse_position` is the same in HUD units |
| `ctx.input.mouse_over_ui` | Whether the cursor is over [`ctx.ui`](#game-ui) |
| `ctx.input.prompt("jump")` | The label to show for an action or key on the device in use: `"Space"`, `"A"`, `"×"`… ([Button prompts](#button-prompts)) |
| `ctx.input.device`, `ctx.input.controller` | What the player used last (`"keyboard"`, `"gamepad"` or `"touch"`), and the gamepad's family (`"xbox"`, `"playstation"`, `"switch"`, `"steam_deck"`, `"generic"` or `None`) |
| `ctx.input.touches` | The fingers on a touch screen, in the order they landed, as `Touch`es with `finger` (0 for the first, and it keeps its number while it's down), `position` and `start` in screen pixels, `moved`, `just_started`, `just_ended` (its last frame in the list) and `primary` (the finger that also works as the left mouse button). On a computer the held left mouse button is finger 0, so touch controls can be tried with a mouse. A finger that lands on `ctx.ui` belongs to the UI and isn't listed |
| `ctx.physics.grounded(entity)` | Same as `entity.grounded` |
| `ctx.physics.raycast(origin, direction, max_distance=100, ignore=None)` | The first collider along a ray, or `None`. Returns a `Hit` with `.entity`, `.point`, `.normal` and `.distance`. `ignore` skips one entity, usually the caster. Sensors are skipped |
| `ctx.physics.water_height(x, z)` | Height of the water surface at a world point, waves included, or `None` where there's no water |
| `ctx.physics.velocity(entity)`, `set_velocity(entity, v)` | A physics body's velocity in m/s (as the frame starts; `(0, 0, 0)` without a moving Rigid Body), and setting it for the next step |
| `ctx.physics.apply_impulse(entity, impulse)`, `apply_force(entity, force)` | Shove a dynamic body (kg·m/s, its velocity changes by impulse ÷ mass), or push it with newtons for the next physics step only (call it every frame for a steady push) |
| `ctx.physics.gravity()`, `set_gravity(g)`, `body_count()` | The 3D world's gravity (m/s²), changing it from the next step, and how many bodies it simulates. `ctx.physics2d` has `apply_impulse(entity, (x, y))`, `grounded`, `zone_force`, `launch`, `ground` and `body_count()` for the 2D world |
| `ctx.physics.cast_ray(...)`, `ray_result(key)` | A ray answered next frame (the engine's queued style; `raycast` answers at once). Also `cast_shape` and `overlap` with half sizes, as in the engine |
| `ctx.physics.step`, `ctx.physics.hash()` | The physics step number and a fingerprint of the physics world, the same on every platform ([determinism](../guides/physics.md#deterministic-physics-and-snapshots)) |
| `ctx.physics.snapshot()`, `ctx.physics.restore(snap)` | Save the whole physics world in memory and rewind to it later; Play keeps the saved worlds while it runs |
| `ctx.water.height(x, z)` | The same |
| `ctx.projectiles.fire(prefab, position, velocity=None, direction=None, owner=None, target=None)` | Fire a bullet, arrow, thrown thing or ball from a prefab with a Projectile. What it strikes comes to `on_hit(entity, ctx, hit)` on the `owner`'s script. Also `steer(shot, ...)`, `clear(prefab=None)`, `count(prefab=None)` and `hits` ([Physics → Projectiles](../guides/physics.md#projectiles)) |
| `ctx.water.splash(position, strength=1.0)` | A splash at a point or an entity: rings spread out and foam gathers. `strength` runs from 0 to 10; 1 is about a crate dropped from a couple of metres. Things that fall in or move through water make their own ripples, and hard landings splash |
| `ctx.particles.burst("sparks", position, direction=None, count=None, **fields)` | A one-off particle effect at a point or an entity that cleans up after itself: a preset (`"fire"`, `"smoke"`, `"sparks"`, `"dust"`, `"splash"`, `"magic"`, `"spell"` and more) or a `.particles` effect file from the scene's folder (`"effects/flare.particles"`), with any field changed (`color=(0.3, 1, 0.4, 1)`). `direction` aims it, for example along a hit's `normal`. `count` is how many particles. See [Particles](../guides/rendering-and-lights.md#particles) |
| `ctx.particles.emit(entity, count)` | Extra particles from the entity's own Particle Emitter |
| `ctx.audio.play("sounds/hit.ogg", volume=1, pitch=1, position=None)` | Play a sound once. With a `position` (a point or an entity) it fades with distance |
| `ctx.hud.image("sprites/crosshair.png", x, y, size=None, color=(1,1,1,1), rotation=0, *, region=None, fit="stretch", slice=None)` | Draw an image this frame, centred on `(x, y)` in HUD units (pixels at UI scale 1). `region=(x, y, w, h)` takes part of the file, like a sprite sheet's cell. With a `size`, `fit` is `"stretch"`, `"contain"`, `"cover"`, `"slice"` (a nine-slice: `slice=8` keeps 8 px corners, or `(left, top, right, bottom)`) or `"tile"`. `rotation` is in radians. `"builtin:circle"` and `"builtin:ring"` are a white disc and ring to tint with `color` |
| `ctx.hud.rect(x, y, width, height, color)` | Draw a filled rectangle this frame, centred on `(x, y)` |
| `ctx.hud.rounded_rect(x, y, width, height, radius, color=(1,1,1,1), border=None)` | A rectangle with round corners, centred on `(x, y)`: filled, or only its edge `border` thick |
| `ctx.hud.circle(x, y, radius, color=(1,1,1,1), width=None)`, `ctx.hud.arc(x, y, radius, start, end, color=(1,1,1,1), width=None)` | A disc, or a ring `width` thick. An arc goes from `start` to `end` degrees, clockwise from the top: a pie slice, or with `width` a band (cooldowns, gauges) |
| `ctx.hud.line(x1, y1, x2, y2, color=(1,1,1,1), width=2)`, `ctx.hud.polyline(points, color, width=2, closed=False)`, `ctx.hud.polygon(points, color)` | Lines, joined lines through `[(x, y), ...]`, and a filled shape through them that doesn't cross itself |
| `ctx.hud.shape(kind, x, y, width, height, *, fill=(1,1,1,1), gradient=None, radius=0, border=0, border_color=(1,1,1,1), shadow=None, blur=0, opacity=1, points=None)` | A vector shape centred on `(x, y)`, styled like a design tool's: `kind` is `"rect"` (`radius` one number or four corners), `"ellipse"`, `"path"` (a closed, maybe concave shape through `points`) or `"line"` (through `points`). `points` are `[(x, y), ...]` from the box's top-left. `gradient={"kind": "linear" or "radial", "angle": 90, "stops": [(0, colour), (1, colour)]}` replaces the fill; `shadow={"x": 0, "y": 6, "blur": 16, "spread": 0, "color": (0, 0, 0, 0.5)}` |
| `with ctx.hud.clip(x, y, width, height):` | Only what's drawn inside the box (top-left `x, y`) shows, for scrolling lists and bars that fill |
| `with ctx.hud.warp(width, height, corners):` | What's drawn inside is bent as a flat picture in 3D looks: the box from `(0, 0)` to `(width, height)` lands on the four `corners` (top-left, top-right, bottom-right, bottom-left). With `ctx.camera.to_screen` it puts a sign on a wall; UI documents [placed in the world](ui-editor.md#in-the-world-and-over-entities) do it for you |
| `ctx.hud.text("100%", x, y, size=24, color=(1,1,1,1), align="left", shadow=None, outline=None, font=None)` | Draw text this frame, in the built-in font or a [font file](#fonts) (see below) |
| `ctx.hud.size`, `ctx.hud.center` | The game view's size in HUD units, and its centre |
| `ctx.hud.scale` | Screen pixels per HUD unit: the player's `ctx.settings.ui_scale` (see [scaling](#scaling-to-any-screen)). Assign a number to fix it (`1` draws in raw pixels), or `None` to follow the setting again |
| `ctx.hud.pixel_size`, `ctx.hud.mouse_position` | The game view in pixels whatever the scale, and the cursor in HUD units (or `None`) |

`ctx.hud` colours go to the renderer as they are, in its linear colour
space. `ctx.ui` and UI documents take colours as a paint program shows
them (sRGB). The same numbers look darker on `ctx.ui` than on `ctx.hud`.
| `ctx.ui.button("Play", x, y)` and friends | Buttons, labels, toggles, sliders, progress bars, panels and images ([Game UI](#game-ui)) |
| `ctx.scene["Name"]` | Another entity by name (raises `KeyError` if missing) |
| `ctx.scene.find("Name")` | The same, but returns `None` if missing |
| `ctx.scene.by_id(id)` | An entity by id (as in `hit.entity.id`), or `None` |
| `"Name" in ctx.scene` | Whether an entity has that name |
| `for e in ctx.scene:` | Every entity |
| `ctx.scene.spawn("prefabs/coin.prefab", position=None, rotation=None, scale=None, name=None, attributes=None, owner=None)` | Add a prefab's entities to the running game; returns the new entity right away ([Spawning](prefabs-and-attributes.md#spawning-while-the-game-runs)). In a network game the server's spawns of Network Object prefabs appear for everyone, simulated by `owner` ([Spawning for everyone](multiplayer.md#spawning-for-everyone)) |
| `entity.despawn()` | Remove the entity at the end of the frame |
| `ctx.camera` | The camera Play renders through, or `None`: `follow`, `look_at`, and `frame` (keep a group in view), `pick` (what's nearest the middle and in sight, or the next one left or right), `can_see`, `to_screen` ([Cameras](cameras.md#target-groups-and-lock-on)) |
| `ctx.cutscene.play("cutscenes/intro.cutscene.ron")` / `.skip()` / `.stop()` | Play a cutscene, jump it to its end, or stop it; `.playing`, `.path`, `.time`, `.length`, `.holds_input`, `.letterbox`. Its news comes on `cutscene:started`, `cutscene:<event>`, `cutscene:skipped`, `cutscene:stopped` and `cutscene:finished` ([Cutscenes](cutscenes.md#from-scripts)) |
| `ctx.get(key)`, `ctx.set(key, value)`, `ctx.scan(pattern)`, `ctx.keys(pattern)`, `ctx.ref(key)` | Other entities' state by key, like `"Player:attr:health"` ([Keys](#keys)) |
| `ctx.subscribe(pattern, fn)`, `ctx.unsubscribe(...)`, `ctx.publish(channel, data)` | Channels: animation events and your own messages ([Channels](#channels)) |
| `ctx.tween(entity, "position", to, seconds, ease="out_cubic")`, `ctx.tween_value(start, end, seconds)` | Move a value smoothly over time ([Tweens and timers](#tweens-and-timers)) |
| `ctx.after(seconds, fn, *args)`, `ctx.every(seconds, fn, *args, times=None)` | Call a function later, or again and again ([Tweens and timers](#tweens-and-timers)) |
| `await ctx.wait(seconds, until=None)` | Suspend an `async def` hook ([await: wait, tweens, animations](#await-wait-tweens-animations)) |
| `ctx.ease("out_back", t)` | `t` (0 to 1) through an easing curve |
| `ctx.save["coins"] = 12` | Values that last between runs, in save slots ([Save games](#save-games)) |
| `ctx.settings.volume`, `.graphics`, `.bind("jump", "space")` | The player's settings, remembered automatically ([Settings](#player-settings)) |
| `ctx.tr("menu.play")`, `ctx.tr("hud.coins", count=3)` | Text in the player's language from `lang/*.csv` ([Languages](#languages)) |
| `ctx.net.host(port=7777)`, `.join("192.168.1.20:7777")`, `.players`, `.send("chat", data)` | Multiplayer: host or join a game, see who's playing, and message other machines on `net:<name>` channels ([Multiplayer](multiplayer.md)) |
| `entity.net.mine`, `.id`, `.owner`, `.authority`, `.velocity` | A Network Object's place in a network game: script its movement only when it's `mine` ([Shared objects](multiplayer.md#shared-objects)) |
| `ctx.steam.unlock("ACH_WIN")`, `.add_stat("coins")`, `.open_overlay()` | Steam achievements, stats, the overlay and Cloud saves. Safe offline and in Play ([Steam](steam.md)) |
| `ctx.log(...)`, `ctx.warn(...)` | Write to the Console. `print()` works too |

HUD shapes last one frame, so draw them in `update` every frame you want
them shown. Image paths are relative to the scene folder. Each call draws on
top of the previous one.

**Text** uses the built-in font (Geist Medium) unless you give `font=`
([Fonts](#fonts)):
- `size` is the line height in pixels.
- `align` says where `x` sits on each line: `"left"` (its left edge),
  `"center"` or `"right"`.
- `y` is the vertical centre, and `\n` starts a new line.
- `shadow` and `outline` take a colour, or `True` for a translucent black
  shadow or a solid black outline.

```python
ctx.hud.text(f"{health}%", 290, ctx.hud.size[1] - 48, size=26, shadow=True)
ctx.hud.text("ARENA CLEAR", *ctx.hud.center, size=56, align="center", outline=True)
```

Text looks the same in Play and in the exported game, because both draw it
with the engine's own glyph atlas. Under `run_scene`,
`ctx.screen.measure_text(text, size, font=None)` returns the
`(width, height)` text will cover.

### Fonts

Put `.ttf` or `.otf` files in the project, usually in a `fonts/` folder,
and name one with `font=`. The path is relative to the scene's folder,
like image paths:

```python
PIXEL = "fonts/PressStart2P-Regular.ttf"
ctx.hud.text(f"SCORE {score}", 24, 24, size=16, font=PIXEL)
ctx.ui.label("PAUSED", x, y, size=28, align="center", font=PIXEL)
ctx.ui.theme.font = PIXEL   # every widget's text from now on
```

- **Getting fonts in:** drop font files on Oberon's window, or use
  **Import…** in the Assets tab with **Fonts** chosen (also under
  GameObject ▸ Import Font…). Each file is copied into `fonts/`, and the
  path to write in scripts is put on the clipboard. Double-click a font
  in the Assets tab to copy its path again.
- **Missing characters** (accents, symbols a pixel font lacks) are drawn
  with the built-in font, so text never shows empty boxes. For scripts the
  built-in font lacks too (Japanese, Chinese, Korean, Greek, Arabic…),
  give the language a font in its string table and it's used next
  ([Languages](#languages)). A character no font has is reported once in
  the Console.
- **Mistakes:** `font=` must be a string ending in `.ttf` or `.otf`
  (otherwise `TypeError` or `ValueError`). A file that's missing or isn't a
  font is reported once in the Console, and the text is drawn in the
  built-in font. `measure_text` raises `ValueError` for it instead.
- **Export** looks through the scripts that ship for strings ending in
  `.ttf` or `.otf`. It warns if a font is missing, isn't a font, sits
  outside the project, or is excluded from the build. The build still
  goes ahead, because that text falls back to the built-in font. A
  script's font can be named relative to the start scene's folder or any
  folder the script sits in, so a demo kept in a subfolder (with its own
  `fonts/`) is fine. Paths built at runtime (f-strings) can't be checked. Docstrings and other
  triple-quoted text, comments, test scripts (`tests/`, `test_*.py`) and
  installed packages are skipped, so a font named only as an example
  doesn't stop the build.
- **Licences:** most free fonts (such as the SIL Open Font License ones on
  Google Fonts) may ship inside games. Keep the licence file next to the
  font.

![The Assets tab with Fonts chosen: "Aa" previews of Geist Medium and Press Start 2P](../../assets/ui/assets_fonts.jpg)

**Key names** are lowercase: `"a"`–`"z"`, `"0"`–`"9"`, `"space"`,
`"enter"`, `"escape"`, `"tab"`, `"backspace"`, the arrows `"arrow_left"`,
`"arrow_right"`, `"arrow_up"` and `"arrow_down"` (or just `"left"`,
`"right"`, `"up"`, `"down"`), and `"shift"` / `"ctrl"` / `"alt"`. The last
three match either side of the keyboard; use `"shift_left"` or
`"shift_right"` (and likewise for ctrl, alt and `"super_left"` /
`"super_right"`) to require one side. Also: `"f1"`–`"f12"`, `"home"`,
`"end"`, `"page_up"`, `"page_down"`, `"insert"`, `"delete"`, punctuation by
name (`"minus"`, `"equal"`, `"comma"`, `"period"`, `"slash"`,
`"backslash"`, `"semicolon"`, `"quote"`, `"backquote"`, `"bracket_left"`,
`"bracket_right"`), the numpad (`"numpad_0"`–`"numpad_9"`, `"numpad_add"`,
`"numpad_subtract"`, `"numpad_multiply"`, `"numpad_divide"`,
`"numpad_decimal"`, `"numpad_enter"`), the locks (`"caps_lock"`,
`"num_lock"`, `"scroll_lock"`), `"print_screen"`, `"pause"`,
`"context_menu"`, and `"back_button"`: Android's Back. `at.Key` has them
all.

**Gamepad buttons** are key names too, on any connected pad: `"pad_south"`,
`"pad_east"`, `"pad_west"` and `"pad_north"` (A, B, X and Y on an Xbox pad),
`"pad_up"`, `"pad_down"`, `"pad_left"` and `"pad_right"` (the d-pad, or the
left stick pushed past halfway), `"pad_start"`, `"pad_select"`, the
shoulders `"pad_lb"` / `"pad_rb"`, the triggers `"pad_lt"` / `"pad_rt"`,
and the stick clicks `"pad_l3"` / `"pad_r3"`. Bind them like keys
(`ctx.settings.bind("jump", "space", "pad_south")`). They work in Play,
under `run_scene` with the engine and in exported games.

## Game UI

`ctx.ui` draws menus and HUD widgets over the game: buttons, labels,
toggles, sliders, progress bars, panels and images. Call them in `update`
every frame they should show (immediate mode). There are no widget objects
to create or remove: whatever you call this frame is the UI.

![A pause menu with Resume, Settings (focused by the keyboard, with a yellow ring) and Reset kicks buttons over a dusk scene of three shapes on pedestals](../../assets/ui/pause_menu.jpg)

```python
def update(entity, ctx):
    ui = ctx.ui
    s = entity.state
    ui.panel(20, 20, 260, 220, title="Options")
    if ui.button("Restart", 40, 70, 220, 44):
        ctx.publish("restart")
    s["music"] = ui.toggle("Music", s.get("music", True), 40, 130)
    ctx.settings.volume = ui.slider(ctx.settings.volume, 40, 180, 220, step=0.05)
    ui.progress(s.get("health", 80), 20, 260, 260, max=100, text=True)
```

| Widget | What it does |
|---|---|
| `ui.button(text, x, y, width=160, height=44, *, id=None, enabled=True, size=None)` | Returns `True` on the frame it's clicked: pressed and released on it. Sliding off before letting go cancels |
| `ui.toggle(text, value, x, y, *, id=None, enabled=True, size=None)` | A check box with its label. Returns the new value, flipped when the box or the text is clicked |
| `ui.slider(value, x, y, width=200, height=24, *, min=0, max=1, step=None, id=None, enabled=True)` | Drag the knob, or press anywhere on the track. Returns the new value, rounded to `step` if given |
| `ui.progress(value, x, y, width=200, height=18, *, max=1, color=None, text=None)` | A bar filled to `value / max`. `text` is drawn on it, and `True` shows the percentage |
| `ui.label(text, x, y, size=None, color=None, align="left", shadow=None, font=None)` | Text with its top at `y`. `align` says where `x` is, like `ctx.hud.text`. `font` defaults to `ui.theme.font` |
| `ui.panel(x, y, width, height, *, color=None, title=None)` | A background box. Clicks on it belong to the UI too |
| `ui.image(path, x, y, width, height, color=(1,1,1,1), *, fit="stretch", region=None, slice=None)` | An image over the box: `fit`, `region` and `slice` as for [`ctx.hud.image`](#ctx) |
| `ui.canvas(width=100, height=100, x, y, *, id=None, enabled=True, clip=True)` | A widget you draw yourself: see [below](#drawing-your-own-widgets) |
| `ui.mouse_over` | The same as `ctx.input.mouse_over_ui` |
| `ui.theme` | Colours, the default text size and font (below) |

Rules that apply to every widget:
- **Position:** `x, y` is the **top-left** corner in UI units (screen
  pixels unless you set a [design size](#scaling-to-any-screen)), unlike
  `ctx.hud` shapes, which are placed by their centre. Inside a
  [layout](#layouts) leave `x, y` out, along with the size if the layout
  gives one.
- **States:** buttons show hover and pressed states.
  `enabled=False` dims a widget and ignores clicks on it.
- **Clicks stay with the UI:** a press that starts on a widget or a panel
  is the UI's until it's released. `ctx.input.mouse_pressed`,
  `mouse_just_pressed` and actions bound to mouse buttons don't see it, so
  a click on a button never also fires the gun. The UI decides from where
  things were drawn the frame before, so a widget takes clicks from the
  second frame it's shown.
- **Keys and gamepads:** see [focus](#keyboard-and-gamepad-focus).
- **Identity:** widgets are told apart by their text and the entity whose
  script draws them. Give `id=` when the text changes (`f"Reset ({n})"`)
  or two widgets share the same text.
- **Touch:** in the exported game, the first finger down on a touch screen
  acts as the left mouse button wherever it touches. Taps press buttons and
  drags move sliders.

`ctx.ui.theme` holds the colours. The default is monochrome, like Oberon:
paper-white text and fills on dark, translucent panels. Colours are RGBA
from 0 to 1, as a paint program shows them. Change any of them at any time:

```python
ctx.ui.theme.accent = (1.0, 0.75, 0.2, 1.0)   # fills: sliders, bars, toggles
ctx.ui.theme.button = (0.1, 0.12, 0.2, 0.95)  # also hover, press, panel, text, text_dim, track, border
ctx.ui.theme.text_size = 24
ctx.ui.theme.font = "fonts/Pixel.ttf"            # None: the built-in font
ctx.ui.theme.focus = (1.0, 0.78, 0.3, 1.0)     # the keyboard focus ring
```

### Drawing your own widgets

`ui.canvas` makes room for a widget the built-in ones don't cover, like a
gauge, a minimap or a graph. It's placed like any widget, by `x, y` or by
its layout. Then draw on what it returns, in UI units from its top-left
corner:

```python
c = ctx.ui.canvas(120, 120)
x, y = c.center
c.circle(x, y, 54, (0.1, 0.1, 0.12, 0.85))
c.arc(x, y, 46, 0, 360 * cooldown, c.color, width=10)   # fills clockwise
c.text("Q", x, y - 12, size=24, align="center")
if c.clicked and cooldown >= 1:
    cast_spell()
```

| `UiCanvas` | |
|---|---|
| `rect(x, y, w, h, color=None)`, `rounded_rect(x, y, w, h, radius, color=None, border=None)` | Boxes by their top-left corner |
| `circle(x, y, r, color=None, width=None)`, `arc(x, y, r, start, end, color=None, width=None)` | By their centre; degrees clockwise from the top |
| `line(x1, y1, x2, y2, color=None, width=2)`, `polyline(points, ...)`, `polygon(points, color=None)` | Lines and shapes through `[(x, y), ...]` |
| `image(path, x=0, y=0, width=None, height=None, color=(1,1,1,1), *, fit, region, slice, rotation=0)` | An image by its top-left corner (its own size unless given) |
| `text(text, x, y, size=None, color=None, align="left", font=None)` | Text with its top at `y` |
| `with c.clip(x, y, w, h):` | Cut what's drawn to a smaller box |
| `width`, `height`, `size`, `center`, `mouse` | Its size, its middle, and the cursor in its units (or `None`) |
| `hovered`, `pressed`, `clicked` | Like a button: clicks on it belong to the UI |
| `color`, `value`, `time` | The theme's accent (or a document widget's colour), a document widget's value, and seconds the UI has run |

Colours are sRGB like the other widgets', and `None` means `c.color`.
What's drawn outside the canvas is cut off, unless you pass `clip=False`.
In a [UI document](#ui-documents), a **Custom** widget is drawn the same
way, by `screen.on_draw(name, fn)`.

### Layouts

Columns, rows and stacks place the widgets drawn inside them, so you don't
work out coordinates. They're `with` blocks and they nest:

```python
def update(entity, ctx):
    ui = ctx.ui
    with ui.column(width=380, anchor="center", padding=40, gap=14, panel=True):
        ui.label("PAUSED", size=28, align="center")
        if ui.button("Resume", height=52):
            ui.screens.clear()
        with ui.row(columns=3, height=40, gap=8):   # three equal buttons
            for preset in ("low", "medium", "high"):
                if ui.button(preset.title()):
                    ctx.settings.graphics = preset
```

| Layout | Places widgets |
|---|---|
| `ui.column(x=None, y=None, width=None, height=None, *, gap=10, padding=0, anchor=None, margin=0, panel=False, title=None, id=None)` | Top to bottom. With a `width`, each widget fills it |
| `ui.row(..., columns=None, ...)` | Left to right. With `columns=n` and a width (given, or from the layout around it), each widget gets an equal share |
| `ui.stack(...)` | On top of each other: an image with a label over it |

- **Where:** give `x, y`, or an `anchor` (below) with a `margin`, or
  neither inside another layout to take its next slot. A layout without a
  size grows to fit what's in it.
- **Sizes:** a widget's own `width` and `height` still apply. A button
  without one fills the column's width.
- **`panel=True`** draws a panel behind everything in the layout (or pass
  a colour), and `title=` adds a title to it. `padding` is the space
  inside it.
- **Mistakes raise errors:** an `x` without a `y`, or `columns=0`.

### Scaling to any screen

**Anchors** put things against the screen's edges and corners:
`"top_left"`, `"top"`, `"top_right"`, `"left"`, `"center"`, `"right"`,
`"bottom_left"`, `"bottom"` and `"bottom_right"`. Layouts take
`anchor=`, and `ui.place(anchor, width, height, margin=0)` returns the
top-left corner of a box anchored that way, for a single widget:

```python
ui.button("Menu", *ui.place("top_right", 120, 44, margin=24), 120, 44)
```

An anchored layout uses its size from the frame before, then moves into
place when the `with` block ends, so it's right on its first frame too.

**Design size.** Set `ui.design_size = (1280, 720)` once and lay the UI
out for that screen. It scales to fit whatever window or phone the game
runs on: `ui.scale` is the smaller of the width and height ratios. All
`ctx.ui` positions and sizes are in these UI units, and so are
`ui.size` (the screen, in UI units) and `ui.mouse_position`. Without a
design size, one unit is one pixel.

The player can make the UI bigger or smaller with
`ctx.settings.ui_scale` (0.5 to 3, 1 by default), which multiplies the
scale and is saved with the other [settings](#player-settings). Use it for
high-DPI screens and phones. It scales **`ctx.hud`** too: positions,
sizes and text grow together, and `ctx.hud.size` shrinks to match, so a
HUD placed against `ctx.hud.size` stays in its corner.

Players can also press **Ctrl+=** / **Ctrl+-** / **Ctrl+0** (⌘ on a Mac)
in any game for 10% bigger, 10% smaller and 100%. A moment of "UI 120%"
shows in the top-right corner, and the choice is saved. A game that uses
those keys for something else turns them off with
`ctx.ui.scale_keys = False`.

In Oberon's Play, Ctrl+= zooms the editor instead. To try the game at
another UI scale there, press **Ctrl+Alt+=** / **Ctrl+Alt+-**, or use
**Window → Game UI Bigger / Smaller** or the presets in **Settings →
Appearance → Game UI scale in Play**. That previews `ctx.settings.ui_scale`
without changing the player's saved setting. **Ctrl+Alt+0** hands it back
to the game.

![The same pause menu in a tall, phone-shaped window, scaled down to fit its width](../../assets/ui/ui_portrait.jpg)

### Screens

`ctx.ui.screens` keeps track of which menus are open, as a stack: the
pause menu, a settings screen over it, an inventory.

```python
def start(entity, ctx):
    ctx.settings.bind("pause", "p", "escape", "pad_start")

def update(entity, ctx):
    ui = ctx.ui
    if ctx.input.just_pressed("pause") and not ui.screens.top:
        ui.screens.show("pause", pause=True)
    if ui.screen("pause"):          # True while it's shown
        with ui.column(width=300, anchor="center", panel=True):
            if ui.button("Resume"):
                ui.screens.hide("pause")
            if ui.button("Settings"):
                ui.screens.show("settings")
    if ui.screen("settings"):
        ...
```

| | |
|---|---|
| `show(name, *, modal=True, pause=False, escape=True)` | Opens a screen on top (or moves it there) |
| `hide(name)`, `toggle(name, **options)`, `back()`, `clear()` | Close one, flip one, close the top one, close them all |
| `shown(name)`, `top`, `names`, `modal` | Is it open, the top one, all of them bottom to top, and the top modal one |
| `paused` | A screen shown with `pause=True` is open |

- **Widgets belong to a screen:** `ui.screen(name)` returns whether it's
  shown, and the widgets drawn after it belong to it. They draw above the
  screens under it, whatever order the scripts run in. `ui.screen(None)`
  goes back to the plain HUD.
- **Modal** screens (the default) take all the input: widgets under them
  draw but don't react, and clicks on them never reach the game.
- **Pausing:** `paused` is a flag your game scripts check
  (`if ctx.ui.screens.paused: return`). It doesn't stop physics.
- **Escape**, or B (`"pad_east"`) on a gamepad, closes the top screen, and
  the script doesn't see that press. Show a screen with `escape=False` to
  keep it open; then the script gets Escape as usual. With no screen open,
  Escape is the game's, so it can open the pause menu.

### Keyboard and gamepad focus

While a modal screen is open, the arrow keys and the gamepad's d-pad (or
left stick) move a focus ring to the nearest widget in that direction.
**Enter**, **Space** or **A** (`"pad_south"`) presses the focused widget,
and left and right move a focused slider by its `step` (or a twentieth of
its range). **Tab** and **Shift+Tab** go through the widgets in order. A
held direction repeats.

- A screen opened from the keyboard or a gamepad focuses its first widget.
  The mouse still works, and a click hides the ring.
- Outside screens, set `ui.keyboard_navigation = True` to get focus in the
  HUD too, and in UI documents placed in the world (within their reach)
  and over entities. `ui.focused` is the focused widget's id, or None.
- Keys the UI uses are hidden from `ctx.input` until they're released, so
  Enter on a menu button doesn't also make the player jump.

`ctx.ui` works the same way in Play, under `run_scene` and in exported games.
`examples/oberon/pause_menu` is a complete pause menu, built from anchored
columns and rows and laid out for 1280×720. It has a menu screen and a
settings screen that changes `ctx.settings` (volume, graphics preset, UI
size and a toggle of its own). Both work with the mouse, the keyboard or a
gamepad. There's also a HUD with a spin meter and a Menu button, and
shapes that turn faster when you click in the game but not when you click
the UI. Its titles and HUD numbers use a pixel font from its `fonts/`
folder.

![The settings screen: a volume slider, a Spin meter toggle, and graphics preset and UI size buttons, with Small focused](../../assets/ui/pause_settings.jpg)

### UI documents

Screens and HUDs can also be made in Oberon's [UI editor](ui-editor.md)
instead of in code. Each is a `ui/<name>.ui.ron` (or [`.ui.json`](ui-format.md))
document in the project.
The game draws it, with its own theme and design size: a HUD document from
the start, under every screen, and any other document while its screen is
shown. Scripts reach its widgets by the names given in the editor:

```python
def update(entity, ctx):
    hud = ctx.ui.screen("hud")                 # ui/hud.ui.ron
    hud.set("score", f"SCORE {entity.state['score']}")
    hud.set("health", entity.attributes["health"])
    if hud.clicked("menu"):
        ctx.ui.screens.show("pause")           # ui/pause.ui.ron, with its own options
    pause = ctx.ui.screen("pause")
    if pause.changed("volume"):
        ctx.settings.volume = pause.get("volume")
```

| `ctx.ui.screen(name)` | |
|---|---|
| `set(widget, value)` | A label's or button's text, a progress bar's or slider's value, a toggle's state, an image's file |
| `get(widget)` | Its value now: what `set` gave it, or what the player chose |
| `clicked(widget)` | The button was clicked (or the toggle or slider used) the last time the document drew |
| `changed(widget)` | The player changed the slider or toggle the last time it drew |
| `fired(event)` | An [`@event` key](ui-format.md#scene-tracks) of one of its animations called `event` was passed the last time it drew (also published on the channel `ui:<event>`) |
| `clicked_on(widget)` | In a document [over entities or in the world](ui-editor.md#in-the-world-and-over-entities): the `Entity` whose copy of the widget was clicked the last time it drew, or `None` |
| `set_visible(widget, visible=True)`, `set_enabled(widget, enabled=True)` | Show or hide a widget (a column, row or stack hides its children too), and enable or dim one |
| `on_draw(widget, fn)` | Draws a Custom widget: `fn(canvas)` runs each frame it shows, with a [`UiCanvas`](#drawing-your-own-widgets) its size whose `value` is what `set` gave it. Works as a decorator (`@screen.on_draw("radar")`); `None` stops it |
| `play(animation, speed=1.0)`, `stop(animation=None)`, `playing(animation=None)` | Play one of the document's [animations](ui-editor.md#animations) from the start (`speed=-1` plays it backwards), stop it (or all of them) and put back what it moved, and ask whether it's running |
| `animate(widget, property, to, duration=0.3, ease="out_cubic", *, delay=0, start=None)` | Tween one property of a widget from where it is: `x`, `y`, `scale`, `rotation` (degrees), `opacity`, `value` or `color`. `widget=""` moves the whole screen |
| `visible` | Whether the screen shows; set a HUD document's to `False` to hide it |
| `widgets`, `animations`, `document`, `name` | Its widget and animation names, its `UiDocument`, and its name |

- **Names are checked.** A widget name that isn't in the document raises
  `KeyError` with the closest match (`ui/hud.ui.ron has no widget named
  'scroe'; did you mean 'score'?`). A value of the wrong type raises
  `TypeError` (`'health' is a progress: set it to a number`). A screen with
  no document raises `LookupError` as soon as you `set` or `clicked`.
- **Clicks arrive a frame later**, like any widget's: the document draws
  after every script's `update`, so `clicked` reports the click made
  when it was last drawn.
- **Screens:** `ctx.ui.screens.show("pause")` takes the document's Modal,
  Pause and Escape settings unless the call passes its own. Keys,
  gamepads and focus work as on any screen.
- **Hot reload:** saving a document in Oberon redraws it in the running
  game within half a second. A broken document is reported once in the
  Console, and the others keep drawing.
- **Animations run in real time**, so menus still slide in while the
  game is paused. `screens.show` plays the document's show animation and
  `screens.hide` waits for its hide animation. `get` returns a widget's
  own value, not where an animation has it now.
- **Completions:** in Oberon's code editor, `screen("` offers the
  project's documents, and `set("`, `clicked("`, `on_draw("` and
  `play("` offer that document's widgets and animations.
- **Components:** an instance's parts are named `instance.part`
  (`set("play.label", "Go")`), and a click on any part also counts as
  `clicked("play")`.
- **Scene keys** in a document's animations (`@camera`, `@sound`,
  `@entity/…`) move the camera, play sounds and entity clips as the
  animation passes them, in the same frame as the scripts' writes.
- **Mixing:** `ui.screen(name)` is still truthy while the screen is shown,
  so a script can draw extra widgets onto a document's screen with
  `if ui.screen("pause"): ...`.

`examples/oberon/starfall_title` is a title menu over its live level:
camera shots in the menu's animations, nameplates over every lantern,
and a sign on a gate clicked in the world.
`examples/oberon/shape_signal` is a game whose title screen, HUD and
results screen are all documents. Its script only calls `set`, `clicked`
and `changed`. `examples/oberon/control_room` adds a nine-sliced frame
image, a Custom radar drawn with `on_draw`, and authored and scripted
animations.

## Keys

Scripts can read and write any entity's state with a key, Redis style.
A key is `entity:component:field`:

```python
ctx.get("Player:animation:clip")            # "Run"
ctx.set("Player:animation:speed", 1.5)
ctx.get("Player:attr:health")                # its attributes
ctx.set("Door:transform:position", (0, 3, 0))

for anim in ctx.scan("Enemy_*:animation"):   # every enemy that has one
    anim.play("Dance", fade=0.3)
ctx.scan("Enemy_*:attr:health")              # [30, 12, 50]
ctx.keys("Player:attr:*")                    # ["Player:attr:health", ...]
```

| Component | Fields |
|---|---|
| `animation` | `clip` (setting it plays that clip), `time`, `speed`, `root_motion`, `graph`; read-only `playing`, `looping`, `duration`, `clips`, `springs`, `state` |
| `transform` | `position`, `rotation` (radians, same as `rotation_euler`), `scale` |
| `joint` | `motor_speed`, `motor_target`, `limits`, `enabled`, `connected`, `break_force`; read-only `angle`, `value`, `force`, `attached`, `broken`, `kind` |
| `attr` | The entity's [attributes](prefabs-and-attributes.md), by name |

A shorter key gives more: `"Player:animation"` is the same handle as
`entity.animation`, and `"Player"` is the entity. Reads and writes follow
the [frame model](#the-frame-model), like everything else.

- **`get`, `set` and `ref` take one exact key.** If two entities share the
  name, `get` raises an error instead of guessing. `scan` returns every match,
  in hierarchy order. It skips entities that lack the component or field,
  and accepts `*` and `?` wildcards.
- **A wrong key raises `KeyError` and suggests the nearest right one**:
  `'Player:animaton:clip': there's no component 'animaton'; did you mean
  'animation'?`. Read-only fields raise `AttributeError`. `set` won't create
  attributes, so a typo can't make a new one; add them with
  `entity.attributes["mana"] = 10`.
- **`ctx.ref(key)`** makes a handle to keep, usually from `start`. It looks
  the key up again each time it's used, so it always shows this frame's
  values:

  ```python
  def start(entity, ctx):
      entity.state["boss"] = ctx.ref("Boss:animation")
      entity.state["hp"] = ctx.ref("Boss:attr:health")

  def update(entity, ctx):
      if entity.state["hp"].value < 20:
          entity.state["boss"].play("Enraged", fade=0.2)
  ```

- **Names:** keys find entities by name, so entity names can't contain `:`.
  Oberon refuses the rename, and `at.Entity("a:b")` raises `ValueError`.
  When several entities share a name, the Inspector says so under the name.
  `entity.animation.play(...)` is still the everyday way to drive your own
  entity. Keys are for reaching the others.

## Channels

`ctx.subscribe(pattern, fn)` calls `fn(msg)` for every message published
on a matching channel. A pattern is an exact name or uses `*` and `?`.
Animation events arrive on their own, as `<entity>:animation:<event>`
(see [Animation events](models.md#animation-events)), and scripts can
publish their own messages:

```python
def opened(msg):
    msg.ctx.log("door opened by", msg.data)

def start(entity, ctx):
    ctx.subscribe("door:*", opened)
    ctx.subscribe("*:animation:footstep", lambda msg: msg.ctx.audio.play("step.ogg", position=msg.entity))

# elsewhere
ctx.publish("door:open", "Player")
```

`msg` has `channel`, `data` and `ctx`. Animation events also set `entity`,
`event` and `clip`. Messages from other machines (`net:*`,
[Multiplayer](multiplayer.md)) set `sender`, the player who sent them. `publish` delivers at once and returns how many
subscribers got the message.

Subscribing the same function to the same pattern again does nothing, so
it's safe in `update`. A subscription ends when the entity whose script
made it goes away. You can also end one with `ctx.unsubscribe(pattern)` or
by calling `cancel()` on what `subscribe` returned. If a subscriber raises,
its script pauses like any other script error.

## Tweens and timers

`ctx.tween` moves one of an entity's values to a target over some seconds,
along an easing curve. `ctx.after` and `ctx.every` call a function later.
Each returns a handle with `cancel()`:

```python
def start(entity, ctx):
    door = ctx.scene["Door"]
    ctx.tween(door, "position", (0, 3, 0), 1.5, ease="in_out_sine")
    ctx.after(2.0, ctx.audio.play, "sounds/clunk.ogg")
    entity.state["spawner"] = ctx.every(5.0, spawn_wave, ctx)

def collected(coin, ctx):
    ctx.tween(coin, "scale", (0, 0, 0), 0.3, ease="in_back", on_done=coin.despawn)
```

**What a tween can move.** `"position"`, `"rotation"` (Euler angles in
radians) and `"scale"`, or an attribute by name (`"score"`). Any writable
[key](#keys) field works as `component:field`, such as
`"animation:speed"` or `"attr:glow"`. Numbers and tuples of numbers
tween. If both ends are whole numbers, the value stays whole, so a score
counts up 1, 2, 3.

| `ctx.tween(...)` argument | Meaning |
|---|---|
| `entity` | The entity, or its name |
| `field`, `to`, `duration` | What moves, where to, and how many seconds it takes |
| `ease` | A curve name (below) or your own function of `t`. Default `"out_cubic"`: fast, then settling |
| `start=` | Where it starts. Otherwise it starts from the value it has when it begins |
| `delay=` | Seconds to wait before it starts |
| `loop=` | `True` repeats it forever. A number plays it that many times |
| `yoyo=` | Every other play runs backwards. `yoyo=True, loop=True` swings back and forth |
| `on_update=`, `on_done=` | `on_update(value)` runs each frame it moves, and `on_done()` runs when it ends |

A `Tween` has `value`, `progress` (0 to 1) and `done`, plus `cancel()`
(stop where it is), `finish()` (jump to the end and call `on_done`),
`pause()` and `resume()`. Starting a tween on the same entity and field
replaces the old one, so a door told to close halfway through opening
turns round smoothly.

`ctx.tween_value(start, end, seconds, on_update=None, ease=...)` tweens a
value of your own. It's handy for fades, because HUD drawing happens every
frame:

```python
def start(entity, ctx):
    entity.state["fade"] = ctx.tween_value(1.0, 0.0, 1.2, ease="in_quad", delay=1.0)

def update(entity, ctx):
    alpha = entity.state["fade"].value
    ctx.hud.text("LEVEL 1", *ctx.hud.center, size=64, align="center", color=(1, 1, 1, alpha))
```

**Easing curves** (31 of them, the standard set that
[easings.net](https://easings.net) draws): `"linear"`, plus `in_`, `out_`
and `in_out_` versions of `sine`, `quad`, `cubic`, `quart`, `quint`,
`expo`, `circ`, `back`, `elastic` and `bounce`. `in_` starts slow, `out_`
ends slow, and `in_out_` does both. `back` overshoots a little and
`elastic` wobbles past the end. `bounce` bounces at the end. Spellings like
`"easeOutCubic"` work too, and a misspelt name gets a suggestion.

**Timers.** `ctx.after(seconds, fn, *args)` calls `fn(*args)` once.
`ctx.every(seconds, fn, *args, times=None)` calls it every `seconds`,
forever or `times` times. A `Timer` has `remaining`, `count` and `done`,
and `cancel()`, `pause()` and `resume()`. Make an `every` timer in `start`
or once on an event, not in `update`, or you'll start a new one each
frame. To repeat at random intervals, let the function book itself again,
like `examples/oberon/campfire/scripts/crackle.py`:

```python
def pop(entity, ctx):
    ctx.particles.emit(entity, random.randint(8, 20))
    ctx.after(random.uniform(0.8, 3.0), pop, entity, ctx)
```

**When they run.** Timers and tweens move once a frame by
`ctx.time.delta`. They run in the order they were made, after animation
events and before any `update`, so `update` already sees this frame's
tweened values. Something made during a frame starts counting the next
frame. After a long hitch, an `every` timer catches up, but at most 8
calls in one frame. Timers and tweens stop when the entity whose script
made them goes away, and a tween also stops when the entity it moves goes
away. They pause while their script is paused by an error, and Stop ends
them all. Functions they call follow hot reloads like subscribers do. If
one raises, its script pauses like any other script error.

## await: wait, tweens, animations

A hook written **`async def`** runs as a *task*: it starts like any hook,
and every `await` holds it while the game goes on. Timed gameplay then
reads top to bottom instead of piling up state timers — this door flips
every three seconds, or the moment E is pressed:

```python
async def start(entity, ctx):
    entity.state["open"] = False
    delay = 1.0
    while True:
        await ctx.wait(delay, until=lambda: ctx.input.just_pressed("e"))
        delay = 3.0
        entity.state["open"] = not entity.state["open"]
        entity.joint.motor_target = 1.4 if entity.state["open"] else 0.0
```

Three things suspend a task:

| Await | Resumes |
| --- | --- |
| `await ctx.wait(seconds, until=None)` | After `seconds` of **the entity's own time** (its `time_scale` counts), or the moment `until()` returns true — checked every frame — whichever comes first. `wait(0)` resumes next frame. |
| `await ctx.tween(...)` / `await ctx.tween_value(...)` | When the handle finishes or is cancelled. |
| `await entity.animation.play("Attack", loop=False)` | When that clip stops playing (a graph waits until it stops). |

The rules of the road:

- An async `update` runs as one task; when its run finishes it starts
  again — like sync update's next frame. Write `while True:` to keep it
  going. Async `start`, `on_hit` and the other hooks run their task once.
- **Re-read `entity.attributes` after every `await`.** Component views
  are this frame's own; holding one across a suspension writes to a
  stale copy.
- A task's error pauses its script exactly like a hook's — the overlay,
  F5. Only these three awaits may suspend; anything else a task yields
  is an error that says so.
- Hot reload drops the running tasks and re-runs their hooks from their
  first line with the new code; a despawned entity takes its tasks with
  it. Tasks tick like timers do: same frame cost, the entity's own
  seconds, paused with a broken script.

## Time control

`ctx.time.scale` sets how fast the game runs: `1` is normal, `0.2` is slow
motion, `0` stops it. `ctx.time.freeze(seconds)` stops it for a moment of
real time and then lets it carry on. A twentieth of a second on a heavy
hit (hit-stop) makes it land harder; longer ones suit photo modes and
dramatic beats.

```python
def on_hit(entity, ctx, hit):
    ctx.time.freeze(0.05)          # hit-stop

def update(entity, ctx):
    if entity.state.get("perfect_dodge"):
        ctx.time.scale = 0.2       # bullet time ...
        entity.time_scale = 1.0    # ... but the player moves at full speed
        ctx.after(0.5, end_slow_mo, entity, ctx)
```

What follows the world's scale: `ctx.time.delta`, timers and tweens,
keyframe and model animation, sprite animation, particles, physics,
cutscenes and weather. What doesn't: sound, video, the HUD and the screen
itself, `ctx.time.real_delta`, and input (so menus and button presses still
work while the game is stopped). Changes take effect from the next frame;
reading `ctx.time.scale` straight after setting it gives the new value.

| Member | Meaning |
|---|---|
| `ctx.time.scale` | The world's time scale, from 0 up to 20 (assign to change it) |
| `ctx.time.freeze(seconds)` | Stop game time for that many real seconds (at most 60). A longer freeze already running wins |
| `ctx.time.unfreeze()` | End a freeze early |
| `ctx.time.frozen`, `ctx.time.frozen_for` | Whether a freeze is running, and its real seconds left |
| `ctx.time.delta`, `ctx.time.real_delta` | This frame's game seconds and real seconds |

**Leaving something out.** `entity.time_scale = 1.0` gives an entity its
own pace: a share of real time that slow motion and freezes don't touch.
`ctx.time.delta` in its script, its timers and tweens, its animation, its
sprite frames and its particles all run at that pace. `0.5` makes it half
speed even when the world isn't slowed; `None` puts it back on the world's
clock. Physics bodies always move with the world, so a player character
that should keep full speed in bullet time should be moved by its script
(a character controller already is).

## Buffered presses and held buttons

`ctx.input.buffered(name, seconds=0.15)` says whether a key or action was
pressed in the last `seconds` of real time and hasn't been used yet. When
it says True it uses the press up, so one press is one jump. This is jump
buffering: a jump pressed a moment before landing still happens. The same
works for queuing the next move in an action game.

```python
def update(entity, ctx):
    if ctx.physics.grounded(entity) and ctx.input.buffered("jump", 0.15):
        entity.state["vy"] = JUMP_SPEED
    charge = min(ctx.input.held_for("fire") / 1.5, 1.0)   # 0 to 1 over 1.5 s
    if ctx.input.just_released("fire"):
        shoot(entity, ctx, power=entity.state.get("charge", 0.0))
    entity.state["charge"] = charge
```

`buffered(name, seconds, use=False)` only looks. `ctx.input.held_for(name)`
is how long it has been held in real seconds, 0 when it isn't (and on the
frame it goes down). Actions bound with `ctx.settings.bind` are watched
from the start; a plain key name such as `"space"` is watched from the
first time a script asks about it, so ask every frame. Both run on real
time, so a press during slow motion or a freeze is still caught.

## Save games

`ctx.save` is a dict that outlives the run. Put anything in it that a
player expects to find next time:

```python
def start(entity, ctx):
    if "checkpoint" in ctx.save:
        entity.transform.position = ctx.save["checkpoint"]

def update(entity, ctx):
    ...
    ctx.save["coins"] = ctx.save.get("coins", 0) + 1
    ctx.save["inventory"].append("key")   # changes inside lists count too
```

- **Values** are JSON: numbers, strings, `True`/`False`/`None`, and lists
  and dicts of those. Tuples come back as lists. Anything else, such as an
  entity or a `NaN`, raises an error when you assign it, so nothing bad
  reaches the file.
- **Writing** happens at the end of the frame, and only if something
  changed. Use `ctx.save.flush()` to write now. Writes are atomic (a temp
  file, then a rename), so a crash can't leave half a save. Every save keeps
  the file it replaces beside it as `<slot>.json.bak`, so a slot that won't
  parse falls back to the save before it; only when that fails too is the
  file renamed to `….broken` (with a warning in the Console) and the slot
  started empty.
- **Slots.** Everything goes to the slot named `"default"` until you switch:

  | | |
  |---|---|
  | `ctx.save.use(2)` / `use("hard mode")` | Switch slots (the old one is written first). A new slot starts empty |
  | `ctx.save.slot` | The current slot's name |
  | `ctx.save.slots()` | Saved slots: each has `name`, `saved_at` (`time.time()` seconds), `keys` (how many values), `playtime` (seconds played in it), `scene` (the scene file it was written in) and `thumbnail` (the picture's path, if it has one). Use them for a load screen |
  | `ctx.save.exists(slot=None)`, `ctx.save.saved_at` | Whether a slot was saved; when the current one was |
  | `ctx.save.delete(slot=None)`, `ctx.save.clear()` | Delete a slot's file; empty the current slot |
  | `get`, `setdefault`, `pop`, `update`, `keys`, `items`, `in`, `len`, `del` | The usual dict methods |

- **Versions.** A slot records the save version this build writes
  (`ctx.save.version`), the `playtime` it has seen (`ctx.save.playtime`) and
  the `scene` it was written in, so a load screen can say what a slot is
  without opening the game. A slot written by a *newer* build is refused
  with an error that says which versions it found and reads, and its file is
  left untouched — a save the engine can't read is never overwritten. A slot
  from before versions existed is read as version 1. The file also records
  the engine's own envelope version, so a change on the engine's side of the
  wrapper reaches old slots whatever number your game is at.
- **Changing what you keep.** When a game renames or reshapes what it saves,
  it says how to read the old slots. In a script-per-entity game the place
  is the top of `start` — before anything reads `ctx.save`:

  ```python
  def start(entity, ctx):
      ctx.save.version = 2        # what this build writes

      @ctx.save.on_migrate(1)     # how to read a version 1 slot
      def from_v1(data):
          data["best_run"] = data.pop("best", 0)
          return data
  ```

  A migration gets the slot's dict and returns it, one per version, and they
  run in order when an older slot is read (the engine's own steps first, then
  yours). The slot is written back at its new version once, at the end of the
  frame — `saved_at` is kept and the Console says what moved. A version with
  no step is an error that names it, not a guess, so a game never reads half
  a save. Coin Run's `rules.py` does exactly this
  ([tutorial](../tutorials/coin-collector.md)).
- **Pictures.** A slot written while a frame is being drawn gets a picture
  beside it: `saves/<slot>.png`, 320×180, what the player was looking at
  when it saved. `SaveSlot.thumbnail` says where it is, so a load screen
  can show it. Headless runs have no frame to draw, so they write none —
  and a slot they rewrite loses an old picture rather than keeping one
  that shows a different moment. Deleting a slot deletes its picture.
- **The page.** The editor's File ▸ Save/Load… lists every slot this project
  wrote — picture, name, playtime, scene and when — and deletes one (with
  its picture) after a yes. It reads `<project>/.oberon/save/saves/`, the
  same folder a script's `ctx.save` writes, so it works with Play stopped.
- **Where the files go.** Each slot is `saves/<slot>.json` in the save
  folder:

  | Running in | Save folder |
  |---|---|
  | Oberon's Play | `<project>/.oberon/save` (delete it to start fresh) |
  | `run_scene(...)` | `.oberon/save` next to the scene. Headless runs keep nothing unless you pass `save_dir=` |
  | `at.Game.run(...)` | `Game(save_dir=...)` if you pass one, else the user-data folder named after `title`; `ctx.save` and `ctx.settings` work in the update callback |
  | An exported game | A folder named after the game (`game.json`'s `name`) in the player's user-data folder: `%APPDATA%` on Windows, `~/Library/Application Support` on macOS, `$XDG_DATA_HOME` or `~/.local/share` on Linux |

  Setting the `AUTOMATA_SAVE_DIR` environment variable overrides all of
  them. `.oberon/` is never exported, so your test saves don't ship.
- **Steam Cloud** can sync the `saves/` folder between a player's
  computers with no code ([Steam Cloud](steam.md#steam-cloud)).

## Player settings

`ctx.settings` holds the player's settings. It's saved in the same folder
as `settings.json`, shared by every save slot, and applied as soon as the
game starts:

| | |
|---|---|
| `ctx.settings.volume = 0.5` | Master volume, 0 to 1 (1 by default) |
| `ctx.settings.graphics = "low"` | Graphics preset: `"low"`, `"medium"`, `"high"`, `"ultra"` or `"beautiful"`. Until the player picks one, it reads as the preset the game is running at |
| `ctx.settings.ui_scale = 1.25` | How big `ctx.ui` and `ctx.hud` draw, 0.5 to 3 (1 by default; Ctrl+= / Ctrl+- / Ctrl+0 in game). See [scaling](#scaling-to-any-screen) |
| `ctx.settings.language = "ja"` | The language `ctx.tr` gives text in. Until the player picks one, it's the computer's language if the string tables have it, else their first. See [Languages](#languages) |
| `ctx.settings["sensitivity"] = 0.4` | Any other setting, with the same JSON rules as `ctx.save` |
| `ctx.settings.reset()` | Everything back to the game's defaults |

In Oberon's Play mode, the graphics setting overrides the editor's preset
until you press Stop.

**Key bindings.** Name your controls as *actions* and give them default
keys in `start`. Then ask `ctx.input` about the action instead of a key:

```python
def start(entity, ctx):
    ctx.settings.bind("jump", "space")
    ctx.settings.bind("fire", "mouse_left", "f")

def update(entity, ctx):
    if ctx.input.just_pressed("jump"):
        ...
```

A settings screen changes them with `rebind`. The change is saved, and it
wins over `bind` from then on:

```python
def update(entity, ctx):
    if entity.state.get("waiting"):
        key = ctx.input.any_just_pressed()
        if key and key != "escape":
            ctx.settings.rebind("jump", key)
            entity.state["waiting"] = False
        return
    if ctx.input.just_pressed("f1"):
        entity.state["waiting"] = True
    ctx.hud.text(f"Jump: {', '.join(ctx.settings.keys('jump'))}", 16, 16)
```

| | |
|---|---|
| `bind(action, *keys)` | Default keys: [key names](#ctx), gamepad buttons (`"pad_south"`) or `"mouse_left"`/`"mouse_right"`/`"mouse_middle"`. Binding again replaces the defaults |
| `rebind(action, *keys)` | The player's keys, saved. With no keys, the action has none |
| `keys(action)`, `bindings()` | One action's keys now, or every action's |
| `reset_keys(action=None)` | Back to the defaults (one action or all) |

A misspelt key (`"spce"`) raises an error that suggests the right one. An
action name that was never bound is treated as a key name, so
`ctx.input.pressed("space")` keeps working.

### Button prompts

Tell players which button to press in terms of the controller in their
hands. `ctx.input.prompt(action)` gives the label of the action's key on
the device they used last, and it follows their rebinding:

```python
def start(entity, ctx):
    ctx.settings.bind("jump", "space", "pad_south")
    ctx.settings.bind("interact", "e", "pad_west")

def update(entity, ctx):
    ctx.hud.text(f"{ctx.input.prompt('jump')} to jump", 24, 24, size=22)
```

This shows "Space to jump" until the player touches a gamepad. Then it
shows "A to jump" on an Xbox pad or a Steam Deck, "× to jump" on a
PlayStation pad, and "B to jump" on a Switch pad. It switches back as
soon as they type or click.

- **`ctx.input.device`** is what the player used last: `"keyboard"` (with
  the mouse), `"gamepad"` or `"touch"`. Before any input, it's
  `"gamepad"` if one is connected or the game runs on a Steam Deck,
  `"touch"` on a touch screen, else `"keyboard"`.
- **`ctx.input.controller`** is the gamepad's family, from its name:
  `"xbox"`, `"playstation"`, `"switch"`, `"steam_deck"` or `"generic"`
  (which gets Xbox labels). It's `None` without a gamepad.
- **`prompt(name, device="gamepad")`** asks for one device, for example
  to show both labels. `name` can also be a key (`prompt("f5")` is `"F5"`).
  The action's first key for the device is used, and an action with no
  keys gives `""`.

| Key | Xbox, generic | PlayStation | Switch | Steam Deck |
|---|---|---|---|---|
| `pad_south` / `east` / `west` / `north` | A B X Y | × ○ □ △ | B A Y X | A B X Y |
| `pad_lb` / `rb` / `lt` / `rt` | LB RB LT RT | L1 R1 L2 R2 | L R ZL ZR | L1 R1 L2 R2 |
| `pad_start` / `select` | ☰ ⧉ | Options Create | + − | ☰ ⧉ |
| `pad_l3` / `r3` | LS RS | L3 R3 | LS RS | L3 R3 |
| `pad_up` / `down` / `left` / `right` | ↑ ↓ ← → | ↑ ↓ ← → | ↑ ↓ ← → | ↑ ↓ ← → |

Labels go by **position**. `pad_south` is the bottom face button, so on a
Switch pad it's labelled B. Keys get short names: `Space`, `W`, `↑`,
`Left click`, `Num 7`. The built-in font has every symbol here.

## Languages

![Shape Signal's title in Japanese: シェイプ・シグナル in amber over the tagline, プレイ, 音量, キーのヒントを表示 and the 言語: 日本語 button](../../assets/ui/shape_signal_ja.jpg)

Put the words your game shows in **string tables**: CSV files in a `lang/`
folder next to the scene. The first column is a key, and each other
column is a language:

```text
key,en,es,ja
@name,English,Español,日本語
@font,,,fonts/MPLUSRounded1c-Medium.ttf
# menus
menu.play,Play,Jugar,プレイ
hud.coins,Coins: {count},Monedas: {count},コイン: {count}
"menu.quit","Quit, now",Salir,終了
```

Then ask for text by key:

```python
ctx.ui.button(ctx.tr("menu.play"), x, y)              # "Play", "Jugar", "プレイ"
ctx.hud.text(ctx.tr("hud.coins", count=coins), 16, 16)
```

**The file.** Save it as UTF-8 from any spreadsheet app or text editor.
- The header names the languages with codes like `en`, `es`, `pt-BR` or
  `zh-Hans`. The first one is the default.
- `@name` gives each language's name in itself, for a language menu.
- `@font` gives a language a font for the characters other fonts lack.
- Rows starting with `#`, and blank rows, are skipped. A cell with a comma
  or a line break goes in "double quotes", and `\n` also makes a line
  break.
- Every `lang/*.csv` file is read, in name order, so you can split a big
  game into `menus.csv`, `dialogue.csv` and so on. They needn't have the
  same columns.

**`ctx.tr(key, language=None, **values)`** gives the key's text in the
player's language. `{name}` placeholders are filled from the keyword
arguments, with Python's format rules (`{score:,}`, `{time:.1f}`).
Nothing in a table stops the game:

| What went wrong | What you see |
|---|---|
| The language's cell is empty | The first language's text, and a Console warning naming the file and line (`lang/strings.csv:5: hud.coins has no ja text; using en`) |
| The key isn't in any table | The key itself, and a warning that suggests a close one |
| A placeholder wasn't given | It's left as written (`Coins: {count}`), with a warning |
| A duplicate key, an odd `@` row, too many cells | A warning with the file and line; the first entry wins |

Each warning shows once. `ctx.tr` also has:

| | |
|---|---|
| `ctx.tr.languages` | The language codes, in column order: `("en", "es", "ja")` |
| `ctx.tr.language` | The language text comes in now (the same as `ctx.settings.language`) |
| `ctx.tr.name("es")` | `"Español"` (from `@name`; the code when there's none). No argument: the current language |
| `ctx.tr.font("ja")` | The language's `@font`, or `None` |
| `ctx.tr.has("menu.play")`, `"menu.play" in ctx.tr` | Whether a table has the key |
| `ctx.tr.keys("menu.")` | The keys, sorted, optionally only those starting with a prefix |

In an `at.Game`, the update callback's `ctx.tr` is the same object (the
tables are read from the working folder, which is the project's), so a game
loop can translate its HUD the same way — and `ctx.cutscene.subtitle` comes
back in the player's language when the line is a key, the way the engine's
own overlay draws it for behaviour scripts.

**Editing the table in Oberon.** **File ▸ Strings…** shows the tables as a
grid: a row per key, a column per language, and `@name` / `@font` on top so a
language's name and its font are edited like any other cell. Click a cell and
type — `Enter` commits, `Tab` moves to the next cell, `Esc` leaves it as it
was — and an empty one reads *untranslated*. **Add key** and **Add language**
grow the table, **Save** writes it back. The file stays the file: only the
rows someone edited are rewritten, so comments, blank lines, quoting and the
line endings are exactly as the translator left them, and the diff is the
edit.

**Choosing the language.** `ctx.settings.language` starts as the
computer's language when a table has it. `es-MX` finds `es`, and `pt`
finds `pt-BR`. Otherwise it's the first column. Setting it switches every
text at once and is saved with the other settings. A language the tables
don't have raises `ValueError`, listing the ones they do. A language
button can step through them:

```python
if ctx.ui.button(ctx.tr("menu.language", name=ctx.tr.name()), x, y):
    langs = ctx.tr.languages
    ctx.settings.language = langs[(langs.index(ctx.tr.language) + 1) % len(langs)]
```

**UI documents** translate themselves. When a label's, button's, toggle's
or progress bar's text, or a panel's title, is a key of the tables, the
player sees that key's text. Write `menu.play` as the Play button's text
in the [UI editor](ui-editor.md); `screen.get()` still gives the key.
Text a script sets with `screen.set()` is translated the same way, so
`set("verdict", "hud.miss")` works, and so does
`set("score", ctx.tr("hud.score", score=s))`.

**Fonts per language.** Text in a language with an `@font` is drawn with
your font first and the language's font for the characters your font
lacks. The pixel title above is Press Start 2P in English and Spanish, and
its kana come from M+ Rounded in Japanese. Fonts for Chinese, Japanese and
Korean are large (3–20 MB). For a game with a fixed script, a subset
with only the characters you use keeps it small; Shape Signal's is 113 KB.
fontTools' `pyftsubset` makes one:

```console
pyftsubset MPLUSRounded1c-Medium.ttf --text-file=lang/strings.csv --output-file=fonts/JP.ttf
```

Full-width characters count as twice as wide when layouts estimate text
size, so Japanese labels get the room they need.

**Right-to-left languages** (Persian, Arabic, Urdu, Hebrew) need nothing
special in the table: write the text in reading order, as you'd type it.
The renderer takes care of the rest:

- **Joining:** Persian and Arabic letters take their joined forms from
  their neighbours, including پ چ ژ گ ک ی, and لا becomes one ligature.
  The half-space (ZWNJ, U+200C) breaks a join, as in «می‌روم».
- **Ordering:** a line whose first letter is right-to-left reads right to
  left. Numbers (`120`, `۴۵`, `1,250`, `80%`) and Latin words inside it
  keep their own order, and brackets are mirrored.
- **Alignment:** in a left-aligned label of several lines, right-to-left
  lines line up on its right edge.

This uses the presentation-form characters most Persian and Arabic fonts
have. Vazirmatn, which Shape Signal uses, does. When you cut a font down,
keep U+FB50–U+FDFF and U+FE70–U+FEFF:

```console
pyftsubset Vazirmatn.ttf --unicodes="U+0020-007E,U+0600-06FF,U+200C-200F,U+FB50-FDFF,U+FE70-FEFF" --output-file=fonts/FA.ttf
```

Not yet: diacritics placed by a font's positioning rules (they're drawn at
the font's default spot, which suits Persian's occasional marks), scripts
that need full shaping (Devanagari, Bengali, Thai), and mirrored layouts
(widgets keep their places; set a label's `align="right"` for
right-to-left text).

![Shape Signal's title in Persian: سیگنال شکل in amber over the tagline, the بازی button, صدا with the volume slider, the hints toggle and the زبان: فارسی button](../../assets/ui/shape_signal_fa.jpg)

**In Oberon**, edited tables reload while the game plays, and `ctx.tr("`
completes keys with their text in the first language. The UI editor's
**Text** menu shows a document in any language, or as keys.

**Export** ships `lang/`. It warns about mistakes in the tables and lists
the keys each language lacks. It stops with an error if a language's
`@font` is missing, isn't a font, or won't ship, or if `lang/` is excluded
from the build.

## Replays

A run in Play can be kept and watched again, exactly: a `.replay` file
holds the run's input (keys, mouse, pads, the Player's controls, each
frame's time step), not its state, so it's small. The physics is
deterministic, so feeding that input back to the same scene and scripts
gives the same run, frame for frame.

- **Record.** The toolbar's **●** button (next to Stop) starts Play and
  records the run. While playing, it turns saving on or off. A run is kept
  from its first frame either way, so you can decide to keep it after the
  interesting part happened. Stop saves it to `replays/<scene>-<date>-<time>.replay`
  in the project. **Edit → Record Replay** does the same, and **Edit → Save
  Replay Now** writes the run so far without stopping.
- **Play one back.** Double-click a `.replay` file in the Project panel,
  or pick one from the replays at the bottom of the **File** menu (the
  newest eight). Play starts over and the replay drives it. Your input is
  ignored until it ends.
- **The Replay bar** along the bottom of the scene view has **Restart**,
  **Play/Pause**, **Step** (one frame on, paused) and a timeline. Drag the
  knob and drop it anywhere: Play starts the run over and runs ahead to that
  frame without drawing, so the scripts' own state is exact too, not just
  the physics. **Take Over** stops the replay where it is and gives you the
  controls: handy to reach a hard spot, then play on from there.
- **Scripts** have the same controls in `ctx.replay` (`record`, `save`,
  `play`, `stop`, `recording`, `playing`, `frame`, `length`, `drift`). See
  [Physics → Replays](../guides/physics.md#replays).

A replay only plays on the build that made it. Change a scene, a script or
an asset and older replays are refused with a message that says so. They
are refused the same way if they were made in another runner (`run_scene`,
an exported game) or of another scene. `replays/` is kept out of the build
fingerprint and out of exports.

To keep a game replayable, use `ctx.random` (or `random`, which each run
seeds) for chance, and `ctx.time` for time, never the wall clock. If
playback stops matching the recording, the Console says at which frame,
and the Replay bar marks it. Editing a script mid-run (hot reload) means
that run's replay may not play back the same.

## Hot reload

Save a script (Ctrl+S in the code editor, or from any external editor)
while the scene is playing. Oberon reloads it within half a second, and the
Console shows `Reloaded spinner.py`. `entity.state` survives the reload,
and `start` is **not** called again. To rerun `start`, press Stop and then
Play.

## Errors

When a script raises an exception, the Console shows the traceback with a
clickable **file:line** link that jumps to the code editor. That script
then **pauses** so you don't get the same error 60 times a second. The rest
of the scene keeps running. Fix the file and save, and the script resumes.

A syntax error found when the script loads works the same way.

The game shows it too: an overlay over the viewport with the same
traceback and its failing source line, plus how to recover — fix the
file and save (it reloads itself) or press **F5** to reload right away.
The overlay clears as soon as the script reloads clean, and its title
says how many scripts are paused when it's more than one.

The same report appears in the terminal for `oberon run --headless` and
`oberon test`. It names the hook and the entity, shows only your own
files (not the engine's), and often ends with a `hint:`:

```text
error in update(Player):
Traceback (most recent call last):
  File "scripts/player.py", line 2, in update
    entity.transfrom.position = (0, 1, 0)
AttributeError: 'Entity' object has no attribute 'transfrom'
hint: did you mean 'transform'?
```

The common mistakes it catches:

| You wrote | What you're told |
|---|---|
| `ctx.scene["Playr"]` | `no entity named 'Playr'; did you mean 'Player'?` (or, for `"Crate"` when there are `Crate 1` to `3`, how to get them all) |
| `entity.position` | the position is on the transform: `entity.transform.position` |
| `entity.transform.position.x += 1` | vectors are tuples: read `x, y, z = …` and set a whole new one |
| `entity.sprite.color` on an entity with no sprite | it has no `sprite` component; add one in the Inspector. An entity you only just spawned gets its components on its next frame, so pass values with `attributes=` and set them in its `start` |
| `entity.attributes["speed"] = (1, 2)` or a dict | attributes hold a bool, a number, a string, or 3 or 4 numbers; use `entity.state` for anything else |
| `entity.attributes["spede"]` when the entity has `speed` | did you mean `'speed'`? |
| `entity.positon = (1, 2, 3)` | a warning, once: entities have no `positon` (setting it would otherwise do nothing) |
| `def udpate(entity, ctx):` | a warning when the script loads: nothing calls `udpate`; Oberon calls `update(entity, ctx)` |
| `def update(entity):` | the hook is called as `update(entity, ctx)` |
| `entity.state["score"] += 1` before setting it | set it first, in `start`, or read it with `entity.state.get("score", 0)` |
| `ctx` used in your own function | `ctx` only exists in the hooks Oberon calls; pass it on as an argument |

## The inspector

**F3** opens the runtime inspector over the game: time pauses (physics,
animation and tweens stop; scripts keep running, so menus and input
still work), and a panel on the left lists the scene's entities — `,`
and `.` move the selection — with the selected one's script, position,
attributes and state. **F10** steps exactly one frame while it's open,
and **F3** resumes with the game's own time scale restored.

The inspector and the error overlay come from the runner, not from
`ctx`: nothing about them appears in the API, and `run_scene` gets
them the same way Play does.

## The console

The **`** key (left of 1) opens an in-game Python console along the
bottom of the screen: a REPL over the running game with `ctx` in
scope, its own `print`, and a scrollback. **Enter** runs the line —
an expression shows its value, a statement just runs — **Up/Down**
walk the history, **Backspace** edits, and the same key closes it.
What a session defines (`x = 1`) stays for the next line.

While the console is open the game sees **no input at all** — typing
can't drive the player — but its scripts keep running. Console errors
are lines in the scrollback: they never pause a script or raise the
error overlay. Like the inspector, the console comes from the runner,
not from `ctx`.

## The profiler

**F4** toggles the script profiler: a panel in the top-right showing
where the frame's Python time goes, per script. The header is the
total time inside script hooks against the frame's delta; each row is
one script file's share, its average cost per call, and how many hooks
ran — the heaviest first, the hottest one in orange. Toggle it off and
it stops timing entirely; toggling on starts the totals fresh.

It times every hook Oberon calls — `start`, `update`, `stop`, `on_hit`
— through the same path the engine uses, so what you see is what the
game actually spends. The console's `prof()` returns the same rows as
`(script, seconds, calls)`, heaviest first, for when you want the
numbers rather than the picture. Like the inspector and the console,
the profiler comes from the runner, not from `ctx`.

## Breakpoints

Mark a line with a **`# bp` comment** — or set one from the console
with `bp("rules.py", 42)` — and when execution reaches it the game
stops **on that line**: the inspector opens with a `BREAK` banner
showing the file, line number, source line, and the hook's local
variables, frozen for as long as you want to look.

The line event fires *before* the line runs, so nothing past the
breakpoint has happened yet — the locals are exactly what the line is
about to see. **F10** continues: the hook re-runs from its start and
carries past its own breakpoint once (one-shot hooks like `start` or
`on_hit` are re-queued and complete on resume; `update` re-runs every
frame anyway). The mark stays, so the next frame stops there again —
remove it with `bp("rules.py", 42)` (toggles) or `bp("clear")`, or
delete the comment; `bp()` lists what's set. A script's own
`except Exception` can't swallow a breakpoint — it isn't an `Exception`.

Breakpoints cost nothing when there are none: tracing is only
registered while a mark exists. Like everything else in this section,
they come from the runner, not from `ctx`.

## Testing scripts headless

`run_scene(..., headless=True)` runs frames as fast as it can, so
`ctx.time.delta` is close to zero and timers barely move. To test gameplay
that depends on time (cooldowns, falling, damage over time), pace the run:

```python
frames = at.run_scene("level.ron", headless=True, max_frames=90, target_fps=60)
```

The [FPS tutorial](../tutorials/fps.md) and
`examples/oberon/fps/tests/test_fps.py` show this in practice.

## Which Python?

Oberon runs scripts with the project's own `.venv`, the same interpreter
that `oberon run`, `oberon test` and the language server use (see
[The project's Python](command-line.md#the-projects-python)). A folder
without `.venv` uses `python3` from your `PATH`. **Settings → Python →
Interpreter** overrides both. The runner needs only the standard library.
Packages you install with `oberon pip install …` can be imported from your
scripts.

## Same scripts, real engine

The scene file plus its scripts run unchanged outside Oberon:

```python
import automata as at

at.run_scene("level.ron")                          # windowed
at.run_scene("level.ron", headless=True, max_frames=600)   # CI test
```

Everything on this page works in both places: one module
(`automata/script_api.py`) implements `entity` and `ctx` for Oberon and for
`run_scene`. A shared test suite (`tests/script_conformance/`) runs the same
scenes through both runners in CI.

Under `run_scene`, `ctx` also exposes the full engine:
- `ctx.events`
- `ctx.resources`
- `ctx.quit()`
- `ctx.raw`, the engine's own frame context

(The whole of `ctx.physics` used to be on this list. Since 0.1.1 every
physics call works in Oberon too; a test runs the same script in both and
checks the answers match.)

In Oberon these raise an error that names the member and says it needs
`run_scene`. See [From Oberon to Python](../tutorials/oberon-to-python.md).
