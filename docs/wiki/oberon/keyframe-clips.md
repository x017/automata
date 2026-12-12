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
3. Double-click the clip's row. The clip opens in the
   [Animation panel](#the-animation-panel) at the bottom of the window.
   Add tracks and keys there, or with **Edit as Text** in the code editor.
4. Choose the clip in the **Clip** menu. Its menu lists the model's clips
   and your keyframe clips together. Press Play.

The **×** button on a row takes that clip off the Animation. The file
itself stays in your project.

## The Animation panel

**View → Animation** shows the panel. It shows the first clip of the
selected entity's Animation. Pick another of its clips in the menu at the
toolbar's left.

* **The dope sheet.** Each track gets a row, with its keys drawn as
  diamonds. The diamond's colour shows its ease. The top row holds the
  clip's events. The ruler across the top counts seconds, and the shaded
  part after the clip's end is past its length.
* **The playhead.** Drag along the ruler to scrub. The scene view shows the clip at that moment, on every entity it
  animates. Your scene doesn't change: the clip's values are only shown
  while the panel is open, and saving, Play and undo all use the scene's
  own values. The transport buttons, or **Space**, **Home**, **End** and
  **←** / **→** (one frame), play and step the clip in the editor.
* **Keys.** Click a diamond to select it. **Shift**- or **Ctrl**-click adds
  to the selection, and dragging over empty space draws a box. Drag
  selected keys left or right to move them. Keys snap to frames (30 a
  second); hold **Alt** to place them freely. A key moved onto another key
  replaces it. **Del** deletes, and **Ctrl+C** / **Ctrl+X** / **Ctrl+V**
  copy, cut and paste at the playhead. **Ctrl+A** selects everything.
* **Adding keys.** **◆ Key** (or **K**) keys every track at the playhead
  with the value it has there. Double-click a track's row to key just that
  track, or the events row to add an event. **+ Track** lists what the
  clip's entity, and the entities its tracks name, can animate.
* **The side panel** edits the selection: a key's time, value and ease
  (or pick a common ease from the buttons), an event's name and time, and
  the clip's **Length** and **Loop**. Right-click a key for its ease, too.
* **Curves.** **Curves** in the toolbar draws the selected track's values
  over time, a line for each part of a vector or colour. Drag a point to
  change a key's time and value.
* **Undo.** **Ctrl+Z** and **Ctrl+Y** undo the panel's own edits, once you
  have clicked in it. A whole drag is one step. The wheel scrolls the
  rows, **Ctrl**+wheel zooms, and **Shift**+wheel or a middle-button drag
  pans along the time.
* **Save.** Edits are saved to the clip file when you save the scene,
  press Play, open another clip, or press **Save** in the panel (or
  **Ctrl+S** in it).

### Recording

Turn on **Record** (the round button) and the playhead becomes a place
to put keys. Move, turn or scale an entity the clip animates with the
gizmo, or change one of its keyable properties in the Inspector, and the
change becomes a key at the playhead. The scene keeps its own value, so a
recorded move leaves nothing to save in the scene and no step in the
scene's undo. The **Animation** tab reads **Animation · ●** while
Record is on.

Recording keys any entity you change. One that isn't the clip's own
entity gets a track with its name as the `target`.

Without Record, the scene view goes on showing the clip's values for
properties the clip animates. A change to one of them shows for a moment,
then snaps back to the clip's value (Oberon says so once). Turn Record on
to key the change, or close the panel to edit the scene's value.

### During Play

While the game runs, the panel's playhead follows its clip if the entity
plays that clip, so you can see which key the game is at. Editing waits
until you stop.

## Posing bones

A clip on an entity that shows a rigged model can key the model's own
bones, so you can make short character clips (a wave, a bow, a reload)
without Blender.

1. Select the model and open its clip in the Animation panel. If you
   need a new clip, use the clip picker's **New Clip**.
2. The model's skeleton shows in the scene view as dots joined by lines.
   Dots of keyed bones are drawn in the accent colour. **Click a dot** to
   pick that bone, or choose one from **Bone ▾** in the panel's toolbar,
   where keyed bones are listed first.
3. The gizmo moves to the bone. Drag a ring of the **Rotate** gizmo
   (**E**) to turn the bone about its joint. Each drag sets a key at the
   playhead, and you can undo the whole drag with one **Ctrl+Z**. In
   **Move** mode (**W**) the gizmo moves the bone instead, which is
   useful for the hips. Turns snap like an entity's if snapping is on, and
   **Ctrl** flips snapping for one drag.
4. Move the playhead and pose again. Press **Space** to play it.

Click the picked bone's dot again, or choose **None** from **Bone ▾**, to
go back to moving the entity.

**Mirror** flips the pose at the playhead from left to right. Each bone
takes its other-side bone's pose, and bones down the middle turn the
other way. **Shift+click Mirror** copies only the picked bone's limb (the
bone and the bones below it) to the other side. Bones pair up by their
names: `UpperArm.L`/`.R`, `hand_l`/`_r`, `L_Thigh`/`R_Thigh`, `HandL`/`HandR`,
`LeftFoot`/`RightFoot`. A model faces +Z, so its left side is +X. Mirroring
works best on a model whose rest pose is symmetric, as most rigs are.

