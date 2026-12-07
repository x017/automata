"""Shader graphs from Python: ``at.ShaderGraph`` builds, checks, saves and
reads ``.shader.ron`` files, which load wherever a ``.wgsl`` does."""

import pytest

import automata as at


def shield():
    return (
        at.ShaderGraph("material")
        .param("tint", (0.3, 0.8, 1.0), name="Tint")
        .param("power", 2.5, name="Rim Power")
        .node("rim", "fresnel", power="power")
        .node("flow", "panner", speed=(0.0, 0.4))
        .node("bands", "noise", p="flow", scale=6.0)
        .node("glow", "multiply", a="tint", b="rim")
        .node("lit", "multiply", a="glow", b="bands")
        .output("emissive", "lit")
        .output("alpha", 0.4)
    )


def test_a_graph_builds_compiles_and_names_its_params():
    g = shield()
    assert g.kind == "material"
    assert g.nodes[0] == ("tint", "param")
    assert g.problems() == []
    assert g.params == [("Tint", "p0.xyz", [pytest.approx(0.3), pytest.approx(0.8), 1.0]),
                        ("Rim Power", "p0.w", [2.5])]
    assert g.defaults()[:4] == pytest.approx([0.3, 0.8, 1.0, 2.5])
    code = g.wgsl("shaders/shield.shader.ron")
    assert "fn material(in: MaterialInput) -> MaterialOutput" in code
    assert "let node_rim: f32 = pow(" in code
    assert "out.color.a = 0.4;" in code
    assert "//   p0.xyz = Tint" in code


def test_ops_are_listed_and_described():
    ops = at.ShaderGraph.ops()
    for name in ("add", "mix", "remap", "noise", "fresnel", "panner", "texture", "time", "uv"):
        assert name in ops
    assert "fresnel" not in at.ShaderGraph.ops("post")
    assert at.ShaderGraph.describe("mix").startswith("mix(a, b, t): ")


def test_mistakes_are_refused_or_reported_by_node():
    g = at.ShaderGraph("post")
    with pytest.raises(ValueError, match="no operation"):
        g.node("a", "wobble")
    with pytest.raises(ValueError, match=r'add has no input "q" \(its inputs: a, b\)'):
        g.node("a", "add", q=1.0)
    with pytest.raises(ValueError, match="use .param"):
        g.node("a", "param")
    with pytest.raises(ValueError, match="isn't a scene input of post graphs"):
        g.input("n", "normal")
    with pytest.raises(ValueError, match="no output"):
        g.output("emissive", 1.0)
    with pytest.raises(ValueError):
        at.ShaderGraph("sound")
    g.node("a", "add", a="nowhere")
    with pytest.raises(ValueError, match="already has a node"):
        g.node("a", "add")
    g.node("e", "fresnel")
    problems = g.problems()
    assert 'node "a": input "a": links to "nowhere", which isn\'t a node' in problems
    assert 'node "e": fresnel works only in material graphs' in problems
    with pytest.raises(ValueError, match='node "a"'):
        g.wgsl()


def test_graphs_save_load_and_pass_check_shader(tmp_path):
    g = shield()
    path = tmp_path / "shaders" / "shield.shader.ron"
    g.save(str(path))
    assert at.ShaderGraph.load(str(path)) == g
    assert path.read_text().startswith("// A shader graph")
    assert at.check_shader(str(path)) is None
    with pytest.raises(ValueError, match=r"\.shader\.ron"):
        g.save(str(tmp_path / "shield.ron"))
    # A broken one names its node and line.
    broken = at.ShaderGraph("material").node("a", "add", a="b").node("b", "add", a="a")
    broken.save(str(tmp_path / "loop.shader.ron"))
    problem = at.check_shader(str(tmp_path / "loop.shader.ron"))
    assert "loop.shader.ron:" in problem and 'node "a": its inputs lead back to it' in problem


def test_graph_shaders_run_on_materials_and_post_effects(tmp_path):
    shield().save(str(tmp_path / "shaders" / "shield.shader.ron"))
    tint = (at.ShaderGraph("post")
            .param("tint", (1.0, 0.8, 0.6))
            .input("frame", "color")
            .node("night", "multiply", a="frame", b="tint")
            .output("color", "night"))
    tint.save(str(tmp_path / "shaders" / "tint.shader.ron"))
    (tmp_path / "materials").mkdir()
    (tmp_path / "materials" / "shield.mat.ron").write_text(
        '(shader: "../shaders/shield.shader.ron")\n')
    old = at.asset_root()
    at.set_asset_root(str(tmp_path))
    try:
        scene = at.Scene()
        scene.add(at.Entity("Look").add(at.PostShader("shaders/tint.shader.ron")))
        scene.add(at.Entity("Shield").add(at.Transform())
                  .add(at.MeshRenderer.sphere(material="materials/shield.mat.ron")))
        scene.add(at.Entity("Cam").add(at.Camera3D(position=(0, 0, 4), target=(0, 0, 0))))
        game = at.Game(headless=True, fixed_delta=1 / 60)
        game.load_scene(scene)
        assert game.run(lambda ctx: None, max_frames=3) == 3
    finally:
        at.set_asset_root(old)


def test_the_templates_are_working_graphs():
    for kind in ("material", "post"):
        g = at.ShaderGraph.template(kind)
        assert g.kind == kind and g.problems() == []
        assert g.params


def test_groups_comments_and_tidy_lay_out_the_canvas(tmp_path):
    g = (at.ShaderGraph("material")
         .param("tint", (1.0, 0.5, 0.2), name="Tint")
         .node("rim", "fresnel")
         .node("glow", "multiply", a="tint", b="rim")
         .output("emissive", "glow"))
    code = g.wgsl()
    g.tidy().group("Rim light", ["rim", "glow"]).comment("Glows at the edges", at=(40, -200))
    # Layout only: the shader is the same.
    assert g.wgsl() == code
    assert g.groups == [("Rim light", ["rim", "glow"])]
    assert g.comments == [("Glows at the edges", (40.0, -200.0))]
    with pytest.raises(ValueError):
        g.group("Nope", ["missing"])
    path = tmp_path / "rim.shader.ron"
    g.save(str(path))
    text = path.read_text()
    assert "Rim light" in text and "Glows at the edges" in text
    # Tidy gave every node a place: readers sit right of what they read.
    assert text.count("at: (") >= 3
    assert at.ShaderGraph.load(str(path)) == g
