# Lantern Gate

A short **intro cutscene that hands over to the game**: it shows the goal,
then ends exactly where the game's camera sits, and the player walks off
without a cut or a "cutscene playing?" check in sight.

```bash
python examples/oberon/lantern_gate/build_level.py   # rewrites level.ron and the intro
cargo run -p oberon --release examples/oberon/lantern_gate/level.ron
pytest examples/oberon/lantern_gate/tests
```

Press **Play**. The **Director**'s Cutscene Player plays
`cutscenes/intro.cutscene.ron` (7.5 seconds):

| Time | Track | What happens |
|---|---|---|
| 0.0–1.2 s | Fade | in from black, on a high shot over the courtyard |
| 0.4–2.0 s | Camera | blends down to look through the gate |
| 3.0–5.0 s | Keyframes | the gate rises |
| 4.9 s | Audio | a thump as it reaches the top |
| 5.2 s | Visibility | the lantern beyond lights up (it starts **Hidden**) |
| 3.2 s, 5.4 s | Subtitles | two lines |
| 6.0–7.5 s | Camera | blends to the follow camera's pose behind the Wanderer |

How the hand-over works:

- **The last shot is the game camera.** It's keyed at the follow camera's
  eye, target and field of view (`FOLLOW_EYE`, `FOLLOW_TARGET` and `FOV` in
  `build_level.py`), and its blend lands on the cutscene's last moment. The
  follow camera starts there and keeps running, out of sight, during the
  intro, so when the view comes back it's already in place.
- **Hold Input does the waiting.** While the intro plays, scripts read no
  keys, so `scripts/wanderer.py` just walks with whatever `ctx.input` says:
  nothing, then W A S D.
- **`cutscene:finished`** tells the Gatekeeper (`scripts/gatekeeper.py`) to
  put up the goal. It arrives whether the intro ran out or was skipped
  (**Enter**, **Space**, or a gamepad's **Start** or **A**); a skip jumps
  to the end state first, so the gate is up and the lantern lit either way.

Then walk (W A S D, **Shift** to jog, **Q** / **E** to orbit) through the
gate to the lantern.

Things to try in Oberon:

- Open the **Timeline** tab (or right-click the cutscene in **Files** →
  **Edit in Timeline**). Drag the playhead and the gate and lantern follow;
  **Look Through** sees the shots, and the last one matches the game view.
- Orbit the scene view somewhere you like and press **+ Shot From View**
  to add a shot there. Drag a shot's blend handle to ease into it slower.
- Press **Record** (the dot), move the Gate in the scene view, and the move
  becomes keys at the playhead.

Guide: [Cutscenes](../../../docs/wiki/oberon/cutscenes.md). Credits:
[CREDITS.md](CREDITS.md).
