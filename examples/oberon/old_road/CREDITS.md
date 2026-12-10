# Credits

## Scenery and ground: Poly Haven, CC0

Every model in `models/` except the mannequin, and every texture in
`ground/`, is from [Poly Haven](https://polyhaven.com), released under
[Creative Commons Zero (CC0 1.0)](https://creativecommons.org/publicdomain/zero/1.0/).
They were fetched from the
[zuujis-cc0](https://github.com/zuujis-cc0) GitHub mirrors of Poly Haven
(checked against each mirror's SHA-256 list) and made smaller by
[`pack_assets.py`](pack_assets.py): fewer triangles, and 256–512 pixel
textures instead of 1K.

| File here | Poly Haven asset |
|---|---|
| `models/fort_tower`, `fort_wall`, `fort_wall_end`, `fort_corner`, `fort_gate`, `fort_stairs` | [Modular Fort 01](https://polyhaven.com/a/modular_fort_01) |
| `models/statue` | [Gothic Statue](https://polyhaven.com/a/gothic_statue) |
| `models/fire_pit` | [Stone Fire Pit](https://polyhaven.com/a/stone_fire_pit) |
| `models/boulder` | [Namaqualand Boulder 03](https://polyhaven.com/a/namaqualand_boulder_03) |
| `models/dead_tree` | [Dead Tree Trunk](https://polyhaven.com/a/dead_tree_trunk) |
| `models/dead_tree_2` | [Dead Tree Trunk 02](https://polyhaven.com/a/dead_tree_trunk_02) |
| `models/stump` | [Tree Stump 01](https://polyhaven.com/a/tree_stump_01) |
| `models/branches` | [Dry Branches Medium 01](https://polyhaven.com/a/dry_branches_medium_01) |
| `models/mossy_rocks` | [Rock Moss Set 01](https://polyhaven.com/a/rock_moss_set_01) |
| `models/stone` | [Stone 01](https://polyhaven.com/a/stone_01) |
| `ground/grass.jpg` | [Leafy Grass](https://polyhaven.com/a/leafy_grass) |
| `ground/rocky.jpg` | [Rocky Terrain 02](https://polyhaven.com/a/rocky_terrain_02) |
| `ground/road.jpg` | [Grassy Cobblestone](https://polyhaven.com/a/grassy_cobblestone) |
| `ground/forest_floor.jpg` | [Dry Decay Leaves](https://polyhaven.com/a/dry_decay_leaves) |

## Mannequin: Quaternius, CC0

`models/mannequin.glb` (the Wayfarer and the training dummies) is the
mannequin from the free (Standard) edition of the **Universal Animation
Library** by
[Quaternius](https://quaternius.com/packs/universalanimationlibrary.html),
as mirrored on GitHub in
[J-Ponzo/gltf-universal-animation-library](https://github.com/J-Ponzo/gltf-universal-animation-library)
(`glTF/AnimationLibrary_Godot_Standard.gltf`). The copy here keeps the
mesh and skeleton, recoloured plain grey so the scene can tint it, and 14
of its animations (walking, running, jumping, punches, a throw, flinches
and a fall), packed by `pack_assets.py` with
[`../pose_studio/pack_mannequin.py`](../pose_studio/pack_mannequin.py).
It is released under
[Creative Commons Zero (CC0 1.0)](https://creativecommons.org/publicdomain/zero/1.0/).

None of these need attribution; credit is still appreciated.

## Everything else

The level, the scripts, the tests and the packing script are part of
AUTOMATA and share its license.
