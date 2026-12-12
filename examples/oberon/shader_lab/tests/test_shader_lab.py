"""Tests for the Shader Lab: custom material and post effect shaders, in WGSL
and as shader graphs.

    pytest examples/oberon/shader_lab/tests

The project rebuilds from ``build_level.py`` and the hand-written shaders,
so the tests rebuild it into a temporary folder and check what Oberon and
the engine will read: every shader and graph passes the engine's checks,
materials name their shader and numbers, the scene carries a post effect,
and a headless run draws with them.
"""

import os
import re

import pytest

import automata as at
from automata.scripting import load_script

GAME = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEVEL = os.path.join(GAME, "level.ron")
SHADERS = os.path.join(GAME, "shaders")
build_level = load_script(os.path.join(GAME, "build_level.py"))


@pytest.fixture(scope="module")
def built(tmp_path_factory):
    folder = str(tmp_path_factory.mktemp("shader_lab"))
    build_level.write_assets(folder)
    scene = build_level.build(folder)
    path = os.path.join(folder, "level.ron")
    scene.save(path)
    yield folder, scene, path
    at.set_asset_root(None)


def shader_names():
    return sorted(n[:-5] for n in os.listdir(SHADERS) if n.endswith(".wgsl"))


def test_every_shader_passes_the_engine_checks():
    names = shader_names()
    assert len(names) == 6
    for name in names:
        assert at.check_shader(os.path.join(SHADERS, f"{name}.wgsl")) is None, name


def test_every_graph_passes_the_checks_and_is_saved_fresh():
    assert sorted(build_level.GRAPHS) == [
        "dissolve", "force_field", "hologram", "lava", "night_vision"
    ]
    for name, make in build_level.GRAPHS.items():
        path = os.path.join(SHADERS, f"{name}.shader.ron")
        assert at.check_shader(path) is None, name
        graph = make()
        assert graph.problems() == [], name
        assert at.ShaderGraph.load(path) == graph, f"{name} is stale: run build_level.py"
        # Every number is a named param, so the material editor shows names.
        assert graph.params and all(n for n, _, _ in graph.params), name
        assert (name in build_level.POST_EFFECTS) == (graph.kind == "post"), name
        assert (name in build_level.MATERIALS) == (graph.kind == "material"), name
        assert "discard" not in graph.wgsl() or graph.kind == "material"


def test_the_force_field_glows_at_its_rim_and_is_see_through():
    code = build_level.force_field().wgsl()
    assert "pow(1.0 - clamp(abs(dot(in.normal, in.view))" in code  # fresnel
    assert "out.emissive = node_light;" in code
    assert "out.color.a = node_alpha;" in code
    # Its numbers: colour, brightness, flow speed, see-through.
    assert [p[1] for p in build_level.force_field().params] == ["p0.xyz", "p0.w", "p1.x", "p1.y"]


# The numbers the hand-written versions were shown with: the graphs'
# defaults are the same, slot for slot, so either version looks the same.
FIRST_NUMBERS = {
    "hologram": [0.25, 0.85, 1.0, 7.0, 0.5],
    "dissolve": [0.0, 0.6, 3.0, 1.0, 0.45, 0.1, 6.0],
    "lava": [1.0, 4.0, 3.0],
}


@pytest.mark.parametrize("name", sorted(FIRST_NUMBERS))
def test_the_rebuilt_materials_keep_their_numbers(name):
    graph = build_level.GRAPHS[name]()
    numbers = [v for _, _, value in graph.params for v in value]
    assert numbers == pytest.approx(FIRST_NUMBERS[name])
    # The materials wear the graph, and the WGSL original stays beside it.
    assert build_level.MATERIALS[name]["shader"] == f"../shaders/{name}.shader.ron"
    assert os.path.isfile(os.path.join(SHADERS, f"{name}.wgsl"))
    # Every node has a place on the canvas (the file stays readable text).
    with open(os.path.join(SHADERS, f"{name}.shader.ron"), encoding="utf-8") as f:
        lines = [line for line in f if "op: " in line]
    assert len(lines) == len(graph.nodes)
    assert all("at: (" in line for line in lines)


def test_the_hologram_is_see_through_with_scanlines_and_flicker():
    graph = build_level.hologram()
    code = graph.wgsl()
    assert "fresnel" in code or "pow(1.0 - clamp(abs(dot(in.normal, in.view))" in code
    assert "sin(" in code and "floor(" in code
    assert "out.color.a = node_see_through;" in code
    assert "out.emissive = node_light;" in code
    assert [title for title, _ in graph.groups] == ["Scanlines", "Flicker"]
    assert len(graph.comments) == 1


def test_the_dissolve_cuts_out_and_glows_at_the_edge():
    code = build_level.dissolve().wgsl()
    assert "discard" in code
    assert "smoothstep(" in code
    assert "out.emissive = node_light;" in code


def test_the_lava_glows_where_it_is_hot():
    code = build_level.lava().wgsl()
    assert code.count("noise3(") >= 3
    assert "out.emissive = node_glow;" in code
    assert "out.roughness = node_rough;" in code


