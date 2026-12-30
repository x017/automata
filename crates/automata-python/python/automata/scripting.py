"""Run an Oberon scene with its behaviour scripts attached.

Oberon lets you attach a Python script to any entity (Inspector → Script).
In the editor's Play mode those scripts run in a bridged Python process;
`run_scene` runs the very same files inside the real engine:

    import automata as at
    at.run_scene("level.ron")

Both run the scripts through one implementation of `entity` and `ctx`,
`automata.script_api`, so a script behaves the same in the editor and in
the game. This module is the engine's driver for it: it turns the engine's
frame context into per-entity records, runs the scripts, and applies what
they changed. Like in Oberon, writes are visible to later scripts in the
same frame and reach the simulation after every script has run.

Under `run_scene`, `ctx` also has the engine's extras: `ctx.events`,
`ctx.resources`, `ctx.quit()`, `ctx.raw` (the engine's frame context) and
the full `ctx.physics` / `ctx.audio` / `ctx.scene` APIs, which accept
script entities wherever they take an entity.
"""

import json
import os
import sys
import time
from typing import Any, Callable, Dict, List, Optional

from . import _core
from . import script_api as api
from .script_api import Hit

__all__ = [
    "Hit",
    "ScriptCamera",
    "ScriptContext",
    "ScriptEntity",
    "SceneScripts",
    "load_script",
    "run_scene",
    "script_error",
]

#: The script-facing classes, under their historical names.
ScriptEntity = api.Entity
ScriptContext = api.Context
ScriptCamera = api.Camera

#: Imports a behaviour script file as a fresh module.
load_script = api.load_module


def _unwrap(value: Any) -> Any:
    """Script entities → engine views (for the engine's own APIs)."""
    if isinstance(value, api.Entity):
        view = value.view
        return view if view is not None else value.id
    return value


def _unwrapping(attr: Any) -> Any:
    if not callable(attr):
        return attr

    def call(*args: Any, **kwargs: Any) -> Any:
        return attr(*(_unwrap(a) for a in args), **{k: _unwrap(v) for k, v in kwargs.items()})

    return call


#: The engine's gamepad button names as the shared API's ``pad_*`` keys.
_PAD_BUTTONS = {
    "south": "pad_south", "east": "pad_east", "west": "pad_west", "north": "pad_north",
    "dpad_up": "pad_up", "dpad_down": "pad_down", "dpad_left": "pad_left",
    "dpad_right": "pad_right", "start": "pad_start", "select": "pad_select",
    "left_trigger": "pad_lb", "right_trigger": "pad_rb", "left_trigger2": "pad_lt",
    "right_trigger2": "pad_rt", "left_thumb": "pad_l3", "right_thumb": "pad_r3",
}


def _pad_keys(gamepads: Any) -> frozenset[str]:
    """The ``pad_*`` keys held on any connected gamepad (the left stick
    past halfway counts as the d-pad)."""
    if gamepads is None:
        return frozenset()
    held = set()
    for pid in gamepads.ids():
        pad = gamepads.get(pid)
        if pad is None:
            continue
        for button, key in _PAD_BUTTONS.items():
            if pad.pressed(button):
                held.add(key)
        x, y = pad.left_stick()
        if x < -0.5:
            held.add("pad_left")
        elif x > 0.5:
            held.add("pad_right")
        if y > 0.5:
            held.add("pad_up")
        elif y < -0.5:
            held.add("pad_down")
    return frozenset(held)


def _ik_target(target: Any) -> Any:
    """An IK target from the script API: None, a name, or a point."""
    return tuple(target) if isinstance(target, (list, tuple)) else target


def _graph_cmd(anim: Any, cmd: list) -> None:
    """Applies one animation graph request from the script API (which
    already checked it) to an engine ``AnimationRef``."""
    try:
        if cmd[0] == "set":
            anim.set(cmd[1], cmd[2])
        elif cmd[0] == "trigger":
            anim.trigger(cmd[1])
        elif cmd[0] == "reset_trigger":
            anim.reset_trigger(cmd[1])
        elif cmd[0] == "layer_weight":
            anim.set_layer_weight(cmd[1], cmd[2])
        elif cmd[0] == "play_state":
            anim.play_state(cmd[2], cmd[1] or None, cmd[3])
    except (KeyError, TypeError, ValueError, RuntimeError):
        pass  # the script already heard about it


class _EngineKeys:
    """The engine's input, as the shared API's key source."""

    def __init__(self) -> None:
        self.raw: Any = None
        self._screen: Any = None

    def begin(self, ctx: Any) -> None:
        self.raw = ctx.input
        self._screen = ctx.screen
        self._pad_prev, self._pads = self._pads, _pad_keys(getattr(ctx.input, "gamepads", None))

    _pads: frozenset[str] = frozenset()
    _pad_prev: frozenset[str] = frozenset()

    def key_down(self, k: str) -> bool:
        if k.startswith("pad_"):
            return k in self._pads
        return bool(self.raw.pressed(k))

    def key_pressed(self, k: str) -> bool:
        if k.startswith("pad_"):
            return k in self._pads and k not in self._pad_prev
        return bool(self.raw.just_pressed(k))

    def key_released(self, k: str) -> bool:
        if k.startswith("pad_"):
            return k in self._pad_prev and k not in self._pads
        return bool(self.raw.just_released(k))

    def button_down(self, b: str) -> bool:
        return bool(self.raw.mouse_pressed(b))

    def button_pressed(self, b: str) -> bool:
        return bool(self.raw.mouse_just_pressed(b))

    def button_released(self, b: str) -> bool:
        return bool(self.raw.mouse_just_released(b))

    def mouse_delta(self) -> Any:
        return self.raw.mouse_delta

    def mouse_locked(self) -> bool:
        return bool(self._screen.cursor_locked)

    def mouse_position(self) -> Any:
        # A captured cursor has no position worth clicking with.
        if self._screen.cursor_locked:
            return None
        return self.raw.cursor

    def touches(self) -> Any:
        return [(t.finger, *t.position, *t.start, t.just_started, t.just_ended, t.primary)
                for t in self.raw.touches]

    def gamepad_names(self) -> list[str]:
        pads = getattr(self.raw, "gamepads", None)
        if pads is None:
            return []
        found = (pads.get(i) for i in pads.ids())
        return [p.name for p in found if p is not None]

    def sample_keys(self) -> tuple:
        """Held, pressed and released keys (gamepad ``pad_*`` keys among
        them), then mouse buttons, as lists: what a replay records."""
        raw, pads, prev = self.raw, self._pads, self._pad_prev
        return (list(raw.keys_down) + sorted(pads),
                list(raw.keys_just_pressed) + sorted(pads - prev),
                list(raw.keys_just_released) + sorted(prev - pads),
                list(raw.buttons_down), list(raw.buttons_just_pressed),
                list(raw.buttons_just_released))


