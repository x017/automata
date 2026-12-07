# Shader Lab

Four showpieces wearing [custom material shaders](../../../docs/wiki/oberon/shaders.md),
seen through a post effect shader. Most looks here are a short `.wgsl` file
in `shaders/`; two are [shader graphs](../../../docs/wiki/oberon/shaders.md#shader-graphs)
(`.shader.ron`), nodes wired together that compile to the same kind of
code.

```console
cargo run -p oberon --release examples/oberon/shader_lab/level.ron
```

| Shader | Kind | Used by | Shows |
|---|---|---|---|
| `hologram` | material | Hologram | see-through, a bright rim, rolling scanlines, flicker |
| `dissolve` | material | Dissolving Crate | burning away and back through noise, with a glowing edge (`discard`) |
| `lava` | material | Lava Ball | drifting crust over glowing rock, all from `noise3` |
| `force_field.shader.ron` | material graph | Force Field | a see-through shield with a bright rim (`fresnel`) and bands of noise flowing up it (`panner`) |
| `crt` | post | Look (the default) | a curved old monitor: scanlines, colour fringes, vignette |
| `ink` | post | | comic outlines (edge detection) and flat colour bands |
| `underwater` | post | | a wavering, blue-green view |
| `night_vision.shader.ron` | post graph | | green, grainy and scanlined, with dark edges |

Each shader starts with a comment saying what its numbers (`p0`, `p1`) do.
The materials set theirs in `materials/*.mat.ron` (`shader_params`), and the
**Look** entity sets the post effect's in its Post Shader component. A
graph's numbers are its `param` nodes, which have names and defaults: the
Force Field's material sets none, so it uses the defaults, and the material
editor lists them as **Colour**, **Brightness**, **Flow Speed** and
**See-through**.

Things to try:

- Open `shaders/lava.wgsl` (double-click it in the Files panel), change
  `0.9, 0.3, 0.05` to another colour and save. The ball changes at once.
- Open `materials/dissolve.mat.ron` in the material editor and set the
  second number to 0. Then drag the first one between 0 and 1 to burn the
  crate by hand.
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

`build_level.py` writes the materials, the two graphs (with
`at.ShaderGraph`) and the scene. The `.wgsl` shaders are hand-written.

```console
python examples/oberon/shader_lab/build_level.py
pytest examples/oberon/shader_lab/tests
```