def _slots_used(wgsl):
    """The shader numbers (`p0.x` … `p1.w`) a hand-written shader reads."""
    rgba = {"r": "x", "g": "y", "b": "z", "a": "w"}
    used = set()
    for vec, parts in re.findall(r"in\.p([01])\.([xyzwrgba]+)", wgsl):
        used |= {f"p{vec}.{rgba.get(c, c)}" for c in parts}
    return used


def _slots_taken(label):
    """`p0.w…p1.y` / `p0.xyz` / `p1.x` → every slot it covers."""
    order = [f"p{v}.{c}" for v in "01" for c in "xyzw"]
    if "…" in label:
        a, b = label.split("…")
        return set(order[order.index(a):order.index(b) + 1])
    vec, parts = label.split(".")
    return {f"{vec}.{c}" for c in parts}


def test_graphs_and_their_hand_written_twins_share_slots():
    """A material can switch between `x.shader.ron` and `x.wgsl` and keep
    its numbers (the README says so)."""
    twins = [n for n in shader_names() if os.path.exists(os.path.join(SHADERS, f"{n}.shader.ron"))]
    assert {"hologram", "dissolve", "lava"} <= set(twins)
    for name in twins:
        graph = at.ShaderGraph.load(os.path.join(SHADERS, f"{name}.shader.ron"))
        taken = set().union(*(_slots_taken(label) for _, label, _ in graph.params))
        with open(os.path.join(SHADERS, f"{name}.wgsl"), encoding="utf-8") as f:
            used = _slots_used(f.read())
        assert used == taken, (name, sorted(used), sorted(taken))


def test_every_shader_documents_its_numbers():
    for name in shader_names():
        with open(os.path.join(SHADERS, f"{name}.wgsl"), encoding="utf-8") as f:
            text = f.read()
        header = text[:text.index("fn ")]
        assert re.search(r"//\s+p0\.", header), f"{name}: say what p0 does"
        post = "fn post(" in text
        assert (name in build_level.POST_EFFECTS) == post, name
        assert (name in build_level.MATERIALS) == (not post), name
        if post:
            assert "discard" not in text, "post effects can't discard"


def test_materials_name_their_shader_and_numbers(built):
    folder, _, _ = built
    for name, fields in build_level.MATERIALS.items():
        path = os.path.join(folder, "materials", f"{name}.mat.ron")
        with open(path, encoding="utf-8") as f:
            text = f.read()
        with open(os.path.join(GAME, "materials", f"{name}.mat.ron"), encoding="utf-8") as f:
            assert f.read() == text, f"materials/{name}.mat.ron is stale: run build_level.py"
        assert f'shader: "../{build_level.shader_path(name)}"' in text
        assert len(fields.get("shader_params", [])) <= 8
        assert os.path.isfile(os.path.join(folder, "materials", fields["shader"]))
        # The engine accepts it (``material=`` loads it eagerly).
        mesh = at.MeshRenderer.sphere(material=f"materials/{name}.mat.ron")
        assert mesh.material == f"materials/{name}.mat.ron"


def test_the_scene_wears_the_shaders(built):
    _, scene, path = built
    with open(path, encoding="utf-8") as f:
        text = f.read()
    used = re.findall(r'material: "([^"]+)"', text)
    assert sorted(used) == sorted(f"materials/{n}.mat.ron" for n in build_level.MATERIALS)
    look = next(c for c in scene.find("Look").components() if isinstance(c, at.PostShader))
    assert look.shader == build_level.shader_path(build_level.LOOK)
    assert look.params == pytest.approx(build_level.POST_EFFECTS[build_level.LOOK])


@pytest.mark.parametrize("look", sorted(build_level.POST_EFFECTS))
def test_each_post_effect_fits_the_component(look):
    params = build_level.POST_EFFECTS[look]
    post = at.PostShader(build_level.shader_path(look), params=params)
    assert post.params == pytest.approx(params)


def test_the_shipped_level_matches_the_builder(built):
    _, scene, _ = built
    with open(LEVEL, encoding="utf-8") as f:
        shipped = at.Scene.from_ron(f.read())
    names = re.compile(r'name: Some\("([^"]+)"\)')
    assert names.findall(shipped.to_ron()) == names.findall(scene.to_ron())
    assert re.findall(r'shader: "[^"]+"', shipped.to_ron()) == re.findall(
        r'shader: "[^"]+"', scene.to_ron()
    )


@pytest.mark.parametrize("look", ["crt", "night_vision"])
def test_a_headless_run_draws_with_the_shaders(built, tmp_path, look):
    folder, _, _ = built
    scene = build_level.build(folder, look=look)
    path = str(tmp_path / "level.ron")
    scene.save(path)
    at.set_asset_root(folder)
    with open(path, encoding="utf-8") as f:
        scene = at.Scene.from_ron(f.read())
    game = at.Game(headless=True, fixed_delta=1 / 60)
    game.load_scene(scene)
    assert game.run(lambda ctx: None, max_frames=3) == 3
