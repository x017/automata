"""ctx.save and ctx.settings: the shared script API's save games and
player settings (standard library only, like the rest of script_api)."""

import json
import os
import pathlib
import struct

import pytest

from automata import script_api as api


class _Backend(api.Backend):
    def __init__(self, gfx="high", picture=False, scale=None):
        self.logs = []
        self.gfx = gfx
        self.picture = picture  # whether this driver draws a picture at all
        self.scale = scale  # the driver's render scale, when it keeps one

    def log(self, level, message):
        self.logs.append((level, message))

    def graphics(self):
        return self.gfx

    def render_scale(self):
        return self.scale

    def save_picture(self, path, size):
        """A driver that can draw writes the picture itself (tests: a solid
        one, the way a renderer would hand its readback over)."""
        if not self.picture:
            return False
        width, height = size
        pixels = bytes([40, 80, 120, 255]) * (width * height)
        api.write_png(path, pixels, size)
        return True


class _NoPicture(_Backend):
    """A driver that can't draw a frame at all (headless, tools)."""

    save_picture = None


def _host(tmp_path, save_dir="saves", source="", gfx="high", keys=None, scene=None,
          backend=None, scale=None):
    script = tmp_path / "s.py"
    script.write_text(source or "def update(entity, ctx):\n    pass\n")
    backend = backend if backend is not None else _Backend(gfx, scale=scale)
    keys = keys if keys is not None else api.KeySource()
    host = api.ScriptHost(backend, keys,
                          save_dir=None if save_dir is None else tmp_path / save_dir,
                          scene=scene)
    rec = {"id": 1, "name": "Player", "script": str(script), "p": [0, 0, 0], "r": [0, 0, 0],
           "s": [1, 1, 1], "attrs": {}}
    return host, keys, [rec]


def _frame(host, recs, n=1):
    out = None
    for i in range(n):
        out = host.frame(recs, delta=1 / 60, elapsed=i / 60, frame=i, screen=(800, 600))
        for w in out.writes:
            if "attrs" in w:
                recs[0]["attrs"] = dict(w["attrs"])
    return out


def test_save_round_trips_through_a_json_file(tmp_path):
    host, _, recs = _host(tmp_path, source=(
        "def start(entity, ctx):\n"
        "    ctx.save['coins'] = ctx.save.get('coins', 0) + 12\n"
        "    ctx.save['spawn'] = (1.0, 2.0, 3.0)\n"
    ))
    _frame(host, recs)
    path = tmp_path / "saves" / "saves" / "default.json"
    data = json.loads(path.read_text())
    assert data["format"] == 1
    assert data["data"] == {"coins": 12, "spawn": [1.0, 2.0, 3.0]}
    assert isinstance(data["saved_at"], float)
    # A second run (a new host) reads it back and adds to it.
    host2, _, recs2 = _host(tmp_path, source=(
        "def start(entity, ctx):\n"
        "    ctx.save['coins'] += 1\n"
    ))
    _frame(host2, recs2)
    assert host2.ctx.save["coins"] == 13
    assert host2.ctx.save["spawn"] == [1.0, 2.0, 3.0]  # tuples come back as lists
    assert json.loads(path.read_text())["data"]["coins"] == 13


def test_nothing_is_written_until_something_changes(tmp_path):
    host, _, recs = _host(tmp_path, source=(
        "def update(entity, ctx):\n"
        "    ctx.save.get('coins', 0)\n"
    ))
    _frame(host, recs, 3)
    assert not (tmp_path / "saves").exists()
    host.ctx.save["coins"] = 1
    _frame(host, recs)
    path = tmp_path / "saves" / "saves" / "default.json"
    first = path.stat().st_mtime_ns
    os.utime(path, ns=(first - 10**9, first - 10**9))
    host.ctx.save["coins"] = 1  # the same value: not rewritten
    _frame(host, recs)
    assert path.stat().st_mtime_ns == first - 10**9


def test_in_place_changes_to_lists_are_saved(tmp_path):
    host, _, recs = _host(tmp_path)
    host.ctx.save["items"] = ["sword"]
    _frame(host, recs)
    host.ctx.save["items"].append("shield")
    _frame(host, recs)
    data = json.loads((tmp_path / "saves" / "saves" / "default.json").read_text())
    assert data["data"]["items"] == ["sword", "shield"]


def test_slots_are_separate_files(tmp_path):
    host, _, recs = _host(tmp_path)
    save = host.ctx.save
    assert save.slot == "default"
    save["level"] = 1
    save.use(2)
    assert save.slot == "2"
    assert "level" not in save
    save["level"] = 5
    save.use("hard mode")
    save["level"] = 9
    _frame(host, recs)
    names = [s.name for s in save.slots()]
    assert names == ["2", "default", "hard mode"]
    assert all(s.keys == 1 and s.saved_at for s in save.slots())
    save.use("default")
    assert save["level"] == 1
    assert save.exists("2") and not save.exists("3")
    save.delete("2")
    assert [s.name for s in save.slots()] == ["default", "hard mode"]
    save.delete()  # the current slot: starts empty
    assert len(save) == 0 and not save.exists()
    assert save.path is not None and save.path.endswith(os.path.join("saves", "default.json"))