# Writes that only set these need none of `apply`'s component handling.
_PLAIN_WRITES = frozenset(("id", "p", "r", "s", "v", "hid", "sol", "ts", "cam", "attrs"))


class _ViewRecord:
    """One entity's start-of-frame values, read lazily from its view.

    What the runner reads of every entity every frame (id, name, script,
    time scale, and whether it has an animation, a joint or a hit volume)
    comes in ``row``, fetched for the whole scene in one call
    (``SceneView._rows``); the rest is asked of the view when a script
    wants it.
    """

    __slots__ = ("view", "_backend", "_t", "_id", "_name", "_script", "_ts", "_flags")

    def __init__(self, view: Any, backend: "_EngineBackend", row: Any = None) -> None:
        self.view = view
        self._backend = backend
        self._t: Any = False
        if row is None:
            row = (view, int(view.id), view.name, view.script, view.time_scale, 7)
        _, self._id, self._name, self._script, self._ts, self._flags = row

    def _transform(self) -> Any:
        if self._t is False:
            self._t = self.view.transform
        return self._t

    def get(self, key: str) -> Any:
        # The keys asked of every entity every frame first.
        if key == "id":
            return self._id
        if key == "name":
            return self._name
        if key == "script":
            return self._backend.resolve(self._script)
        if key == "anim" and not self._flags & 1:
            return None
        if key == "joint" and not self._flags & 2:
            return None
        if key == "hv" and not self._flags & 4:
            return None
        if key == "ts":
            return self._ts
        v = self.view
        if key == "p":
            return v._position()
        if key == "r":
            t = self._transform()
            return None if t is None else t.rotation_euler
        if key == "s":
            t = self._transform()
            return None if t is None else t.scale
        if key == "v":
            return v.character_velocity
        if key == "bv":
            ctx = self._backend.ctx
            return None if ctx is None else ctx.physics.velocity(v)
        if key == "g":
            return self._backend.grounded(v)
        if key == "cam":
            c = v.camera_3d
            return None if c is None else (*c.position, *c.target, c.fov)
        if key == "attrs":
            return v._attrs_dict()
        if key == "snd":
            return v.audio_source
        if key == "anim":
            a = v.animation
            if a is None:
                return None
            clips = a.clips
            rec = {
                "clip": a.clip, "time": a.time, "len": a.duration, "playing": a.playing,
                "speed": a.speed, "loop": a.looping, "clips": clips,
                "lens": [a.length(c) for c in clips], "springs": a.springs,
                "rm": a.root_motion, "ev": a.recent_events,
                "fik": a.foot_ik, "look": a.looking, "reach": list(a.reaching),
            }
            if a.graph is not None:
                rec["graph"] = a.graph
                rec["gl"] = [list(row) for row in a._graph_layers]
                rec["gp"] = [list(row) for row in a._graph_params]
            return rec
        if key == "joint":
            j = v.joint
            if j is None:
                return None
            mt = j.motor_target
            ms = j.motor_speed
            return {
                "kind": j.kind, "to": j.connected, "on": j.enabled, "value": j.value,
                "attached": j.attached, "broken": j.broken, "force": j.force,
                "motor": None if ms is None else [ms, mt],
                "limits": None if j.limits is None else list(j.limits),
                "bf": j.break_force,
            }
        if key == "zone":
            return v.zone_state
        if key == "mot":
            return v.motor_state
        if key == "hv":
            return v.hit_volume_state
        if key == "veh":
            return v.vehicle_state
        if key in ("push", "launch", "gnd"):
            return self._backend.zone_feel(v, key)
        if key == "att":
            a = v.attached_to
            return None if a is None else list(a)
        if key == "nav":
            return v.nav_state
        if key == "rag":
            return v.ragdoll_state
        if key == "spr":
            return v.sprite_state
        if key == "vid":
            vp = v.video_player
            if vp is None:
                return None
            ctx = self._backend.ctx
            state = ctx.video.state(v) if ctx is not None else None
            return {"clip": vp.clip, "target": vp.target, "state": state}
        if key == "net":
            return v.net
        if key == "hid":
            return not v.visible
        if key == "sol":
            return v.solid
        if key == "view":
            return v
        return None


