"""Big worlds streamed in cells: world files, the World Streamer, far
stand-ins, and ``ctx.world`` (status, focus, and memory kept in saves)."""

import time

import pytest

import automata as at
from automata import script_api as api

CELL = 32.0
CELLS = 6


def _write_world(tmp_path):
    """A strip of cells, each with a sloping terrain and a crate."""
    world = at.WorldFile(cell_size=CELL, cells=[(x, 0) for x in range(CELLS)])
    world.save(str(tmp_path / "land.world.ron"))
    (tmp_path / "land").mkdir(exist_ok=True)
    for x in range(CELLS):
        cx, cz = world.cell_centre((x, 0))[0], world.cell_centre((x, 0))[2]
        ground = at.Entity(f"Ground {x}").add(at.Transform(position=(cx, 0.0, cz)))
        lift = 1.5 * x
        ground.add(at.Terrain(size=CELL, resolution=17).shape(lambda u, v, lift=lift: lift + 0.05 * u))
        crate = at.Entity(f"Crate {x}").add(at.Transform(position=(cx, 3.0, cz)))
        crate.add(at.MeshRenderer.cube(size=4.0))
        crate.attributes["opened"] = False
        cell = at.Scene().add(ground).add(crate)
        cell.save(str(tmp_path / world.cell_scene("land.world.ron", (x, 0))))
    return world


def test_world_files_and_the_streamer_round_trip(tmp_path):
    world = _write_world(tmp_path)
    back = at.WorldFile.load(str(tmp_path / "land.world.ron"))
    assert back.cell_size == CELL and back.cells == [(x, 0) for x in range(CELLS)]
    # Load 1.25 cells out by default, unload half a cell further.
    assert back.load_distance == pytest.approx(40.0)
    assert back.unload_distance == pytest.approx(56.0)
    assert world.cell_scene("land.world.ron", (2, -1)) == "land/2_-1.cell.ron"
    assert world.far_mesh("worlds/land.world.ron", (0, 3)) == "worlds/land/0_3.far.obj"
    assert world.cell_at((40.0, 0.0, -1.0)) == (1, -1)
    assert world.cell_bounds((1, 0)) == ((32.0, 0.0), (64.0, 32.0))
    with pytest.raises(ValueError):
        at.WorldFile(cell_size=-1.0)
    with pytest.raises(ValueError):
        at.WorldFile(cells=[(0, 0), (0, 0)])

    streamer = at.WorldStreamer("land.world.ron", focus="Hero")
    assert (streamer.file, streamer.focus) == ("land.world.ron", "Hero")
    scene = at.Scene().add(at.Entity("World").add(streamer))
    scene.save(str(tmp_path / "main.ron"))
    text = (tmp_path / "main.ron").read_text()
    assert "world_streamer" in text and "land.world.ron" in text
    again = at.Scene.load(str(tmp_path / "main.ron"))
    assert streamer in again.find("World").components()
    with pytest.raises(ValueError):
        at.WorldStreamer("")


def test_bake_world_writes_stand_ins_and_skips_fresh_ones(tmp_path):
    _write_world(tmp_path)
    report = at.bake_world(str(tmp_path / "land.world.ron"))
    assert report["problems"] == []
    assert len(report["written"]) == CELLS
    obj = (tmp_path / "land" / "0_0.far.obj").read_text()
    assert obj.startswith("# Far stand-in") and "\nf " in obj
    assert (tmp_path / "land" / "0_0.far.mtl").is_file()
    again = at.bake_world(str(tmp_path / "land.world.ron"))
    assert again["written"] == [] and again["up_to_date"] == CELLS
    forced = at.bake_world(str(tmp_path / "land.world.ron"), force=True)
    assert len(forced["written"]) == CELLS


class FakeBackend(api.Backend):
    """Plays the engine: hands out a world state and keeps the requests."""

    def __init__(self):
        self.state = None
        self.requests = []

    def error(self, report):
        raise AssertionError(report["traceback"])

    def log(self, level, message):
        pass

    def world_state(self):
        return self.state

    def world_request(self, op):
        self.requests.append(op)


KEEPER = """
def update(entity, ctx):
    w = ctx.world
    entity.state["seen"] = (w.active, w.file, w.loaded, w.ready, w.cell_at((70, 0, 5)))
    if ctx.time.frame == 1:
        w.save()
        w.save("slot2")
        w.focus_on(entity)
        w.focus_on((1, 2, 3))
        w.focus_on(None)
    if ctx.time.frame == 3:
        entity.state["loaded"] = w.load()
        entity.state["none"] = w.load("nothing")
        w.forget()
"""


