# Modular snapping

Levels made from a **modular kit** are built from walls, doorways,
corners, floor tiles and pipes that are meant to fit together. Oberon
helps them fit exactly:

- **Snap points** pull a dragged piece onto the next one, end to end.
- **Vertex snapping** puts a corner of the dragged piece on a corner of
  another one.
- **Drop to Floor** lands things on whatever is under them.
- **Array** repeats a piece along a line or in a grid.

Grid, angle and scale steps ([Snap](editor-workflow.md#snapping)) still
apply while you drag. The [Modular Keep](../../../examples/oberon/modular_keep/README.md)
example was built this way.

## Snap points

A **Snap Point** marks a spot on a piece where other pieces join, such as
the bottom end of a wall, the edge of a doorway or the socket of a pipe.

1. Select the piece and choose **GameObject → Snap Point**. The new point
   **rides on** the piece: it's attached with no bone, so it moves and
   turns with the piece. A point added with **Component → Snap Point**
   works the same way once it's attached to the piece.
2. Move the point to the join. Each point is drawn in the scene view as a
   small blue diamond.
3. Give it a **Kind** in the Inspector, such as `wall`, `door` or `pipe`.
   Points only join points of the same kind (ignoring case). A point with
   no kind (shown as *any*) joins every kind. The Inspector shows what the
   point can join and which piece it rides on.
4. Right-click the piece and choose **Save as Prefab…**. The prefab saves
   the piece **and everything riding on it**, so the snap points become
   part of the kit. Every copy you place brings its own points, and they
   follow that copy.

While you drag a piece with the **Move** gizmo, Oberon looks for the
closest pair of matching points, one on the dragged piece and one
anywhere else, that are within **half a metre** of each other. If it
finds one, the piece jumps so the two points meet exactly, and a ring
shows where they joined. Hold **Shift** to drag freely past them.

Only the piece moves; rotation and scale are left as they are. Turn a
piece first (with Snap's angle steps, 15° by default), then drag it into
place.

Running games ignore snap points. They're editing aids that cost nothing
at run time, and scripts can still read them (see
[`at.SnapPoint`](../api-reference.md#snappoint)).

## Vertex snapping

Hold **V** while dragging with the Move gizmo. Oberon takes the corner
of the dragged piece that's closest to the cursor on screen. It then
moves the piece so that corner lands on the nearest corner of any other
object within 24 pixels. The corners it uses are a [block's](blockout.md)
vertices, a model's vertices (up to 512), or else the corners of the
object's bounding box. Vertex snapping doesn't need snap points, so it
works with any object.

## Drop to Floor

**Edit → Drop to Floor** (**End**) moves each selected object straight
down until it rests on the highest surface under it. That can be the
ground, a terrain, a block or another mesh, or the ground plane if
nothing else is there. Oberon checks under the object's centre and its
four bottom corners, so a crate resting half over a ledge sits on the
ledge. Something sunk into the floor comes up to rest on it instead.
Things riding on the object, such as its snap points or a lamp's bulb,
go with it. It's one undo step for the whole selection.

## Array

**Edit → Array…** (**Ctrl+Shift+D**, or right-click an object) repeats
the selected object, together with everything riding on it, in a line or
a grid.

| Setting | |
|---|---|
| Copies | How many copies along the line, besides the original (up to 500). |
| Offset X / Y / Z | The step from one copy to the next, in metres. It starts at the object's own width plus half a metre, along X. Use the kit's piece length for walls that join. |
| Turn | How far each copy turns about Y from the previous one, in degrees. Use it for a spiral staircase or a ring of pillars. |
| Rows | How many lines, counting the first. 1 makes a line; more makes a grid. |
| Row Offset X / Y / Z | The step from one row to the next. It starts at the object's own depth plus half a metre, along Z. |

**−** and **+** change a value; hold **Shift** for bigger steps. The
summary line shows how many copies the array makes. **Make Copies** (or
Enter) makes them as one undo step and selects them all, the original
too, so you can move them as one. Copies of a prefab instance stay linked
to the prefab. Each copy's parts get their own names and ride on that
copy: the array of `Wall` makes `Wall 2` with its own `Wall End L 2`.

## Shortcuts

| Key | Action |
|---|---|
| Shift while dragging | Don't snap to snap points this time |
| V while dragging | Snap a corner onto the nearest corner |
| End | Drop to Floor |
| Ctrl+Shift+D | Array… |