class _EngineBackend(api.Backend):
    """Answers the shared API's questions from the engine's frame context."""

    def __init__(self, base_dir: str) -> None:
        self.base = base_dir
        self.ctx: Any = None
        self.keys = _EngineKeys()
        self._paths: Dict[str, str] = {}
        self._prefabs: Dict[str, Any] = {}  # loaded prefab files, by path
        self._tickets: List[Any] = []  # (stand-in id, engine spawn ticket)
        self._shot_n = 0  # projectile hits handed to the script host so far
        #: Whether the run draws frames (a headless run has none to picture).
        self.pictures = False
        self._net: Optional[api.NetDriver] = None  # made on first use

    def base_dir(self) -> str:
        return self.base

    def save_picture(self, path: str, size: Any) -> bool:
        """A save slot's picture: this frame, drawn small once the frame is
        rendered. The file lands a moment after the save; `slots()` sees it
        from the next frame on. A screen that can't take one — the browser
        build has no readback inside a frame — answers False, and the slot
        then keeps its values and no picture."""
        screen = getattr(self.ctx, "screen", None)
        if not self.pictures or screen is None:
            return False
        return bool(screen.save_picture(path))

    # --- frames -----------------------------------------------------------

    def begin(self, ctx: Any) -> List[_ViewRecord]:
        self.ctx = ctx
        self.keys.begin(ctx)
        rows = getattr(ctx.scene, "_rows", None)
        if rows is None:
            return [_ViewRecord(view, self) for view in ctx.scene]
        return [_ViewRecord(row[0], self, row) for row in rows()]

    def prepare_spawn(self, prefab: Any) -> Any:
        if isinstance(prefab, (_core.Prefab, _core.Entity)):
            return prefab
        path = api._prefab_path(prefab)
        full = self.resolve(path) or path
        loaded = self._prefabs.get(full)
        if loaded is None:
            if not os.path.isfile(full):
                raise FileNotFoundError(f"no prefab file {path!r} (looked for {full})")
            loaded = self._prefabs[full] = _core.Prefab.load(full)
        return loaded

    # --- multiplayer (ctx.net) ----------------------------------------------

    def networking(self) -> bool:
        return True

    def take_net(self) -> Any:
        if self._net is None:
            return None
        delta = self.ctx.time.delta if self.ctx is not None else 0.0
        return self._net.take(delta)

    def close_net(self) -> None:
        if self._net is not None:
            self._net.close()
            self._net = None

    def take_spawned(self) -> List[Any]:
        made = list(self.ctx.scene.spawned) if self.ctx is not None and self._tickets else []
        done = [(sid, made[t] if t < len(made) else None, None) for sid, t in self._tickets]
        self._tickets = []
        return done

    def apply(self, out: api.FrameOutput, records: List[_ViewRecord]) -> None:
        ctx = self.ctx
        if out.net and self._net is None:
            self._net = api.NetDriver(_core.NetSession())
            # The engine copies the scene's Network Objects over it.
            ctx.scene.replicate(self._net.session)
        if self._net is not None:
            self._net.apply(out.net, self.log)
        for req in out.spawns:
            ticket = ctx.scene.spawn(
                req["prefab"], position=req.get("p"), rotation=req.get("r"),
                scale=req.get("s"), name=req.get("name"), attributes=req.get("attrs"),
                owner=req.get("owner"),
            )
            self._tickets.append((req["id"], ticket))
        views = {r._id: r.view for r in records}
        for w in out.writes:
            view = views.get(w["id"])
            if view is None:
                continue
            if "p" in w and "r" not in w and "s" not in w and view._set_position(w["p"]):
                pass
            elif "p" in w or "r" in w or "s" in w:
                t = view.transform
                if t is None:
                    view.transform = _core.Transform(
                        position=w.get("p", (0.0, 0.0, 0.0)),
                        rotation_euler=w.get("r", (0.0, 0.0, 0.0)),
                        scale=w.get("s", (1.0, 1.0, 1.0)),
                    )
                else:
                    if "p" in w:
                        t.position = w["p"]
                    if "r" in w:
                        t.rotation_euler = w["r"]
                    if "s" in w:
                        t.scale = w["s"]
            if "v" in w:
                view.character_velocity = w["v"]
            if "hid" in w:
                view.visible = not w["hid"]
            if "sol" in w:
                view.solid = w["sol"]
            if "ts" in w:
                view.time_scale = w["ts"]
            if "cam" in w:
                c = w["cam"]
                view.camera_3d = _core.Camera3D(position=c[0:3], target=c[3:6], fov=c[6])
            if "attrs" in w:
                view.attributes = w["attrs"]
            if w.keys() <= _PLAIN_WRITES:
                continue
            audio = w.get("audio")
            if audio == "play":
                ctx.audio.play_source(view)
            elif audio == "stop":
                ctx.audio.stop_source(view)
            nav = w.get("nav")
            if nav:
                if isinstance(nav.get("go"), list):
                    nav = {**nav, "go": tuple(nav["go"])}
                view.nav_edit(**nav)
            if "drop" in w:
                view.drop_through(float(w["drop"]))
            rag = w.get("rag")
            if rag:
                for impulse, bone in rag.get("push") or ():
                    view.ragdoll_edit(push=(tuple(impulse), bone))
                changes = {k: val for k, val in rag.items() if k != "push"}
                if changes:
                    view.ragdoll_edit(**changes)
            for op in w.get("vid") or ():
                if op[0] == "seek":
                    ctx.video.seek(view, float(op[1]))
                elif op[0] in ("play", "pause", "resume", "stop", "skip"):
                    getattr(ctx.video, op[0])(view)
            spr = w.get("spr")
            if spr:
                if "play" in spr:
                    spr = {**spr, "play": tuple(spr["play"])}
                if "size" in spr:
                    spr = {**spr, "size": tuple(spr["size"])}
                view.sprite_edit(**spr)
            veh = w.get("veh")
            if veh:
                names = {"t": "throttle", "s": "steer", "b": "brake", "ctl": "controls"}
                view.vehicle_edit(**{names[k]: val for k, val in veh.items() if k in names})
            hv = w.get("hv")
            if hv:
                view.hit_volume_edit(
                    active=bool(hv["on"]) if "on" in hv else None,
                    restart=bool(hv.get("rs")),
                )
            mot = w.get("mot")
            if mot:
                changes = dict(mot.get("set") or {})
                if "mv" in mot:
                    changes["move"] = tuple(mot["mv"])
                if "vel" in mot:
                    changes["velocity"] = tuple(mot["vel"])
                if mot.get("j"):
                    changes["jump"] = True
                view.motor_edit(**changes)
            zone = w.get("zone")
            if zone:
                changes = {}
                if "on" in zone:
                    changes["on"] = bool(zone["on"])
                if "str" in zone:
                    changes["strength"] = float(zone["str"])
                if "dir" in zone:
                    changes["direction"] = [float(x) for x in zone["dir"]]
                view.zone_edit(**changes)
            joint = view.joint if w.get("joint") else None
            if joint is not None:
                for k, val in w["joint"].items():
                    if k == "on":
                        joint.enabled = val
                    elif k == "to":
                        joint.connected = val
                    elif k == "limits":
                        joint.limits = None if val is None else tuple(val)
                    elif k == "bf":
                        joint.break_force = val
                    elif k == "motor":
                        if val is None:
                            joint.motor_speed = None
                        elif val[1] is None:
                            joint.motor_speed = val[0]
                        else:
                            joint.motor_target = val[1]
            anim = view.animation if w.get("anim") else None
            for cmd in w.get("anim", ()) if anim is not None else ():
                if cmd[0] == "play":
                    anim.play(cmd[1], cmd[2], cmd[3], cmd[4], cmd[5])
                elif cmd[0] == "stop":
                    anim.stop(cmd[1])
                elif cmd[0] == "seek":
                    anim.time = cmd[1]
                elif cmd[0] == "speed":
                    anim.speed = cmd[1]
                elif cmd[0] == "reset_springs":
                    anim.reset_springs()
                elif cmd[0] == "root_motion":
                    anim.root_motion = cmd[1]
                elif cmd[0] == "graph":
                    anim.graph = cmd[1] or None
                elif cmd[0] in ("set", "trigger", "reset_trigger", "layer_weight", "play_state"):
                    _graph_cmd(anim, cmd)
                elif cmd[0] == "look_at":
                    anim.look_at(_ik_target(cmd[1]), cmd[2])
                elif cmd[0] == "reach":
                    anim.reach(cmd[1], _ik_target(cmd[2]), cmd[3])
                elif cmd[0] == "foot_ik":
                    anim.foot_ik = cmd[1]
            if "att" in w:
                att = w["att"]
                if att:
                    to, bone, p, r, s = att
                    offset = _core.Transform(position=tuple(p), rotation_euler=tuple(r),
                                             scale=tuple(s))
                    view.attach(to, bone, offset)
                else:
                    view.detach()
            if w.get("despawn"):
                view.despawn()
        for path, volume, pitch, pos in out.sounds:
            ctx.audio.play_at(path, volume, pitch, tuple(pos) if pos is not None else None)
        for item in out.hud:
            color = tuple(item["c"])
            kind = item["k"]
            # Every kind can be clipped and turned.
            extra = {}
            if "clip" in item:
                extra["clip"] = item["clip"]
            if "turn" in item:
                extra["turn"] = item["turn"]
            if "warp" in item:
                extra["warp"] = item["warp"]
            if kind == "shape":
                ctx.screen.shape(json.dumps(item), **extra)
                continue
            if kind == "img":
                size = (item["w"], item["h"]) if "w" in item else None
                for key in ("region", "fit", "slice"):
                    if key in item:
                        extra[key] = item[key]
                # The HUD scale: an image at its own size, and nine-slice
                # borders and tiles.
                scale = item.get("px", item.get("s"))
                if scale is not None:
                    extra["scale"] = scale
                ctx.screen.image(item["path"], item["x"], item["y"], size, color, item["rot"],
                                 **extra)
            elif kind == "text":
                shadow, outline = item.get("shadow"), item.get("outline")
                ctx.screen.text(
                    item["text"], item["x"], item["y"], item["size"], color, item["align"],
                    tuple(shadow) if shadow else None, tuple(outline) if outline else None,
                    item.get("font"), item.get("fallback"), **extra,
                )
            elif kind == "quads":
                ctx.screen.quads(item["x"], item["y"], item["q"], color, **extra)
            else:
                ctx.screen.rect(item["x"], item["y"], item["w"], item["h"], color, **extra)
        if out.lock is not None:
            ctx.screen.lock_cursor(out.lock)
        if out.settings:
            if "volume" in out.settings:
                ctx.audio.set_master_volume(float(out.settings["volume"]))
            if "graphics" in out.settings:
                ctx.screen.set_graphics(out.settings["graphics"])
            if "render_scale" in out.settings:
                ctx.screen.set_render_scale(float(out.settings["render_scale"]))

    def graphics(self) -> Any:
        return self.ctx.screen.graphics if self.ctx is not None else None

    def cutscene_state(self) -> Any:
        cut = getattr(self.ctx, "cutscene", None)
        if cut is None:
            return None
        drawn = getattr(cut, "_overlay_drawn", None)
        if drawn is not None:
            drawn()  # the script host draws the fade and subtitle, translated
        news = [list(n) for n in cut.news]
        if not cut.playing:
            return {"news": news} if news else None
        fade = cut.fade
        return {
            "path": cut.path, "time": cut.time, "length": cut.length,
            "skippable": cut.skippable, "hold": cut.holds_input,
            "fade": None if fade is None else list(fade), "sub": cut.subtitle,
            "bars": cut.letterbox, "news": news,
        }

    def cutscene_request(self, op: list) -> None:
        cut = self.ctx.cutscene
        if op[0] == "play":
            # Relative to the asset root, the scene's folder, as the
            # Cutscene Player's file is.
            cut.play(op[1], skippable=bool(op[2]), hold_input=bool(op[3]))
        elif op[0] == "skip":
            cut.skip()
        elif op[0] == "stop":
            cut.stop()

    def weather_state(self) -> Any:
        wx = getattr(self.ctx, "weather", None)
        if wx is None:
            return None
        current, target = wx.current, wx.target
        if wx.strikes == 0 and all(
            not current.get(k) and not target.get(k)
            for k in wx.fields() if k != "haze_color"
        ):
            return None
        return {
            "cur": current, "tgt": target, "preset": wx.preset,
            "fade": wx.fade_left, "strikes": wx.strikes,
        }

    def prepare_projectile(self, prefab: Any) -> Any:
        path = api._prefab_path(prefab)
        full = os.path.normpath(self.resolve(path) or path)
        if not os.path.isfile(full):
            raise FileNotFoundError(f"no prefab file {path!r} (looked for {full})")
        return full

    def projectile_state(self) -> Any:
        p = getattr(self.ctx, "projectiles", None) if self.ctx is not None else None
        if p is None:
            return None
        hits = []
        for h in p.hits:
            self._shot_n += 1
            hits.append([
                self._shot_n, h.projectile, h.owner, h.other, h.point, h.normal,
                h.direction, h.velocity, h.name, h.seq, h.outcome,
            ])
        counts = p.counts
        if not hits and not counts:
            return None
        return {"hits": hits, "counts": counts}

    def projectile_request(self, op: list) -> None:
        p = self.ctx.projectiles
        if op[0] == "fire":
            p.fire(op[1], op[2], velocity=op[3], direction=op[4], owner=op[5],
                   target=op[6], rotation=None if op[7] is None else tuple(op[7]))
        elif op[0] == "clear":
            p.clear(op[1])
        else:
            p.steer(op[1], velocity=op[2], target=op[3], vanish=op[4], stop_homing=op[5])

    def time_state(self) -> Any:
        t = self.ctx.time if self.ctx is not None else None
        if t is None or not hasattr(t, "game_delta"):
            return None
        return (t.scale, t.frozen_for, t.game_delta)

    def time_request(self, op: list) -> None:
        t = self.ctx.time
        if op[0] == "scale":
            t.scale = float(op[1])
        elif op[0] == "freeze":
            t.freeze(float(op[1]))
        else:
            t.unfreeze()

    def weather_request(self, op: list) -> None:
        self.ctx.weather.set(op[0], op[1], **dict(op[2] or {}))

    def world_state(self) -> Any:
        w = getattr(self.ctx, "world", None)
        if w is None:
            return None
        mem = w.memory()
        if not w.active:
            return {"mem": mem} if mem is not None else None
        out = {
            "file": w.file, "cell": w.cell_size, "loaded": w.loaded, "ready": w.ready,
            "pending": w.pending, "new": w.just_loaded, "gone": w.just_unloaded,
            "focus": w.focus, "stand": w.stand_ins,
        }
        if mem is not None:
            out["mem"] = mem
        return out

    def world_request(self, op: list) -> None:
        w = self.ctx.world
        if op[0] == "focus":
            w.focus_on(None if op[1] is None else (tuple(op[1]) if isinstance(op[1], list) else op[1]))
        elif op[0] == "save":
            w.request_save()
        elif op[0] == "load":
            w.load(op[1])
        elif op[0] == "forget":
            w.forget()

    def resolve(self, script: Optional[str]) -> Optional[str]:
        """A scene's script path (relative to the scene file) made absolute."""
        if not script:
            return None
        path = self._paths.get(script)
        if path is None:
            if os.path.isabs(script):
                path = script
            else:
                # Scenes store `/`-separated paths; join per component so they
                # also resolve under Windows `\\?\` verbatim base paths.
                path = os.path.join(self.base, *script.replace("\\", "/").split("/"))
            self._paths[script] = path
        return path

    # --- the shared API's questions ---------------------------------------

    def raycast(
        self, origin: Any, direction: Any, max_distance: float, ignore_id: Any, layers: Any = None,
        at: Any = None,
    ) -> Any:
        if at is None:
            return self.ctx.physics.raycast(origin, direction, max_distance, ignore_id, layers)
        return self.ctx.physics.raycast(origin, direction, max_distance, ignore_id, layers, at)

    def cast_shape(
        self, kind: str, half: Any, rotation: Any, origin: Any, direction: Any,
        max_distance: float, ignore_id: Any, layers: Any = None,
    ) -> Any:
        return self.ctx.physics.cast_shape(
            kind, list(half), tuple(origin), tuple(direction), max_distance, ignore_id, layers,
            tuple(rotation),
        )

    def overlap(
        self, kind: str, half: Any, rotation: Any, center: Any, ignore_id: Any, layers: Any = None,
    ) -> Any:
        return self.ctx.physics.overlap(
            kind, list(half), tuple(center), ignore_id, layers, tuple(rotation)
        )

    def point(self, point: Any, ignore_id: Any, layers: Any = None) -> Any:
        return self.ctx.physics.point(tuple(point), ignore_id, layers)

    def physics_debug(self) -> bool:
        return bool(self.ctx.physics.debug)

    def set_physics_debug(self, on: bool) -> None:
        self.ctx.physics.debug = bool(on)

    def water_height(self, x: float, z: float) -> Any:
        return self.ctx.physics.water_height(x, z)

    def nav_ready(self) -> bool:
        return bool(self.ctx.physics.nav_ready)

    def nav_path(self, start: Any, end: Any, partial: bool) -> Any:
        return self.ctx.physics.nav_path(tuple(start), tuple(end), partial)

    def nav_nearest(self, point: Any, max_distance: float) -> Any:
        return self.ctx.physics.nav_nearest(tuple(point), max_distance)

    def splash(self, position: Any, strength: float) -> None:
        self.ctx.physics.splash(tuple(position), strength)

    def body_world(self) -> Any:
        p = self.ctx.physics
        return tuple(p.gravity()), int(p.body_count()), int(self.ctx.physics2d.body_count())

    def body_request(self, op: Any) -> None:
        kind, rest = op[0], op[1:]
        p = self.ctx.physics
        if kind == "gravity":
            p.set_gravity(tuple(rest))
            return
        entity, vector = int(rest[0]), tuple(rest[1:])
        try:
            if kind == "impulse":
                p.apply_impulse(entity, vector)
            elif kind == "force":
                p.apply_force(entity, vector)
            elif kind == "velocity":
                p.set_velocity(entity, vector)
            elif kind == "impulse2d":
                self.ctx.physics2d.apply_impulse(entity, vector)
        except ValueError:
            pass  # an entity that's gone: nothing to push, as in Play

    # --- determinism (H3a) ------------------------------------------------

    def physics_step(self) -> int:
        return int(self.ctx.physics.step)

    def physics_hash(self) -> str:
        return str(self.ctx.physics.hash())

    def physics_snapshot(self) -> Any:
        # The engine's own snapshot object (filled after the callback).
        return self.ctx.physics.snapshot()

    def physics_snapshot_step(self, token: Any) -> Any:
        return token.step

    def physics_restore(self, token: Any) -> None:
        self.ctx.physics.restore(token)

    def burst(self, preset: Any, fields: Any, position: Any, direction: Any, count: Any) -> None:
        if preset:
            emitter = _core.ParticleEmitter.effect(preset, **fields)
        else:
            emitter = _core.ParticleEmitter(**fields)
        self.ctx.scene.burst(emitter, position, direction, count)

    def burst_emitter(self, entity_id: Any, count: int) -> None:
        self.ctx.scene.burst_emitter(int(entity_id), count)

    def grounded(self, entity: Any) -> bool:
        try:
            e = _unwrap(entity)
            # A 2D character (with a Collider2D) lives in the 2D world.
            return bool(self.ctx.physics.grounded(e) or self.ctx.physics2d.grounded(e))
        except Exception:  # noqa: BLE001 - not a character
            return False

    def zone_feel(self, entity: Any, key: str) -> Any:
        """A character's Force-Zone push, jump-pad launch or ground id."""
        try:
            e = _unwrap(entity)
            p3, p2 = self.ctx.physics, self.ctx.physics2d
            if key == "push":
                a, b = p3.zone_force(e), p2.zone_force(e)
                f = (a[0] + b[0], a[1] + b[1], a[2] + b[2])
                return None if f == (0.0, 0.0, 0.0) else f
            if key == "launch":
                return p3.launch(e) or p2.launch(e)
            g = p3.ground(e)
            return g if g is not None else p2.ground(e)
        except Exception:  # noqa: BLE001 - not a character
            return None

    def source_playing(self, entity: Any) -> bool:
        return bool(self.ctx.audio.source_playing(_unwrap(entity)))

    def camera_3d(self, entity: Any) -> Any:
        c = entity._read("cam")
        if c is None:
            return None
        return _core.Camera3D(position=c[0:3], target=c[3:6], fov=c[6])

    def log(self, level: str, message: str) -> None:
        print(message, file=sys.stderr if level != "info" else sys.stdout)

    def extra(self, owner: str, name: str) -> Any:
        ctx = self.ctx
        if ctx is None:
            return super().extra(owner, name)
        raw = ctx if owner == "ctx" else getattr(ctx, owner)
        if owner == "ctx" and name == "raw":
            return ctx
        try:
            value = getattr(raw, name)
        except AttributeError:
            # Say it in script terms (`ctx`, not the engine's FrameContext),
            # with the nearest name scripts can use.
            where = "ctx" if owner == "ctx" else f"ctx.{owner}"
            own = api._public(api._EXTRA_OWNERS.get(owner, object))
            near = api._near(name, own + api._public(raw))
            tip = f"; did you mean {near!r}?" if near else ""
            raise AttributeError(f"{where} has no {name!r}{tip}") from None
        return _unwrapping(value)