def test_scripts_see_the_world_and_keep_its_memory_in_the_save(tmp_path):
    script = tmp_path / "keeper.py"
    script.write_text(KEEPER)
    back = FakeBackend()
    host = api.ScriptHost(back, api.KeySource(), save_dir=tmp_path / "saves")
    rec = {"id": 7, "name": "Keeper", "script": str(script)}
    host.frame([rec], delta=1 / 60, frame=1)
    keeper = host.entities[7]
    assert keeper.state["seen"] == (False, "", [], False, (0, 0))
    assert back.requests == [["save"], ["save"], ["focus", 7], ["focus", [1.0, 2.0, 3.0]],
                             ["focus", None]]
    assert "world" not in host.ctx.save, "the memory comes next frame"
    # The engine answers with the memory (and the world's state).
    back.state = {"file": "land.world.ron", "cell": 32.0, "loaded": [[0, 0], [1, 0]],
                  "new": [[1, 0]], "gone": [], "ready": True, "pending": 0, "stand": 4,
                  "focus": [16.0, 0.0, 16.0], "mem": {"land.world.ron": "(world: ...)"}}
    host.frame([rec], delta=1 / 60, frame=2)
    assert keeper.state["seen"] == (True, "land.world.ron", [(0, 0), (1, 0)], True, (2, 0))
    assert host.ctx.save["world"] == {"land.world.ron": "(world: ...)"}
    assert host.ctx.save["slot2"] == host.ctx.save["world"]
    w = host.ctx.world
    assert w.just_loaded == [(1, 0)] and w.stand_ins == 4 and w.focus == (16.0, 0.0, 16.0)
    assert w.is_loaded((1, 0)) and not w.is_loaded((5, 0))
    assert "2 cells" in repr(w)
    # A later frame without a save request leaves the slot alone.
    back.state = dict(back.state, mem={"land.world.ron": "other"})
    back.requests = []
    host.frame([rec], delta=1 / 60, frame=3)
    assert host.ctx.save["world"] == {"land.world.ron": "(world: ...)"}
    assert keeper.state["loaded"] is True and keeper.state["none"] is False
    assert back.requests == [["load", {"land.world.ron": "(world: ...)"}], ["forget"]]


def test_the_default_backend_says_streaming_needs_the_engine():
    host = api.ScriptHost(api.Backend(), api.KeySource())
    assert not host.ctx.world.active and host.ctx.world.loaded == []
    with pytest.raises(RuntimeError, match="engine"):
        host.ctx.world.forget()


WALKER = """
def update(entity, ctx):
    # One step a frame, but only once the cells around are in.
    if ctx.world.ready and entity.state.get("dir", 1) != 0:
        p = entity.transform.position
        x = p[0] + 4.0 * entity.state.get("dir", 1)
        if x > 180:
            entity.state["dir"] = -1
        if entity.state.get("dir", 1) < 0 and x < 16:
            x, entity.state["dir"] = 16.0, 0
        entity.transform.position = (x, p[1], p[2])
    entity.attributes["x"] = entity.transform.position[0]
    entity.attributes["dir"] = entity.state.get("dir", 1)
"""

OPENER = """
def update(entity, ctx):
    if ctx.time.frame == 1 and ctx.save.get("world") is not None:
        entity.attributes["restored"] = ctx.world.load()
    crate = ctx.scene.find("Crate 0")
    if crate is not None and not ctx.save.get("world") and ctx.world.ready:
        crate.despawn()
        entity.attributes["destroyed"] = True
    if entity.attributes.get("destroyed") and not entity.attributes.get("saved"):
        if ctx.scene.find("Crate 0") is None:
            ctx.world.save()
            entity.attributes["saved"] = True
"""


def _main_scene(tmp_path):
    (tmp_path / "walker.py").write_text(WALKER)
    (tmp_path / "opener.py").write_text(OPENER)
    walker = at.Entity("Walker").add(at.Transform(position=(16.0, 0.0, 16.0)))
    walker.script = "walker.py"
    opener = at.Entity("Opener").add(at.Transform())
    opener.script = "opener.py"
    world = at.Entity("World").add(at.WorldStreamer("land.world.ron", focus="Walker"))
    at.Scene().add(world).add(walker).add(opener).save(str(tmp_path / "main.ron"))
    return str(tmp_path / "main.ron")


def test_run_scene_streams_cells_around_the_walker_and_remembers(tmp_path):
    _write_world(tmp_path)
    at.bake_world(str(tmp_path / "land.world.ron"))
    level = _main_scene(tmp_path)
    at.set_asset_root(str(tmp_path))
    seen = []

    def after(ctx):
        names = set(ctx.scene.names())
        w = ctx.world
        # Headless frames don't wait for the clock; give the loading thread
        # some real time, or a busy machine sees the walker outrun it.
        time.sleep(0.002 if w.ready else 0.02)
        seen.append((w.loaded, w.ready, "Crate 0" in names, ctx.scene["Walker"].attributes.get("dir"),
                     w.stand_ins))

    saves = tmp_path / "saves"
    at.run_scene(level, headless=True, fixed_delta=1 / 60, max_frames=400, update=after,
                 save_dir=str(saves))
    loaded_ever = {c for s in seen for c in s[0]}
    assert loaded_ever == {(x, 0) for x in range(CELLS)}, "every cell came in on the way"
    # Never everything at once: cells unload behind the walker.
    assert max(len(s[0]) for s in seen) <= 4
    assert seen[-1][3] == 0, "walked there and back"
    assert (0, 0) in seen[-1][0] and (1, 0) in seen[-1][0] and (5, 0) not in seen[-1][0]
    assert not seen[-1][2], "the destroyed crate stays destroyed after the round trip"
    assert any(s[4] > 0 for s in seen), "far cells showed stand-ins"

    # A new run with the same save: the crate is still gone.
    seen.clear()
    at.run_scene(level, headless=True, fixed_delta=1 / 60, max_frames=30, update=after,
                 save_dir=str(saves))
    assert seen[-1][1], "the cells around came in"
    assert not seen[-1][2], "the save kept the crate destroyed"
