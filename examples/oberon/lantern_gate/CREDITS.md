# Credits

## Mannequin: CC0

`models/mannequin.glb` is the mannequin from the free (Standard) edition of
the **Universal Animation Library** by
[Quaternius](https://quaternius.com/packs/universalanimationlibrary.html),
as mirrored on GitHub in
[J-Ponzo/gltf-universal-animation-library](https://github.com/J-Ponzo/gltf-universal-animation-library)
(`glTF/AnimationLibrary_Godot_Standard.gltf`). The copy here keeps the
mesh, materials and 53-bone skeleton and three of its animations
(`Idle_Loop`, `Walk_Loop` and `Jog_Fwd_Loop`), packed into one `.glb` by
[`../pose_studio/pack_mannequin.py`](../pose_studio/pack_mannequin.py):

```bash
python examples/oberon/pose_studio/pack_mannequin.py \
    AnimationLibrary_Godot_Standard.gltf models/mannequin.glb \
    Idle_Loop Walk_Loop Jog_Fwd_Loop
```

It is released under
[Creative Commons Zero (CC0 1.0)](https://creativecommons.org/publicdomain/zero/1.0/).

## Sound: CC0

`sounds/thump.ogg` is `land.ogg` from [Kenney](https://kenney.nl)'s sounds
in the FPS example, released under
[Creative Commons Zero (CC0 1.0)](https://creativecommons.org/publicdomain/zero/1.0/).

Neither needs attribution; credit is still appreciated.

## Everything else

The scene, the cutscene, the scripts and the tests are part of AUTOMATA and
share its license.
