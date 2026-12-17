# Prefab brush

The **Prefab Brush** paints copies of prefabs onto the ground: rocks along
a path, trees on a hillside, crates around a warehouse. Each copy is a real
entity, a linked instance of its prefab. Its scripts run, it collides and
it saves like anything else you place by hand. The copies belong to one
**group** entity, so moving the group moves all of them, and deleting it
deletes them.

[Scatter](foliage.md#scatter) is different. It draws many copies of one
model that aren't entities, can't collide and have no scripts. Use the
Prefab Brush when the copies need to be real things.

## Making a brush

**GameObject → Create Prefab Brush** adds an empty group at the origin
with a Prefab Brush component. **Add Component → Prefab Brush** turns any
entity into a group.

The brush paints from a **palette** of prefabs. To add one, drag a
`.prefab` file from the Files panel onto the Inspector (or onto the
group's row in the Hierarchy). The Inspector lists each prefab by name
with a **weight**. A prefab with weight 3 is painted three times as often
as one with weight 1. The **×** at the end of a row takes that prefab off
the brush, and copies already painted stay where they are.

## Painting

Select the group. In its Prefab Brush section, press **Paint** and drag in
the scene view. The ring under the cursor is the brush, and **Size** and
**Strength** set how wide and how full it paints. Copies land on whatever
is under the brush: a [Terrain](terrain.md), meshes, [blocks](blockout.md),
or the ground plane when nothing else is there. The brush looks through
the group's own copies, so a second pass never stacks rocks on top of
rocks. **Erase** removes whole copies, each with its parts, from under the
brush; at lower strength it thins them out. Each stroke is one undo step.

The rules for where copies go:

| Setting | What it does |
|---|---|
| Density | Copies per square metre at 100% strength |
| Spacing | The least distance between two copies, old or new (metres) |
| Turn | A random turn about the up axis, up to this many degrees (360: any way round) |
| Scale Min / Max | A random size between these, times the prefab's own size |
| Follow Slope | 0 stands copies upright, 1 tilts them with the surface |
| Height Offset | Lifts copies above the surface (or sinks them, below 0) |
| Max Slope | Ground steeper than this (degrees) gets no copies |

The note under the section counts the copies. A brush paints at most 64
copies per dab, so a big brush with high density takes a few passes.

## What a copy is

Each copy is a linked instance of its prefab, named after it (`Rock 1`,
`Rock 2`, …). Edit the `.prefab` file and every copy follows, keeping
what you changed on it ([Prefabs](prefabs-and-attributes.md#prefabs)).
Each copy is attached to the group with no bone (an **Attach** component
following the group's name). Its Transform is therefore its offset from
the group, and the group's scale doesn't stretch it.

A prefab with several entities, such as a lamp post with a light on top,
comes in whole. Its parts follow the copy's first entity (or the part
they followed inside the prefab), so the eraser and the group take them
along.

Copies of the same mesh and material draw in one instanced batch, so a
field of a few thousand rocks stays fast.

## From Python

```python
rocks = (
    at.Entity("Rocks")
    .add(at.Transform(position=(0.0, 0.0, 0.0)))
    .add(at.PrefabBrush(["prefabs/rock.prefab", ("prefabs/tree.prefab", 0.5)],
                        density=0.5, spacing=1.2, scale=(0.7, 1.3)))
)
copy = at.Entity("Rock 1").add(at.Transform(position=(2.0, 0.0, 1.0))).add(at.Attach("Rocks"))
```

The component holds the brush's settings for Oberon. Painting happens in
the editor. An `Attach` without a bone follows the named entity's
position and turn. The game resolves attachments when the scene loads, so
copies stand in place from the first frame. See
[`PrefabBrush`](../api-reference.md#prefabbrush) in the API reference.
