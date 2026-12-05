# Credits

## Mannequin: CC0

`models/mannequin.glb` is the mannequin from the free (Standard) edition of
the **Universal Animation Library** by
[Quaternius](https://quaternius.com/packs/universalanimationlibrary.html),
as mirrored on GitHub in
[J-Ponzo/gltf-universal-animation-library](https://github.com/J-Ponzo/gltf-universal-animation-library)
(`glTF/AnimationLibrary_Godot_Standard.gltf`). The copy here keeps the
mesh, materials and 53-bone skeleton and one of its animations
(`Idle_Loop`), packed into a single `.glb`. The other 45 animations were
left out to keep the file small (about 0.7 MB).

[`pack_mannequin.py`](pack_mannequin.py) makes it from that glTF (and its
`.bin`) and can keep other animations too:

```bash
python examples/oberon/pose_studio/pack_mannequin.py \
    AnimationLibrary_Godot_Standard.gltf models/mannequin.glb Idle_Loop
```

It is released under
[Creative Commons Zero (CC0 1.0)](https://creativecommons.org/publicdomain/zero/1.0/).
You may use it in any project, commercial or not, without attribution.
Credit is still appreciated.

## Everything else

The scene, the clips, the scripts and the tests are part of AUTOMATA and
share its license.
