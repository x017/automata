# Pose Studio

Two mannequins move on clips made only of **bone keys**, with no Blender
and no scripts:

- **Waver** raises her right arm and waves (`anims/wave.clip.ron`).
- **Bower** lowers his arms and bows from the waist (`anims/bow.clip.ron`).

```bash
python examples/oberon/pose_studio/build_level.py        # rewrites level.ron and the clips
cargo run -p oberon --release examples/oberon/pose_studio/level.ron
pytest examples/oberon/pose_studio/tests
```

A bone key such as `bone.DEF-forearm.R.rotation` holds that bone's turn
from its parent bone, in Euler degrees. You'd normally make these keys in
Oberon by turning bones with the gizmo. `build_level.py` makes them from
poses written as turns about the model's own axes ("the right upper arm
turns 55° up about Z"), so the poses read as words in the script.

The mannequin is Quaternius' CC0 Universal Animation Library model: a
53-bone rig with realistic proportions and Blender-style `.L`/`.R` side
names. See [CREDITS.md](CREDITS.md).

Things to try in Oberon:

- Open **View → Animation** and select **Waver**. Her wave opens in the
  Animation panel and her skeleton shows as dots in the scene view. Click
  in the panel and press **Space** to play it.
- Stop the preview at 0.5 s and click the dot on her right forearm. The
  gizmo jumps to the bone; press **E** for Rotate and drag a ring. That
  sets a key at the playhead, and the hand follows. **Ctrl+Z** takes the
  whole drag back.
- Press **Mirror** in the panel's toolbar. Now she waves with her left
  hand and her right arm goes down. Mirror again to put it back.
- Click the dot on her right upper arm and **Shift+click Mirror**. This
  copies the raised arm to her left side, so both hands wave.
- Press **Rest Pose** to key every keyed bone back to the T-pose at the
  playhead. With a bone picked, only that bone goes back.
- Select **Bower**, choose **+ Track** or the clip picker → **New Clip**,
  and make your own clip. Pick a bone from **Bone ▾** (keyed bones are
  listed first), set the playhead, turn the bone, and repeat.

Guide: [Keyframe clips → Posing bones](../../../docs/wiki/oberon/keyframe-clips.md#posing-bones).
