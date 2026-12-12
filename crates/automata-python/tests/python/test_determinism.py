"""Deterministic physics and snapshots from Python (H3a): the built-in
cross-platform check, the step counter and fingerprint scripts read
(``ctx.physics.step``, ``hash()``), and ``snapshot()`` / ``restore()``
rewinding both worlds so the run steps on bit for bit. What scripts see is
held to Oberon's Play by ``tests/script_conformance/snapshots``."""

import os

import automata as at
import pytest

EXPECTED = os.path.join(
    os.path.dirname(__file__), "..", "..", "..", "..", "tests", "determinism", "expected.txt"
)


def _expected_hash():
    with open(EXPECTED, encoding="utf-8") as f:
        return next(line.strip() for line in f if line.strip() and not line.startswith("#"))


def test_the_check_matches_the_committed_hash():
    # Every platform must print this; CI compares them.
    assert at.determinism_check() == _expected_hash()
    short = at.determinism_check(30)
    assert short == at.determinism_check(30) and short != _expected_hash()
    assert len(short) == 16 and int(short, 16) >= 0


def _scene():
    return (
        at.Scene()
        .add(at.Entity("Floor").add(at.Transform(position=(0, -0.5, 0)))
             .add(at.Collider3D.cuboid(40, 1, 40)))
        .add(at.Entity("Ball").add(at.Transform(position=(0, 6, 0)))
             .add(at.RigidBody.dynamic()).add(at.Collider3D.ball(0.5)))
        .add(at.Entity("Crate").add(at.Transform(position=(0.3, 9, 0.2)))
             .add(at.RigidBody.dynamic()).add(at.Collider3D.cuboid(1, 1, 1)))
        .add(at.Entity("Floor2D").add(at.Transform(position=(50, -0.5, 0)))
             .add(at.Collider2D.cuboid(20, 1)))
        .add(at.Entity("Box2D").add(at.Transform(position=(50, 5, 0)))
             .add(at.RigidBody.dynamic()).add(at.Collider2D.cuboid(1, 1)))
    )


def _run(frames, update):
    g = at.Game(headless=True, fixed_delta=1 / 60)
    g.load_scene(_scene())
    g.update(update)
    g.run(max_frames=frames)


def test_the_same_run_gives_the_same_hashes():
    runs = []
    for _ in range(2):
        seen = []
        _run(60, lambda ctx: seen.append((ctx.physics.step, ctx.physics.hash())))
        runs.append(seen)
    assert runs[0] == runs[1]
    steps = [s for s, _ in runs[0]]
    assert steps == sorted(steps) and steps[-1] > steps[0]
    assert len({h for _, h in runs[0]}) > 30  # the bodies move


def test_restore_rewinds_and_the_world_steps_on_bit_for_bit():
    state = {}
    first, second = {}, {}

    def update(ctx):
        p = ctx.physics
        n = state["n"] = state.get("n", 0) + 1
        ball = ctx.scene["Ball"]
        (second if "restored" in state else first)[p.step] = (p.hash(), ball.transform.position)
        if n == 10:
            snap = state["snap"] = p.snapshot()
            assert snap.step is None and repr(snap) == "PhysicsSnapshot(step=None)"
            state["at"] = p.step
        elif n == 11:
            assert state["snap"].step == state["at"]
            assert repr(state["snap"]) == f"PhysicsSnapshot(step={state['at']})"
        elif n == 50:
            state["before"] = p.step
            p.restore(state["snap"])
            state["restored"] = True
        elif n == 51:
            # Back where the snapshot was taken, one step on.
            assert p.step == state["at"] + 1 < state["before"]

    _run(70, update)
    assert "restored" in state
    replayed = [s for s in second if s in first]
    assert len(replayed) >= 15
    for s in replayed:
        assert second[s] == first[s], s


def test_changes_made_with_a_restore_land_on_the_restored_world():
    state = {}

    def update(ctx):
        p = ctx.physics
        n = state["n"] = state.get("n", 0) + 1
        ball = ctx.scene["Ball"]
        if n == 5:
            state["snap"] = p.snapshot()
            state["y"] = ball.transform.position[1]
        elif n == 40:
            p.restore(state["snap"])
            p.set_velocity(ball, (0, 20, 0))
        elif n == 41:
            state["after"] = (ball.transform.position[1], p.velocity(ball)[1])

    _run(45, update)
    y, vy = state["after"]
    # Restored to where it was at frame 5 and launched upward from there.
    assert y > state["y"] and vy > 15


def test_restore_takes_only_snapshots():
    def update(ctx):
        with pytest.raises(TypeError):
            ctx.physics.restore("snapshot")
        ctx.quit()

    _run(3, update)