def test_bad_values_and_slot_names_explain_themselves(tmp_path):
    host, _, _ = _host(tmp_path)
    save = host.ctx.save
    with pytest.raises(TypeError, match="can't save object"):
        save["thing"] = object()
    with pytest.raises(TypeError, match="keys must be strings"):
        save["d"] = {1: "x"}
    with pytest.raises(ValueError, match="finite"):
        save["x"] = float("nan")
    with pytest.raises(ValueError, match="save slot"):
        save.use("../escape")
    save["coins"] = 3
    with pytest.raises(KeyError, match="did you mean 'coins'"):
        save["coin"]
    assert save.get("missing", 7) == 7


def test_a_broken_save_file_is_set_aside(tmp_path):
    folder = tmp_path / "saves" / "saves"
    folder.mkdir(parents=True)
    (folder / "default.json").write_text("{not json")
    host, _, _ = _host(tmp_path)
    assert len(host.ctx.save) == 0
    assert (folder / "default.json.broken").exists()
    assert host.backend.logs and host.backend.logs[0][0] == "warn"


def test_without_a_folder_saves_live_in_memory(tmp_path):
    host, _, recs = _host(tmp_path, save_dir=None)
    host.ctx.save["coins"] = 2
    host.ctx.settings.volume = 0.5
    _frame(host, recs)
    assert host.ctx.save["coins"] == 2 and host.ctx.save.path is None
    assert [s.name for s in host.ctx.save.slots()] == ["default"]
    assert not (tmp_path / "saves").exists()
    assert {p.name for p in tmp_path.iterdir()} <= {"s.py", "__pycache__"}


def test_write_failures_are_logged_once_not_raised(tmp_path):
    (tmp_path / "saves").write_text("a file where the folder should be")
    host, _, recs = _host(tmp_path)
    host.ctx.save["coins"] = 1
    _frame(host, recs, 3)
    warnings = [m for level, m in host.backend.logs if level == "warn"]
    assert len(warnings) == 1 and "couldn't save" in warnings[0]


def test_stop_writes_what_is_left(tmp_path):
    host, _, recs = _host(tmp_path, source=(
        "def stop(entity, ctx):\n"
        "    ctx.save['quit_cleanly'] = True\n"
    ))
    _frame(host, recs)
    host.stop()
    data = json.loads((tmp_path / "saves" / "saves" / "default.json").read_text())
    assert data["data"] == {"quit_cleanly": True}


# --- settings ---------------------------------------------------------------


def test_a_slot_carries_its_version_playtime_and_scene(tmp_path):
    host, _, recs = _host(tmp_path, scene="levels/dungeon.scene.ron")
    _frame(host, recs, 2)
    host.ctx.save["coins"] = 3
    _frame(host, recs)
    data = json.loads((tmp_path / "saves" / "saves" / "default.json").read_text())
    assert data["version"] == api._SAVE_VERSION
    assert data["scene"] == "levels/dungeon.scene.ron"
    assert data["playtime"] == pytest.approx(3 / 60, abs=1e-3)
    assert data["data"] == {"coins": 3}
    # A new run reads the time back rather than starting the clock over.
    host2, _, _ = _host(tmp_path, scene="levels/dungeon.scene.ron")
    assert host2.ctx.save.playtime == pytest.approx(3 / 60, abs=1e-3)


def test_a_slot_from_a_newer_build_is_refused(tmp_path):
    path = tmp_path / "saves" / "saves" / "default.json"
    path.parent.mkdir(parents=True)
    path.write_text(json.dumps({"format": 1, "version": api._SAVE_VERSION + 1,
                                "data": {"coins": 4}}))
    host, _, recs = _host(tmp_path)
    with pytest.raises(api.SaveError, match="update the game"):
        host.ctx.save["coins"]
    _frame(host, recs)
    # Left exactly as it was: a save we cannot read is never overwritten.
    assert json.loads(path.read_text())["version"] == api._SAVE_VERSION + 1


def test_a_slot_written_before_versions_existed_reads_as_version_one(tmp_path):
    path = tmp_path / "saves" / "saves" / "default.json"
    path.parent.mkdir(parents=True)
    path.write_text(json.dumps({"format": 1, "saved_at": 5.0, "data": {"coins": 4}}))
    host, _, recs = _host(tmp_path)
    assert host.ctx.save["coins"] == 4
    assert host.ctx.save.playtime == 0.0  # nothing kept a playtime then
    # Reading it leaves the file alone; the next real save carries a version.
    _frame(host, recs)
    assert "version" not in json.loads(path.read_text())
    host.ctx.save["coins"] = 5
    _frame(host, recs)
    data = json.loads(path.read_text())
    assert data["version"] == api._SAVE_VERSION and data["data"] == {"coins": 5}


