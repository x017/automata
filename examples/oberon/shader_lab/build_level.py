#!/usr/bin/env python3
"""Writes the Shader Lab: four showpieces wearing custom material shaders,
seen through a post effect shader.

    python examples/oberon/shader_lab/build_level.py   # then open it in Oberon
    cargo run -p oberon --release examples/oberon/shader_lab/level.ron

The four materials wear shader graphs (``.shader.ron``, built below with
``at.ShaderGraph``): nodes that compile to a material shader. A
``.mat.ron`` names one with ``shader:``; the graph's ``param`` nodes are
its numbers, shown by name in Oberon's material editor. Open a graph in
Oberon (double-click it in the Files panel) for the Shader Graph editor:
change a node and every object wearing it changes at once.

The hologram, dissolve and lava looks are also in ``shaders/`` as the
hand-written ``.wgsl`` they were first made as: point a material's Shader
at one to compare. Three post effects are plain ``.wgsl`` too, and a fourth
(Night Vision) is a graph; the scene's "Look" entity carries a Post Shader
naming one. Make a mistake in a shader and the Console says where, while
the scene keeps the standard look until it's fixed.

This script writes the materials, the graphs and the scene; the ``.wgsl``
shaders are hand-written.
"""

import os

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))

HEADER = (
    "// A material. Entities that use it share its colour, surface and\n"
    '// textures: material: "PATH" on a Mesh Renderer. Texture paths are\n'
    "// relative to this file's folder.\n"
)

# name -> fields, in the order Oberon's material editor writes them. Each
# shader's header comment says what its numbers do.
MATERIALS = {
    # The graphs' params start at their defaults; set "shader_params" to
    # change them (in the order the params come, as the graph says).
    "hologram": {
        "color": (1.0, 1.0, 1.0, 1.0),
        "shader": "../shaders/hologram.shader.ron",
    },
    "dissolve": {
        "color": (0.85, 0.82, 0.78, 1.0),
        "roughness": 0.6,
        "shader": "../shaders/dissolve.shader.ron",
    },
    "lava": {
        "color": (1.0, 1.0, 1.0, 1.0),
        "shader": "../shaders/lava.shader.ron",
    },
    "force_field": {
        "color": (0.04, 0.08, 0.12, 1.0),
        "shader": "../shaders/force_field.shader.ron",
        # No numbers: the graph's params start at their defaults.
    },
}


def hologram():
    """See-through light with scanlines rolling up, a bright rim and an
    occasional flicker (``shaders/hologram.wgsl`` as a graph)."""
    return (
        at.ShaderGraph("material")
        .param("colour", (0.25, 0.85, 1.0), name="Colour")
        .param("lines_per_metre", 7.0, name="Scanlines per Metre")
        .param("flicker", 0.5, name="Flicker")
        .node("rim", "fresnel", power=2.0)
        # Scanlines: sin((height - time x 0.6) x lines x 2 pi), 0.55..1.
        .input("position", "position")
        .node("clock", "time")
        .node("rise", "multiply", a="clock", b=0.6)
        .node("height", "subtract", a="position.y", b="rise")
        .node("frequency", "multiply", a="lines_per_metre", b=6.2832)
        .node("phase", "multiply", a="height", b="frequency")
        .node("wave", "sin", a="phase")
        .node("lines", "remap", x="wave", from_min=-1.0, to_min=0.55)
        # Flicker: now and then (a random 7% of 1/24 s steps) it dims.
        .node("frames", "multiply", a="clock", b=24.0)
        .node("frame", "floor", a="frames")
        .node("chance", "random", a="frame")
        .node("drop", "step", edge=0.93, x="chance")
        .node("dip", "multiply", a="drop", b="flicker")
        .node("steady", "one_minus", a="dip")
        # Light: the colour, brightest at the rim.
        .node("rim_glow", "remap", x="rim", to_min=0.25, to_max=2.25)
        .node("glow", "multiply", a="colour", b="rim_glow")
        .node("scanned", "multiply", a="glow", b="lines")
        .node("light", "multiply", a="scanned", b="steady")
        .node("dim", "multiply", a="colour", b=0.1)
        .node("see_through", "remap", x="rim", to_min=0.35, to_max=0.85)
        .output("color", "dim")
        .output("alpha", "see_through")
        .output("roughness", 0.2)
        .output("metallic", 0.0)
        .output("emissive", "light")
        .tidy()
        .group("Scanlines", ["position", "rise", "height", "frequency", "phase", "wave", "lines"])
        .group("Flicker", ["frames", "frame", "chance", "drop", "dip", "steady"])
        .comment("Brightest at the rim, see-through in the middle", at=(-780, -640))
    )


