# Control Room

A game UI made in Oberon's **UI editor**, with the three things scripts
used to draw by hand: an **image** panel, a **custom-drawn widget** and
**animations**.

| In `ui/hud.ui.ron` | What it is | Made with |
|---|---|---|
| `frame` | `ui/panel.png` (24×24 px) nine-sliced over a 320×372 panel: the corners keep their size, the edges stretch | An Image widget: **Fit** `slice`, **Slice** 8 |
| `radar` | Rings, a turning beam and the contacts, drawn by `scripts/console.py` each frame | A Custom widget and `screen.on_draw("radar", fn)` |
| `intro` | The panel slides in from the left and fades up, then the Ping button rises | The editor's Animation section. It's the document's **Show animation**, so `screens.show("hud")` plays it |
| `pulse` | The CONTACT alert throbs and flashes, round and round | A looping animation that the script plays and stops |
| `signal` | A bar that slides to how many contacts there are | `screen.animate("signal", "value", n / 5, 0.4)` |

The ping's charge dial at the bottom isn't in the document: the script
draws it on `ctx.hud` with `circle` and `arc`.

## Playing

A contact shows up on the radar every 2.5 seconds. **Ping** (the button or
**Space**) clears them once the dial is full; then it takes 3 seconds to
charge again.

## Making it your own

Open `ui/hud.ui.ron` in Oberon. Then:
- drag the panel's corner handles to resize it;
- pick another image for `frame`;
- set the playhead in the Animation section and type new key values.

Script completions know the document: in `scripts/console.py`, typing
`hud.play("` offers `intro` and `pulse`, and `hud.set("` offers the
widget names.

`build_level.py` writes `level.ron` and draws `ui/panel.png`:

    python examples/oberon/control_room/build_level.py
    cargo run -p oberon --release examples/oberon/control_room/level.ron

The tests play it headless:

    pytest examples/oberon/control_room/tests
