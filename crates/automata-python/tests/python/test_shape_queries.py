"""Scripts' shape queries and Show Colliders (H1e): ``ctx.physics``'s
casts, overlaps and point tests through ``run_scene``, the arguments they
refuse, and ``ctx.physics.debug``. The answers themselves are held to
Oberon's Play by ``tests/script_conformance/shape_queries``."""

import automata as at
import pytest
from automata import script_api

PROBE = """
import math


def update(entity, ctx):
    p = ctx.physics
    a = entity.attributes
    crate = ctx.scene.find("Crate")
    # Entities stand for their position.
    a["at_crate"] = ",".join(e.name for e in p.overlap_sphere(crate, 0.1))
    a["not_me"] = ",".join(e.name for e in p.overlap_sphere(crate, 0.1, ignore=crate))
    hit = p.cast_sphere((0, 1, 5), 0.5, (0, 0, -1), 50, layers="World")
    a["world_only"] = hit.entity.name if hit else ""
    # Sizes are full sizes: a 2 m box from z = 5 meets the crate face (z = 0.5) after 3.5 m.
    hit = p.cast_box((0, 1, 5), (2, 2, 2), (0, 0, -1))
    a["box_dist"] = round(hit.distance, 2) if hit else -1.0
    errors = []
    for bad in (
        lambda: p.cast_sphere((0, 1, 5), -1, (0, 0, -1)),
        lambda: p.cast_sphere((0, 1, 5), float("nan"), (0, 0, -1)),
        lambda: p.cast_box((0, 1, 5), (1, 1, 1, 1), (0, 0, -1)),
        lambda: p.overlap_box((0, 1, 0), (1, -1, 1)),
        lambda: p.point((0, float("inf"), 0)),
        lambda: p.overlap_circle((0,), 1),
    ):
        try:
            bad()
            errors.append("none")
        except (TypeError, ValueError) as e:
            errors.append(type(e).__name__)
    a["errors"] = ",".join(errors)
    a["debug_before"] = p.debug
    p.debug = entity.state.setdefault("n", 0) % 2 == 0
    entity.state["n"] += 1
    a["debug_after"] = p.debug
"""


def test_script_shape_queries_through_run_scene(tmp_path):
    (tmp_path / "probe.py").write_text(PROBE)
    probe = at.Entity("Probe").add(at.Transform(position=(0, 1, 5)))
    probe.script = "probe.py"
    scene = (
        at.Scene()
        .add(at.Entity("Physics").add(at.PhysicsSettings(layers=["World"])))
        .add(probe)
        .add(
            at.Entity("Crate")
            .add(at.Transform(position=(0, 1, 0)))
            .add(at.Collider3D.cuboid(1, 1, 1))
        )
        .add(
            at.Entity("Wall")
            .add(at.Transform(position=(0, 1, -6)))
            .add(at.Collider3D.cuboid(4, 4, 1).layer("World"))
        )
    )
    scene.save(str(tmp_path / "level.ron"))
    seen = []

    def after(ctx):
        seen.append((dict(ctx.scene["Probe"].attributes), ctx.physics.debug))

    at.run_scene(str(tmp_path / "level.ron"), headless=True, max_frames=4, update=after)
    attrs, _ = seen[-1]
    assert attrs["at_crate"] == "Crate"
    assert attrs["not_me"] == ""
    assert attrs["world_only"] == "Wall"
    assert attrs["box_dist"] == pytest.approx(3.5, abs=1e-2)
    assert attrs["errors"] == "ValueError,ValueError,ValueError,ValueError,ValueError,ValueError"
    # Debug flips every frame; the engine sees each frame's choice.
    flags = [(a["debug_before"], a["debug_after"], engine) for a, engine in seen[1:]]
    for before, after_, engine in flags:
        assert before != after_
        assert engine == after_


def test_backend_without_physics_answers_nothing():
    """A driver without physics (the base Backend) answers every question
    with nothing, and remembers Show Colliders."""
    backend = script_api.Backend()
    assert backend.cast_shape("sphere", [1.0], (0, 0, 0), (0, 0, 0), (1, 0, 0), 5.0, None) is None
    assert backend.overlap("box", [1.0, 1.0, 1.0], (0, 0, 0), (0, 0, 0), None) == []
    assert backend.point((0, 0, 0), None) == []
    assert backend.physics_debug() is False
    backend.set_physics_debug(1)
    assert backend.physics_debug() is True
