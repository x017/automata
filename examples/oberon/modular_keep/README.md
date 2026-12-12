# Modular Keep

A small walled keep made only in Oberon, from
[blocks](../../../docs/wiki/oberon/blockout.md), a **modular kit** whose
pieces [snap together](../../../docs/wiki/oberon/modular-snapping.md),
**Drop to Floor** and the
[Prefab Brush](../../../docs/wiki/oberon/prefab-brush.md).

```console
cargo run -p oberon --release examples/oberon/modular_keep/level.ron
```

Press **Play** and the camera tours the keep. Drag with the mouse (or use
A / D and the arrow keys) to look around, and W / S to zoom.

## How it was made

1. **Blocks** for the ground, the courtyard's paving, a dais and the stairs
   up to it (Create ▸ Block, Stairs).
2. **The kit.** A wall block, an arch block for the doorway, and a pillar.
   With each one selected, **Create ▸ Snap Point** adds a point that rides
   on it: one at each bottom end of the wall and the doorway, and one at
   the pillar's foot. All of them have the kind `wall`, so any end joins
   any other end or a pillar. **Save as Prefab** writes each piece, with
   its points, to `prefabs/`.
3. **The walls.** Starting from a pillar in the north-west corner, each
   piece was dragged roughly into place. When one of its snap points came
   within half a metre of a matching point, it **snapped** the rest of the
   way. **Edit ▸ Array…** then repeated the first wall of each side three
   more times, 4 m apart. The south side was laid piece by piece, with the
   doorway second. The last wall's far end lands exactly on the first
   pillar.
4. **Crates** were dropped in the air over the courtyard. Then all of
   them were selected and **Edit ▸ Drop to Floor** (End) was used: each fell
   onto whatever was under it, whether paving, the dais or the grass.
   They're physics crates, and they stay put because they're resting.
5. **Rocks and bushes.** A Prefab Brush group with `rock.prefab` (twice as
   likely) and `bush.prefab` was painted in dabs round the outside of the
   walls.

The build is recorded edit by edit in
[`crates/oberon/tests/modular_keep.rs`](../../../crates/oberon/tests/modular_keep.rs).
It makes the same `Document` calls the editor's menus, gizmo and Inspector
make. The test checks that the committed files still match. To rewrite
them:

```console
OBERON_WRITE_KEEP=1 cargo test -p oberon --no-default-features --test modular_keep
```

## What's in it

| Entity | What it is |
|---|---|
| **Ground**, **Paving**, **Dais**, **Dais Stairs** | Blocks, coloured with a Mesh Renderer |
| **Wall**, **Wall 2** … | 15 linked copies of `wall.prefab`, each with **Wall End L** / **R** snap points |
| **Doorway** | `doorway.prefab`: an arch block with the same ends |
| **Pillar** … | 4 copies of `pillar.prefab`, a **Pillar Foot** snap point each |
| **Crate** … | 5 copies of `crate.prefab`: dynamic bodies, dropped to the floor |
| **Rocks** | A Prefab Brush group: the painted rocks and bushes ride on it |
| **Tour Camera** | `scripts/tour.py` circles the keep |

```console
pytest examples/oberon/modular_keep/tests
```