def test_the_previous_save_is_kept_and_is_the_fallback(tmp_path):
    host, _, recs = _host(tmp_path)
    host.ctx.save["coins"] = 1
    _frame(host, recs)
    host.ctx.save["coins"] = 2
    _frame(host, recs)
    bak = tmp_path / "saves" / "saves" / "default.json.bak"
    assert json.loads(bak.read_text())["data"] == {"coins": 1}
    (tmp_path / "saves" / "saves" / "default.json").write_text("{ not json")
    host2, _, _ = _host(tmp_path)
    assert host2.ctx.save["coins"] == 1  # one save back, not nothing
    assert any("recovered" in message for _, message in host2.backend.logs)


def _coins_to_pennies(data):
    data["pennies"] = data.pop("coins", 0) * 100
    return data


def test_an_old_slot_is_migrated_and_rewritten_once(tmp_path):
    path = tmp_path / "saves" / "saves" / "default.json"
    path.parent.mkdir(parents=True)
    path.write_text(json.dumps({"format": 1, "version": 1, "playtime": 2.0,
                                "data": {"coins": 4}}))
    host, _, recs = _host(tmp_path)
    host.ctx.save.on_migrate(1)(_coins_to_pennies)
    host.ctx.save.version = 2
    assert host.ctx.save["pennies"] == 400
    _frame(host, recs)
    data = json.loads(path.read_text())
    assert data["version"] == 2 and data["data"] == {"pennies": 400}
    assert data["playtime"] >= 2.0  # the slot's time survives the migration
    moved = [m for _, m in host.backend.logs if "moved from version 1 to 2" in m]
    assert len(moved) == 1


def test_slots_report_playtime_and_scene(tmp_path):
    host, _, recs = _host(tmp_path, scene="levels/a.scene.ron")
    host.ctx.save["k"] = 1
    _frame(host, recs)
    slot = host.ctx.save.slots()[0]
    assert slot.scene == "levels/a.scene.ron"
    assert slot.playtime == pytest.approx(1 / 60, abs=1e-3)


def test_settings_from_a_newer_build_are_read_but_not_overwritten(tmp_path):
    path = tmp_path / "saves" / "settings.json"
    path.parent.mkdir(parents=True)
    path.write_text(json.dumps({"format": 1, "version": api._SAVE_VERSION + 1,
                                "values": {}, "volume": 0.25}))
    host, _, recs = _host(tmp_path)
    assert host.ctx.settings.volume == 0.25  # what it understands still applies
    host.ctx.settings.volume = 0.5
    _frame(host, recs)
    data = json.loads(path.read_text())
    assert data["version"] == api._SAVE_VERSION + 1 and data["volume"] == 0.25
    assert any("version" in message for _, message in host.backend.logs)


def _fixture(name):
    return pathlib.Path(__file__).parent / "fixtures" / "saves" / name


def test_a_game_declares_its_version_and_slots_are_written_at_it(tmp_path):
    host, _, recs = _host(tmp_path)
    host.ctx.save.version = 3
    host.ctx.save["k"] = 1
    _frame(host, recs)
    data = json.loads((tmp_path / "saves" / "saves" / "default.json").read_text())
    assert data["version"] == 3
    assert host.ctx.save.version == 3


def test_a_games_migrations_run_in_order_and_the_slot_is_written_once(tmp_path):
    path = tmp_path / "saves" / "saves" / "default.json"
    path.parent.mkdir(parents=True)
    path.write_text(json.dumps({"format": 1, "version": 1, "playtime": 1.0,
                                "data": {"coins": 4}}))
    host, _, recs = _host(tmp_path)
    save = host.ctx.save
    order = []

    @save.on_migrate(1)
    def from_v1(data):
        order.append(1)
        data["credits"] = data.pop("coins") * 100
        return data

    @save.on_migrate(2)
    def from_v2(data):
        order.append(2)
        data["credits"] += 1
        return data

    save.version = 3

    assert save["credits"] == 401
    _frame(host, recs)
    assert order == [1, 2]
    data = json.loads(path.read_text())
    assert data["version"] == 3 and data["data"] == {"credits": 401}
    moved = [m for _, m in host.backend.logs if "moved from version 1 to 3" in m]
    assert len(moved) == 1


def test_a_step_that_returns_something_else_says_so_and_keeps_the_file(tmp_path):
    path = tmp_path / "saves" / "saves" / "default.json"
    path.parent.mkdir(parents=True)
    path.write_text(json.dumps({"format": 1, "version": 1, "data": {"coins": 4}}))
    host, _, recs = _host(tmp_path)

    @host.ctx.save.on_migrate(1)
    def broken(data):
        return ["not", "a", "dict"]

    host.ctx.save.version = 2
    with pytest.raises(api.SaveError, match="not a dict"):
        host.ctx.save["coins"]
    assert json.loads(path.read_text())["version"] == 1  # untouched