def _runner_name() -> str:
    """The runner replays are stamped with: run_scene and the engine's version."""
    from . import __version__

    return f"run_scene {__version__}"


class SceneScripts:
    """The behaviour scripts of one running scene, advanced frame by frame.

    `run_scene` drives one of these from the game loop: call `tick(ctx)` in
    every update callback, and `stop()` once the game ends. `save_dir` is
    where `ctx.save` and `ctx.settings` are kept; without one they last
    only while it runs.

    `scene` is the scene file (what a replay starts over from: without
    one, `ctx.replay.play` can't restart the run); `replay_dir` is where
    replays go by default (`replays` next to the scene); `windowed` says
    whether the game has a window (replays note it).
    """

    def __init__(self, base_dir: str, save_dir: Optional[str] = None,
                 touch_controls: Optional[dict] = None, scene: Optional[str] = None,
                 replay_dir: Optional[str] = None, windowed: Optional[bool] = None) -> None:
        self.backend = _EngineBackend(base_dir)
        # Only a run with a window draws frames to picture.
        self.backend.pictures = bool(windowed)
        self.base = os.path.abspath(base_dir)
        self.scene_path = None if scene is None else os.path.abspath(scene)
        self._save_dir = save_dir
        self._touch = touch_controls
        root = api.project_root(self.base)
        rel = os.path.relpath(self.scene_path, root) if self.scene_path else "scene"
        self.scene_rel = rel
        self.replays = api.Replays(self.backend, _runner_name(), self.base, rel,
                                   folder=replay_dir, save_dir=save_dir, windowed=windowed)
        self._frame = 0
        self._elapsed_ns = 0
        self.host = self._new_host(None)

    def _new_host(self, playback: Optional[dict]) -> Any:
        """A fresh script host for a run (over, for `playback`)."""
        store = self.replays.new_run(playback)
        host = api.ScriptHost(self.backend, self.backend.keys, on_error="raise",
                              save_dir=self._save_dir, touch_controls=self._touch, store=store,
                              scene=self.scene_rel)
        self.replays.attach(host)
        self._frame = 0
        self._elapsed_ns = 0
        return host

    def tick(self, ctx: Any) -> None:
        """Runs every script for this frame and queues what they changed."""
        records = self.backend.begin(ctx)
        run = getattr(ctx, "run", None)
        if self.replays.pending is not None and run is not None:
            self._restart(ctx, run)  # run_scene(replay=...): before any script runs
            return
        if run is not None:
            live = {"dt": int(run.delta_ns), "x": None if run.drive is None else list(run.drive),
                    "w": bool(run.skipped)}
        else:
            live = {"dt": int(round(ctx.time.delta * 1e9)), "x": None, "w": False}
        tick = self.replays.begin_frame(live, ctx.screen.size)
        ns = int(tick.get("dt") or 0)
        self._frame += 1
        self._elapsed_ns += ns
        self.host.ctx.time.raw = ctx.time
        out = self.host.frame(
            records,
            delta=api._ns_seconds(ns),
            elapsed=api._ns_seconds(self._elapsed_ns),
            frame=self._frame,
            screen=self.replays.screen(ctx.screen.size),
        )
        if self.replays.pending is not None and run is not None:
            self._restart(ctx, run)  # ctx.replay.play: this frame's writes are dropped
            return
        self.backend.apply(out, records)
        if run is not None and self.replays.playing is not None:
            nxt = self.replays.next_tick()
            if nxt is not None:
                self._feed(run, nxt)
            run.skip_video(bool(nxt.get("w")) if nxt is not None else False)

    @staticmethod
    def _feed(run: Any, tick: dict) -> None:
        """Gives the next frame a replay's time step and vehicle controls."""
        x = tick.get("x")
        run.feed(int(tick.get("dt") or 0), None if x is None else tuple(x), True)

    def _restart(self, ctx: Any, run: Any) -> None:
        """Starts the run over to play the pending replay."""
        data = self.replays.pending
        self.replays.pending = None
        if self.scene_path is None:
            raise RuntimeError("this run can't start over for a replay (no scene file)")
        self.host.on_error = "report"
        try:
            self.host.stop()
        finally:
            self.backend.close_net()
        ctx.scene.load(_core.Scene.load(self.scene_path))
        run.restart()
        api.forget_project_modules(api.project_root(self.base))
        self.host = self._new_host(data)
        first = self.replays.first_tick()
        if first is not None:
            self._feed(run, first)

    def stop(self) -> None:
        """Calls every started script's `stop`, then writes the replay being
        recorded. Their writes have nowhere to go, and one failing script
        doesn't skip the others."""
        self.host.on_error = "report"
        try:
            self.host.stop()
        finally:
            self.backend.close_net()  # a goodbye, so others don't wait to time out
            self.replays.end_run()


