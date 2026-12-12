# Blockout

**Blocks** are quick level geometry: boxes, ramps, stairs, pillars and
arches you drop in, drag to size and cut holes in. You don't need a
modelling program for them. A block is solid on its own, takes materials
that tile evenly across neighbouring blocks, and turns into triangles
when the game loads. Use blocks to try out a layout, then keep them or
swap in art later.

## Making blocks

The **GameObject** menu (or a right-click on empty space in the scene
view) has six creators. Each one puts its block on the ground at the
origin:

| Item | Shape | Size |
|---|---|---|
| Create Block | A box | 1 × 1 × 1 m |
| Create Ramp | A wedge: high at the back (−Z), down to nothing at the front | its default |
| Create Stairs | Steps climbing from the front (+Z) to the back | its default |
| Create Pillar | A cylinder | 1 × 3 × 1 m |
| Create Arch | A wall with a round-topped opening running front to back | its default |
| Create Subtract Block | A box that cuts instead of adding (see [Cutting holes](#cutting-holes)) | 1 × 2 × 1 m, door-sized |

**Add Component → Block** turns any entity into a box. Every shape fills
its **Size** box, centred on the entity, and the Transform still moves,
turns and scales it.

## Resizing in the scene view

A selected block shows six small squares, one in the middle of each
face. Their colours follow the axes: red for X, green for Y and blue for
Z. Drag one to move that face. The opposite face stays where it is, so
the block grows or shrinks in one direction, much like pulling a wall
out. The handles take priority over the move gizmo where the two
overlap, and you can grab the gizmo anywhere else along its arrows.

With **Snap** on, the dragged face lands on the grid (the step next to
Snap in the toolbar), so walls meet without gaps. This applies when the
face points along a world axis. On a turned block the size snaps to
whole steps instead. Hold **Ctrl** while dragging to flip snapping for
that drag. A block is never thinner than 1 cm, and each drag is one
undo step.

## The Block section

| Row | Meaning |
|---|---|
| Shape | **Box**, **Wedge**, **Stairs**, **Cylinder** or **Arch**. Switching keeps the size and resets the shape's own settings |
| Size | Width, height and depth in metres |
| Steps | Stairs only: 1 to 64 |
| Sides | Cylinders (3 and up) and arches (4 and up): how round the curve is |
| Thickness | Arches only: how thick the wall around the opening is |
| Subtract | Cut instead of adding |
| Collides | Whether it's solid. Off: drawn only |
| Tile (m) | Metres one repeat of the texture covers |
| World UVs | Textures placed in the world (on), so they line up across blocks; off places them on each block |
| Face | Which side the three rows below edit: **+X** (right), **−X** (left), **+Y** (top), **−Y** (bottom), **+Z** (front), **−Z** (back). Sides with their own look are filled in |
| Material | That side's own material file; empty uses the block's look |
| UV Offset | Slides that side's texture, in repeats |
| UV Scale | Makes that side's texture bigger (above 1) or smaller |

The note under the rows says how the block collides.

### Materials

A block draws with its **Mesh** section's colour and material, plain grey
to start with. Dragging a material from the Files panel onto a block
does the same as setting it there: it changes the whole block. To give a
single side its own material (grass on top, rock on the sides), pick the
side under **Face** and click **Material**. A side counts as the one its
surface faces most: a ramp's slope is its top, and so is any 45° slope.

Textures are placed by world position. Two blocks side by side with the
same material line up seamlessly, and a stretched block repeats its
texture instead of smearing it. That holds while **World UVs** is on.
Turn it off to keep the texture fixed to the block as it moves, as you
would for a crate.

## Cutting holes

A **subtract** block cuts its shape out of every block it overlaps. That
gives you doors, windows and tunnels. The game never draws it: the scene
view outlines it with a dashed orange box, and a click inside the
outline selects it, even where it sits in a wall. Move or resize it and
the hole follows.

To make a doorway, put a wall block down, add **Create Subtract Block**,
and move it into the wall with its bottom on the floor. Each subtract
block cuts every ordinary block it touches. Cuts go into the shape and
into its collider, so you can walk through the doorway.

## Collision

Blocks are static scenery: there's nothing to add for them to be solid.

| Setup | How it collides |
|---|---|
| A block (Collides on) | Its exact shape, cuts included |
| Collides off | Not at all: drawn only |
| A block with its own **Collider** | With that collider instead, e.g. a ramp that's a simple box for physics |
| A subtract block | Never: it only cuts |

Ray casts, character controllers and navigation baking all see the same
shape.

## Convert to Mesh

**Convert to Mesh** at the bottom of the section replaces the block with
the mesh it draws now. The cuts and the materials on each side are baked
in, so further changes to subtract blocks no longer affect it. A block
that collided gets a **Mesh** collider with an empty model, meaning
"collide with this entity's own triangles". Convert to Mesh is one undo
step. Convert a block once its shape is final, to edit it as a mesh or
to stop it reacting to cutters.

## In scene files and Python

A scene file stores the block's settings, not its triangles, so a
blockout level stays small and easy to read in a diff:

```ron
block: Some((
    kind: Box,
    size: (1.0, 2.0, 1.0),
    subtract: true,
)),
```

The game turns blocks into triangles once, when the scene loads or the
entity spawns, and never during play. From Python:

```python
import automata as at

wall = at.Entity("wall").add(at.Transform(position=(0, 1.5, 0))).add(
    at.Block(size=(4, 3, 0.5), faces={"front": at.BlockFace("brick.mat.ron")})
)
door = at.Entity("door").add(at.Transform(position=(0, 1, 0))).add(
    at.Block(size=(1, 2, 1), subtract=True)
)
stairs = at.Entity("stairs").add(at.Transform(position=(4, 0.75, 0))).add(
    at.Block("stairs", size=(2, 1.5, 3), steps=5)
)
```

[`at.Block` and `at.BlockFace`](../api-reference.md#block) list every
option.