def test_a_version_no_step_covers_is_refused_not_guessed(tmp_path):
    path = tmp_path / "saves" / "saves" / "default.json"
    path.parent.mkdir(parents=True)
    path.write_text(json.dumps({"format": 1, "version": 1, "data": {"coins": 4}}))
    host, _, recs = _host(tmp_path)
    host.ctx.save.version = 3  # neither 1 -> 2 nor 2 -> 3 is registered
    with pytest.raises(api.SaveError, match="no migration"):
        host.ctx.save["coins"]


def test_a_game_reading_down_a_newer_slot_is_refused(tmp_path):
    path = tmp_path / "saves" / "saves" / "default.json"
    path.parent.mkdir(parents=True)
    path.write_text(json.dumps({"format": 1, "version": 5, "data": {"coins": 4}}))
    host, _, _ = _host(tmp_path)
    host.ctx.save.version = 2
    with pytest.raises(api.SaveError, match="update the game"):
        host.ctx.save["coins"]


def test_the_envelopes_step_runs_before_the_games_and_only_once(tmp_path, monkeypatch):
    order = []

    def envelope_step(data):
        order.append("envelope")
        return data

    monkeypatch.setattr(api, "_SAVE_VERSION", 2)
    monkeypatch.setattr(api, "_SAVE_MIGRATIONS", {1: envelope_step})
    path = tmp_path / "saves" / "saves" / "default.json"
    path.parent.mkdir(parents=True)
    path.write_text(json.dumps({"format": 1, "version": 1, "data": {"coins": 4}}))
    host, _, recs = _host(tmp_path)

    @host.ctx.save.on_migrate(1)
    def game_step(data):
        order.append("game")
        data["credits"] = data.pop("coins")
        return data

    host.ctx.save.version = 2
    assert host.ctx.save["credits"] == 4
    # The envelope's own step is the engine's (fixed table), the payload's is
    # the game's, and neither runs twice.
    assert order == ["envelope", "game"]


def test_the_envelope_counts_its_own_versions_apart_from_the_games(tmp_path, monkeypatch):
    def envelope_step(data):
        data.setdefault("envelope", 0)
        return data

    monkeypatch.setattr(api, "_SAVE_VERSION", 2)
    monkeypatch.setattr(api, "_SAVE_MIGRATIONS", {1: envelope_step})
    path = tmp_path / "saves" / "saves" / "default.json"
    path.parent.mkdir(parents=True)
    # A game at version 5, saved before the engine's envelope reached 2: the
    # engine's step still has to run, though the number is already above it.
    path.write_text(json.dumps({"format": 1, "version": 5, "data": {"coins": 4}}))
    host, _, recs = _host(tmp_path)
    host.ctx.save.version = 5

    assert host.ctx.save["coins"] == 4
    _frame(host, recs)
    written = json.loads(path.read_text())
    assert written["engine"] == 2 and written["version"] == 5
    moved = [m for _, m in host.backend.logs if "envelope moved from version 1 to 2" in m]
    assert len(moved) == 1


def test_a_slot_from_a_newer_engine_build_is_refused(tmp_path):
    path = tmp_path / "saves" / "saves" / "default.json"
    path.parent.mkdir(parents=True)
    path.write_text(json.dumps({"format": 1, "engine": 9, "version": 1, "data": {}}))
    host, _, _ = _host(tmp_path)
    with pytest.raises(api.SaveError, match="newer build"):
        host.ctx.save["coins"]


def test_a_version_one_slot_migrates_to_the_checked_in_version_two_one(tmp_path):
    """The pair of real slots a migration has to carry: Coin Run's save before
    and after ``best`` became ``best_run`` (fixtures/saves/coin_run-v{1,2})."""
    saves = tmp_path / "saves" / "saves"
    saves.mkdir(parents=True)
    (saves / "default.json").write_text(_fixture("coin_run-v1.json").read_text())
    host, _, recs = _host(tmp_path)

    @host.ctx.save.on_migrate(1)
    def from_v1(data):
        data["best_run"] = data.pop("best", 0)
        return data

    host.ctx.save.version = 2
    assert host.ctx.save["best_run"] == 7

    _frame(host, recs)
    migrated = json.loads((saves / "default.json").read_text())
    expected = json.loads(_fixture("coin_run-v2.json").read_text())
    assert migrated["version"] == expected["version"] == 2
    assert migrated["data"] == expected["data"]
    # The playtime carries over the migration; the frame that rewrote the
    # slot adds its own delta on top of it.
    assert migrated["playtime"] >= expected["playtime"]