class _FrameStats:
    """Times frames for benchmarks (``examples/bench``).

    Enabled by the ``AUTOMATA_FRAME_STATS`` environment variable (a JSON
    file to write when the run ends), so exported builds can be measured
    too. ``AUTOMATA_FRAME_STATS_WARMUP`` frames (default 30) are skipped;
    after ``AUTOMATA_FRAME_STATS_SECONDS`` of measuring (default: no limit)
    the game quits. A frame runs from one script tick to the next, so it
    holds the scripts plus everything the engine does in between.
    """

    def __init__(self, path: str) -> None:
        self.path = path
        self.warmup = int(os.environ.get("AUTOMATA_FRAME_STATS_WARMUP", "30"))
        seconds = os.environ.get("AUTOMATA_FRAME_STATS_SECONDS")
        self.seconds = float(seconds) if seconds else None
        self.frame_ms: List[float] = []
        self.script_ms: List[float] = []
        self._frames = 0
        self._last: Optional[float] = None
        self._last_script = 0.0
        self._since: Optional[float] = None

    @classmethod
    def from_env(cls) -> "Optional[_FrameStats]":
        path = os.environ.get("AUTOMATA_FRAME_STATS")
        return cls(path) if path else None

    def begin(self) -> float:
        now = time.perf_counter()
        if self._last is not None and self._frames > self.warmup:
            self.frame_ms.append((now - self._last) * 1000.0)
            self.script_ms.append(self._last_script * 1000.0)
            if self._since is None:
                self._since = self._last
        self._last = now
        self._frames += 1
        return now

    def end(self, started: float, ctx: Any) -> None:
        self._last_script = time.perf_counter() - started
        if self.seconds is not None and self._since is not None:
            if time.perf_counter() - self._since > self.seconds:
                ctx.quit()

    def write(self) -> None:
        with open(self.path, "w", encoding="utf-8") as f:
            json.dump(
                {"runner": "run_scene", "frame_ms": self.frame_ms, "script_ms": self.script_ms},
                f,
            )


