"""``at.Block``: blockout shapes that bake to meshes and colliders."""

import pytest

import automata as at


def block_of(entity):
    (block,) = [c for c in entity.components() if isinstance(c, at.Block)]
    return block


def test_shapes_have_their_own_defaults():
    box = at.Block()
    assert box.kind == "box" and box.size == (1.0, 1.0, 1.0)
    assert box.steps is None and box.sides is None and box.thickness is None
    assert box.collider and not box.subtract and box.world_uv and box.tile == 1.0
    stairs = at.Block("stairs", steps=4)
    assert stairs.kind == "stairs" and stairs.steps == 4
    cylinder = at.Block("cylinder", sides=8)
    assert cylinder.sides == 8 and cylinder.steps is None
    arch = at.Block("arch", size=(3, 3, 1), thickness=0.25, sides=12)
    assert arch.kind == "arch" and arch.thickness == 0.25 and arch.sides == 12
    assert arch.size == (3.0, 3.0, 1.0)
    for kind in ("wedge", "stairs", "cylinder", "arch"):
        assert at.Block(kind).kind == kind


def test_bad_settings_say_what_was_wrong():
    with pytest.raises(ValueError, match="block kind"):
        at.Block("pyramid")
    with pytest.raises(ValueError, match="size"):
        at.Block(size=(1, 0, 1))
    with pytest.raises(ValueError, match="steps"):
        at.Block("stairs", steps=0)
    with pytest.raises(ValueError, match="sides"):
        at.Block("cylinder", sides=2)
    with pytest.raises(ValueError, match="sides"):
        at.Block("arch", sides=3)
    with pytest.raises(ValueError, match="thickness"):
        at.Block("arch", thickness=0)
    with pytest.raises(ValueError, match="tile"):
        at.Block(tile=-1)
    with pytest.raises(ValueError, match="block side"):
        at.Block(faces={"up": at.BlockFace("a.mat.ron")})


def test_faces_get_their_own_material_and_placement():
    grass = at.BlockFace("grass.mat.ron", offset=(0.5, 0.25), scale=2.0)
    block = at.Block("box", size=(6, 0.5, 6), faces={"top": grass})
    assert block.face("top") == grass
    assert block.face("top").offset == (0.5, 0.25) and block.face("top").scale == 2.0
    assert block.face("left").material == ""
    assert block.faces == {"top": grass}, "only the sides with a look of their own"
    stone = block.with_face("front", at.BlockFace("stone.mat.ron"))
    assert stone.face("front").material == "stone.mat.ron"
    assert block.face("front").material == "", "with_face returns a copy"
    assert stone != block and block == at.Block("box", size=(6, 0.5, 6), faces={"top": grass})
    with pytest.raises(ValueError):
        block.face("sideways")


def test_triangle_counts_follow_the_shape():
    assert at.Block().triangle_count() == 12
    assert at.Block("wedge").triangle_count() == 8
    assert at.Block("stairs", steps=8).triangle_count() > at.Block("stairs", steps=2).triangle_count()
    assert at.Block("cylinder", sides=24).triangle_count() > at.Block("cylinder", sides=6).triangle_count()
    assert at.Block("box", subtract=True).triangle_count() == 12, "the shape it cuts"


def test_blocks_round_trip_through_scene_files(tmp_path):
    block = at.Block(
        "stairs",
        size=(2, 1.5, 3),
        steps=5,
        collider=False,
        tile=2.0,
        faces={"top": at.BlockFace("wood.mat.ron", offset=(0.1, 0.2))},
    )
    scene = (
        at.Scene()
        .add(at.Entity("steps").add(at.Transform()).add(block))
        .add(at.Entity("door").add(at.Transform()).add(at.Block("box", size=(1, 2, 1), subtract=True)))
    )
    text = scene.to_ron()
    assert "block" in text and "Stairs" in text
    assert "vertices" not in text, "scene files keep the shape, not its triangles"
    path = tmp_path / "blockout.ron"
    scene.save(str(path))
    loaded = at.Scene.load(str(path))
    assert block_of(loaded.find("steps")) == block
    assert block_of(loaded.find("door")).subtract


def test_bodies_stand_on_blocks_and_rays_pass_through_cut_doors():
    wall = at.Entity("wall").add(at.Transform(position=(0, 1.5, 0))).add(at.Block(size=(4, 3, 0.5)))
    door = (
        at.Entity("door")
        .add(at.Transform(position=(0, 1, 0)))
        .add(at.Block(size=(1, 2, 1), subtract=True))
    )
    floor = at.Entity("floor").add(at.Transform(position=(0, -0.5, 6))).add(at.Block(size=(4, 1, 4)))
    ball = (
        at.Entity("ball")
        .add(at.Transform(position=(0, 4, 6)))
        .add(at.RigidBody.dynamic())
        .add(at.Collider3D.ball(0.5))
    )
    scene = at.Scene().add(wall).add(door).add(floor).add(ball)
    seen = {}

    def update(ctx):
        through = ctx.physics.raycast((0, 1, -5), (0, 0, 1), 4.5)
        beside = ctx.physics.raycast((1.5, 1, -5), (0, 0, 1), 10)
        seen["door"] = through
        seen["wall"] = beside[1][2] if beside else None  # (entity, point, normal, distance)
        seen["ball"] = ctx.scene["ball"].transform.position[1]

    game = at.Game(headless=True, fixed_delta=1 / 60)
    game.load_scene(scene)
    game.run(update, max_frames=120)
    assert seen["door"] is None, "the doorway is open"
    assert seen["wall"] == pytest.approx(-0.25, abs=0.01)
    assert seen["ball"] == pytest.approx(0.5, abs=0.05)


def test_an_empty_mesh_collider_is_the_entitys_own_mesh():
    scene = (
        at.Scene()
        .add(at.Entity("crate").add(at.Transform()).add(at.MeshRenderer.cube(2)).add(at.Collider3D.mesh("")))
        .add(
            at.Entity("ball")
            .add(at.Transform(position=(0, 3, 0)))
            .add(at.RigidBody.dynamic())
            .add(at.Collider3D.ball(0.5))
        )
    )
    seen = {}

    def update(ctx):
        seen["ball"] = ctx.scene["ball"].transform.position[1]

    game = at.Game(headless=True, fixed_delta=1 / 60)
    game.load_scene(scene)
    game.run(update, max_frames=120)
    assert seen["ball"] == pytest.approx(1.5, abs=0.05)