def test_an_at_game_gets_ctx_save_and_settings(tmp_path):
    import automata as at

    seen = {}

    class Game(at.Game):
        headless = True

        def on_start(self):
            self.save.version = 2

            @self.save.on_migrate(1)
            def from_v1(data):
                data["credits"] = data.pop("coins", 0) * 100
                return data

            self.settings.volume = 0.3

        def on_update(self, ctx):
            seen["credits"] = ctx.save.get("credits", 0)
            seen["volume"] = ctx.settings.volume
            ctx.save["runs"] = ctx.save.get("runs", 0) + 1
            ctx.quit()

    folder = tmp_path / "userdata"  # slots live in <save_dir>/saves
    slots = folder / "saves"
    slots.mkdir(parents=True)
    (slots / "default.json").write_text(json.dumps({"format": 1, "version": 1,
                                                    "data": {"coins": 2}}))
    Game(save_dir=str(folder)).run()
    assert seen == {"credits": 200, "volume": 0.3}
    data = json.loads((slots / "default.json").read_text())
    assert data["version"] == 2 and data["data"] == {"credits": 200, "runs": 1}
    assert json.loads((folder / "settings.json").read_text())["volume"] == 0.3


def test_the_engine_driver_pictures_frames_only_when_it_has_a_window():
    from automata import scripting

    class _Screen:
        def __init__(self, takes=True):
            self.pictures = []
            self.takes = takes

        def save_picture(self, path):
            if not self.takes:
                return False
            self.pictures.append(path)
            return True

    class _Ctx:
        def __init__(self, takes=True):
            self.screen = _Screen(takes)

    backend = scripting._EngineBackend(".")
    backend.ctx = _Ctx()
    # Headless: no frame is drawn, so the slot keeps no picture.
    assert backend.save_picture("/tmp/slot.png", api.THUMBNAIL_SIZE) is False
    assert backend.ctx.screen.pictures == []
    # Windowed: the request goes to the frame, which the runtime draws small.
    backend.pictures = True
    assert backend.save_picture("/tmp/slot.png", api.THUMBNAIL_SIZE) is True
    assert backend.ctx.screen.pictures == ["/tmp/slot.png"]
    # A screen that can't take one (the browser: no readback inside a frame)
    # answers False, so the slot keeps no picture rather than a broken one.
    backend.ctx = _Ctx(takes=False)
    assert backend.save_picture("/tmp/slot.png", api.THUMBNAIL_SIZE) is False
    assert backend.ctx.screen.pictures == []


def test_a_slot_written_with_a_frame_gets_a_picture_beside_it(tmp_path):
    host, _, recs = _host(tmp_path, backend=_Backend(picture=True))
    host.ctx.save["coins"] = 1
    _frame(host, recs)

    path = tmp_path / "saves" / "saves" / "default.png"
    blob = path.read_bytes()
    assert blob.startswith(b"\x89PNG\r\n\x1a\n")
    width, height = struct.unpack(">II", blob[16:24])
    assert (width, height) == api.THUMBNAIL_SIZE
    slot = host.ctx.save.slots()[0]
    assert slot.thumbnail == str(path)


def test_a_driver_without_a_frame_leaves_no_picture_and_clears_an_old_one(tmp_path):
    host, _, recs = _host(tmp_path, backend=_Backend(picture=True))
    host.ctx.save["coins"] = 1
    _frame(host, recs)
    picture = tmp_path / "saves" / "saves" / "default.png"
    assert picture.exists()

    # The same slot, saved by a headless run: the picture goes, the save stays.
    host2, _, recs2 = _host(tmp_path, backend=_NoPicture())
    host2.ctx.save["coins"] = 2
    _frame(host2, recs2)
    assert not picture.exists()
    assert host2.ctx.save.slots()[0].thumbnail is None
    assert json.loads((tmp_path / "saves" / "saves" / "default.json").read_text())[
        "data"] == {"coins": 2}


def test_deleting_a_slot_deletes_its_picture_too(tmp_path):
    host, _, recs = _host(tmp_path, backend=_Backend(picture=True))
    host.ctx.save.use(2)
    host.ctx.save["coins"] = 1
    _frame(host, recs)
    saves = tmp_path / "saves" / "saves"
    assert (saves / "2.json").exists() and (saves / "2.png").exists()

    host.ctx.save.delete(2)
    assert not (saves / "2.json").exists()
    assert not (saves / "2.png").exists()


class _BrokenPicture(_Backend):
    """A driver whose renderer gives up inside the save."""

    def save_picture(self, path, size):
        raise RuntimeError("no GPU today")


def test_a_picture_that_fails_costs_the_save_nothing(tmp_path):
    host, _, recs = _host(tmp_path, backend=_BrokenPicture())
    host.ctx.save["coins"] = 3
    _frame(host, recs)

    saves = tmp_path / "saves" / "saves"
    assert json.loads((saves / "default.json").read_text())["data"] == {"coins": 3}
    assert not (saves / "default.png").exists()
    warned = [m for level, m in host.backend.logs if level == "warn" and "picture" in m]
    assert len(warned) == 1 and "no GPU today" in warned[0]


