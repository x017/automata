# Keyframe clips

A keyframe clip animates an entity's properties over time. It can open a
door, pulse a light, fade a sound, float a platform up and down, or count an
attribute up. You don't need a model or a skeleton for any of this. The
clip says what each property is at a few moments (its **keys**), and the
engine fills in the frames between them.

Clips are `.clip.ron` files in your project (put them in `anims/`). An
[Animation](models.md#animation) component lists them under **Keyframes**,
and plays each one **by its file name**. `anims/door_open.clip.ron` plays as
`"door_open"`, the same way a model's own `"Walk"` plays. So the
Animation's **Clip**, **Loop**, **Play On Start** and **Speed**,
`entity.animation.play("door_open")`, crossfades, events and
[animation graphs](animation-graphs.md) all work with keyframe clips too.

```ron
// anims/door_open.clip.ron
(
    length: 1.2,
    looping: false,
    tracks: [
        (target: "Panel", property: "transform.rotation", keys: [
            (time: 0, value: (0, 0, 0), ease: "out_cubic"),
            (time: 1, value: (0, 90, 0)),
        ]),
        (property: "point_light.intensity", keys: [
            (time: 0, value: 0),
            (time: 1.2, value: 3, ease: "in_quad"),
        ]),
    ],
    events: [(time: 1, name: "opened")],
)
```

## In Oberon

1. Select the entity and find its **Animation** section. If the entity has
   no Animation, add one with **Add Component → Animation**. A plain cube or
   an empty entity is fine.
2. Under **Keyframes**, click **Add Clip File…**. Pick an existing
   `.clip.ron`, or type a new name and Oberon creates an empty clip.
   You can also drag a `.clip.ron` from **Files** onto the entity.
3. Double-click the clip's row to open the file in the code editor. Write
   its tracks, then save. Play picks up the change when you next press it.
4. Choose the clip in the **Clip** menu. Its menu lists the model's clips
   and your keyframe clips together. Press Play.

The **×** button on a row takes that clip off the Animation. The file
itself stays in your project.

## What a clip holds

| Field | What it is |
|---|---|
| `tracks` | One per animated property: `property` (a path, below), an optional `target`, and its `keys` |
| `keys` | `(time, value, ease)`. `time` is in seconds. `ease` is how the value travels **to the next key**. It's `"linear"` unless you say otherwise |
| `events` | `(time, name)`: named moments that scripts hear, like a model clip's [animation events](models.md#animation-events) |
| `length` | How long the clip lasts, in seconds. Leave it out to end at the last key or event |
| `looping` | `false` makes the clip play once and hold its last frame, however the Animation is set. The default, `true`, lets the Animation's **Loop** decide |

Before the first key, a track holds the first key's value. After the last
key, it holds the last key's value.

### Values

Write values plainly:

| Value | Example |
|---|---|
| A number | `1.5`, `60` |
| A vector | `(0, 2, 0)`. Rotations are in degrees |
| A colour | `(1, 0.5, 0, 1)` (red, green, blue, alpha) or `(1, 0.5, 0)` |
| A flag | `true`, `false`. Flags always step from one key to the next |

### What can be keyed

| Property | Value | Needs |
|---|---|---|
| `transform.position`, `.rotation`, `.scale` | vector | Transform |
| `mesh_visual.color` | colour | Mesh Renderer |
| `mesh_visual.emissive` | colour (RGB) | Mesh Renderer |
| `point_light.color`, `.intensity`, `.range` | colour, number | Point Light |
| `spot_light.color`, `.intensity`, `.range` | colour, number | Spot Light |
| `directional_light.color`, `.ambient` | colour, number | Directional Light |
| `camera.position`, `.target`, `.fov` | vector, number | Camera |
| `audio_source.volume` | number | Audio Source (a playing sound gets louder or quieter as it plays) |
| `attributes.<name>` | number, flag, vector or colour | Nothing. The clip adds the attribute if it's missing. An existing attribute keeps its type, so an `Int` stays a whole number. Text can't be animated |
| `material.p0`, `material.p1` (or `.x` … `.w` of either) | 4 numbers, or one | A [material file with a custom shader](shaders.md): the shader's numbers |

### Targets

A track with no `target` animates the entity that plays the clip. A
`target` names another entity. Oberon looks for a child or grandchild with
that name first, then any entity with it. That lets one clip on a door's
frame swing its `"Panel"` and dim its `"Lamp"`.

### Eases

`ease` names how a key's value travels to the next key's:

* `"linear"`: at a steady rate (the default).
* `"step"`: holds, then jumps when the next key arrives.
* `"smooth"`: a curve through all the keys that never overshoots a peak.
  It's good for camera paths and floating platforms.
* The tween curves `ctx.tween` uses: `in_` / `out_` / `in_out_` followed by
  `sine`, `quad`, `cubic`, `quart`, `quint`, `expo`, `circ`, `back`,
  `elastic` or `bounce`. For example, `"out_back"` overshoots a little and
  settles.

## Playing clips

Keyframe clips play like model clips:

* With **Play On Start** ticked, the **Clip** starts when the game does.
* `entity.animation.play("door_open", loop=False, fade=0.25)` plays one from
  a script. `fade` crossfades properties smoothly from the clip that was
  playing.
* `entity.animation.clips` lists the model's clips and the keyframe clips.
* Events fire `on_animation_event(entity, ctx, name)` and the channel
  message `"Door:animation:opened"`. A clip that plays once also fires
  `"end"`.

```python
def on_interact(entity, ctx):
    entity.animation.play("door_open", loop=False)

def on_animation_event(entity, ctx, name):
    if name == "opened":
        ctx.audio.play("sounds/creak.ogg")
```

While a clip plays, it owns the properties it keys. Once it stops or ends,
a script can move the entity again.

A keyframe clip with the same name as one of the model's clips replaces
it. You can keep a model's `"Idle"` but swap in your own `"Wave"`.

## From Python

`at.Clip` builds, reads and writes clip files:

```python
import automata as at

door = (at.Clip(looping=False)
    .key("transform.rotation", 0.0, (0, 0, 0), ease="out_cubic", target="Panel")
    .key("transform.rotation", 1.0, (0, 90, 0), target="Panel")
    .event(1.0, "opened"))
door.save("anims/door_open.clip.ron")

frame = at.Entity("Door").add(at.Transform()).add(
    at.Animation("door_open", play_on_start=False,
                 clip_files=["anims/door_open.clip.ron"]))
```

`clip.sample(prop, time, target="")` gives the value the engine would play,
and `clip.problems()` lists what `automata check` would say about the clip.
The [API reference](../api-reference.md#animation) has the full list.

## Checking clips

`automata check` (and **Export**) reads every clip file a scene uses. It
reports clip files that are missing, unreadable, or outside the project.
It warns about properties that can't be keyed, values of the wrong kind,
and targets that don't exist. It also warns when a target lacks what a
track keys, such as a `point_light.intensity` track on an entity with no
Point Light.

## Troubleshooting

* **Nothing moves.** Check that the **Clip** is the clip's file name without
  `.clip.ron`, and that **Play On Start** is ticked, or that a script plays
  the clip. In the editor, clips only play when you press Play.
* **A track does nothing.** Run `automata check`. Usually the property is
  misspelt, or the target is missing the component the track keys.
* **The object snaps back when the clip ends.** A clip that loops starts
  over. Set `looping: false` in the file, or untick **Loop**, so it holds
  its last frame.
