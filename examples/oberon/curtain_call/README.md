# Curtain Call

A little theatre whose opening is a **cutscene**: shots, a fade, subtitles,
a sound, show/hide, animation and keyframes on one clock, and an event a
script answers.

```bash
python examples/oberon/curtain_call/build_level.py   # rewrites level.ron and the cutscene
cargo run -p oberon --release examples/oberon/curtain_call/level.ron
pytest examples/oberon/curtain_call/tests
```

Press **Play**. The **Director**'s Cutscene Player plays
`cutscenes/opening.cutscene.ron` (8 seconds):

| Time | Track | What happens |
|---|---|---|
| 0.0–1.2 s | Fade | in from black, on the wide shot (Camera) |
| 0.8 s | Visibility | the house lights go out |
| 0.8–3.3 s | Keyframes | the curtain flies up, the spotlight comes on |
| 1.6 s | Visibility | the Actor appears (she starts **Hidden**) |
| 2.8 s | Audio | a thump as the curtain reaches the top |
| 3.4–5.0 s | Camera | blends to a close-up through the **Close Up** marker |
| 3.6 s | Animation | the Actor waves (`anims/wave.clip.ron`) |
| 1.4 s, 4.0 s | Subtitles | two lines |
| 5.6 s | Events | `applause`: the Stage Manager brings the house lights up |
| 6.3 s | Camera | cuts back to the wide shot |
| 7.3–8.0 s | Fade | dips to black and back to the game's camera |

While it plays, it holds the input: scripts see no keys and Play's built-in
controls rest. **Enter**, **Space**, or a gamepad's **Start** or **A** skips
it to its end state: the curtain up, the Actor on stage, the house lights
on. Events it skipped over don't fire, so the script also turns the lights
on when it hears `cutscene:finished`.

When it ends, the Stage Manager (`scripts/stage_manager.py`) offers an
encore: press **R** and it calls `ctx.cutscene.play(...)`.

Things to try in Oberon:

- Double-click `cutscenes/opening.cutscene.ron` in **Files** to read it.
  Every track is plain RON; change a time, save, and press Play again.
- Select the **Director** and untick **Skippable** or **Hold Input** in
  its Cutscene Player.
- Untick **Hidden** in the Actor's Transform to see her while editing.
- Drag the cutscene file onto another entity: it gets its own Cutscene
  Player, which waits for a script to play it.

Guide: [Cutscenes](../../../docs/wiki/oberon/cutscenes.md). Credits:
[CREDITS.md](CREDITS.md).