def test_volume_and_graphics_apply_and_persist(tmp_path):
    host, _, recs = _host(tmp_path, gfx="medium")
    settings = host.ctx.settings
    assert settings.volume == 1.0
    assert settings.graphics == "medium"  # what the game runs at
    out = _frame(host, recs)
    assert out.settings is None  # nothing to apply
    settings.volume = 1.7  # clamped
    settings.graphics = "Low"
    out = _frame(host, recs)
    assert out.settings == {"volume": 1.0, "graphics": "low"}
    assert _frame(host, recs).settings is None  # applied once
    settings.volume = 0.25
    _frame(host, recs)
    data = json.loads((tmp_path / "saves" / "settings.json").read_text())
    assert data["volume"] == 0.25 and data["graphics"] == "low"
    # The next run applies the saved settings on its first frame.
    host2, _, recs2 = _host(tmp_path)
    out = _frame(host2, recs2)
    assert out.settings == {"volume": 0.25, "graphics": "low"}
    with pytest.raises(ValueError, match="did you mean 'ultra'"):
        host2.ctx.settings.graphics = "ultr"


def test_render_scale_is_clamped_applied_and_persisted(tmp_path):
    host, _, recs = _host(tmp_path, scale=0.75)
    settings = host.ctx.settings
    assert settings.render_scale == 0.75  # what the game runs at
    assert _frame(host, recs).settings is None  # nothing to apply
    settings.render_scale = 0.3  # clamped to the floor
    out = _frame(host, recs)
    assert out.settings == {"render_scale": 0.5}
    assert _frame(host, recs).settings is None  # applied once
    assert settings.render_scale == 0.5
    settings.render_scale = 0.9
    _frame(host, recs)
    data = json.loads((tmp_path / "saves" / "settings.json").read_text())
    assert data["render_scale"] == 0.9
    # The next run applies the saved scale on its first frame.
    host2, _, recs2 = _host(tmp_path)
    assert _frame(host2, recs2).settings == {"render_scale": 0.9}
    with pytest.raises(ValueError, match="render_scale is 0.5 to 1"):
        host2.ctx.settings.render_scale = float("nan")


def test_assigning_the_same_settings_every_frame_saves_once(tmp_path):
    # The immediate-mode pattern: settings.volume = ctx.ui.slider(...) each frame.
    host, _, recs = _host(tmp_path, source=(
        "def update(entity, ctx):\n"
        "    ctx.settings.volume = 0.5\n"
        "    ctx.settings.graphics = 'low'\n"
        "    ctx.settings['subtitles'] = True\n"
    ))
    assert _frame(host, recs).settings == {"volume": 0.5, "graphics": "low"}
    path = tmp_path / "saves" / "settings.json"
    assert json.loads(path.read_text())["values"] == {"subtitles": True}
    path.unlink()
    for _ in range(5):
        assert _frame(host, recs).settings is None
    assert not path.exists(), "nothing changed, so nothing was written"
    host.ctx.settings["subtitles"] = 1  # a different value, though == True
    _frame(host, recs)
    assert path.exists()


def test_settings_reset_goes_back_to_the_start(tmp_path):
    host, _, recs = _host(tmp_path, gfx="ultra")
    settings = host.ctx.settings
    settings.graphics = "low"
    settings.volume = 0.1
    settings["fov"] = 90
    _frame(host, recs)
    settings.reset()
    out = _frame(host, recs)
    assert out.settings == {"volume": 1.0, "graphics": "ultra"}
    assert "fov" not in settings and settings.volume == 1.0
    assert json.loads((tmp_path / "saves" / "settings.json").read_text())["values"] == {}


def test_custom_settings_are_shared_by_every_slot(tmp_path):
    host, _, recs = _host(tmp_path)
    host.ctx.settings["subtitles"] = True
    host.ctx.save.use(3)
    _frame(host, recs)
    host2, _, _ = _host(tmp_path)
    assert host2.ctx.settings["subtitles"] is True
    assert host2.ctx.settings.get("missing", 1) == 1


def test_bound_actions_work_with_input(tmp_path):
    host, keys, recs = _host(tmp_path)
    settings, inp = host.ctx.settings, host.ctx.input
    settings.bind("jump", "space", "w")
    settings.bind("fire", "mouse_left")
    assert settings.keys("jump") == ("space", "w")
    keys.update({"w"})
    assert inp.pressed("jump") and inp.just_pressed("jump")
    assert not inp.pressed("fire")
    keys.update(set(), buttons={"left"})
    assert inp.pressed("fire") and inp.just_pressed("fire")
    assert inp.just_released("jump")
    # Plain key names still work, and an unbound name is just a key.
    keys.update({"space"})
    assert inp.pressed("space") and inp.pressed("jump")
    assert inp.axis("jump", "fire") == -1.0


