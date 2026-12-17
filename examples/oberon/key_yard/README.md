# Key Yard

Three things in a yard move on **keyframe clips**, with no scripts:

- A **gate** swings open on its hinge, waits, and swings shut
  (`anims/gate.clip.ron`). It fires `"opened"` and `"closed"` events.
- A **lift** rides up to the upper deck and back down
  (`anims/lift.clip.ron`).
- A **lamp** pulses: its Point Light's intensity and its bulb's glow go up
  and down together (`anims/lamp.clip.ron`).

```bash
python examples/oberon/key_yard/build_level.py        # rewrites level.ron and the clips
cargo run -p oberon --release examples/oberon/key_yard/level.ron
pytest examples/oberon/key_yard/tests
```

Scene files have no parents, so the gate's swing is a rotation track plus
a position track that keeps the panel's edge on the hinge post.
`build_level.py` works the keys out (one every few frames, on an
`out_cubic` curve).

Things to try in Oberon:

- Open **View → Animation** and select the lamp. Its clip opens in the
  Animation panel. Drag the playhead along the ruler: the scene view shows
  the lamp at that moment. Click in the panel and press **Space** to play
  the clip in the editor.
- Select the lift. Drag its top key (the diamond at 3.5 s) to the right:
  the lift now takes longer to rise. **Ctrl+Z** puts it back.
- Turn on **Record** (the red dot), move the playhead to 6 s, and drag the
  lift sideways with the Move tool. That makes a key: the lift now swerves
  on its way down. The scene itself doesn't change; only the clip does.
- Switch to **Curves** and pick the lamp's intensity track. Drag the top
  key up to make the pulse brighter.
- Press **Play**. The panel's playhead follows the clip it shows
  as the game runs.

Guide: [Keyframe clips](../../../docs/wiki/oberon/keyframe-clips.md).
