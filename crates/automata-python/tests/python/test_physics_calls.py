"""ctx.physics' engine-style calls in behaviour scripts.

Whether Play and run_scene give the same answers is checked by the script
conformance scenario ``tests/script_conformance/physics_bodies``; this
file checks what only run_scene can show in a few lines.
"""

import automata as at


RAYS = """
def update(entity, ctx):
    s = entity.state
    n = s.get("n", 0)
    s["n"] = n + 1
    seen = entity.attributes.get("seen", "")
    if n == 0:
        s["key"] = ctx.physics.cast_ray((0, 20, 0), (0, -1, 0), 40.0)
        hit = ctx.physics.ray_result(s["key"])
        entity.attributes["seen"] = seen + ("-" if hit is None else hit.entity.name) + ";"
    elif n in (1, 2):
        hit = ctx.physics.ray_result(s["key"])
        entity.attributes["seen"] = seen + ("-" if hit is None else hit.entity.name) + ";"
"""


def test_ray_results_come_a_frame_later_and_last_one_frame(tmp_path):
    (tmp_path / "rays.py").write_text(RAYS)
    probe = at.Entity("Probe").add(at.Transform())
    probe.script = "rays.py"
    floor = at.Entity("Floor").add(at.Transform()).add(at.Collider3D.cuboid(10, 1, 10))
    at.Scene().add(floor).add(probe).save(str(tmp_path / "level.ron"))
    got = {}

    def watch(ctx):
        got.update(dict(ctx.scene["Probe"].attributes.items()))

    at.run_scene(str(tmp_path / "level.ron"), headless=True, max_frames=5, update=watch)
    # Not yet; next frame the hit (unpackable like the engine's tuple);
    # then it's gone.
    assert got["seen"] == "-;Floor;-;", got