def test_rebinding_wins_over_defaults_and_persists(tmp_path):
    host, keys, recs = _host(tmp_path)
    settings = host.ctx.settings
    settings.bind("jump", "space")
    settings.rebind("jump", "k")
    keys.update({"space"})
    assert not host.ctx.input.pressed("jump")
    keys.update({"k"})
    assert host.ctx.input.pressed("jump")
    _frame(host, recs)
    host2, _, _ = _host(tmp_path)
    host2.ctx.settings.bind("jump", "space")  # the game's start() does this again
    assert host2.ctx.settings.keys("jump") == ("k",)
    assert host2.ctx.settings.bindings() == {"jump": ("k",)}
    host2.ctx.settings.reset_keys("jump")
    assert host2.ctx.settings.keys("jump") == ("space",)
    with pytest.raises(ValueError, match="did you mean 'space'"):
        host2.ctx.settings.rebind("jump", "spce")


def test_conflicts_names_the_keys_two_actions_share(tmp_path):
    backend = _Backend()
    host, _, _ = _host(tmp_path, backend=backend)
    settings = host.ctx.settings
    settings.bind("jump", "space", "w")
    settings.bind("crouch", "space")
    settings.bind("fire", "mouse_left")
    assert settings.conflicts() == {"space": ("crouch", "jump")}
    assert settings.conflicts("jump") == {"space": ("crouch", "jump")}
    assert settings.conflicts("crouch") == {"space": ("crouch", "jump")}
    assert settings.conflicts("fire") == {}
    assert [m for lvl, m in backend.logs if lvl == "warn"] == []  # defaults: the author's
    # A rebinding that steals a key says so, with the key and both actions.
    settings.rebind("crouch", "w")
    warnings = [m for lvl, m in backend.logs if lvl == "warn"]
    assert len(warnings) == 1 and warnings[0].startswith("crouch and jump both use 'w'"), warnings
    assert settings.conflicts() == {"w": ("crouch", "jump")}
    # A rebinding screen can look before it saves: "that's jump too".
    assert settings.conflicts("crouch") == {"w": ("crouch", "jump")}
    # Back to the defaults: the clash is the pair of defaults again.
    settings.reset_keys("crouch")
    assert settings.conflicts() == {"space": ("crouch", "jump")}


def test_any_just_pressed_finds_the_new_key(tmp_path):
    host, keys, _ = _host(tmp_path)
    inp = host.ctx.input
    keys.update(set())
    assert inp.any_just_pressed() is None
    keys.update({"k"})
    assert inp.any_just_pressed() == "k"
    keys.update({"k"})  # still held: not new
    assert inp.any_just_pressed() is None
    keys.update({"k"}, buttons={"right"})
    assert inp.any_just_pressed() == "mouse_right"
    assert set(api.KEY_NAMES) >= {"space", "arrow_up", "f12", "shift_left", "z", "0"}


def test_a_rebinding_screen_end_to_end(tmp_path):
    source = (
        "def start(entity, ctx):\n"
        "    ctx.settings.bind('jump', 'space')\n"
        "    entity.attributes['waiting'] = False\n"
        "def update(entity, ctx):\n"
        "    if entity.attributes['waiting']:\n"
        "        key = ctx.input.any_just_pressed()\n"
        "        if key and key != 'escape':\n"
        "            ctx.settings.rebind('jump', key)\n"
        "            entity.attributes['waiting'] = False\n"
        "        return\n"
        "    if ctx.input.just_pressed('f1'):\n"
        "        entity.attributes['waiting'] = True\n"
        "    if ctx.input.just_pressed('jump'):\n"
        "        ctx.save['jumps'] = ctx.save.get('jumps', 0) + 1\n"
    )
    host, keys, recs = _host(tmp_path, source=source)
    for held in [set(), {"space"}, set(), {"f1"}, set(), {"j"}, set(), {"space"}, set(), {"j"}]:
        keys.update(held)
        _frame(host, recs)
    assert host.ctx.settings.keys("jump") == ("j",)
    # Space jumped once before the rebind, J once after (the J that set
    # it doesn't jump: the screen returns while waiting).
    assert host.ctx.save["jumps"] == 2