**Rest Pose** keys every bone the clip keys back to the model's rest pose
(often a T-pose or A-pose) at the playhead. With a bone picked, only that
bone goes back.

The keys are ordinary tracks with no target:

```ron
(property: "bone.DEF-forearm.R.rotation", keys: [
    (time: 0, value: (1.79, -0.564, -35), ease: "in_out_sine"),
    (time: 0.5, value: (1.237, -0.952, -75), ease: "in_out_sine"),
]),
```

* `bone.<name>.rotation` is the bone's turn from its parent bone, as
  Euler degrees (X, then Y, then Z), the way a clip made in Blender
  stores it. Oberon works the numbers out from the gizmo, so you rarely
  type them. `(0, 0, 0)` means "lined up with the parent bone", which is
  usually not the rest pose.
* `bone.<name>.position` is the bone's place in its parent's space, in the
  model's units.
* Bone names can contain dots and colons (`mixamorig:LeftArm`).

A clip with bone keys poses the model from its rest pose. Bones the clip
doesn't key stay at rest; they don't keep the model's own `"Idle"`. Play
it like any clip, crossfades included. Laying a few keyed bones over
another clip that's playing (an arm waving over a walk) isn't possible
yet.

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
| `hit_volume.active` | flag | [Hit Volume](../guides/physics.md#hit-volumes). Key it on and off to time a swing or a hazard |
| `weather.rain`, `.snow`, `.dust`, `.wetness`, `.snow_cover`, `.wind`, `.gusts`, `.clouds`, `.haze`, `.fog_noise`, `.dim`, `.lightning` | number (0..1) | Environment. A key sets that field of the [weather](../guides/rendering-and-lights.md#weather) and leaves the rest fading as they were |
| `weather.haze_color` | colour (RGB) | Environment |
| `attributes.<name>` | number, flag, vector or colour | Nothing. The clip adds the attribute if it's missing. An existing attribute keeps its type, so an `Int` stays a whole number. Text can't be animated |
| `material.p0`, `material.p1` (or `.x` … `.w` of either) | 4 numbers, or one | A [material file with a custom shader](shaders.md): the shader's numbers |
| `bone.<name>.rotation`, `bone.<name>.position` | vector | An animated model with that bone, and no `target`. See [Posing bones](#posing-bones) |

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

## Example

[Key Yard](../../../examples/oberon/key_yard/README.md) has a gate, a lift and
a pulsing lamp, each on its own clip and with no scripts. Open it in
Oberon and select each one to see its clip in the Animation panel.

[Pose Studio](../../../examples/oberon/pose_studio/README.md) has two
mannequins (a CC0 53-bone rig) that wave and bow on clips made only of
bone keys. Select one to see its skeleton and pose it.

## Checking clips

`automata check` (and **Export**) reads every clip file a scene uses. It
reports clip files that are missing, unreadable, or outside the project.
It warns about properties that can't be keyed, values of the wrong kind,
and targets that don't exist. It also warns when a target lacks what a
track keys, such as a `point_light.intensity` track on an entity with no
Point Light. A bone track gets a warning when the entity has no animated
model, when its model has no bone by that name, or when the track has a
`target`.

## Troubleshooting

* **Nothing moves.** Check that the **Clip** is the clip's file name without
  `.clip.ron`, and that **Play On Start** is ticked, or that a script plays
  the clip. In the editor, clips only play when you press Play, or with
  the Animation panel's own play button.
* **An entity won't stay where I put it.** The Animation panel is showing
  a clip that animates that property. Turn on **Record** to key the new
  value, or close the panel to change the scene's own value.
* **A track does nothing.** Run `automata check`. Usually the property is
  misspelt, or the target is missing the component the track keys.
* **A bone doesn't move.** Bone tracks pose the entity's own model, so
  leave `target` out. Check the bone's name in **Bone ▾**: names are
  case-sensitive, and `automata check` warns about names the model lacks.
* **Mirror twists a limb.** The model's rest pose isn't quite symmetric,
  or its side bones aren't named in a way Oberon pairs up. Copy the limb
  with **Shift+click Mirror** and fix what's left with the gizmo.
* **The object snaps back when the clip ends.** A clip that loops starts
  over. Set `looping: false` in the file, or untick **Loop**, so it holds
  its last frame.
