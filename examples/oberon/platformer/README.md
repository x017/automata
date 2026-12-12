# Pixel Peaks

A small 2D platformer built with AUTOMATA's 2D toolkit: a painted tilemap
with an auto-tiling ground, animated sprites, 2D physics and a follow camera.
Run and jump to the flag, collect the 11 coins on the way, and squash the
slimes by landing on them. If a slime touches you from the side, or you fall
into a pit, you go back to the start.

**Level 2** (`level2.ron`) is a cave with 17 coins, three slimes and pools of
water to jump over. It's painted only with the I1b level tools: **rule tiles**
(`.rules.ron` files) and the **Layers** panel. Its rock is a 47-tile blob set,
so every edge, corner and inner corner has its own piece, and plain rock is
mixed with cracked and gem-studded fill. The water's surface ripples (an
animated rule) over deep water, and the crystals come in three colours at
random. Two backdrops scroll at their own speed (parallax) and repeat
endlessly, set on their layers rather than in a script.

| Key | Action |
| --- | --- |
| A / D or ← / → | Run |
| Space, W or ↑ | Jump (hold it for a higher jump) |

The jump forgives a little. It still works for a moment after you run off a
ledge ("coyote time"), and a press just before landing counts ("jump buffer").

## Run it

```sh
# In the editor: open the scene and press Play (Ctrl+P)
cargo run -p oberon --release examples/oberon/platformer/level.ron

# Without the editor
python examples/oberon/platformer/main.py
python examples/oberon/platformer/main.py --headless   # 600 frames, no window
python examples/oberon/platformer/main.py --level 2    # the cave

# The cave in the editor
cargo run -p oberon --release examples/oberon/platformer/level2.ron
```

Oberon opens 2D scenes in its 2D view (toggle it with the **2D** button or the
`2` key). Select **Ground** to paint tiles with the brush in the Inspector's
palette.

To paint a level like the cave yourself:

1. **+ Create → Tilemap** and pick `sprites/cave.png` (8 × 8 tiles) in the
   Inspector.
2. Click **+ Rule Tile**. The tileset has 47 tiles or more, so Oberon writes
   `sprites/cave.rules.ron` as a blob set. Paint with it, and each cell picks
   its piece from its eight neighbours.
3. Click **Edit** on the rule tile to open the file. The last rule is "rock
   all round"; give it `tiles: [46, 47, 48], weights: [10.0, 1.0, 1.0]` for
   variety. Oberon reloads the file when you save it.
4. In the **Layers** tab (next to Inspector and Graphics), click **Set Up N
   Layers** (one for each draw layer in use), then name your layers, hide or lock the ones in the way, and
   click a layer's name to set its opacity, parallax and repeat.

## Export it

The folder has a `build.ron`, so it exports as is (you can also use Build → Build in Oberon):

```sh
automata-cli build examples/oberon/platformer --target all
# → build/linux/Pixel Peaks/Pixel Peaks
# → build/windows/Pixel Peaks/Pixel Peaks.exe
```

## What's inside

| Path | What |
| --- | --- |
| `level.ron` | The scene. **Sky** is a sprite backdrop. **Ground** is a solid tilemap; its `Ground` auto-tile picks edge pieces from the neighbouring cells. **Scenery** is a second tilemap with no collision. Also in the scene: the **Player** (sprite clips, a 2D box collider and a character controller), coins, slimes, the **Flag**, and a **Camera** (`Camera2D` plus `CameraFollow2D`, held inside the level). |
| `level2.ron` | The cave. **Layers** holds the Layers panel's settings: *Far Wall* (parallax 0.3 × 0.6) and *Pillars* (0.6 × 0.8) repeat side to side, and *Water* is drawn over the player at 80% opacity. **Rock**, **Scenery** and **Water** are tilemaps painted with rule tiles. |
| `sprites/*.rules.ron` | The cave's rule tiles: `cave.rules.ron` (Rock: the blob set and fill variants), `water.rules.ron` (an animated surface over deep water) and `crystals.rules.ron` (three colours, weighted). |
| `scripts/player.py` | Running with acceleration, a variable-height jump with coyote time and a jump buffer, picking the sprite clip (idle, run, jump, fall), coins, stomping slimes, respawning, the flag and the HUD. |
| `scripts/slime.py` | Slimes hop back and forth within their `range` attribute and face the way they go. |
| `scripts/sky.py` | The backdrop follows most of the camera's movement, for a parallax effect. |
| `sprites/` | The pixel art: the tilesets, sprite sheets, the sky and the cave's backdrops. |
| `build_art.py` | Draws everything in `sprites/` pixel by pixel, with no outside assets or dependencies. |
| `build_level.py` | Writes `level.ron`, `level2.ron` and the rule files from ASCII maps. Edit `MAP` or `MAP2` and run it again to change the layout. |
| `tests/` | Headless tests: `pytest examples/oberon/platformer/tests`. |

The walkthrough is in the wiki: [Tutorial: a 2D platformer](../../../docs/wiki/tutorials/platformer.md).
All art and code here is part of AUTOMATA and under its licence.