def test_user_data_dir_follows_the_platform(monkeypatch, tmp_path):
    monkeypatch.delenv("AUTOMATA_SAVE_DIR", raising=False)
    monkeypatch.delenv("ANDROID_PRIVATE", raising=False)
    monkeypatch.setattr(api.sys, "platform", "linux")
    monkeypatch.setenv("XDG_DATA_HOME", str(tmp_path / "xdg"))
    assert api.user_data_dir("Coin Run") == str(tmp_path / "xdg" / "Coin Run")
    monkeypatch.setenv("XDG_DATA_HOME", "relative/ignored")
    assert api.user_data_dir("a/b:c") == os.path.join(
        os.path.expanduser("~"), ".local", "share", "abc")
    monkeypatch.setattr(api.sys, "platform", "win32")
    monkeypatch.setenv("APPDATA", str(tmp_path / "roaming"))
    assert api.user_data_dir("Coin Run") == str(tmp_path / "roaming" / "Coin Run")
    monkeypatch.setattr(api.sys, "platform", "darwin")
    assert api.user_data_dir("..") == os.path.join(
        os.path.expanduser("~"), "Library", "Application Support", "AUTOMATA game")
    monkeypatch.setattr(api.sys, "platform", "emscripten")  # the browser
    assert api.user_data_dir("Coin Run") == os.path.join(api.WEB_DATA_DIR, "Coin Run")
    monkeypatch.setenv("AUTOMATA_SAVE_DIR", str(tmp_path / "override"))
    assert api.user_data_dir("Coin Run") == str(tmp_path / "override")
    assert api.dev_save_dir("/anything") == str(tmp_path / "override")
    monkeypatch.delenv("AUTOMATA_SAVE_DIR")
    assert api.dev_save_dir(str(tmp_path)) == str(tmp_path / ".oberon" / "save")


# --- the engine (run_scene) -------------------------------------------------


def _engine_scene(tmp_path, source):
    at = pytest.importorskip("automata")
    (tmp_path / "game.py").write_text(source)
    player = at.Entity("Player").add(at.Transform())
    player.script = "game.py"
    at.Scene().add(player).save(str(tmp_path / "level.ron"))
    return at, str(tmp_path / "level.ron")


def test_run_scene_saves_and_applies_settings(tmp_path):
    at, level = _engine_scene(tmp_path, (
        "def start(entity, ctx):\n"
        "    ctx.save['runs'] = ctx.save.get('runs', 0) + 1\n"
        "    if ctx.save['runs'] == 1:\n"
        "        ctx.settings.graphics = 'low'\n"
        "        ctx.settings.volume = 0.5\n"
        "def update(entity, ctx):\n"
        "    entity.attributes['gfx'] = ctx.raw.screen.graphics\n"
        "    entity.attributes['runs'] = ctx.save['runs']\n"
    ))
    saves = tmp_path / "data"
    seen = {}

    def after(ctx):
        seen.update(dict(ctx.scene["Player"].attributes))

    at.run_scene(level, headless=True, max_frames=4, update=after, save_dir=str(saves))
    assert seen == {"gfx": "low", "runs": 1}
    assert json.loads((saves / "settings.json").read_text())["graphics"] == "low"
    # The second run starts at the saved graphics preset.
    seen.clear()
    at.run_scene(level, headless=True, max_frames=4, update=after, save_dir=str(saves))
    assert seen == {"gfx": "low", "runs": 2}


def test_headless_run_scene_keeps_nothing_by_default(tmp_path):
    at, level = _engine_scene(tmp_path, (
        "def start(entity, ctx):\n"
        "    ctx.save['x'] = 1\n"
        "    entity.attributes['path'] = str(ctx.save.path)\n"
    ))
    seen = {}
    at.run_scene(level, headless=True, max_frames=2,
                 update=lambda ctx: seen.update(dict(ctx.scene["Player"].attributes)))
    assert seen["path"] == "None"
    assert not (tmp_path / ".oberon").exists()


def test_the_player_saves_into_the_user_data_folder(tmp_path, monkeypatch):
    at, level = _engine_scene(tmp_path, (
        "def start(entity, ctx):\n"
        "    ctx.save['coins'] = 12\n"
    ))
    (tmp_path / "game.json").write_text(json.dumps(
        {"name": "Save Test", "start_scene": "level.ron", "resolution": [320, 240]}))
    data = tmp_path / "xdg"
    monkeypatch.delenv("AUTOMATA_SAVE_DIR", raising=False)
    monkeypatch.setenv("XDG_DATA_HOME", str(data))
    monkeypatch.setenv("APPDATA", str(data))
    monkeypatch.setattr(api.sys, "platform", "linux")
    monkeypatch.chdir(tmp_path)
    monkeypatch.setattr(api.sys, "path", list(api.sys.path))
    from automata import player

    player.main([str(tmp_path), "--headless", "--frames", "2"])
    saved = json.loads((data / "Save Test" / "saves" / "default.json").read_text())
    assert saved["data"] == {"coins": 12}


def test_store_hooks_hear_every_write_and_removal(tmp_path, monkeypatch):
    """The web player copies saves to IndexedDB when it hears of them."""
    heard = []
    monkeypatch.setattr(api, "store_hooks", [heard.append, lambda p: 1 / 0])
    store = api._Store(str(tmp_path), lambda *a: None)
    store.write("settings.json", {"graphics": "low"})
    store.write("saves/a.json", {"x": 1})
    store.remove("saves/a.json")
    store.remove("saves/missing.json")
    path = str(tmp_path / "settings.json")
    assert heard == [path, str(tmp_path / "saves" / "a.json"), str(tmp_path / "saves" / "a.json")]
    assert json.loads((tmp_path / "settings.json").read_text()) == {"graphics": "low"}
