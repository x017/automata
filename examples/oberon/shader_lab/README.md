# Shader Lab

Four showpieces wearing [custom material shaders](../../../docs/wiki/oberon/shaders.md),
seen through a post effect shader. All four materials are
[shader graphs](../../../docs/wiki/oberon/shaders.md#shader-graphs)
(`.shader.ron`): nodes wired together that compile to WGSL. Open one in
Oberon to edit it in the **Shader Graph editor**. The hologram, dissolve and
lava looks also sit beside their graphs as the hand-written `.wgsl` they
started as, so you can compare the two ways of writing the same shader.

```console
cargo run -p oberon --release examples/oberon/shader_lab/level.ron
```

| Shader | Kind | Used by | Shows |
|---|---|---|---|
| `hologram.shader.ron` | material graph | Hologram | see-through, a bright rim, rolling scanlines, flicker |
| `dissolve.shader.ron` | material graph | Dissolving Crate | burning away and back through noise, with a glowing edge (`cutout`) |
| `lava.shader.ron` | material graph | Lava Ball | drifting crust over glowing rock, from three layers of `noise` |
| `force_field.shader.ron` | material graph | Force Field | a see-through shield with a bright rim (`fresnel`) and bands of noise flowing up it (`panner`) |
| `crt` | post | Look (the default) | a curved old monitor: scanlines, colour fringes, vignette |
| `ink` | post | | comic outlines (edge detection) and flat colour bands |
| `underwater` | post | | a wavering, blue-green view |
| `night_vision.shader.ron` | post graph | | green, grainy and scanlined, with dark edges |
| `hologram`, `dissolve`, `lava` (`.wgsl`) | material | | the same three looks, hand-written |

Each `.wgsl` shader starts with a comment saying what its numbers (`p0`,
`p1`) do, and the **Look** entity sets the post effect's in its Post Shader
component. A graph's numbers are its `param` nodes, which have names and
defaults. The materials set none, so they use the defaults, and the material
editor lists them by name: the Hologram's are **Colour**, **Scanlines per
Metre** and **Flicker**. They take the same slots as the hand-written
versions, so a material can switch between the two and keep its numbers.

Things to try:

- Open `shaders/lava.shader.ron` (double-click it in the Files panel).
  Each node shows a small picture of what it makes, and the big preview
  shows the whole material. Click the `rock` node and change its `b` colour:
  the ball changes at once. **View Code** shows the WGSL it becomes.
- In the hologram graph, **Tidy** lays the nodes out again, and right-click
  on the canvas adds nodes, groups and comments. Ctrl+Z undoes.
- Open `materials/dissolve.mat.ron` in the material editor and set
  **Speed** to 0. Then drag **Amount** between 0 and 1 to burn the crate by
  hand.
- Point `materials/lava.mat.ron` at `../shaders/lava.wgsl` instead: it
  looks the same. Change `0.9, 0.3, 0.05` there and save.
- Drag `shaders/ink.wgsl` onto **Look** and set its **p0** to
  `0.85, 0.12, 4, 0`. For `underwater`, use `p0 = 3, 1.5, 0, 0` and
  `p1 = 0.45, 0.85, 0.9, 0.6`.
- Open `materials/force_field.mat.ron` and turn **Flow Speed** up, or
  change its **Colour**.
- Drag `shaders/night_vision.shader.ron` onto **Look** and clear its **p0**
  and **p1** (a graph fills in its defaults).
- Open `shaders/force_field.shader.ron` as text, change `"power": 2.5` on
  the `rim` node to `6.0` and save: the rim gets thinner.
- Break something: delete a `;`. The Console names the file, line and
  column, the code editor underlines it, and the object falls back to its
  standard look until you fix it.

`build_level.py` writes the materials, the five graphs (with
`at.ShaderGraph`) and the scene. The `.wgsl` shaders are hand-written.

```console
python examples/oberon/shader_lab/build_level.py
pytest examples/oberon/shader_lab/tests
```