def script_error(exc: BaseException) -> Optional[str]:
    """What to show people for an error a behaviour script raised under
    `run_scene`: where (the script's own lines only, paths from the
    project), the error, and a hint when there's one. None when `exc`
    didn't come from a script. `oberon run` prints this instead of the
    whole traceback::

        try:
            at.run_scene("level.ron")
        except Exception as exc:
            text = script_error(exc)
            if text is None:
                raise
            sys.exit(text)
    """
    info = getattr(exc, "automata_error", None)
    if not isinstance(info, dict):
        return None
    during = info.get("during") or ""
    if during == "import":
        head = f"error loading {os.path.basename(info['file'])}:"
    elif during == "reload":
        head = f"error reloading {os.path.basename(info['file'])}:"
    else:
        head = f"error in {during}:"
    return f"{head}\n{info['traceback']}"


def run_scene(
    path: str,
    *,
    max_frames: Optional[int] = None,
    update: Optional[Callable[[Any], None]] = None,
    save_dir: "str | bool | None" = None,
    touch_controls: Optional[dict] = None,
    record: "str | bool | None" = None,
    replay: Optional[str] = None,
    base_dir: Optional[str] = None,
    before_run: Optional[Callable[[Any], None]] = None,
    **game_options: Any,
) -> int:
    """Loads an Oberon scene file and runs it with its behaviour scripts.

    Script paths are resolved relative to the scene file. `update`, if
    given, runs after the scripts every frame (with the raw frame context).
    Extra keyword arguments go to `Game` (`headless=True`, `title=...`).
    Exceptions raised by scripts propagate out of `run_scene`, like any
    update callback. Returns the number of frames run.

    `save_dir` is where `ctx.save` and `ctx.settings` live. By default
    that's `.oberon/save` next to the scene, the same folder Oberon's Play
    mode uses, except in headless runs, which start fresh and keep nothing
    (so tests don't see each other's saves). Pass a folder to keep them
    there, `True` for `.oberon/save` even when headless, or `False` to keep
    nothing. Exported games use the player's user-data
    folder.

    `touch_controls` sets up the on-screen thumbsticks and buttons, as a
    dict of `ctx.input.touch_controls.set`'s arguments (`sticks`,
    `buttons`, `look`, `show`); exported games pass their `build.ron`'s.

    `record` saves the run as a replay when it ends: a path, or `True`
    for `replays/<scene>-<date>-<time>.replay` (see `ctx.replay`).
    `replay` plays one back from the start instead of the player's input
    (refused with `ReplayError` if it's from another build of the game).
    The environment variables `AUTOMATA_RECORD` and `AUTOMATA_REPLAY` do
    the same, for exported games.

    `base_dir` is the folder the scene's scripts and prefabs are found in
    (default: the scene file's): Oberon passes it when extra players run a
    copy of the scene being edited.

    The environment variables `AUTOMATA_NET_HOST` (a port) or
    `AUTOMATA_NET_JOIN` (an address) host or join a network game before the
    scripts' first frame, with `AUTOMATA_NET_SIMULATE` (`"latency=100ms,
    loss=2%"`) making the connection worse on purpose: see
    `ctx.net.started_for_you`.

    `before_run`, if given, is called with the `Game` just before it runs:
    `automata.headless.run_report` uses it to script input and pictures.
    """
    scene = _core.Scene.load(path)

    from . import Game  # local import: automata/__init__ imports this module

    game_options.setdefault("title", f"{os.path.basename(path)} — AUTOMATA")
    game = Game(**game_options)
    # Scripts get ctx.save from SceneScripts below; the loop's own slot would
    # be a second writer, and its frames would stop being the engine's own.
    game._own_save = False
    game.load_scene(scene)
    base = os.path.abspath(base_dir) if base_dir else os.path.dirname(os.path.abspath(path))
    if save_dir is None:
        save_dir = not game_options.get("headless")
    if save_dir is True:
        save_dir = api.dev_save_dir(base)
    explicit_dir = isinstance(save_dir, str) and save_dir != api.dev_save_dir(base)
    scripts = SceneScripts(base, save_dir=save_dir if isinstance(save_dir, str) else None,
                           touch_controls=touch_controls, scene=path,
                           replay_dir=os.path.join(save_dir, "replays") if explicit_dir else None,
                           windowed=not game_options.get("headless"))
    if record is None and os.environ.get("AUTOMATA_RECORD"):
        record = os.environ["AUTOMATA_RECORD"]
    if replay is None and os.environ.get("AUTOMATA_REPLAY"):
        replay = os.environ["AUTOMATA_REPLAY"]
    if replay is not None:
        scripts.replays.play(replay)
    if record:
        scripts.replays.record(None if record is True or record == "1" else record)
    stats = _FrameStats.from_env()

    def tick(ctx: Any) -> None:
        started = stats.begin() if stats is not None else 0.0
        scripts.tick(ctx)
        if stats is not None:
            stats.end(started, ctx)
        if update is not None:
            update(ctx)

    def finish() -> None:
        scripts.stop()
        if stats is not None:
            stats.write()

    try:
        if before_run is not None:
            before_run(game)
        frames = game.run(tick, max_frames=max_frames)
    except BaseException:
        finish()
        raise
    # On the web `run` only starts the game; clean up when it ends.
    game.on_finish(finish)
    return frames