def dissolve():
    """The surface burns away through noise, with a glowing edge
    (``shaders/dissolve.wgsl`` as a graph)."""
    return (
        at.ShaderGraph("material")
        .param("amount", 0.0, name="Amount")
        .param("speed", 0.6, name="Speed")
        .param("size", 3.0, name="Noise Size")
        .param("edge_colour", (1.0, 0.45, 0.1), name="Edge Colour")
        .param("edge_brightness", 6.0, name="Edge Brightness")
        # Two layers of noise over the surface.
        .input("position", "position")
        .node("p", "multiply", a="position", b="size")
        .node("coarse", "noise", p="p")
        .node("p_fine", "multiply", a="p", b=2.7)
        .node("fine", "noise", p="p_fine")
        .node("coarse_part", "multiply", a="coarse", b=0.7)
        .node("fine_part", "multiply", a="fine", b=0.3)
        .node("pattern", "add", a="coarse_part", b="fine_part")
        # How much is gone: Amount, or (with a Speed) to and fro on its own.
        .node("clock", "time")
        .node("swing_angle", "multiply", a="clock", b="speed")
        .node("swing", "sin", a="swing_angle")
        .node("to_and_fro", "remap", x="swing", from_min=-1.0)
        .node("moving", "step", edge=0.0001, x="speed")
        .node("gone", "mix", a="amount", b="to_and_fro", t="moving")
        .node("threshold", "multiply", a="gone", b=1.05)
        # Below 0: burnt away; just above it glows.
        .node("edge", "subtract", a="pattern", b="threshold")
        .node("kept", "step", edge=0.0, x="edge")
        .node("near", "smoothstep", **{"from": 0.0, "to": 0.06, "x": "edge"})
        .node("glow", "one_minus", a="near")
        .node("edge_light", "multiply", a="edge_colour", b="edge_brightness")
        .node("burn", "multiply", a="edge_light", b="glow")
        .input("emissive_in", "emissive")
        .node("light", "add", a="emissive_in", b="burn")
        .input("base", "color")
        .node("charred", "multiply", a="base.rgb", b="near")
        .output("color", "charred")
        .output("emissive", "light")
        .output("cutout", "kept")
        .tidy()
        .group("Pattern", ["position", "p", "coarse", "p_fine", "fine", "coarse_part",
                           "fine_part", "pattern"])
        .comment("Cut out where the pattern is below the amount gone", at=(-520, -600))
    )


def lava():
    """Dark crust drifting over glowing molten rock: three layers of noise
    (``shaders/lava.wgsl`` as a graph)."""
    return (
        at.ShaderGraph("material")
        .param("speed", 1.0, name="Flow Speed")
        .param("size", 4.0, name="Pattern Size")
        .param("brightness", 3.0, name="Glow Brightness")
        .node("surface", "uv")
        .node("spread", "multiply", a="surface", b="size")
        .node("p", "combine", x="spread.x", y="spread.y")
        # The flow: (time x speed) x (0.1, 0, 0.05).
        .node("clock", "time")
        .node("drift", "multiply", a="clock", b="speed")
        .node("flow", "multiply", a="drift", b=(0.1, 0.0, 0.05))
        .node("p1", "add", a="p.xyz", b="flow")
        .node("big", "noise", p="p1")
        .node("p2_scaled", "multiply", a="p.xyz", b=2.3)
        .node("p2", "subtract", a="p2_scaled", b="flow")
        .node("middle", "noise", p="p2")
        .node("p3", "multiply", a="p.xyz", b=5.1)
        .node("small", "noise", p="p3")
        .node("big_part", "multiply", a="big", b=0.6)
        .node("middle_part", "multiply", a="middle", b=0.3)
        .node("small_part", "multiply", a="small", b=0.1)
        .node("big_middle", "add", a="big_part", b="middle_part")
        .node("pattern", "add", a="big_middle", b="small_part")
        .node("heat", "smoothstep", **{"from": 0.45, "to": 0.72, "x": "pattern"})
        .node("rock", "mix", a=(0.07, 0.05, 0.04), b=(0.9, 0.3, 0.05), t="heat")
        .node("heat2", "multiply", a="heat", b="heat")
        .node("strength", "multiply", a="heat2", b="brightness")
        .node("glow", "multiply", a=(1.0, 0.35, 0.05), b="strength")
        .node("rough", "mix", a=0.95, b=0.5, t="heat")
        .output("color", "rock")
        .output("roughness", "rough")
        .output("metallic", 0.0)
        .output("emissive", "glow")
        .tidy()
        .group("Three layers of noise", ["p1", "big", "p2_scaled", "p2", "middle", "p3",
                                         "small", "big_part", "middle_part", "small_part",
                                         "big_middle", "pattern"])
    )


