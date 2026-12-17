# Custom shaders

Write your own [WGSL](https://www.w3.org/TR/WGSL/) to change how a surface
looks (**material shaders**) or how the whole frame looks (**post
shaders**). Both are plain `.wgsl` files in your project. Save one and the
scene changes at once. If you'd rather not write code, wire nodes together
in a [shader graph](#shader-graphs) (`.shader.ron`) instead; it becomes the
same kind of shader.

You don't write a whole GPU shader. You write a single function that gets
fixed inputs and returns a result, and the engine does everything around it:
bindings, lighting, shadows, fog, the web build. The engine checks a shader
each time it reads it. A broken shader never reaches the GPU. Instead the
Console says what's wrong and on which line, and the scene keeps its
standard look until you fix it.

| Kind | You write | Used by |
|---|---|---|
| Material | `fn material(in: MaterialInput) -> MaterialOutput` | a [material file](materials.md)'s **Shader**: every object wearing that material |
| Post | `fn post(in: PostInput) -> vec3<f32>` | a **Post Shader** component: the whole frame |

## Making one

- **File ▸ New Material Shader…** or **New Post Shader…** (also under **+**
  in the Files panel). Either one starts a file from a template that
  already works, then opens it in the [code editor](code-editor.md).
- In the material editor, **Shader ▸ Choose…** picks a `.wgsl`. If you type
  a name that doesn't exist yet, Oberon makes the file from the template.
- Click the **Shader** row of a Post Shader component. It works the same
  way.

New shaders go in `shaders/` by default.

While you type, the code editor runs the same checks the engine does. Errors
are underlined, with the message on hover, before you even save. WGSL gets
syntax highlighting.

## Material shaders

```wgsl
// Glows at the edges, like a soap bubble.
fn material(in: MaterialInput) -> MaterialOutput {
    var out = material_defaults(in);           // the standard surface
    let rim = pow(1.0 - abs(dot(in.normal, in.view)), 2.0);
    out.emissive = out.emissive + in.p0.rgb * rim * in.p0.a;
    return out;
}
```

Your function runs for every pixel of every object wearing the material. It
runs after the standard material has been read (colour, textures, tiling)
and before lighting. So what you return is lit, shadowed and fogged like
any other surface.

**`MaterialInput`**

| Field | Type | What |
|---|---|---|
| `position` | `vec3<f32>` | world position (metres) |
| `normal` | `vec3<f32>` | world normal, unit length, normal map applied |
| `view` | `vec3<f32>` | unit vector toward the camera |
| `uv` | `vec2<f32>` | texture coordinates, with the material's tiling and offset |
| `pixel` | `vec2<f32>` | window position in pixels (top-left origin) |
| `color` | `vec4<f32>` | base colour × base map (alpha in `a`) |
| `roughness`, `metallic` | `f32` | the material's (maps applied) |
| `emissive` | `vec3<f32>` | the material's glow |
| `time` | `f32` | seconds since the scene started |
| `p0`, `p1` | `vec4<f32>` | the material's **shader numbers** (below) |

**`MaterialOutput`** has `color` (`vec4`, where alpha below 1 is
see-through), `normal`, `roughness`, `metallic` and `emissive`. Start from
`material_defaults(in)` and change only what you need. `discard` cuts a
pixel out (see the dissolve example below).

`base_map(uv)` reads the material's base colour texture anywhere, untinted.
It also works inside branches and loops.

## Post shaders

```wgsl
// Black and white, with a little warmth left in.
fn post(in: PostInput) -> vec3<f32> {
    let grey = vec3<f32>(dot(in.color, vec3<f32>(0.2126, 0.7152, 0.0722)));
    return mix(grey, in.color, in.p0.x);
}
```

Your function runs once per pixel of the finished frame. That is after tone
mapping, [grading](graphics.md) and anti-aliasing, and before game menus
and the HUD (those stay crisp). Colours are linear RGB in 0..1, and the
engine encodes them for the screen afterwards.

**`PostInput`**

| Field | Type | What |
|---|---|---|
| `uv` | `vec2<f32>` | where on the screen, 0..1 (top-left origin) |
| `pixel` | `vec2<f32>` | the same in pixels |
| `color` | `vec3<f32>` | the finished image here |
| `resolution` | `vec2<f32>` | the image size in pixels |
| `time` | `f32` | seconds since the scene started |
| `p0`, `p1` | `vec4<f32>` | the component's **params** |

Use `image(uv)` to read the image anywhere else (blur, warp, fringes) and
`image_pixel(pixel)` to read it at an exact pixel (edge detection). Every
pixel must get a colour, so `discard` isn't allowed here.

**Using one:** select any entity and use **Add Component ▸ Post Shader**,
then pick the file. You can also drag a `.wgsl` from the Files panel onto
an entity, or right-click the file and choose **Use as *Entity*'s Post
Effect** (switching files keeps the numbers). The first entity with a Post Shader draws it. It sits on top of
the [Environment](graphics.md)'s own effects (bloom, vignette, outlines),
which still apply.

## Numbers: `p0` and `p1`

Each shader gets up to **8 numbers** you can tune without editing code:

- `p0` holds the first four (`p0.x`, `p0.y`, `p0.z`, `p0.w`, or `p0.rgb` /
  `p0.a` for a colour). `p1` holds the next four.
- Missing numbers are 0.
- Material numbers are set in the material editor's **Shader** section.
- Post numbers are set in the component's **p0** and **p1** rows.
- Both can be dragged live.

Put a comment at the top of the shader saying what each number does. The
templates and examples all do.

## Helpers

Both kinds can call:

| Function | What |
|---|---|
| `noise3(p: vec3<f32>) -> f32` | smooth value noise in 0..1 |
| `hash1(n: f32) -> f32` | a pseudo-random number in 0..1 from any number |

You can add your own functions, structs and constants freely, as long as
the names don't clash with the engine's. The message says if one does.

## The rules

These are checked on every load:

- Define the function, with exactly the signature above.
- No `@group`/`@binding`, entry points (`@vertex`, `@fragment`,
  `@compute`), or other attributes. The engine owns those.
- No global variables (`var<private>`, `var<uniform>`, …), only locals
  inside functions. No `override`, `enable`, `requires` or `diagnostic`.
- It must also translate for WebGL2, so it runs in [web
  exports](exporting.md).
- At most 64 KB.

An error looks like `shaders/glow.wgsl:12:9: no definition in scope for
identifier: 'colr'`. It shows in the Console and in the log (and in the
material editor, where the shader row turns red). When you save a fix, the
Console says `shaders/glow.wgsl: shader reloaded`.

## Shader graphs

A shader graph is a `.shader.ron` file of **nodes** wired together. Each
node does one thing (add, mix, noise, fresnel...), its inputs come from
other nodes or are plain numbers, and the graph's **outputs** say what the
surface (or frame) gets. The engine turns the graph into the same WGSL
function you would write by hand, so everything on this page applies to it
too: the checks, saving to see the change at once, the error messages, and
web and Android exports. Use one anywhere a `.wgsl` goes: a material's
**Shader**, or a Post Shader.

```ron
// shaders/shield.shader.ron
(
    kind: material,
    nodes: [
        (id: "tint", op: "param", name: "Colour", value: [0.3, 0.8, 1.0]),
        (id: "rim", op: "fresnel", inputs: {"power": 2.5}),
        (id: "glow", op: "multiply", inputs: {"a": "tint", "b": "rim"}),
    ],
    output: {"emissive": "glow"},
)
```

- `kind` is `material` or `post`.
- Each node has an `id` (letters, digits and `_`) and an `op`. `inputs`
  feeds its ports. Ports you leave out take their defaults: the `uv` port
  of `texture` reads the surface's own coordinates, `fresnel`'s `normal` is
  the surface's normal, and so on.
- An input is another node's id (`"rim"`), or some of its parts (`"tex.a"`,
  `"tint.rgb"`, `"flow.yx"`; `xyzw` or `rgba`), or a number (`2.5`), or 1
  to 4 numbers (`[0.5, 0.5]`).
- Values are 1 to 4 numbers wide. Maths works on the widest of its inputs,
  and narrower ones are widened to fit: a number spreads to every part, a
  colour gets alpha 1. A value that is too wide is cut short.
- Nodes can be in any order. Links decide what runs first, and a loop is an
  error.
- `at` is where a node sits on the editor's canvas. The engine ignores it.

**Outputs.** Material graphs: `color` (4 numbers), `alpha` (just the
colour's alpha; below 1 is see-through), `normal`, `roughness`, `metallic`,
`emissive`, and `cutout` (pixels where it's below 0.5 are cut out). Post
graphs: `color`. Outputs you leave out stay as the standard surface (or the
finished frame) has them.

**Params.** `param` nodes are the graph's tunable numbers. `name` is the
label the material editor shows and `value` is the default (1 to 4
numbers; 3 or 4 also show a colour swatch). Params take the shader's
[numbers](#numbers-p0-and-p1) in order: the first param holding 3 numbers
is `p0.xyz`, then a single number is `p0.w`, and so on, up to eight numbers
in all. Numbers the material (or Post Shader) leaves out take the params'
defaults. When you pick a graph in the material editor, its numbers start
at the defaults and show under the params' names. Hover a name to see which
numbers it takes. Keyframe clips animate them like any shader number
(`material.p0.w`).

**Nodes**

| Op | Inputs (defaults) | Gives |
|---|---|---|
| `number` | `value`: 1 to 4 numbers | the constant |
| `param` | `name`, `value` (the default) | the material's numbers (see above) |
| `input` | `name`: `position`, `normal`, `view`, `uv`, `pixel`, `color`, `roughness`, `metallic`, `emissive`, `time` (post graphs: `uv`, `pixel`, `color`, `resolution`, `time`) | that scene input |
| `time` | | seconds since the scene started |
| `uv` | `scale` (1, 1), `offset` (0, 0) | texture coordinates (post graphs: the screen, 0..1) × scale + offset |
| `combine` | `x`, `y`, `z` (0), `w` (1) | one 4-number vector |
| `add`, `subtract`, `multiply`, `divide`, `power`, `min`, `max`, `modulo` | `a`, `b` | a with b |
| `abs`, `negate`, `one_minus`, `floor`, `ceil`, `fract`, `sqrt`, `sin`, `cos`, `saturate` | `a` | the function of a (`one_minus`: 1 − a; `saturate`: kept within 0..1) |
| `clamp` | `x`, `min` (0), `max` (1) | x kept within min..max |
| `step` | `edge` (0.5), `x` | 0 below the edge, 1 above |
| `smoothstep` | `from` (0), `to` (1), `x` | 0 at from, 1 at to, smooth in between |
| `mix` | `a` (0), `b` (1), `t` (0.5) | a at t = 0, b at t = 1 |
| `remap` | `x`, `from_min` (0), `from_max` (1), `to_min` (0), `to_max` (1) | x moved from one range to the other |
| `length`, `distance`, `dot`, `cross`, `normalize` | `a` (and `b`) | vector maths |
| `luminance` | `color` (the surface's or frame's) | how bright it looks |
| `texture` | `uv` (the surface's) | the material's base colour map there (post graphs: the finished frame) |
| `noise` | `p` (world position; post graphs: the screen position), `scale` (1) | smooth noise in 0..1 |
| `fresnel` | `power` (5), `normal` (the surface's) | 1 at the edges as seen from the camera, 0 face on (material graphs only) |
| `panner` | `uv` (the surface's), `speed` (0.1, 0), `time` (the scene's) | coordinates sliding by speed per second |

**Problems name the node.** `shaders/shield.shader.ron:7: node "glow":
input "b": links to "rimm", which isn't a node`. The line is where that
node is in the file. The Console, the material editor, the code editor (as
you type, on the node's line) and `automata check` all report it, and the
surface keeps its standard look until you fix it.

**The generated code** starts with a comment listing which numbers each
param takes. Oberon shows it with **View Code** (below); in Python, call
`at.ShaderGraph.load(path).wgsl()`.

To make a graph, choose a material's **Shader ▸ Choose…** (or **File ▸ New
Material Shader…** / **New Post Shader…**) and type a name ending in
`.shader.ron`. It starts from a working template.

**Optional extras in the file**, used only by the editor: `output_at` (where
the Output box sits), `groups: [("Title", ["node", "node"])]` and
`comments: [("A note", (x, y))]`. The shader is the same with or without
them, and they stay readable text.

### The Shader Graph editor

Double-click a `.shader.ron` in the Files panel and it opens in a tab with
three parts: the node canvas, a big live preview, and a panel showing what
you've selected.

**The canvas.** Each node is a box. Its inputs are on the left, its result
is on the right, and a small picture shows what it makes on a sphere (for
post graphs, on the screen). The **Output** box on the far right lists what
the graph sets.

- **Add a node:** right-click (or double-click) empty canvas, or use the
  **Add** button. Nodes are sorted into groups such as Values, Arithmetic
  and Shaping.
- **Connect:** drag from a node's right edge onto another node's input, or
  onto a row of the Output. Drag a linked input away to unlink it.
- **Move, select, pan:** drag a node to move it, Shift-drag to select
  several with a box, and drag empty canvas to pan. The scroll wheel zooms.
- **Change a node:** click it and the right-hand panel shows its operation,
  its inputs (type numbers, or pick how many numbers a value holds) and,
  for a `param`, its name and default.
- **Group and comment:** select nodes and press Ctrl+G (or right-click ▸
  **Group**) to box them under a title. Dragging the title moves the whole
  group. Right-click ▸ **Add Comment** drops a note on the canvas.
- **Tidy:** the **Tidy** button (or right-click ▸ **Tidy Up**) lays every
  node out in columns, each to the left of what it feeds. **Frame** (or F)
  fits everything in view.
- Ctrl+D copies the selection, Delete removes it, and right-click on a
  node ▸ **Use as the Output's …** feeds an output straight from it.

**The live preview** shows the finished material on a **Sphere**, **Cube**,
**Plane**, or the **Selected** object's own mesh, lit like the material
editor's preview. A post graph shows as the look over a simple scene.
Animated graphs (anything using `time`) keep moving. **Pictures** turns the
small node pictures off if you'd rather have a cleaner canvas.

**Changes show everywhere at once.** Every edit updates every object
wearing the graph straight away, even before you save. Ctrl+S saves, and
closing the tab without saving puts things back.

**View Code** shows the WGSL the graph becomes, beside the canvas. Click a
line to select the node that wrote it, and selecting a node highlights its
lines. **Convert to Code** writes that code to a `.wgsl` file next to the
graph, switches the materials using the graph over to it (keeping their
numbers), and opens it, so you can carry on by hand.

**Undo and text.** Every edit is one step of Ctrl+Z / Ctrl+Y. **Edit as
Text** shows the same file as text; edit it there and the canvas follows.
A problem in the graph shows on its node in red (hover it for the
message) and in the status bar under the canvas.

## In the scene file

```ron
// materials/glow.mat.ron (paths relative to the material file)
(
    color: (1.0, 1.0, 1.0, 1.0),
    shader: "../shaders/glow.wgsl",
    shader_params: [0.25, 0.85, 1.0, 3.0],
)
```

```ron
// an entity in a scene (paths relative to the project)
post_shader: Some((shader: "shaders/crt.wgsl", params: [0.08, 0.35, 1.5, 0.6])),
```

## From Python

```python
import automata as at

entity.add(at.PostShader("shaders/crt.wgsl", params=[0.08, 0.35, 1.5, 0.6]))

at.check_shader("shaders/glow.wgsl")  # None, or "file:line:col: message"

shield = (at.ShaderGraph("material")
    .param("tint", (0.3, 0.8, 1.0), name="Colour")
    .node("rim", "fresnel", power=2.5)
    .node("glow", "multiply", a="tint", b="rim")
    .output("emissive", "glow"))
shield.save("shaders/shield.shader.ron")
print(shield.problems())  # [] when it loads
print(shield.wgsl())      # the code it becomes
```

`check_shader` runs the engine's checks without a GPU, which is handy in
tests. It takes graphs too. `at.ShaderGraph` builds, loads
(`ShaderGraph.load`) and saves graphs. Node inputs are keyword arguments
(a string links to a node, numbers are values). `.param`, `.number` and
`.input` add those nodes, and `ShaderGraph.ops()` and
`ShaderGraph.describe("mix")` list what's available. For the editor's
canvas, `.tidy()` lays the nodes out, `.group("Title", ["a", "b"])` boxes
some under a title, and `.comment("A note", at=(x, y))` adds a note; read
them back with `.groups` and `.comments`. Material shaders are named in the `.mat.ron` file, and
`MeshRenderer(material=...)` picks those up.

## Exporting

`automata check` and every export check the shaders the scene uses:

- **A material's shader:** if it breaks the rules, that's an error, since
  the objects wearing it would draw plain.
- **A post shader:** if it's missing, outside the project, or broken,
  that's also an error.

## The Shader Lab

`examples/oberon/shader_lab/` has four showpieces with material shaders and
four post effects to switch between. All four materials are shader graphs,
and the hologram, dissolve and lava looks are also there as the
hand-written `.wgsl` they started as, to compare:

| Shader | Kind | Shows |
|---|---|---|
| `hologram.shader.ron` | material graph | see-through, a bright rim, rolling scanlines, flicker (grouped and commented) |
| `dissolve.shader.ron` | material graph | burning away through noise with a glowing edge (`cutout`) |
| `lava.shader.ron` | material graph | drifting crust over glowing rock, from three layers of `noise` |
| `hologram`, `dissolve`, `lava` | material | the same three, hand-written (`discard`, `noise3`) |
| `force_field.shader.ron` | material graph | a see-through shield: a `fresnel` rim and noise bands flowing up it |
| `crt` | post | a curved old monitor: scanlines, colour fringes, vignette |
| `ink` | post | comic outlines (edge detection with `image_pixel`) and flat colour bands |
| `underwater` | post | a wavering, blue-green view (`image` with offsets) |
| `night_vision.shader.ron` | post graph | green, grainy and scanlined, with dark edges |

```console
cargo run -p oberon --release examples/oberon/shader_lab/level.ron
```

Open `shaders/lava.shader.ron` to see it in the Shader Graph editor: click
the `rock` node and change its `b` colour, and the Lava Ball changes at
once. Or open `shaders/lava.wgsl`, the same look written by hand. To switch the post effect, drag `shaders/ink.wgsl` onto the **Look**
entity. Its numbers stay as they were, so set **p0** to `0.85, 0.12, 4, 0`
(each shader's header says what its numbers do; `build_level.py` lists a
good start for each in `POST_EFFECTS`).
