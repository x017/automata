"""ctx.subtitles: what is spoken, shown as text (standard library only, like
script_api itself)."""

import pytest

from automata import script_api as api

TABLE = (
    "key,en,es,ja\n"
    "voice.greet,Welcome back.,Bienvenido de nuevo.,おかえりなさい。\n"
    "voice.locked,The door is locked.,La puerta está cerrada.,ドアは鍵がかかっている。\n"
)


class _Backend(api.Backend):
    def __init__(self, base):
        self.base = str(base)
        self.logs = []

    def base_dir(self):
        return self.base

    def language(self):
        return "en-US"

    def log(self, level, message):
        self.logs.append((level, message))


def _project(tmp_path, table=TABLE):
    (tmp_path / "lang").mkdir(exist_ok=True)
    (tmp_path / "lang" / "strings.csv").write_text(table, encoding="utf-8")
    return tmp_path


def _host(tmp_path):
    host = api.ScriptHost(_Backend(tmp_path), api.KeySource(),
                          save_dir=tmp_path / "save")
    return host


def _frame(host, frame=1, dt=1 / 60):
    out = host.frame([], delta=dt, elapsed=frame * dt, frame=frame, screen=(1280, 720))
    return out


def _texts(out):
    return [i["text"] for i in out.hud if i["k"] == "text"]


def _bands(out):
    return [i for i in out.hud if i["k"] == "rect" and i["c"][:3] == [0.0, 0.0, 0.0]]


def test_a_said_line_is_drawn_in_the_players_language(tmp_path):
    host = _host(_project(tmp_path))
    host.ctx.subtitles.say("voice.greet")
    assert _texts(_frame(host)) == ["Welcome back."]
    assert host.ctx.subtitles.showing == "Welcome back."
    # Text that is not a key is shown as written.
    host.ctx.subtitles.clear()
    host.ctx.subtitles.say("The door is locked.")
    assert _texts(_frame(host, 2)) == ["The door is locked."]
    # A language change mid-line changes the line, not the queue.
    host.ctx.subtitles.clear()
    host.ctx.subtitles.say("voice.greet")
    _frame(host, 3)
    host.ctx.settings.language = "ja"
    assert _texts(_frame(host, 4)) == ["おかえりなさい。"]


def test_a_line_stays_up_long_enough_to_read_and_lines_wait_their_turn(tmp_path):
    host = _host(_project(tmp_path))
    subs = host.ctx.subtitles
    # 14 characters at 15 a second, never less than a second and a half.
    assert api.subtitle_seconds("Welcome back.") == pytest.approx(1.5)
    assert api.subtitle_seconds("x" * 60) == pytest.approx(60 / 15 + 0.4)
    subs.say("Welcome back.")
    subs.say("voice.locked", speaker="Mara")
    assert subs.pending == 1
    assert subs.showing == "Welcome back."
    # Two and a half seconds of frames: the first line is gone, the second
    # up, with its speaker named.
    for frame in range(2, 152):
        out = _frame(host, frame)
    assert "Mara: The door is locked." in _texts(out)
    assert subs.pending == 0
    # And it goes by itself.
    for frame in range(152, 400):
        out = _frame(host, frame)
    assert subs.showing is None
    assert _texts(out) == []


def test_seconds_is_a_least_time_and_clear_takes_it_down(tmp_path):
    host = _host(_project(tmp_path))
    subs = host.ctx.subtitles
    subs.say("The door is locked.", seconds=0.1)
    # Never less than the time it takes to read it.
    assert subs._line[2] >= api.subtitle_seconds("The door is locked.")
    subs.say("x" * 200, seconds=30)
    assert subs._queue[0][2] == pytest.approx(30)
    subs.say("voice.greet")
    assert subs.pending == 2
    subs.clear()
    assert subs.showing is None and subs.pending == 0
    assert _texts(_frame(host)) == []
    with pytest.raises(ValueError):
        subs.say("")
    with pytest.raises(ValueError):
        subs.say("hello", seconds=-1)


def test_the_band_is_behind_it_and_the_size_follows_the_setting(tmp_path):
    host = _host(_project(tmp_path))
    host.ctx.subtitles.say("Welcome back.")
    out = _frame(host)
    text = next(i for i in out.hud if i["k"] == "text")
    band = _bands(out)
    assert len(band) == 1
    assert band[0]["c"][3] == pytest.approx(0.55)  # the default
    # The band covers the text: wider and taller than it, and centred.
    assert band[0]["w"] > text["size"]
    assert band[0]["h"] > text["size"]
    assert band[0]["x"] == pytest.approx(1280 / 2)
    # A player who needs bigger text gets it, and can drop the band.
    host.ctx.settings.subtitle_size = 2.0
    host.ctx.settings.subtitle_background = 0.0
    out = _frame(host, 2)
    bigger = next(i for i in out.hud if i["k"] == "text")
    assert bigger["size"] == pytest.approx(text["size"] * 2)
    assert _bands(out) == []
    # Both are remembered between runs.
    host.ctx.settings._flush()
    again = _host(tmp_path)
    assert again.ctx.settings.subtitle_size == pytest.approx(2.0)
    assert again.ctx.settings.subtitle_background == pytest.approx(0.0)


class _Playing:
    """A cutscene with a subtitle up."""

    def __init__(self, subtitle):
        self.subtitle = subtitle


def test_a_cutscenes_subtitle_is_the_subtitle_while_it_is_up(tmp_path):
    host = _host(_project(tmp_path))
    ctx = host.ctx

    def drawn(subs):
        ctx.hud._items = []
        subs._frame(0.0)
        items = [i["text"] for i in ctx.hud._items if i["k"] == "text"]
        ctx.hud._items = []
        return items

    up = api.Subtitles(ctx.hud, ctx.settings, ctx.tr, _Playing("voice.locked"))
    up.say("voice.greet")
    # The cutscene's own subtitle is the one on screen, so this stays quiet.
    assert drawn(up) == []
    none = api.Subtitles(ctx.hud, ctx.settings, ctx.tr, _Playing(None))
    none.say("voice.greet")
    assert drawn(none) == ["Welcome back."]