def force_field():
    """A shimmering energy shield: a bright rim from ``fresnel`` and bands of
    noise flowing up the surface, mostly see-through."""
    return (
        at.ShaderGraph("material")
        .param("tint", (0.3, 0.8, 1.0), name="Colour")
        .param("brightness", 3.0, name="Brightness")
        .param("speed", 0.35, name="Flow Speed")
        .param("see_through", 0.25, name="See-through")
        .node("rim", "fresnel", power=2.5)
        .node("up", "combine", y="speed")
        .node("flow", "panner", speed="up.xy")
        .node("bands", "noise", p="flow", scale=8.0)
        .node("shimmer", "smoothstep", **{"from": 0.45, "to": 0.75, "x": "bands"})
        .node("energy", "mix", a="rim", b=1.0, t="shimmer")
        .node("glow", "multiply", a="tint", b="brightness")
        .node("light", "multiply", a="glow", b="energy")
        .node("alpha", "mix", a="see_through", b=1.0, t="rim")
        .output("emissive", "light")
        .output("alpha", "alpha")
        .tidy()
    )


def night_vision():
    """A green, grainy, scanlined night-vision view with dark edges."""
    return (
        at.ShaderGraph("post")
        .param("tint", (0.35, 1.0, 0.45), name="Tint")
        .param("gain", 1.8, name="Gain")
        .param("grain", 0.3, name="Grain")
        .node("lum", "luminance")
        .node("bright", "multiply", a="lum", b="gain")
        .node("jitter", "panner", speed=(13.7, 7.3))
        .node("static", "noise", p="jitter", scale=300.0)
        .node("centred", "subtract", a="static", b=0.5)
        .node("speckle", "multiply", a="centred", b="grain")
        .node("grainy", "add", a="bright", b="speckle")
        .input("pixel", "pixel")
        .node("rows", "sin", a="pixel.y")
        .node("scan", "remap", x="rows", from_min=-1.0, to_min=0.8)
        .node("middle", "distance", a="uv", b=(0.5, 0.5))
        .input("uv", "uv")
        .node("edge", "smoothstep", **{"from": 0.35, "to": 0.75, "x": "middle"})
        .node("vignette", "one_minus", a="edge")
        .node("shade", "multiply", a="scan", b="vignette")
        .node("lit", "multiply", a="grainy", b="shade")
        .node("green", "multiply", a="tint", b="lit")
        .output("color", "green")
        .tidy()
    )


# Shader graphs by name (written to ``shaders/<name>.shader.ron``).
GRAPHS = {
    "hologram": hologram,
    "dissolve": dissolve,
    "lava": lava,
    "force_field": force_field,
    "night_vision": night_vision,
}

# Post effects, by shader: the numbers each one starts with (``p0`` then
# ``p1``, as in the shader's header). ``LOOK`` is the one the scene uses.
POST_EFFECTS = {
    "crt": [0.08, 0.35, 1.5, 0.6],
    "ink": [0.85, 0.12, 4.0],
    "underwater": [3.0, 1.5, 0.0, 0.0, 0.45, 0.85, 0.9, 0.6],
    # A graph: no numbers, so its params' defaults.
    "night_vision": [],
}
LOOK = "crt"

# Showpieces on plinths: (name, material, shape, x).
SHOWPIECES = [
    ("Hologram", "hologram", "sphere", -3.0),
    ("Dissolving Crate", "dissolve", "cube", -1.0),
    ("Lava Ball", "lava", "sphere", 1.0),
    ("Force Field", "force_field", "sphere", 3.0),
]


def shader_path(name):
    """A shader's file, relative to the project: a graph or a ``.wgsl``."""
    ending = ".shader.ron" if name in GRAPHS else ".wgsl"
    return f"shaders/{name}{ending}"


