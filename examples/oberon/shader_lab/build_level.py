#!/usr/bin/env python3
"""Writes the Shader Lab: four showpieces wearing custom material shaders,
seen through a post effect shader.

    python examples/oberon/shader_lab/build_level.py   # then open it in Oberon
    cargo run -p oberon --release examples/oberon/shader_lab/level.ron

The shaders are plain ``.wgsl`` files in ``shaders/``. Three are material
shaders: a ``.mat.ron`` names one with ``shader:`` and passes it numbers
with ``shader_params:``. The other three are post effects; the scene's
"Look" entity carries a Post Shader naming one. Open a shader in Oberon,
change a number and save: the scene changes at once. Make a mistake and the
Console says which line, while the scene keeps the standard look until it's
fixed.

Two looks are shader graphs instead (``.shader.ron``, built below with
``at.ShaderGraph``): the Force Field material and the Night Vision post
effect. They compile to the same kind of WGSL, and Oberon shows a graph's
numbers under their names.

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
    "hologram": {
        "color": (1.0, 1.0, 1.0, 1.0),
        "shader": "../shaders/hologram.wgsl",
        # colour (p0.rgb), scanlines per metre (p0.a), flicker (p1.x)
        "shader_params": [0.25, 0.85, 1.0, 7.0, 0.5],
    },
    "dissolve": {
        "color": (0.85, 0.82, 0.78, 1.0),
        "roughness": 0.6,
        "shader": "../shaders/dissolve.wgsl",
        # amount, speed, noise size (p0.xyz); edge colour and brightness (p1)
        "shader_params": [0.0, 0.6, 3.0, 0.0, 1.0, 0.45, 0.1, 6.0],
    },
    "lava": {
        "color": (1.0, 1.0, 1.0, 1.0),
        "shader": "../shaders/lava.wgsl",
        # flow speed, pattern size, glow brightness
        "shader_params": [1.0, 4.0, 3.0],
    },
    "force_field": {
        "color": (0.04, 0.08, 0.12, 1.0),
        "shader": "../shaders/force_field.shader.ron",
        # No numbers: the graph's params start at their defaults.
    },
}


def force_field():
    """A shimmering energy shield: a bright rim from ``fresnel`` and bands of
    noise flowing up the surface, mostly see-through."""
    return (
        at.ShaderGraph("material")
        .param("tint", (0.3, 0.8, 1.0), name="Colour", at=(0, -240))
        .param("brightness", 3.0, name="Brightness", at=(0, -120))
        .param("speed", 0.35, name="Flow Speed", at=(-220, 140))
        .param("see_through", 0.25, name="See-through", at=(660, 300))
        .node("rim", "fresnel", power=2.5, at=(0, 0))
        .node("up", "combine", y="speed", at=(0, 140))
        .node("flow", "panner", speed="up.xy", at=(220, 140))
        .node("bands", "noise", p="flow", scale=8.0, at=(440, 140))
        .node("shimmer", "smoothstep", **{"from": 0.45, "to": 0.75, "x": "bands"},
              at=(660, 140))
        .node("energy", "mix", a="rim", b=1.0, t="shimmer", at=(880, 60))
        .node("glow", "multiply", a="tint", b="brightness", at=(220, -120))
        .node("light", "multiply", a="glow", b="energy", at=(1100, 0))
        .node("alpha", "mix", a="see_through", b=1.0, t="rim", at=(880, 240))
        .output("emissive", "light")
        .output("alpha", "alpha")
    )


def night_vision():
    """A green, grainy, scanlined night-vision view with dark edges."""
    return (
        at.ShaderGraph("post")
        .param("tint", (0.35, 1.0, 0.45), name="Tint", at=(1100, 0))
        .param("gain", 1.8, name="Gain", at=(0, -120))
        .param("grain", 0.3, name="Grain", at=(440, 20))
        .node("lum", "luminance", at=(0, 0))
        .node("bright", "multiply", a="lum", b="gain", at=(220, 0))
        .node("jitter", "panner", speed=(13.7, 7.3), at=(0, 140))
        .node("static", "noise", p="jitter", scale=300.0, at=(220, 140))
        .node("centred", "subtract", a="static", b=0.5, at=(440, 140))
        .node("speckle", "multiply", a="centred", b="grain", at=(660, 140))
        .node("grainy", "add", a="bright", b="speckle", at=(880, 0))
        .input("pixel", "pixel", at=(0, 280))
        .node("rows", "sin", a="pixel.y", at=(220, 280))
        .node("scan", "remap", x="rows", from_min=-1.0, to_min=0.8, at=(440, 280))
        .node("middle", "distance", a="uv", b=(0.5, 0.5), at=(220, 420))
        .input("uv", "uv", at=(0, 420))
        .node("edge", "smoothstep", **{"from": 0.35, "to": 0.75, "x": "middle"},
              at=(440, 420))
        .node("vignette", "one_minus", a="edge", at=(660, 420))
        .node("shade", "multiply", a="scan", b="vignette", at=(880, 280))
        .node("lit", "multiply", a="grainy", b="shade", at=(1100, 140))
        .node("green", "multiply", a="tint", b="lit", at=(1320, 140))
        .output("color", "green")
    )


# Shader graphs by name (written to ``shaders/<name>.shader.ron``).
GRAPHS = {"force_field": force_field, "night_vision": night_vision}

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
