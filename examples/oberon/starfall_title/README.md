# Starfall Title

A title menu made from the game's own scene, with UI documents from
Oberon's [UI editor](../../../docs/wiki/oberon/ui-editor.md). It uses
everything [version 2 of the UI format](../../../docs/wiki/oberon/ui-format.md)
adds: styles, frames, components, scene keys, and documents placed in the
world and over entities. `scripts/title.py` draws nothing: it only answers
the documents by name.

| Document | Shown | What it does |
|---|---|---|
| `ui/title.ui.json` | A modal screen over the live level | A gradient shade, and a styled menu **Frame** with a title, a line, a spinning star and two instances of a `MenuButton` component (`play`, `options`), each overriding its label |
| `ui/options.ui.json` | A modal screen over the title, opened by **Options** | A **Volume** slider, an **Interface size** slider and a **Nameplates** toggle, applied as they change and kept in `ctx.settings` between runs; **Back** returns to the title |
| `ui/lantern.ui.json` | **Follow**: over every entity with a `flame` attribute | A nameplate: a label bound to the lantern's `name`, a bar bound to its `flame`, and a **Light** button |
| `ui/sign.ui.json` | **World**: a 1.6 m panel on the `Gate Sign` entity | A sign in the scene with a **Ring** button, clicked with the mouse from up to 16 m away |

The title's animations direct the scene around the menu with
[scene keys](../../../docs/wiki/oberon/ui-editor.md#scene-keys):

- **`intro`** (its show animation) cuts the camera to `ShotSky` and glides
  to `ShotGate`, plays `sounds/thump.ogg`, shows the `Banner` entity, slides
  and fades the menu in, spins the star, and fires `menu_ready`.
- **`start`**, played when **Play** is clicked, glides the camera to
  `ShotPlay`, slides the menu away, fades the shade, and fires `begin`;
  the script then hides the title.

The shots are empty entities with a Camera, placed by `build_level.py`
where the camera should go. Clicking a lantern's **Light** fills that
lantern's flame (`screen.clicked_on("light")` says which lantern), and
its nameplate's bar follows. Ringing the sign counts the rings on it.

**Options** opens the options screen over the title with the player's
current settings; each change goes to `ctx.settings` at once (the volume,
`ui_scale`, and a `nameplates` setting that shows or hides the lanterns'
nameplates). **Back**, Escape or the gamepad's B button closes it.

Every menu works with the mouse, the keyboard and a gamepad: Tab or the
arrow keys (or the d-pad) move the focus, Enter (or A) presses. Once the
game has begun the script sets `ctx.ui.keyboard_navigation = True`, so the
placed documents take the focus too: the sign's
**Ring** and the lanterns' **Light** buttons, each drawn with a focus ring
in the scene. The sign takes clicks and presses only from within its
16 m reach.

```python
title = ctx.ui.screen("title")
if title.clicked("play"):                 # a click anywhere in the instance
    title.play("start")
if title.fired("begin"):                  # the @event key at the end
    ctx.ui.screens.hide("title")
if title.clicked("options"):
    ctx.ui.screens.show("options")        # over the title; Back returns
lit = ctx.ui.screen("lantern").clicked_on("light")
if lit is not None:
    lit.attributes["flame"] = 1.0
```

Open `level.ron` in Oberon and double-click a document in `ui/` to see
it in the editor: the menu frame, the `MenuButton` component under the
screen's settings, the animations' camera keys, and each document's
**Show on**. The sign and the nameplates are drawn in the scene view as
you edit, where the game puts them (**View ▸ Show UI in Scene** turns
that off).

```sh
python examples/oberon/starfall_title/build_level.py      # writes level.ron
cargo run -p oberon --release examples/oberon/starfall_title/level.ron
pytest examples/oberon/starfall_title/tests
```

Sound credits are in [CREDITS.md](CREDITS.md).