def _value(v):
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, str):
        return f'"{v}"'
    if isinstance(v, tuple):
        return "(" + ", ".join(_value(x) for x in v) + ")"
    if isinstance(v, list):
        return "[" + ", ".join(_value(x) for x in v) + "]"
    return repr(float(v))


def material_text(name):
    """The ``.mat.ron`` file for ``MATERIALS[name]``."""
    fields = MATERIALS[name]
    body = "".join(f"    {k}: {_value(v)},\n" for k, v in fields.items())
    return HEADER.replace("PATH", f"materials/{name}.mat.ron") + "(\n" + body + ")\n"


def write_assets(folder=HERE):
    """Writes ``materials/`` and the shader graphs under ``folder`` (and
    copies the hand-written ``shaders/`` there when it's another folder)."""
    mats = os.path.join(folder, "materials")
    os.makedirs(mats, exist_ok=True)
    for name in MATERIALS:
        with open(os.path.join(mats, f"{name}.mat.ron"), "w", encoding="utf-8") as f:
            f.write(material_text(name))
    if os.path.abspath(folder) != HERE:
        shaders = os.path.join(folder, "shaders")
        os.makedirs(shaders, exist_ok=True)
        for name in os.listdir(os.path.join(HERE, "shaders")):
            with open(os.path.join(HERE, "shaders", name), encoding="utf-8") as src:
                text = src.read()
            with open(os.path.join(shaders, name), "w", encoding="utf-8") as dst:
                dst.write(text)
    for name, graph in GRAPHS.items():
        graph().save(os.path.join(folder, "shaders", f"{name}.shader.ron"))


def mat(name):
    return f"materials/{name}.mat.ron"


def build(folder=HERE, look=LOOK):
    """The scene (materials and shaders must already be under ``folder``)."""
    at.set_asset_root(folder)
    scene = at.Scene()
    scene.add(at.Entity("Environment").add(at.Environment.preset("night")))
    scene.add(
        at.Entity("Moon").add(
            at.DirectionalLight(direction=(0.4, -1.0, -0.5), color=(0.7, 0.78, 1.0),
                                ambient=0.35)
        )
    )
    # The post effect: the first entity with a Post Shader draws it.
    scene.add(
        at.Entity("Look").add(at.PostShader(shader_path(look), params=POST_EFFECTS[look]))
    )
    scene.add(
        at.Entity("Floor")
        .add(at.Transform(position=(0.0, -0.05, 0.0), scale=(11.0, 0.1, 8.0)))
        .add(at.MeshRenderer.cube(size=1.0, color=(0.16, 0.17, 0.2, 1.0), roughness=0.8))
    )
    scene.add(
        at.Entity("Back Wall")
        .add(at.Transform(position=(0.0, 2.0, -3.2), scale=(11.0, 4.0, 0.2)))
        .add(at.MeshRenderer.cube(size=1.0, color=(0.22, 0.23, 0.27, 1.0), roughness=0.9))
    )
    for name, material, shape, x in SHOWPIECES:
        scene.add(
            at.Entity(f"{name} Plinth")
            .add(at.Transform(position=(x, 0.35, -0.6), scale=(0.9, 0.7, 0.9)))
            .add(at.MeshRenderer.cube(size=1.0, color=(0.3, 0.3, 0.33, 1.0), roughness=0.9))
        )
        make = at.MeshRenderer.sphere if shape == "sphere" else at.MeshRenderer.cube
        scene.add(
            at.Entity(name)
            .add(at.Transform(position=(x, 1.2, -0.6), rotation_euler=(0.0, 0.5, 0.0)))
            .add(make(size=0.9, material=mat(material)))
        )
    scene.add(
        at.Entity("Glow")
        .add(at.Transform(position=(1.0, 1.4, 0.4)))
        .add(at.PointLight(color=(1.0, 0.45, 0.15), intensity=6.0, range=5.0))
    )
    scene.add(
        at.Entity("Main Camera")
        .add(at.Transform(position=(0.0, 2.4, 6.2)))
        .add(at.Camera3D(position=(0.0, 2.4, 6.2), target=(0.0, 1.0, -0.6)))
    )
    return scene


if __name__ == "__main__":
    write_assets()
    path = os.path.join(HERE, "level.ron")
    build().save(path)
    print(f"wrote {path}")
