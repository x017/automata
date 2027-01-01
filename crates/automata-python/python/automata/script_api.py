"""The behaviour-script API, shared by Oberon's Play mode and `run_scene`.

A behaviour script is a Python file with optional `start(entity, ctx)`,
`update(entity, ctx)` and `stop(entity, ctx)` functions. This module is the
one implementation of the `entity` and `ctx` objects those functions receive,
plus script loading, hot reload and error reporting. Two thin drivers run it:

- Oberon's bridge (`crates/oberon/src/bridge.py`) feeds it the JSON frames
  the editor sends and replies with what the scripts changed. Oberon ships a
  copy of this file next to the bridge, so Play mode needs only a plain
  `python3`.
- `automata.scripting.run_scene` feeds it the real engine's frame context.

It is standard-library Python on purpose, for the bridge's sake.

The frame model
---------------

Every frame, the driver hands the host one *record* per entity: an object
with a ``get(key)`` method returning the start-of-frame value of:

- ``id``, ``name``, ``script`` (absolute path or None);
- ``p``, ``r``, ``s``: position, rotation (XYZ Euler radians), scale;
- ``v``: character velocity or None; ``g``: grounded;
- ``cam``: ``(x, y, z, tx, ty, tz, fov)`` or None;
- ``attrs``: attribute dict; ``snd``: the Audio Source (truthy) or None;
- ``anim``: an animated model's playback or None: a dict with ``clip``
  (name or None), ``time``, ``len`` (the clip's seconds), ``playing``,
  ``speed``, ``loop``, ``clips`` (names), ``lens`` (their seconds),
  ``springs``, ``rm`` (root motion on) and ``ev``: the latest animation
  events passed, ``[seq, clip, name]`` oldest first, ``seq`` counting up
  per entity (the host delivers each new one once);
- ``joint``: the entity's Joint or None: a dict with ``kind``, ``to`` (the
  connected entity's name or None), ``on`` (enabled), ``value`` (hinge
  angle, slider position or anchor distance), ``attached``, ``broken``,
  ``force`` (newtons), ``motor`` (``[speed, target or None]`` or None),
  ``limits`` (``[min, max]`` or None) and ``bf`` (break force, 0 = never);
- ``hv``: the entity's hit volume or None: a dict with ``name`` (its own,
  may be empty), ``shape``, ``on`` (active), ``n`` (activations so far),
  ``own`` (the id of the entity it belongs to, or None for itself) and
  ``hits``: the latest hits, ``[seq, other id, point, direction, volume]``
  oldest first, ``seq`` counting up per volume (the host hands each new
  one to ``on_hit`` once);
- ``view``: the engine's own handle (run_scene only).

Scripts read those values and write new ones. **Writes are visible to every
script that reads later in the same frame, and apply to the simulation
after all scripts have run.** That's why four drones doing
``player.attributes["health"] -= 5`` in one frame take 20 health, not 5.
The host returns the writes (plus sounds, HUD items and cursor-lock
requests) as a :class:`FrameOutput` for the driver to apply.

Channels
--------

Scripts talk through named channels, Redis style: ``ctx.publish(channel,
data)`` delivers a :class:`Message` at once to every function subscribed
with ``ctx.subscribe(pattern, fn)``. Patterns match exactly, or with ``*``
and ``?`` wildcards (``"*:animation:hit"``). The engine publishes animation
events as ``<entity name>:animation:<event>`` at the start of the frame
after the playhead passes them, just before ``update`` runs,
``<entity name>:joint:broken`` the frame after a joint snaps and
``<entity name>:hit:<volume name>`` for each thing a hit volume touches.
"""

from __future__ import annotations

import bisect
import csv
import difflib
import fnmatch
import gzip
import importlib.util
import inspect
import hashlib
import json
import linecache
import math
import numbers
import os
import random
import re
import shutil
import struct
import sys
import time
import traceback
import types
import unicodedata
import zlib
from typing import TYPE_CHECKING, Any, Callable, Iterable

#: An (x, y, z) triple.
Vec3 = tuple[float, float, float]

__all__ = [
    "Attributes",
    "Camera",
    "Context",
    "Cutscene",
    "Entity",
    "EntityAnimation",
    "EntityAudio",
    "EntityJoint",
    "EntityHitVolume",
    "VolumeHit",
    "EntityVehicle",
    "VehicleWheel",
    "EntityNav",
    "EntityRagdoll",
    "Nav",
    "NavGraph",
    "AI",
    "StateMachine",
    "Node",
    "Action",
    "Condition",
    "Sequence",
    "Selector",
    "Parallel",
    "Invert",
    "Succeed",
    "Repeat",
    "Wait",
    "Cooldown",
    "Noise",
    "SUCCESS",
    "FAILURE",
    "RUNNING",
    "Gameplay",
    "Waves",
    "Phases",
    "GameStack",
    "FrameOutput",
    "Hit",
    "PhysicsSnapshot",
    "Hud",
    "Input",
    "Touch",
    "ComponentRef",
    "FieldRef",
    "KeySource",
    "KeyStore",
    "Replay",
    "ReplayError",
    "Replays",
    "build_hash",
    "read_replay",
    "replay_info",
    "Message",
    "Net",
    "NetDriver",
    "parse_net_simulate",
    "NetPlayer",
    "ScriptHost",
    "Subscription",
    "Time",
    "Timer",
    "Tween",
    "EASINGS",
    "ease",
    "easing",
    "SaveData",
    "SaveSlot",
    "Settings",
    "KEY_NAMES",
    "GRAPHICS_PRESETS",
    "user_data_dir",
    "dev_save_dir",
]


def _vec(v, n):
    t = tuple(map(float, v))
    if len(t) != n:
        raise ValueError(f"expected {n} numbers, got {len(t)}")
    return t


def _rgba(c, what="a colour"):
    """A colour as four floats from 0 to 1: ``(r, g, b)`` gets alpha 1,
    ``(r, g, b, a)`` is kept.

    Channels from 0 to 255 work too, as a paint program shows them: once any
    of ``r``, ``g``, ``b`` is above 1, all three are read out of 255 (and
    ``a`` too when it is above 1), so ``(255, 128, 0)`` is orange rather
    than every channel clamped to full. A ``"#rrggbb"`` / ``"#rrggbbaa"`` /
    ``"#rgb"`` hex string works as well."""
    if isinstance(c, str):
        return _hex_rgba(c, what)
    try:
        t = tuple(map(float, c))
    except (TypeError, ValueError):
        raise TypeError(f"{what} is (r, g, b), (r, g, b, a) or \"#rrggbb\", not {c!r}") from None
    if len(t) == 3:
        t = t + (1.0,)
    elif len(t) != 4:
        raise ValueError(f"{what} is (r, g, b) or (r, g, b, a), not {len(t)} numbers")
    if max(t[:3]) > 1.001:  # a hair over 1 is float noise, not 0..255
        r, g, b, a = t
        t = (r / 255.0, g / 255.0, b / 255.0, a / 255.0 if a > 1.0 else a)
    return t


def _hex_rgba(text, what="a colour"):
    """``"#rgb"``, ``"#rrggbb"`` or ``"#rrggbbaa"`` as four floats."""
    h = text.strip()
    h = h[1:] if h.startswith("#") else h
    if len(h) in (3, 4):
        h = "".join(ch * 2 for ch in h)
    try:
        if len(h) not in (6, 8):
            raise ValueError
        v = [int(h[i:i + 2], 16) / 255.0 for i in range(0, len(h), 2)]
    except ValueError:
        raise ValueError(f'{what} as text is "#rrggbb" or "#rrggbbaa", not {text!r}') from None
    return tuple(v) if len(v) == 4 else (v[0], v[1], v[2], 1.0)


def _vec3_prefix(v):
    """The first three numbers of ``v`` as floats (a ray's origin or
    direction)."""
    if type(v) is tuple and len(v) == 3:
        x, y, z = v
        return (float(x), float(y), float(z))
    return _vec(tuple(v)[:3], 3)


def _tuple(v):
    return tuple(v) if isinstance(v, list) else v


def _unit(x) -> float:
    x = float(x)
    if x != x:
        raise ValueError("weight must be a number")
    return min(max(x, 0.0), 1.0)


def _ik_target(target):
    """An IK target on the wire: None, an entity's name, or a point."""
    if target is None or isinstance(target, str):
        return target
    name = getattr(target, "name", None)
    if isinstance(name, str) and hasattr(target, "id"):
        if not name:
            raise ValueError("only named entities can be IK targets; give it a name")
        return name
    try:
        return list(_vec(target, 3))
    except (TypeError, ValueError):
        raise TypeError(
            "the target must be an entity, an entity's name, a point (x, y, z), or None"
        ) from None


KEY_ALIASES = {
    "shift": ("shift_left", "shift_right"),
    "ctrl": ("ctrl_left", "ctrl_right"),
    "alt": ("alt_left", "alt_right"),
    "left": ("arrow_left",),
    "right": ("arrow_right",),
    "up": ("arrow_up",),
    "down": ("arrow_down",),
}


def keys_for(key):
    """The key names a script's key means (``"shift"`` is either Shift)."""
    k = str(getattr(key, "value", key)).lower()
    return KEY_ALIASES.get(k, (k,))


_MISSING = object()
_ATTRS_ONLY = frozenset(("attrs",))


def _same_attrs(attrs, raw):
    """Whether ``attrs`` (an entity's, as scripts left them) still hold
    exactly the frame's ``raw`` record values, types and all (``1`` isn't
    ``1.0``): most scripts set an attribute every frame, mostly to what it
    was, and those needn't go back."""
    raw = raw or {}
    if len(attrs) != len(raw):
        return False
    for key, value in attrs.items():
        old = raw.get(key, _MISSING)
        if type(old) is list:
            old = tuple(old)
        if type(old) is not type(value) or old != value:
            return False
    return True
_UNREAD = object()  # a per-frame value not read yet


# --------------------------------------------------------------------------
# entity
# --------------------------------------------------------------------------


class Transform:
    """`entity.transform`: position / rotation_euler (radians) / scale."""

    __slots__ = ("_e",)

    def __init__(self, entity):
        self._e = entity

    @property
    def position(self) -> Vec3:
        return self._e._read("p", (0.0, 0.0, 0.0))

    @position.setter
    def position(self, v: Iterable[float]) -> None:
        self._e._write("p", _vec(v, 3))

    @property
    def rotation_euler(self) -> Vec3:
        return self._e._read("r", (0.0, 0.0, 0.0))

    @rotation_euler.setter
    def rotation_euler(self, v: Iterable[float]) -> None:
        self._e._write("r", _vec(v, 3))

    @property
    def scale(self) -> Vec3:
        return self._e._read("s", (1.0, 1.0, 1.0))

    @scale.setter
    def scale(self, v: Iterable[float]) -> None:
        self._e._write("s", _vec(v, 3))

    def translate(self, delta: Iterable[float]) -> None:
        """Moves by ``delta`` (x, y, z)."""
        d = _vec(delta, 3)
        self.position = tuple(a + b for a, b in zip(self.position, d))

    def rotate(self, delta: Iterable[float]) -> None:
        """Adds ``delta`` (radians, x, y, z) to the rotation."""
        d = _vec(delta, 3)
        self.rotation_euler = tuple(a + b for a, b in zip(self.rotation_euler, d))

    def __repr__(self):
        return f"Transform(position={self.position}, rotation_euler={self.rotation_euler})"


class Camera:
    """An entity's perspective camera (``entity.camera`` / ``ctx.camera``).

    Play renders through the scene's first camera. Move it by setting
    ``position`` / ``target`` or with ``look_at`` and ``follow``.
    """

    __slots__ = ("_e",)

    def __init__(self, entity):
        self._e = entity

    def _get(self, a, b):
        return tuple(self._e._read("cam")[a:b])

    def _set(self, a, values):
        cam = list(self._e._read("cam"))
        cam[a:a + len(values)] = values
        self._e._write("cam", tuple(cam))

    @property
    def position(self) -> Vec3:
        """The eye position (x, y, z)."""
        return self._get(0, 3)

    @position.setter
    def position(self, v: Iterable[float]) -> None:
        self._set(0, _vec(v, 3))

    @property
    def target(self) -> Vec3:
        """The point the camera looks at (x, y, z)."""
        return self._get(3, 6)

    @target.setter
    def target(self, v: Iterable[float]) -> None:
        self._set(3, _vec(v, 3))

    @property
    def fov(self) -> float:
        """Vertical field of view in degrees."""
        return self._e._read("cam")[6]

    @fov.setter
    def fov(self, degrees: float) -> None:
        self._set(6, (min(179.0, max(1.0, float(degrees))),))

    def look_at(self, point: Iterable[float], smooth: float = 0.0) -> None:
        """Aims the camera at a point or an entity. ``smooth`` above 0
        turns towards it over a few frames (call it every frame), so a
        switch between targets slides rather than cuts."""
        goal = self._point(point)
        k = self._ease(smooth)
        cur = self.target
        self.target = tuple(cur[i] + (goal[i] - cur[i]) * k for i in range(3))

    # -- targeting (L1d): the same sums as the engine's Camera3D ----------

    def _ease(self, smooth):
        if smooth is None or float(smooth) <= 0.0:
            return 1.0
        return 1.0 - math.exp(-float(smooth) * max(self._e._host.ctx.time.delta, 0.0))

    def _screen(self):
        w, h = self._e._host.ctx.hud.size
        w, h = float(w) or 1280.0, float(h) or 720.0
        return w, h

    def _resolve(self, thing):
        """An entity for a name (None if there's no such entity)."""
        if isinstance(thing, str):
            return self._e._host.ctx.scene.find(thing)
        return thing

    def _point(self, thing):
        thing = self._resolve(thing)
        if thing is None:
            raise ValueError("no such entity")
        if hasattr(thing, "transform"):
            return tuple(float(v) for v in thing.transform.position)
        return _vec(thing, 3)

    def _axes(self):
        eye, look = self.position, self.target
        f = tuple(look[i] - eye[i] for i in range(3))
        n = math.sqrt(sum(v * v for v in f))
        if n < 1e-6:
            f = (0.0, -0.3, -1.0)
            n = math.sqrt(1.09)
        f = (f[0] / n, f[1] / n, f[2] / n)
        r = (-f[2], 0.0, f[0])  # f x (0, 1, 0)
        n = math.hypot(r[0], r[2])
        r = (1.0, 0.0, 0.0) if n < 1e-6 else (r[0] / n, 0.0, r[2] / n)
        u = (r[1] * f[2] - r[2] * f[1], r[2] * f[0] - r[0] * f[2], r[0] * f[1] - r[1] * f[0])
        return f, r, u

    def _view(self, p, aspect, axes=None):
        """``(x, y)`` from -1 to 1 across the screen (+y up), or None
        behind the eye."""
        f, r, u = axes or self._axes()
        eye = self.position
        d = (p[0] - eye[0], p[1] - eye[1], p[2] - eye[2])
        depth = d[0] * f[0] + d[1] * f[1] + d[2] * f[2]
        if depth <= 1e-4:
            return None
        t = math.tan(math.radians(min(179.0, max(1.0, self.fov))) * 0.5) * depth
        x = (d[0] * r[0] + d[1] * r[1] + d[2] * r[2]) / (t * max(aspect, 1e-3))
        y = (d[0] * u[0] + d[1] * u[1] + d[2] * u[2]) / t
        return (x, y)

    def to_screen(self, point) -> tuple[float, float] | None:
        """Where a point or an entity shows on screen, in pixels from the
        top-left like ``ctx.hud`` (off screen outside it), or None behind
        the camera: put a marker over a target with
        ``ctx.hud.image(..., *cam.to_screen(foe))``."""
        w, h = self._screen()
        s = self._view(self._point(point), w / h)
        if s is None:
            return None
        return ((s[0] + 1.0) * 0.5 * w, (1.0 - s[1]) * 0.5 * h)

    def frame(self, targets, direction=None, padding: float = 1.2, min_distance: float = 3.0,
              max_distance: float = 60.0, smooth: float = 6.0) -> None:
        """Keeps a **target group** in frame (call it every frame): two
        players, a player and what they face, a race pack. Each target is
        an entity, a name or a point, or ``(target, weight)`` /
        ``(target, weight, radius)``: a heavier one pulls the centre more
        (weight 1 and a 1 m margin otherwise). The camera looks at the
        weighted centre along ``direction`` (else the way it already
        looks) from just far enough back that every target fits, times
        ``padding``, between ``min_distance`` and ``max_distance``.
        ``smooth`` is how quickly it gets there (0 snaps): adding or
        dropping a target slides rather than cuts."""
        group = []
        for t in targets:
            weight, radius = 1.0, 1.0
            if isinstance(t, (tuple, list)) and len(t) in (2, 3) and (
                    hasattr(t[0], "transform") or isinstance(t[0], (str, tuple, list))):
                weight = float(t[1])
                radius = float(t[2]) if len(t) == 3 else 1.0
                if not (weight >= 0.0 and radius >= 0.0 and math.isfinite(weight + radius)):
                    raise ValueError("a target's weight and radius are numbers from 0")
                t = t[0]
            if self._resolve(t) is None:
                continue  # gone
            group.append((self._point(t), weight, radius))
        if not group:
            return
        total = sum(g[1] for g in group)
        if total > 1e-6:
            c = tuple(sum(g[0][i] * g[1] for g in group) / total for i in range(3))
        else:
            c = tuple(sum(g[0][i] for g in group) / len(group) for i in range(3))
        reach = max(math.dist(g[0], c) + g[2] for g in group)
        if direction is not None:
            f = _vec(direction, 3)
            n = math.sqrt(sum(v * v for v in f))
            f = self._axes()[0] if n < 1e-6 else (f[0] / n, f[1] / n, f[2] / n)
        else:
            f = self._axes()[0]
        w, h = self._screen()
        aspect = w / h
        half_v = math.radians(min(179.0, max(1.0, self.fov))) * 0.5
        half_h = math.atan(math.tan(half_v) * aspect)
        lo = max(float(min_distance), 0.0)
        hi = max(float(max_distance), lo)
        dist = min(hi, max(lo, reach * max(float(padding), 0.0) / math.sin(min(half_v, half_h))))
        eye_goal = (c[0] - f[0] * dist, c[1] - f[1] * dist, c[2] - f[2] * dist)
        k = self._ease(smooth)
        eye, look = self.position, self.target
        self.position = tuple(eye[i] + (eye_goal[i] - eye[i]) * k for i in range(3))
        self.target = tuple(look[i] + (c[i] - look[i]) * k for i in range(3))

    def _in_sight(self, point, target, ignore):
        """Whether nothing but ``ignore`` stands between the eye and
        ``point`` (where ``target``, an entity or None, is)."""
        physics = self._e._host.ctx.physics
        eye = self.position
        d = tuple(point[i] - eye[i] for i in range(3))
        left = math.sqrt(sum(v * v for v in d))
        if left < 1e-6:
            return True
        d = tuple(v / left for v in d)
        skip = {self._e.id} | {getattr(i, "id", i) for i in ignore}
        want = getattr(target, "id", None)
        origin = eye
        for _ in range(8):
            hit = physics.raycast(origin, d, left, ignore=self._e)
            if hit is None:
                return True
            got = getattr(hit.entity, "id", None)
            if (want is not None and got == want) or hit.distance >= left - 0.25:
                return True
            if got not in skip:
                return False
            step = hit.distance + 0.01
            origin = tuple(origin[i] + d[i] * step for i in range(3))
            left -= step
        return False

    def can_see(self, target, ignore=()) -> bool:
        """Whether a point, an entity or a name is on screen and in sight
        (nothing in the way but what ``ignore`` lists: the player, say)."""
        thing = self._resolve(target)
        if thing is None:
            return False
        p = self._point(thing)
        w, h = self._screen()
        s = self._view(p, w / h)
        if s is None or abs(s[0]) > 1.0 or abs(s[1]) > 1.0:
            return False
        return self._in_sight(p, thing if hasattr(thing, "id") else None,
                              [ignore] if hasattr(ignore, "id") else list(ignore or ()))

    def pick(self, candidates, current=None, step=None, max_distance=None, max_angle=None,
             in_sight: bool = True, ignore=()):
        """What a lock-on, an aim assist or a "look at" button chooses:
        of ``candidates`` (entities, names or points), the one nearest the
        middle of the screen that's in front, on screen (or within
        ``max_angle`` degrees of the view), within ``max_distance`` metres
        of the camera and, with ``in_sight``, not hidden behind anything
        (but what ``ignore`` lists). ``step="left"`` / ``"right"`` takes
        the next one to that side of ``current`` instead. Returns the
        candidate as given, or None when nothing qualifies."""
        if step in (None, "", "nearest", 0):
            way = 0
        elif step in ("left", -1):
            way = -1
        elif step in ("right", 1):
            way = 1
        else:
            raise ValueError(f'step is "left", "right" or None, not {step!r}')
        items = list(candidates)
        n = len(items)
        things = [self._resolve(c) for c in items]
        points = [None if t is None else self._point(t) for t in things]
        cur = None
        if current is not None:
            for i, c in enumerate(items):
                if c is current or things[i] is current or (
                        hasattr(current, "id") and getattr(things[i], "id", None) == current.id):
                    cur = i
                    break
            else:
                cur_thing = self._resolve(current)
                if cur_thing is not None:
                    points.append(self._point(cur_thing))
                    things.append(cur_thing)
                    items.append(current)
                    cur = len(items) - 1
        w, h = self._screen()
        aspect = w / h
        axes = self._axes()
        f = axes[0]
        eye = self.position
        start = (0.0, 0.0)
        if cur is not None:
            start = self._view(points[cur], aspect, axes) or (0.0, 0.0)
        ignore = [ignore] if hasattr(ignore, "id") else list(ignore or ())
        best = None
        for i, p in enumerate(points):
            if p is None or i >= n or (way and i == cur):
                continue
            s = self._view(p, aspect, axes)
            if s is None:
                continue
            d = (p[0] - eye[0], p[1] - eye[1], p[2] - eye[2])
            dist = math.sqrt(sum(v * v for v in d))
            if max_distance is not None and dist > float(max_distance):
                continue
            if max_angle is not None:
                cos = 1.0 if dist < 1e-9 else (d[0] * f[0] + d[1] * f[1] + d[2] * f[2]) / dist
                if cos < math.cos(math.radians(min(180.0, max(0.0, float(max_angle))))):
                    continue
            elif abs(s[0]) > 1.0 or abs(s[1]) > 1.0:
                continue
            across = (s[0] - start[0]) * aspect
            if way == 0:
                score = math.hypot(s[0] * aspect, s[1])
            elif way * across > 1e-4:
                score = way * across + 0.5 * abs(s[1] - start[1])
            else:
                continue
            if best is not None and best[0] <= score:
                continue
            if in_sight and not self._in_sight(
                    p, things[i] if hasattr(things[i], "id") else None, ignore):
                continue
            best = (score, i)
        return None if best is None else items[best[1]]

    def follow(
        self,
        entity: Entity,
        offset: Iterable[float] = (0.0, 3.0, 8.0),
        smooth: float = 8.0,
        look_height: float = 0.6,
    ) -> None:
        """Moves the camera toward ``entity + offset`` and looks at it.

        Call every frame from ``update``. ``smooth`` is how quickly it
        catches up (0 = snap).
        """
        p = entity.transform.position
        goal = tuple(p[i] + float(offset[i]) for i in range(3))
        k = 1.0
        if smooth > 0:
            k = 1.0 - math.exp(-float(smooth) * max(self._e._host.ctx.time.delta, 0.0))
        cur = self.position
        self.position = tuple(cur[i] + (goal[i] - cur[i]) * k for i in range(3))
        self.target = (p[0], p[1] + float(look_height), p[2])

    def __repr__(self):
        return f"Camera(position={self.position}, target={self.target}, fov={self.fov})"


def _attribute_value(key, value):
    """``value`` as an attribute holds it, or a ``TypeError`` that says what
    attributes can hold, raised here (on the script's line) rather than
    when the engine applies the frame."""
    if isinstance(value, (bool, int, float, str)):
        return value
    v = _tuple(value)
    if (isinstance(v, tuple) and len(v) in (3, 4)
            and all(isinstance(n, numbers.Real) for n in v)):
        return v
    if isinstance(v, tuple) and all(isinstance(n, numbers.Real) for n in v):
        what = (f"{len(v)} numbers; vectors are 3 numbers (x, y, z) and colours 4 "
                f"(r, g, b, a), so add a 0.0 or use one attribute per number")
    else:
        what = (f"a {type(value).__name__}; keep values like that in entity.state, "
                f"which takes anything")
    raise TypeError(f"attribute {key!r} can't hold {value!r}: attributes hold a bool, int, "
                    f"float, str, or 3 or 4 numbers, and this is {what}")


class Attributes(dict):
    """`entity.attributes`: a dict whose edits are written back."""

    def __init__(self, entity, values):
        super().__init__(values)
        self._e = entity

    def _touch(self):
        self._e._dirty.add("attrs")

    def __missing__(self, key):
        # The closest name it does have rides along for explain()'s hint.
        error = KeyError(key)
        if isinstance(key, str):
            error.near = _near(key, [k for k in self if isinstance(k, str)])
        raise error

    def __setitem__(self, key, value):
        super().__setitem__(key, _attribute_value(key, value))
        self._touch()

    def __delitem__(self, key):
        super().__delitem__(key)
        self._touch()

    def update(self, *args, **kwargs):
        for key, value in dict(*args, **kwargs).items():
            super().__setitem__(key, _attribute_value(key, value))
        self._touch()

    def pop(self, *args):
        self._touch()
        return super().pop(*args)

    def popitem(self):
        self._touch()
        return super().popitem()

    def setdefault(self, key, default=None):
        if key not in self:
            self[key] = default
        return self[key]

    def clear(self):
        super().clear()
        self._touch()


class EntityAudio:
    """``entity.audio``: plays the entity's Audio Source component."""

    __slots__ = ("_e",)

    def __init__(self, entity):
        self._e = entity

    def play(self) -> None:
        """Starts the sound (restarts it if it's already playing)."""
        self._e._audio = "play"
        self._e._dirty.add("audio")

    def stop(self) -> None:
        self._e._audio = "stop"
        self._e._dirty.add("audio")

    @property
    def playing(self) -> bool:
        """Whether it was playing at the start of the frame."""
        return bool(self._e._host.backend.source_playing(self._e))

    @property
    def source(self) -> Any:
        """The Audio Source (truthy), or None if the entity has none."""
        return self._e._record.get("snd") or None

    def __repr__(self):
        return f"Audio({self._e.name!r})"


class EntityVideo:
    """``entity.video``: plays the entity's Video Player (an AV1 ``.webm``
    full screen or on its mesh). States are from the start of the frame;
    requests apply after it::

        intro = ctx.scene.find("Intro")
        if intro.video.finished:          # played to the end, or skipped
            ctx.scene.load("menu.scene.ron")
    """

    __slots__ = ("_e",)

    def __init__(self, entity):
        self._e = entity

    def _ask(self, *op) -> None:
        e = self._e
        if e._video_w is None:
            e._video_w = []
        e._video_w.append(list(op))
        e._dirty.add("vid")

    def play(self) -> None:
        """Starts the video (restarts it if it's already playing)."""
        self._ask("play")

    def pause(self) -> None:
        """Holds it at the current frame."""
        self._ask("pause")

    def resume(self) -> None:
        """Carries on after ``pause()``."""
        self._ask("resume")

    def stop(self) -> None:
        """Stops it and takes it off the screen (or mesh)."""
        self._ask("stop")

    def skip(self) -> None:
        """Ends it now, as if it had played to the end (``skipped`` is set)."""
        self._ask("skip")

    def seek(self, time: float) -> None:
        """Jumps to ``time`` seconds."""
        time = float(time)
        if time != time or time in (float("inf"), float("-inf")):
            raise ValueError("time must be a number of seconds")
        self._ask("seek", max(0.0, time))

    def _state(self) -> dict:
        rec = self._e._record.get("vid") or {}
        return rec.get("state") or {}

    @property
    def clip(self) -> str:
        """The video file."""
        return (self._e._record.get("vid") or {}).get("clip", "")

    @property
    def target(self) -> str:
        """Where it shows: ``"screen"`` or ``"mesh"``."""
        return (self._e._record.get("vid") or {}).get("target", "screen")

    @property
    def playing(self) -> bool:
        """Playing (not paused or done)."""
        return bool(self._state().get("playing", False))

    @property
    def paused(self) -> bool:
        return bool(self._state().get("paused", False))

    @property
    def finished(self) -> bool:
        """It played to the end or was skipped (until played again)."""
        return bool(self._state().get("finished", False))

    @property
    def skipped(self) -> bool:
        """It finished by being skipped (a key press, or ``skip()``)."""
        return bool(self._state().get("skipped", False))

    @property
    def time(self) -> float:
        """Its position in seconds (0 before it's played)."""
        return float(self._state().get("time", 0.0))

    @property
    def duration(self) -> float:
        """Its length in seconds (0 before it's played)."""
        return float(self._state().get("duration", 0.0))

    def __repr__(self):
        return f"Video({self._e.name!r})"


class EntityAnimation:
    """``entity.animation``: plays the clips of the entity's animated model.

    ``play("Walking", fade=0.2)`` crossfades to a clip; calling it every
    frame with the same clip keeps it going. Reads see this frame's own
    requests (``play`` then ``clip`` gives the new clip).

    With an animation graph (``graph``), scripts set its parameters
    instead (``set("speed", 3.0)``, ``trigger("jump")``) and the graph
    picks the clips; ``state`` says where it is.
    """

    __slots__ = ("_e",)

    def __init__(self, entity):
        self._e = entity

    def _st(self):
        return self._e._anim_state()

    def play(
        self,
        clip: str,
        loop: bool = True,
        fade: float = 0.0,
        speed: float | None = None,
        restart: bool = False,
    ) -> _AnimWait:
        """Plays ``clip``, crossfading from the current pose over ``fade``
        seconds. Playing the clip that's already playing keeps it going
        unless ``restart``; ``speed`` (if given) sets the playback rate.
        ``loop=False`` plays it once and holds the last frame. Raises
        ``KeyError`` when the model has no such clip.

        Returns a handle you can ``await`` until the clip stops playing::

            await entity.animation.play("Attack", loop=False)

        With an animation graph, ``clip`` names a state of its first layer
        and the graph goes straight there (``play_state``)."""
        st = self._st()
        clip = str(clip)
        if st.get("graph"):
            self.play_state(clip, fade=fade)
            return _AnimWait(self._e, clip)
        clips = list(st.get("clips") or ())
        if clip not in clips:
            raise KeyError(f"the model has no clip {clip!r}; it has: {', '.join(clips)}")
        speed = None if speed is None else float(speed)
        fade = max(0.0, float(fade))
        self._e._anim_cmd(["play", clip, bool(loop), fade, speed, bool(restart)])
        if speed is not None:
            st["speed"] = speed
        st["loop"] = bool(loop)
        if not (st.get("clip") == clip and st.get("playing") and not restart):
            length = (st.get("lens") or [0.0] * len(clips))[clips.index(clip)]
            st.update(clip=clip, len=length, playing=True)
            st["time"] = length if float(st.get("speed") or 1.0) < 0 else 0.0
        return _AnimWait(self._e, clip)

    def stop(self, fade: float = 0.0) -> None:
        """Stops, fading back to the rest pose over ``fade`` seconds. An
        animation graph stops running too."""
        self._e._anim_cmd(["stop", max(0.0, float(fade))])
        self._st().update(clip=None, time=0.0, len=0.0, playing=False, graph=None, gl=[], gp=[])

    @property
    def clip(self) -> str | None:
        """The current clip's name, or None in the rest pose."""
        return self._st().get("clip")

    @property
    def playing(self) -> bool:
        """Whether time advances (False once a one-shot clip has ended)."""
        return bool(self._st().get("playing"))

    @property
    def time(self) -> float:
        """Seconds into the current clip; set it to jump."""
        return float(self._st().get("time") or 0.0)

    @time.setter
    def time(self, t: float) -> None:
        t = float(t)
        self._e._anim_cmd(["seek", t])
        st = self._st()
        length = float(st.get("len") or 0.0)
        if st.get("loop") and length > 0:
            t %= length
        st["time"] = min(max(t, 0.0), length)

    @property
    def duration(self) -> float:
        """The current clip's length in seconds (0 with no clip)."""
        return float(self._st().get("len") or 0.0)

    @property
    def speed(self) -> float:
        """Playback rate (1 is normal speed, negative plays backwards)."""
        return float(self._st().get("speed", 1.0))

    @speed.setter
    def speed(self, v: float) -> None:
        v = float(v)
        self._e._anim_cmd(["speed", v])
        self._st()["speed"] = v

    @property
    def looping(self) -> bool:
        """Whether the current clip loops."""
        return bool(self._st().get("loop"))

    @property
    def clips(self) -> tuple[str, ...]:
        """Every clip the model has."""
        return tuple(self._st().get("clips") or ())

    @property
    def springs(self) -> bool:
        """Whether the model has spring bones (set up in its import settings)."""
        return bool(self._st().get("springs"))

    def reset_springs(self) -> None:
        """Puts the spring bones back at rest, as if the entity had just
        appeared (after moving it somewhere new, say)."""
        self._e._anim_cmd(["reset_springs"])

    @property
    def root_motion(self) -> bool:
        """Whether the clip's own travel across the ground moves the entity
        (through its Character Controller, if it has one) instead of
        sliding the model away from it. Settable."""
        return bool(self._st().get("rm"))

    @root_motion.setter
    def root_motion(self, on: bool) -> None:
        self._e._anim_cmd(["root_motion", bool(on)])
        self._st()["rm"] = bool(on)

    # --- Inverse kinematics ----------------------------------------------

    def look_at(self, target=None, weight: float = 1.0) -> None:
        """Turns the head (and neck) towards ``target``: an entity, an
        entity's name, or a point ``(x, y, z)``; None stops. ``weight``
        (0 to 1) says how far. It eases in and out, and stops turning
        past a natural limit. An animated entity is looked in the eye."""
        self._e._anim_cmd(["look_at", _ik_target(target), _unit(weight)])
        st = self._st()
        if st is not None:
            st["look"] = target is not None

    def reach(self, bone: str, target=None, weight: float = 1.0) -> None:
        """Bends the limb ending at ``bone`` (a hand, a foot) so it
        reaches ``target``: an entity, an entity's name, or a point; None
        stops. ``weight`` (0 to 1) says how far. Eases in and out."""
        bone = str(bone)
        self._e._anim_cmd(["reach", bone, _ik_target(target), _unit(weight)])
        st = self._st()
        if st is not None:
            bones = [b for b in st.get("reach") or () if b != bone]
            st["reach"] = bones + [bone] if target is not None else bones

    @property
    def foot_ik(self) -> bool:
        """Whether the feet follow the ground: on slopes and stairs each
        foot stands on what's under it and the hips drop for the lower
        one. Settable (also the Animation component's Feet On Ground)."""
        return bool(self._st().get("fik"))

    @foot_ik.setter
    def foot_ik(self, on: bool) -> None:
        self._e._anim_cmd(["foot_ik", bool(on)])
        self._st()["fik"] = bool(on)

    @property
    def looking(self) -> bool:
        """Whether the head is set to look at something."""
        return bool(self._st().get("look"))

    @property
    def reaching(self) -> tuple:
        """The bones set to reach for something."""
        return tuple(self._st().get("reach") or ())

    def length(self, clip: str | None = None) -> float:
        """A clip's length in seconds (default: the current clip's)."""
        if clip is None:
            return self.duration
        st = self._st()
        clips = list(st.get("clips") or ())
        if clip not in clips:
            raise KeyError(f"the model has no clip {clip!r}")
        return float((st.get("lens") or [0.0] * len(clips))[clips.index(clip)])

    # --- Animation graphs ------------------------------------------------

    @property
    def graph(self) -> str | None:
        """The animation graph (a ``.anim.ron`` path) picking the clips, or
        None. Set a path to run one, None to go back to clips. A new
        graph's parameters can be set at once; they're checked from the
        next frame."""
        return self._st().get("graph") or None

    @graph.setter
    def graph(self, path: str | None) -> None:
        path = "" if path is None else str(path)
        self._e._anim_cmd(["graph", path])
        # Its states and parameters arrive next frame; None means unknown.
        self._st().update(graph=path or None, gl=None if path else [], gp=None if path else [])

    def _graph_st(self, what: str):
        st = self._st()
        if not st.get("graph"):
            raise RuntimeError(
                f"{what} needs an animation graph; set entity.animation.graph "
                "(or the Animation's Graph in the Inspector) first. If one is "
                "set, it didn't load: the log says why"
            )
        return st

    def _param(self, name: str, what: str):
        """The parameter's row ``[name, kind, value]``, or None while a new
        graph's parameters aren't known yet."""
        st = self._graph_st(what)
        rows = st.get("gp")
        if rows is None:
            return None
        for row in rows:
            if row[0] == name:
                return row
        names = ", ".join(r[0] for r in rows) or "none"
        raise KeyError(f"the graph has no parameter {name!r}; it has: {names}")

    def _layer(self, layer: str | None, what: str):
        """The layer's row ``[name, state, time, from, fade, weight,
        states]`` (None: the first), or None while unknown."""
        st = self._graph_st(what)
        rows = st.get("gl")
        if rows is None:
            return None
        if layer is None:
            return rows[0] if rows else None
        for row in rows:
            if row[0] == layer:
                return row
        names = ", ".join(r[0] for r in rows) or "none"
        raise KeyError(f"the graph has no layer {layer!r}; it has: {names}")

    def set(self, name: str, value) -> None:
        """Sets a graph parameter: a number for a float or an int (rounded),
        True/False for a bool. Raises ``KeyError`` for an unknown name and
        ``TypeError`` for a trigger (use ``trigger``)."""
        name = str(name)
        row = self._param(name, "set()")
        kind = row[1] if row is not None else None
        if kind == "trigger":
            raise TypeError(f"{name!r} is a trigger; use trigger({name!r})")
        if kind == "bool" or isinstance(value, bool):
            value = bool(value)
            stored = 1.0 if value else 0.0
        else:
            value = float(value)
            if value != value or value in (float("inf"), float("-inf")):
                raise ValueError(f"{name!r} must be a finite number")
            if kind == "int":
                value = float(round(value))
            stored = value
        self._e._anim_cmd(["set", name, value])
        if row is not None:
            row[2] = stored

    def get(self, name: str):
        """A graph parameter's value: a float, an int, or a bool (bools and
        triggers). Raises ``KeyError`` for an unknown name."""
        name = str(name)
        row = self._param(name, "get()")
        if row is None:
            raise KeyError(f"the graph's parameters arrive next frame; {name!r} isn't known yet")
        kind, value = row[1], float(row[2])
        if kind in ("bool", "trigger"):
            return value >= 0.5
        if kind == "int":
            return int(round(value))
        return value

    def trigger(self, name: str) -> None:
        """Sets a trigger: the next transition that tests it fires (and
        clears it). Raises ``KeyError`` for an unknown name and
        ``TypeError`` for a number."""
        name = str(name)
        row = self._param(name, "trigger()")
        if row is not None and row[1] not in ("trigger", "bool"):
            raise TypeError(f"{name!r} is a {row[1]}; use set({name!r}, value)")
        self._e._anim_cmd(["trigger", name])
        if row is not None:
            row[2] = 1.0

    def reset_trigger(self, name: str) -> None:
        """Clears a trigger no transition has used yet."""
        name = str(name)
        row = self._param(name, "reset_trigger()")
        if row is not None and row[1] != "trigger":
            raise TypeError(f"{name!r} is a {row[1]}, not a trigger")
        self._e._anim_cmd(["reset_trigger", name])
        if row is not None:
            row[2] = 0.0

    @property
    def parameters(self) -> dict:
        """Every graph parameter and its value (empty without a graph)."""
        st = self._st()
        if not st.get("graph"):
            return {}
        return {row[0]: self.get(row[0]) for row in st.get("gp") or ()}

    @property
    def state(self) -> str | None:
        """The state the graph's first layer is in (or fading to), or None
        without a graph."""
        st = self._st()
        if not st.get("graph"):
            return None
        rows = st.get("gl") or ()
        return rows[0][1] if rows else None

    @property
    def state_time(self) -> float:
        """How far through its motion the first layer's state is, 0 to 1."""
        st = self._st()
        rows = st.get("gl") or () if st.get("graph") else ()
        return float(rows[0][2]) if rows else 0.0

    @property
    def in_transition(self) -> bool:
        """Whether the first layer is crossfading between states."""
        st = self._st()
        rows = st.get("gl") or () if st.get("graph") else ()
        return bool(rows) and rows[0][3] is not None

    @property
    def layers(self) -> tuple[str, ...]:
        """The graph's layer names, bottom first (empty without a graph)."""
        st = self._st()
        return tuple(r[0] for r in st.get("gl") or ()) if st.get("graph") else ()

    def layer_state(self, layer: str) -> str:
        """The state a graph layer is in. Raises ``KeyError`` for an unknown
        layer."""
        row = self._layer(str(layer), "layer_state()")
        if row is None:
            raise KeyError(f"the graph's layers arrive next frame; {layer!r} isn't known yet")
        return row[1]

    def layer_weight(self, layer: str) -> float:
        """How strongly a graph layer shows over the ones below, 0 to 1."""
        row = self._layer(str(layer), "layer_weight()")
        return 1.0 if row is None else float(row[5])

    def set_layer_weight(self, layer: str, weight: float) -> None:
        """Fades a graph layer in or out (0 hides it, 1 shows it fully).
        The first layer always shows fully."""
        layer = str(layer)
        weight = min(max(float(weight), 0.0), 1.0)
        row = self._layer(layer, "set_layer_weight()")
        self._e._anim_cmd(["layer_weight", layer, weight])
        if row is not None:
            row[5] = weight

    def play_state(self, state: str, layer: str | None = None, fade: float = 0.0) -> None:
        """Sends a graph layer (default: the first) straight to ``state``,
        crossfading over ``fade`` seconds, whatever its transitions say.
        Raises ``KeyError`` for an unknown layer or state."""
        state = str(state)
        fade = max(0.0, float(fade))
        row = self._layer(None if layer is None else str(layer), "play_state()")
        if row is not None:
            if state not in row[6]:
                raise KeyError(
                    f"the layer {row[0]!r} has no state {state!r}; it has: {', '.join(row[6])}"
                )
            row[3] = row[1] if fade > 0 else None  # fading from
            row[4] = 0.0 if fade > 0 else 1.0
            row[1], row[2] = state, 0.0
        self._e._anim_cmd(["play_state", "" if layer is None else str(layer), state, fade])

    def __repr__(self):
        if self.graph:
            return f"Animation({self._e.name!r}, graph={self.graph!r}, state={self.state!r})"
        return f"Animation({self._e.name!r}, clip={self.clip!r})"


class EntityZone:
    """An entity's Force Zone as a script sees it (``entity.zone``).

    ``kind`` is ``"directional"`` (wind, a current), ``"radial"`` (a pull to
    the centre; negative strength pushes away) or ``"impulse"`` (a jump
    pad: a launch on entering). Scripts can switch it and retune it::

        fan.zone.enabled = not fan.zone.enabled
        current.zone.direction = (-1, 0, 0)  # turn the current around
    """

    __slots__ = ("_e",)

    def __init__(self, entity):
        self._e = entity

    def _st(self):
        return self._e._zone_state() or {}

    @property
    def kind(self) -> str:
        """``"directional"``, ``"radial"`` or ``"impulse"``."""
        return str(self._st().get("kind", "directional"))

    @property
    def falloff(self) -> str:
        """``"none"``, ``"linear"`` or ``"smooth"``: how it fades to the edge."""
        return str(self._st().get("fall", "none"))

    @property
    def enabled(self) -> bool:
        """Whether it pushes; set False to switch it off."""
        return bool(self._st().get("on", True))

    @enabled.setter
    def enabled(self, on: bool) -> None:
        self._e._zone_set("on", bool(on))

    @property
    def strength(self) -> float:
        """m/s² (directional, radial) or take-off speed in m/s (impulse)."""
        return float(self._st().get("str", 0.0))

    @strength.setter
    def strength(self, value: float) -> None:
        v = float(value)
        if v != v or v in (float("inf"), float("-inf")):
            raise ValueError("strength must be a number")
        self._e._zone_set("str", v)

    @property
    def direction(self) -> Vec3:
        """Which way it pushes, in the entity's own axes (unit length)."""
        d = self._st().get("dir") or (0.0, 1.0, 0.0)
        return (float(d[0]), float(d[1]), float(d[2]) if len(d) > 2 else 0.0)

    @direction.setter
    def direction(self, value: Iterable[float]) -> None:
        d = [float(x) for x in value]
        if len(d) == 2:
            d.append(0.0)
        if len(d) != 3 or any(x != x for x in d):
            raise ValueError("direction takes 2 or 3 numbers")
        n = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) ** 0.5
        if n <= 1e-9 or n == float("inf"):
            raise ValueError("direction can't be zero")
        self._e._zone_set("dir", [d[0] / n, d[1] / n, d[2] / n])

    def __repr__(self):
        return f"ForceZone({self._e.name!r}, {self.kind}, strength={self.strength:g})"


class VolumeHit:
    """Something a hit volume touched, as ``on_hit(entity, ctx, hit)`` gets
    it: ``volume`` (the volume's name, else its entity's), ``entity`` (the
    entity with the volume), ``other`` (what it touched; None if that's
    gone), ``point`` (where, in the world) and ``direction`` (which way the
    volume was moving, unit length). The engine only says what was touched:
    the game decides what a hit means (damage, a kick, a switch)."""

    __slots__ = ("volume", "entity", "other", "point", "direction", "seq")

    #: None: a hit volume's hit, not a shot's (:class:`ShotHit` has the
    #: shot), so ``hit.projectile is not None`` tells them apart.
    projectile = None

    volume: str
    entity: Entity
    other: Entity | None
    point: Vec3
    direction: Vec3
    seq: int

    def __init__(self, volume, entity, other, point, direction, seq=0):
        self.volume = str(volume)
        self.entity = entity
        self.other = other
        self.point = (float(point[0]), float(point[1]), float(point[2]))
        self.direction = (float(direction[0]), float(direction[1]), float(direction[2]))
        self.seq = int(seq)

    def __repr__(self):
        return f"VolumeHit({self.volume!r} -> {getattr(self.other, 'name', None)!r})"


class ShotHit(VolumeHit):
    """Something a projectile struck, as ``on_hit(entity, ctx, hit)`` gets
    it on the shooter (and on the shot, if it has a script): ``volume``
    (the Projectile's name, else the shot entity's), ``entity`` and
    ``projectile`` (the shot), ``owner`` (who fired it, or None),
    ``other`` (what it struck; None if that's gone), ``point`` (where, on
    the surface), ``normal`` (the surface's, pointing out of it),
    ``direction`` (which way the shot was going), ``velocity`` (m/s, as it
    struck) and ``outcome``: ``"flying"`` (it bounced on), ``"resting"``,
    ``"stuck"`` or ``"parked"`` (it's gone). Tell it from a hit volume's
    with ``isinstance(hit, ShotHit)`` or ``hit.projectile is not None``.
    """

    __slots__ = ("projectile", "owner", "normal", "velocity", "outcome")

    projectile: Entity | None
    owner: Entity | None
    normal: Vec3
    velocity: Vec3
    outcome: str

    def __init__(self, name, shot, owner, other, point, normal, direction, velocity,
                 outcome, seq=0):
        super().__init__(name, shot, other, point, direction, seq)
        self.projectile = shot
        self.owner = owner
        self.normal = (float(normal[0]), float(normal[1]), float(normal[2]))
        self.velocity = (float(velocity[0]), float(velocity[1]), float(velocity[2]))
        self.outcome = str(outcome)

    def __repr__(self):
        return (f"ShotHit({self.volume!r} -> {getattr(self.other, 'name', None)!r}, "
                f"{self.outcome})")


def _finite(value: Any, what: str) -> float:
    v = float(value)
    if v != v or v in (float("inf"), float("-inf")):
        raise ValueError(f"{what} must be a number")
    return v


def _motor_setting(name: str, doc: str) -> property:
    """A Character Motor setting as a read-write property."""

    def get(self) -> float:
        return float(self._st().get(name, 0.0))

    def put(self, value: float) -> None:
        v = max(0.0, _finite(value, name))
        if name == "air_control":
            v = min(v, 1.0)
        self._e._motor_setting(name, v)

    return property(get, put, doc=doc)


class EntityMotor:
    """An entity's Character Motor as a script sees it (``entity.motor``).

    Say where to go; the engine does the rest, every physics step (easing
    up to speed and back down, steering less in the air, turning to face
    the way it walks, coyote time, a jump buffer, gravity)::

        x = ctx.input.axis("a", "d")
        z = ctx.input.axis("w", "s")
        entity.motor.move(x, z)          # stays as set until changed
        if ctx.input.pressed("space"):
            entity.motor.jump()          # now, or on landing
        if entity.motor.grounded: ...

    Settings can be retuned as it runs (``entity.motor.speed = 9`` to
    sprint). ``entity.motor.velocity = (0, 12, 0)`` launches it: it goes
    on from there.
    """

    __slots__ = ("_e",)

    def __init__(self, entity):
        self._e = entity

    def _st(self):
        return self._e._motor_state() or {}

    def move(self, x: float, z: float = 0.0) -> None:
        """Walk along ``x`` (+X) and ``z`` (+Z; forward is -Z), each -1..1,
        until asked otherwise (``move(0, 0)`` stops). Longer than 1 is
        shortened to 1. A side-on (2D) character uses ``x`` only."""
        self._e._motor_set("mv", [_finite(x, "x"), _finite(z, "z")])

    def stop(self) -> None:
        """Stop walking (it slows down as its deceleration says)."""
        self.move(0.0, 0.0)

    def jump(self) -> None:
        """Jump: at once when it stands (or just walked off a ledge), else
        as soon as it lands within ``jump_buffer`` seconds."""
        self._e._motor_set("j", True)

    @property
    def moving(self) -> tuple[float, float]:
        """Where it's asked to walk: ``(x, z)``."""
        w = self._st().get("w") or (0.0, 0.0)
        return (float(w[0]), float(w[1]))

    @property
    def grounded(self) -> bool:
        """Whether it stood on something (and wasn't going up) at its last
        physics step."""
        return bool(self._st().get("g", False))

    @property
    def velocity(self) -> Vec3:
        """Its velocity at its last physics step (m/s). Set it for a
        knockback, a dash or a launch; it eases back to walking."""
        v = self._st().get("v") or (0.0, 0.0, 0.0)
        return (float(v[0]), float(v[1]), float(v[2]))

    @velocity.setter
    def velocity(self, value: Iterable[float]) -> None:
        v = [_finite(x, "velocity") for x in _vec(value, 3)]
        self._e._motor_set("vel", v)

    speed = _motor_setting("speed", "Top walking speed (m/s).")
    acceleration = _motor_setting("acceleration", "How quickly it gets up to speed (m/s²).")
    deceleration = _motor_setting(
        "deceleration", "How quickly it stops when no longer asked to walk (m/s²)."
    )
    air_control = _motor_setting("air_control", "How much steering it keeps in the air (0..1).")
    turn_speed = _motor_setting(
        "turn_speed", "How quickly it turns to face where it walks (0: never; 3D only)."
    )
    jump_speed = _motor_setting("jump_speed", "Take-off speed of a jump (m/s upwards).")
    gravity = _motor_setting("gravity", "How quickly it falls (m/s²).")
    max_fall_speed = _motor_setting("max_fall_speed", "The fastest it falls (m/s).")
    coyote_time = _motor_setting(
        "coyote_time", "Seconds after walking off a ledge it can still jump."
    )
    jump_buffer = _motor_setting(
        "jump_buffer", "Seconds a jump asked for just before landing still counts."
    )

    def __repr__(self):
        return f"Motor({self._e.name!r}, speed={self.speed:g})"


class EntityHitVolume:
    """An entity's hit volume as a script sees it (``entity.hit_volume``).

    It reports what it touches only while ``active``; each thing once per
    activation. Animation events and keyframe clips usually switch it, but
    a script can too::

        spikes.hit_volume.active = not spikes.hit_volume.active
        fist.hit_volume.restart()  # the combo's next swing: hit them again
    """

    __slots__ = ("_e",)

    def __init__(self, entity):
        self._e = entity

    def _st(self):
        return self._e._record.get("hv") or {}

    @property
    def name(self) -> str:
        """The name hits carry: the volume's own, else its entity's."""
        return str(self._st().get("name") or self._e.name)

    @property
    def shape(self) -> str:
        """``"sphere"``, ``"box"`` or ``"capsule"``."""
        return str(self._st().get("shape", "sphere"))

    @property
    def active(self) -> bool:
        """Whether it's on (with this frame's own writes)."""
        w = self._e._hv_w or {}
        if w.get("rs"):
            return True
        if "on" in w:
            return bool(w["on"])
        return bool(self._st().get("on", False))

    @active.setter
    def active(self, on: bool) -> None:
        self._e._hv_set("on", bool(on))

    @property
    def activations(self) -> int:
        """How many times it has switched on (or restarted) so far."""
        return int(self._st().get("n", 0))

    @property
    def hits(self) -> list[VolumeHit]:
        """Its latest hits (up to 16), oldest first."""
        host = self._e._host
        return [
            VolumeHit(vol or self.name, self._e,
                      host.entities.get(host._script_id(int(o))) if o is not None else None,
                      p, d, seq)
            for seq, o, p, d, vol in (self._st().get("hits") or ())
        ]

    def restart(self) -> None:
        """Starts a new activation: on, and what it already hit can be hit
        again (a combo's next swing, a hazard's next pulse)."""
        self._e._hv_set("rs", True)

    def __repr__(self):
        return f"HitVolume({self.name!r}, {self.shape}, active={self.active})"


class VehicleWheel:
    """One wheel of ``entity.vehicle`` as the last physics step left it."""

    __slots__ = ("grounded", "spin", "steer", "suspension")

    def __init__(self, rec: dict) -> None:
        #: Whether it touches the ground.
        self.grounded = bool(rec.get("on", False))
        #: How far it has rolled (radians; grows driving forward).
        self.spin = float(rec.get("spin", 0.0))
        #: How far it's turned (degrees, positive right).
        self.steer = float(rec.get("steer", 0.0))
        #: The suspension's length now (m): shorter when compressed.
        self.suspension = float(rec.get("susp", 0.0))

    def __repr__(self):
        return (f"VehicleWheel(grounded={self.grounded}, steer={self.steer:.1f}, "
                f"suspension={self.suspension:.3f})")


def _input(value: Any, low: float, what: str) -> float:
    v = float(value)
    if v != v or v in (float("inf"), float("-inf")):
        raise ValueError(f"{what} must be a number")
    return max(low, min(1.0, v))


class EntityVehicle:
    """An entity's Vehicle as a script sees it (``entity.vehicle``).

    Set the inputs every frame you drive it; they stay as set::

        car.vehicle.throttle = 1.0       # -1..1: negative brakes, then reverses
        car.vehicle.steer = -0.5         # -1..1: positive turns right
        car.vehicle.brake = 1.0          # 0..1
        if car.vehicle.speed > 15: ...   # m/s along its forward

    Setting an input hands the vehicle to the script: the default keys
    and gamepad stop driving it (``controls = True`` gives it back).
    """

    __slots__ = ("_e",)

    def __init__(self, entity):
        self._e = entity

    def _st(self):
        return self._e._vehicle_state() or {}

    @property
    def throttle(self) -> float:
        """The engine input, -1..1 (negative: brake, then reverse)."""
        return float(self._st().get("t", 0.0))

    @throttle.setter
    def throttle(self, value: float) -> None:
        self._e._vehicle_set("t", _input(value, -1.0, "throttle"))

    @property
    def steer(self) -> float:
        """The steering input, -1..1 (positive turns right)."""
        return float(self._st().get("s", 0.0))

    @steer.setter
    def steer(self, value: float) -> None:
        self._e._vehicle_set("s", _input(value, -1.0, "steer"))

    @property
    def brake(self) -> float:
        """The brake input, 0..1."""
        return float(self._st().get("b", 0.0))

    @brake.setter
    def brake(self, value: float) -> None:
        self._e._vehicle_set("b", _input(value, 0.0, "brake"))

    @property
    def controls(self) -> bool:
        """Whether the default keys and gamepad drive it."""
        return bool(self._st().get("ctl", True))

    @controls.setter
    def controls(self, on: bool) -> None:
        self._e._vehicle_set("ctl", bool(on))

    @property
    def speed(self) -> float:
        """Speed along its forward (m/s; negative reversing)."""
        return float(self._st().get("speed", 0.0))

    @property
    def grounded(self) -> bool:
        """Whether any wheel touches the ground (2D cars: always)."""
        return bool(self._st().get("gnd", False))

    @property
    def steering(self) -> float:
        """The steering as it is now, -1..1: it eases toward ``steer``."""
        return float(self._st().get("steering", 0.0))

    @property
    def wheels(self) -> list[VehicleWheel]:
        """Each wheel (3D) as the last physics step left it."""
        return [VehicleWheel(w) for w in self._st().get("wheels") or ()]

    def drive(self, throttle: float = 0.0, steer: float = 0.0, brake: float = 0.0) -> None:
        """Sets all three inputs at once."""
        self.throttle = throttle
        self.steer = steer
        self.brake = brake

    def __repr__(self):
        return f"Vehicle({self._e.name!r}, speed={self.speed:.2f})"


class EntityJoint:
    """``entity.joint``: the entity's Joint and how it's holding up.

    Reads come from the start of the frame (plus this frame's own
    writes); writes apply after every script has run::

        door.joint.motor_target = 1.6       # swing open
        if door.joint.angle > 1.5: ...
        bridge_plank.joint.enabled = False  # let go
    """

    __slots__ = ("_e",)

    def __init__(self, entity):
        self._e = entity

    def _st(self):
        return self._e._joint_state() or {}

    @property
    def kind(self) -> str:
        """``"hinge"``, ``"ball"``, ``"slider"``, ``"fixed"``, ``"rope"`` or ``"spring"``."""
        return str(self._st().get("kind", "hinge"))

    @property
    def connected(self) -> str | None:
        """The name of the entity it holds on to (None = the world)."""
        return self._st().get("to")

    @connected.setter
    def connected(self, name: str | None) -> None:
        self._e._joint_set("to", None if name is None else str(name))

    @property
    def value(self) -> float:
        """A hinge's angle (radians), a slider's position (metres) or, for
        the others, how far apart its two anchors are."""
        return float(self._st().get("value", 0.0))

    @property
    def angle(self) -> float:
        """A hinge's angle in radians from where it started (same as ``value``)."""
        return self.value

    @property
    def attached(self) -> bool:
        """Whether it's holding two things together right now."""
        return bool(self._st().get("attached", False))

    @property
    def broken(self) -> bool:
        """Whether it snapped past its ``break_force``."""
        return bool(self._st().get("broken", False))

    @property
    def force(self) -> float:
        """The force it held with last step, in newtons."""
        return float(self._st().get("force", 0.0))

    @property
    def enabled(self) -> bool:
        """Whether it holds at all; set False to let go."""
        return bool(self._st().get("on", True))

    @enabled.setter
    def enabled(self, on: bool) -> None:
        self._e._joint_set("on", bool(on))

    @property
    def motor_speed(self) -> float | None:
        """The motor's speed (rad/s or m/s), or None without a motor.
        Setting it drives at that speed; None removes the motor."""
        m = self._st().get("motor")
        return None if m is None else float(m[0])

    @motor_speed.setter
    def motor_speed(self, speed: float | None) -> None:
        self._e._joint_set("motor", None if speed is None else [float(speed), None])

    @property
    def motor_target(self) -> float | None:
        """The angle / position the motor pulls to, or None. Setting it
        pulls there; None removes the motor."""
        m = self._st().get("motor")
        return None if m is None or m[1] is None else float(m[1])

    @motor_target.setter
    def motor_target(self, target: float | None) -> None:
        if target is None:
            self._e._joint_set("motor", None)
        else:
            m = self._st().get("motor")
            speed = float(m[0]) if m is not None else 0.0
            self._e._joint_set("motor", [speed, float(target)])

    @property
    def limits(self) -> tuple[float, float] | None:
        """``(min, max)`` angle (radians) or slide (metres), or None."""
        lim = self._st().get("limits")
        return None if lim is None else (float(lim[0]), float(lim[1]))

    @limits.setter
    def limits(self, value: Iterable[float] | None) -> None:
        if value is None:
            self._e._joint_set("limits", None)
        else:
            lo, hi = _vec(value, 2)
            self._e._joint_set("limits", [min(lo, hi), max(lo, hi)])

    @property
    def break_force(self) -> float:
        """Newtons that snap it (0 = unbreakable)."""
        return float(self._st().get("bf", 0.0))

    @break_force.setter
    def break_force(self, newtons: float) -> None:
        self._e._joint_set("bf", max(0.0, float(newtons)))

    def __repr__(self):
        return f"Joint({self._e.name!r}, {self.kind})"


# What an entity's writes can be without touching any of its components
# (every component request marks the entity with its own key).
_PLAIN_DIRTY = frozenset(("p", "r", "s", "v", "cam", "hid", "sol", "ts", "attrs", "att"))

# What `Entity._begin` resets every frame (besides its record, values
# and dirty set).
_FRAME_RESET = {
    "_attrs": None,
    "_audio": None,
    "_anim": None,
    "_anim_st": None,
    "_joint_st": None,
    "_joint_read": False,
    "_joint_w": None,
    "_zone_st": None,
    "_zone_read": False,
    "_zone_w": None,
    "_mot_st": None,
    "_mot_read": False,
    "_mot_w": None,
    "_hv_w": None,
    "_veh_st": None,
    "_veh_read": False,
    "_veh_w": None,
    "_nav_w": None,
    "_rag_w": None,
    "_spr_w": None,
    "_video_w": None,
    "_drop": None,
}


class Entity:
    """A scene entity as seen by a script.

    One handle per entity lives for the whole run, so ``state`` survives
    between frames, and every script sees the same handle (and its writes).
    """

    def __setattr__(self, name, value):
        # entity.positon = ... would otherwise just make a new Python
        # attribute that nothing reads: say so, once per line.
        if name[0] != "_" and name not in _ENTITY_FIELDS and name not in self.__dict__:
            _unknown_entity_attribute(self, name)
        object.__setattr__(self, name, value)

    def __init__(self, host, entity_id):
        self._host = host
        self.id = entity_id
        self.name = ""
        self.script = None
        self.state = {}
        self._transform = Transform(self)
        self._record = {}
        self._vals = {}
        self._attrs = None
        self._dirty = set()
        self._audio = None
        self._anim = None
        self._anim_st = None
        self._despawn = False
        self._ev_seen = 0  # the last animation event delivered
        self._joint_st: dict[str, Any] | None = None
        self._joint_read = False
        self._joint_w: dict[str, Any] | None = None
        self._joint_was_broken = False
        self._hit_seen = 0  # the last hit delivered
        self._hv_w: dict[str, Any] | None = None
        self._zone_st: dict[str, Any] | None = None
        self._zone_read = False
        self._zone_w: dict[str, Any] | None = None
        self._mot_st: dict[str, Any] | None = None
        self._mot_read = False
        self._mot_w: dict[str, Any] | None = None
        self._veh_st: dict[str, Any] | None = None
        self._veh_read = False
        self._veh_w: dict[str, Any] | None = None
        self._nav_w: dict[str, Any] | None = None
        self._rag_w: dict[str, Any] | None = None
        self._spr_w: dict[str, Any] | None = None
        self._video_w: list[list[Any]] | None = None
        self._drop: float | None = None

    def _begin(self, record):
        """Starts a frame from a fresh record."""
        d = self.__dict__
        d.update(_FRAME_RESET)
        d["_record"] = record
        d["_vals"] = {}
        d["_dirty"] = set()
        d["name"] = record.get("name") or ""
        d["script"] = record.get("script")

    def _read(self, key, default=None):
        vals = self._vals
        v = vals.get(key, _MISSING)
        if v is _MISSING:
            v = self._record.get(key)
            v = default if v is None else _tuple(v)
            vals[key] = v
        return v

    def _write(self, key, value):
        self._vals[key] = value
        self._dirty.add(key)

    @property
    def transform(self) -> Transform:
        """Position, rotation (``rotation_euler``, radians) and scale."""
        return self._transform

    @transform.setter
    def transform(self, value: Any) -> None:
        # Any transform-like object: ours, the engine's Transform, ...
        self._transform.position = value.position
        if hasattr(value, "rotation_euler"):
            self._transform.rotation_euler = value.rotation_euler
        if hasattr(value, "scale"):
            self._transform.scale = value.scale

    @property
    def visible(self) -> bool:
        """Whether it's drawn (and seen by raycasts and other physics
        queries). False hides it and everything attached under it; its
        colliders still block. Cutscenes' Visibility tracks set it too."""
        return not self._read("hid", False)

    @visible.setter
    def visible(self, on: bool) -> None:
        self._write("hid", not bool(on))

    @property
    def solid(self) -> bool:
        """Whether its collider is on: it blocks, is struck by shots and hit
        volumes, and is seen by rays. False lets everything through (a door
        that opened, a foe that fell). True for an entity with no collider;
        setting it then does nothing."""
        return bool(self._read("sol", True))

    @solid.setter
    def solid(self, on: bool) -> None:
        self._write("sol", bool(on))

    @property
    def time_scale(self) -> float | None:
        """Its own pace, left out of the world's time scale and freezes:
        ``1`` keeps it at full speed while ``ctx.time.scale`` slows the
        world (the player in a bullet time, a pause menu's entity), ``0.5``
        half speed. Its animation, sprite, particles, timers and tweens and
        its script's ``ctx.time.delta`` follow it; physics bodies stay on
        the world's clock. None (the default) follows the world. Not saved
        with the scene; set it from ``start``."""
        v = self._read("ts")
        return None if v is None else float(v)

    @time_scale.setter
    def time_scale(self, value: float | None) -> None:
        self._write("ts", None if value is None else _time_scale(value, "time_scale"))

    @property
    def character_velocity(self) -> Vec3 | None:
        """The Character Controller's velocity, or None without one."""
        return self._read("v")

    @character_velocity.setter
    def character_velocity(self, v: Iterable[float]) -> None:
        self._write("v", _vec(v, 3))

    @property
    def grounded(self) -> bool:
        """True when a character is standing on something."""
        return bool(self._read("g", False))

    @property
    def ground(self) -> Entity | None:
        """What a character stands on (a platform, a conveyor ...), or None
        in the air. Lifts and spinning platforms carry what stands on them."""
        gid = self._read("gnd")
        if gid is None:
            return None
        return self._host.entities.get(self._host._script_id(int(gid)))

    @property
    def zone_force(self) -> Vec3:
        """The push (m/s²) Force Zones give this character now: add
        ``zone_force * dt`` to your velocity. (0, 0, 0) outside them.
        Physics bodies get pushed by themselves; characters move as their
        script says, so they read it."""
        f = self._read("push")
        return (0.0, 0.0, 0.0) if f is None else (float(f[0]), float(f[1]), float(f[2]))

    @property
    def launched(self) -> Vec3 | None:
        """The take-off velocity a jump pad (an impulse Force Zone) gave this
        character this frame, or None. Set your velocity from it::

            if entity.launched:
                s["vx"], s["vy"] = entity.launched[0], entity.launched[1]
        """
        v = self._read("launch")
        return None if v is None else (float(v[0]), float(v[1]), float(v[2]))

    @property
    def zone(self) -> EntityZone | None:
        """The entity's Force Zone (``enabled``, ``strength``, ``direction``,
        ``kind``, ``falloff``), or None without one."""
        return EntityZone(self) if self._zone_state() is not None else None

    def _zone_state(self) -> dict[str, Any] | None:
        """This frame's Force Zone (a dict our own writes update), or None."""
        if not self._zone_read:
            self._zone_read = True
            rec = self._record.get("zone")
            self._zone_st = None if rec is None else dict(rec)
        return self._zone_st

    def _zone_set(self, key, value):
        st = self._zone_state()
        if st is None:
            raise AttributeError(f"{self.name!r} has no ForceZone")
        st[key] = value
        if self._zone_w is None:
            self._zone_w = {}
        self._zone_w[key] = value
        self._dirty.add("zone")

    @property
    def motor(self) -> EntityMotor | None:
        """The entity's Character Motor (``move(x, z)``, ``jump()``,
        ``grounded``, ``velocity``, its settings), or None without one."""
        return EntityMotor(self) if self._motor_state() is not None else None

    def _motor_state(self) -> dict[str, Any] | None:
        """This frame's Character Motor (a dict our own writes update), or
        None."""
        if not self._mot_read:
            self._mot_read = True
            rec = self._record.get("mot")
            self._mot_st = None if rec is None else dict(rec)
        return self._mot_st

    def _motor_w(self) -> dict[str, Any]:
        if self._motor_state() is None:
            raise AttributeError(f"{self.name!r} has no CharacterMotor")
        if self._mot_w is None:
            self._mot_w = {}
        self._dirty.add("mot")
        return self._mot_w

    def _motor_set(self, key, value):
        w = self._motor_w()
        w[key] = value
        st = self._mot_st
        if key == "mv":
            st["w"] = list(value)
        elif key == "vel":
            st["v"] = list(value)

    def _motor_setting(self, name, value):
        self._motor_w().setdefault("set", {})[name] = value
        self._mot_st[name] = value

    @property
    def hit_volume(self) -> EntityHitVolume | None:
        """The entity's hit volume (``active``, ``name``, ``shape``,
        ``activations``, ``hits``, ``restart()``), or None without one. What
        it touches comes to ``on_hit(entity, ctx, hit)``."""
        return EntityHitVolume(self) if self._record.get("hv") is not None else None

    def _hv_set(self, key, value):
        if self._record.get("hv") is None:
            raise AttributeError(f"{self.name!r} has no HitVolume")
        if self._hv_w is None:
            self._hv_w = {}
        self._hv_w[key] = value
        self._dirty.add("hv")

    @property
    def vehicle(self) -> EntityVehicle | None:
        """The entity's Vehicle (``throttle``, ``steer``, ``brake`` to drive;
        ``speed``, ``grounded``, ``wheels`` to read), or None without one."""
        return EntityVehicle(self) if self._vehicle_state() is not None else None

    def _vehicle_state(self) -> dict[str, Any] | None:
        """This frame's vehicle (a dict our own writes update), or None."""
        if not self._veh_read:
            self._veh_read = True
            rec = self._record.get("veh")
            self._veh_st = None if rec is None else dict(rec)
        return self._veh_st

    def _vehicle_set(self, key, value):
        st = self._vehicle_state()
        if st is None:
            raise AttributeError(f"{self.name!r} has no Vehicle")
        st[key] = value
        if key != "ctl":
            st["ctl"] = False  # the script drives it now
        if self._veh_w is None:
            self._veh_w = {}
        self._veh_w[key] = value
        self._dirty.add("veh")

    @property
    def attributes(self) -> Attributes:
        """Custom values from the Inspector; read and write like a dict."""
        if self._attrs is None:
            raw = self._record.get("attrs")
            attrs = self._attrs = Attributes(self, raw or {})
            for k, v in attrs.items():
                if type(v) is list:  # from a JSON record (Oberon)
                    dict.__setitem__(attrs, k, tuple(v))
        return self._attrs

    @attributes.setter
    def attributes(self, values: dict[str, Any]) -> None:
        self._attrs = Attributes(self, {k: _tuple(v) for k, v in dict(values).items()})
        self._dirty.add("attrs")

    @property
    def camera(self) -> Camera | None:
        """This entity's Camera, or None if it has no Camera component."""
        return Camera(self) if self._read("cam") is not None else None

    @property
    def camera_3d(self) -> Any:
        """The engine's ``Camera3D`` (``run_scene`` only; prefer ``camera``)."""
        return self._host.backend.camera_3d(self)

    @camera_3d.setter
    def camera_3d(self, value: Any) -> None:
        self._write("cam", (*_vec(value.position, 3), *_vec(value.target, 3), float(value.fov)))

    @property
    def audio(self) -> EntityAudio | None:
        """This entity's Audio Source: ``play()``, ``stop()``, ``playing``."""
        return EntityAudio(self)

    @property
    def video(self) -> "EntityVideo | None":
        """This entity's Video Player: ``play()``, ``pause()``, ``skip()``,
        ``seek(t)``, ``playing``, ``finished``, ``time``. None without one."""
        return EntityVideo(self) if self._record.get("vid") is not None else None

    @property
    def net(self) -> "EntityNet":
        """This entity's place in a network game: ``mine`` (this machine
        simulates it: script its movement only when it's yours), ``id``,
        ``owner``, ``authority``, ``velocity`` and ``relevant``. Offline, or for entities
        without a Network Object, everything is ``mine``."""
        return EntityNet(self._record.get("net"))

    @property
    def animation(self) -> EntityAnimation | None:
        """This entity's animated model: ``play(clip, loop=True, fade=0,
        speed=None)``, ``stop(fade=0)``, ``clip``, ``time``, ``playing``,
        ``speed``, ``clips``. With an animation graph, ``set(name, value)``
        and ``trigger(name)`` steer it and ``state`` / ``layer_state(layer)``
        say where it is. None when its mesh isn't animated."""
        return EntityAnimation(self) if self._anim_state() is not None else None

    def _anim_state(self):
        """This frame's playback (a dict our own requests update), or None."""
        if self._anim_st is None:
            rec = self._record.get("anim")
            if rec is None:
                self._anim_st = False
            else:
                st = dict(rec)
                for key in ("gl", "gp"):  # our requests edit these rows
                    if st.get(key) is not None:
                        st[key] = [list(row) for row in st[key]]
                self._anim_st = st
        return self._anim_st if self._anim_st is not False else None

    def _anim_cmd(self, cmd):
        if self._anim is None:
            self._anim = []
        self._anim.append(cmd)
        self._dirty.add("anim")

    @property
    def joint(self) -> EntityJoint | None:
        """This entity's Joint: ``angle``, ``broken``, ``force``,
        ``enabled``, ``motor_speed``, ``motor_target``, ``limits``. None
        without a Joint component."""
        return EntityJoint(self) if self._joint_state() is not None else None

    def _joint_state(self) -> dict[str, Any] | None:
        """This frame's joint (a dict our own writes update), or None."""
        if not self._joint_read:
            self._joint_read = True
            rec = self._record.get("joint")
            self._joint_st = None if rec is None else dict(rec)
        return self._joint_st

    def _joint_set(self, key, value):
        st = self._joint_state()
        if st is None:
            raise AttributeError(f"{self.name!r} has no Joint")
        st[key] = value
        if self._joint_w is None:
            self._joint_w = {}
        self._joint_w[key] = value
        self._dirty.add("joint")

    @property
    def view(self) -> Any:
        """The engine's own handle for the entity (``run_scene`` only)."""
        return self._record.get("view")

    def attach(
        self,
        to: Any,
        bone: str = "",
        position: Iterable[float] = (0.0, 0.0, 0.0),
        rotation_euler: Iterable[float] = (0.0, 0.0, 0.0),
        scale: Iterable[float] = (1.0, 1.0, 1.0),
    ) -> None:
        """Follows ``bone`` of ``to`` (an entity or its name; no bone: the
        entity itself) from the next frame on, sitting at ``position`` /
        ``rotation_euler`` (radians) / ``scale`` in the bone's space: a
        sword picked up into a hand, a hat put on a head. It keeps its own
        size, whatever the model's. A ``Transform`` can stand in for all
        three: ``hat.attach("Robot", "Head", at.Transform(position=...))``."""
        if hasattr(position, "rotation_euler"):
            t = position
            position, rotation_euler = t.position, t.rotation_euler
            scale = getattr(t, "scale", scale)
        name = to if isinstance(to, str) else getattr(to, "name", None)
        if not name or not isinstance(name, str):
            raise ValueError("attach() needs a named entity (or a name) to follow")
        self._write("att", [name, str(bone), list(_vec(position, 3)),
                            list(_vec(rotation_euler, 3)), list(_vec(scale, 3))])

    def detach(self) -> None:
        """Stops following a bone, staying where it is (from the next frame)."""
        self._write("att", False)

    @property
    def attached_to(self) -> tuple[str, str] | None:
        """What the entity follows, ``(entity name, bone)``, or None."""
        v = self._read("att", None)
        if not v:
            return None
        return (v[0], v[1])

    @property
    def nav(self) -> "EntityNav | None":
        """This entity's Nav Agent: ``go(target)``, ``stop()``,
        ``arrived``, ``path``, ``speed``. None without one."""
        return EntityNav(self) if self._record.get("nav") is not None else None

    @property
    def ragdoll(self) -> "EntityRagdoll | None":
        """This entity's Ragdoll: ``on()``, ``off()``, ``push(impulse,
        bone)``, ``limp``, ``resting``, ``hips``. None without one."""
        return EntityRagdoll(self) if self._record.get("rag") is not None else None

    @property
    def sprite(self) -> "EntitySprite | None":
        """This entity's Sprite: ``play(clip)``, ``stop()``, ``flip_x``,
        ``frame``, ``color``, ``clip``, ``finished``. None without one."""
        return EntitySprite(self) if self._record.get("spr") is not None else None

    def drop_through(self, seconds: float = 0.3) -> None:
        """Lets it fall through one-way platforms (and one-way tiles) for
        ``seconds``: press down to drop off a ledge you're standing on.

        ::

            if ctx.input.pressed("down") and self.entity.grounded:
                self.entity.drop_through()
        """
        seconds = float(seconds)
        if not seconds > 0.0 or seconds == float("inf"):
            raise ValueError(f"drop_through takes a number of seconds above 0, got {seconds}")
        self._drop = max(seconds, self._drop or 0.0)
        self._dirty.add("drop")

    def despawn(self) -> None:
        """Removes the entity from the running scene (after this frame)."""
        self._despawn = True
        self._dirty.add("despawn")

    def _writes(self):
        d = self._dirty
        if not d:
            return None
        w = {"id": self.id}
        if not d <= _PLAIN_DIRTY:
            self._feature_writes(w, d)
        vals = self._vals
        for key in ("p", "r", "s", "v", "cam"):
            if key in d and vals.get(key) is not None:
                w[key] = vals[key]
        if "hid" in d:
            w["hid"] = bool(vals.get("hid"))
        if "sol" in d:
            w["sol"] = bool(vals.get("sol"))
        if "ts" in d:
            w["ts"] = vals.get("ts")
        if "attrs" in d and self._attrs is not None:
            if not _same_attrs(self._attrs, self._record.get("attrs")):
                w["attrs"] = dict(self._attrs)
            elif len(w) == 1 and d == _ATTRS_ONLY:
                return None  # set to what they were: nothing to write
        if "att" in d:
            w["att"] = vals.get("att")
        return w

    def _feature_writes(self, w, d):
        """Adds what was asked of its components (audio, animation, joint,
        zone, ...) to ``w``."""
        if "despawn" in d:
            w["despawn"] = True
        if self._audio is not None:
            w["audio"] = self._audio
        if self._anim:
            w["anim"] = list(self._anim)
        if self._joint_w:
            w["joint"] = dict(self._joint_w)
        if self._zone_w:
            w["zone"] = dict(self._zone_w)
        if self._mot_w:
            mot = dict(self._mot_w)
            if "set" in mot:
                mot["set"] = dict(mot["set"])
            w["mot"] = mot
        if self._hv_w:
            w["hv"] = dict(self._hv_w)
        if self._veh_w:
            w["veh"] = dict(self._veh_w)
        if self._nav_w:
            w["nav"] = dict(self._nav_w)
        if self._rag_w:
            w["rag"] = dict(self._rag_w)
        if self._spr_w:
            w["spr"] = dict(self._spr_w)
        if self._video_w:
            w["vid"] = [list(op) for op in self._video_w]
        if self._drop is not None:
            w["drop"] = self._drop

    def __repr__(self):
        return f"Entity({self.name!r})"


# --------------------------------------------------------------------------
# ctx
# --------------------------------------------------------------------------


class KeySource:
    """Keyboard and mouse state from plain sets (what Oberon sends).

    Drivers with their own input (the engine) pass any object with the same
    methods to :class:`Input`.
    """

    def __init__(self):
        self.down = set()
        self.prev = set()
        self.buttons = set()
        self.prev_buttons = set()
        self.delta = (0.0, 0.0)
        self.locked = False
        self.pos = None
        self.raw = None
        self._finger = None  # the left button as finger 0: [x, y, start_x, start_y]
        self.pads: list[str] = []  # connected gamepads' names

    #: Its touches are the mouse's left button (``ctx.input.device`` stays
    #: ``"keyboard"`` for them).
    touch_from_mouse = True

    def update(self, keys, buttons=(), delta=(0.0, 0.0), locked=False, pos=None, pads=None):
        if pads is not None:
            self.pads = [str(p) for p in pads]
        self.prev, self.down = self.down, set(keys)
        self.prev_buttons, self.buttons = self.buttons, set(buttons)
        self.delta = (float(delta[0]), float(delta[1]))
        self.locked = bool(locked)
        self.pos = None if pos is None else (float(pos[0]), float(pos[1]))
        if self.button_pressed("left"):
            x, y = self.pos or (0.0, 0.0)
            self._finger = [x, y, x, y]
        elif self._finger is not None and self.pos is not None:
            self._finger[0:2] = self.pos

    def gamepad_names(self):
        return self.pads

    def sample_keys(self):
        """Held, pressed and released keys, then the same for mouse
        buttons, as sorted lists (what a replay records)."""
        d, p, b, pb = self.down, self.prev, self.buttons, self.prev_buttons
        return (sorted(d), sorted(d - p), sorted(p - d), sorted(b), sorted(b - pb), sorted(pb - b))

    def touches(self):
        """The left mouse button as finger 0 (there's no touch screen)."""
        held, released = self.button_down("left"), self.button_released("left")
        if self._finger is None or not (held or released):
            return []
        x, y, sx, sy = self._finger
        return [(0, x, y, sx, sy, self.button_pressed("left"), released, True)]

    def key_down(self, k):
        return k in self.down

    def key_pressed(self, k):
        return k in self.down and k not in self.prev

    def key_released(self, k):
        return k in self.prev and k not in self.down

    def button_down(self, b):
        return b in self.buttons

    def button_pressed(self, b):
        return b in self.buttons and b not in self.prev_buttons

    def button_released(self, b):
        return b in self.prev_buttons and b not in self.buttons

    def mouse_delta(self):
        return self.delta

    def mouse_locked(self):
        return self.locked

    def mouse_position(self):
        return self.pos


class Touch:
    """A finger on the screen, from ``ctx.input.touches``.

    ``finger`` is a small number that stays the same while it's down (0
    for the first finger; the lowest free number for the next).
    ``position`` and ``start`` (where it landed) are screen pixels, like
    ``ctx.input.mouse_position``. ``just_started`` is True on the frame it
    lands and ``just_ended`` on the frame it lifts (its last frame in the
    list). ``primary`` marks the finger that also works as the left mouse
    button: the first one down."""

    __slots__ = ("finger", "position", "start", "just_started", "just_ended", "primary")

    def __init__(self, finger, position, start, just_started=False, just_ended=False,
                 primary=False):
        self.finger = int(finger)
        self.position = (float(position[0]), float(position[1]))
        self.start = (float(start[0]), float(start[1]))
        self.just_started = bool(just_started)
        self.just_ended = bool(just_ended)
        self.primary = bool(primary)

    @property
    def moved(self) -> tuple[float, float]:
        """How far it has moved since it landed (dx, dy); +y is down."""
        return (self.position[0] - self.start[0], self.position[1] - self.start[1])

    def __repr__(self):
        x, y = self.position
        state = " started" if self.just_started else " ended" if self.just_ended else ""
        return f"Touch(finger={self.finger}, position=({x:g}, {y:g}){state})"


#: How far a thumbstick is pushed (0 to 1) before it holds its key.
STICK_PRESS = 0.4
#: Pushes shorter than this (a fraction of the stick's reach) count as none.
STICK_DEAD_ZONE = 0.12


def _on_touch_screen():
    """Whether touch controls show by default: on Android, or when
    ``$AUTOMATA_TOUCH_CONTROLS`` says so (``1``: show, ``0``: hide)."""
    env = os.environ.get("AUTOMATA_TOUCH_CONTROLS", "").strip().lower()
    if env in ("1", "true", "on", "yes"):
        return True
    if env in ("0", "false", "off", "no"):
        return False
    return sys.platform == "android" or "ANDROID_PRIVATE" in os.environ


def _side(value, what):
    side = str(getattr(value, "value", value)).strip().lower()
    if side not in ("left", "right"):
        raise ValueError(f'{what} is "left" or "right", not {value!r}')
    return side


class _TouchStick:
    __slots__ = ("side", "keys", "finger", "origin", "vector", "rest", "radius")

    def __init__(self, side, keys):
        self.side = side
        self.keys = keys
        self.finger = None
        self.origin = (0.0, 0.0)
        self.vector = (0.0, 0.0)  # +y is up
        self.rest = (0.0, 0.0)
        self.radius = 1.0

    def strengths(self):
        """How hard each key is held, by name (0 to 1)."""
        x, y = self.vector
        if len(self.keys) == 2:
            left, right = self.keys
            return ((left, max(0.0, -x)), (right, max(0.0, x)))
        up, left, down, right = self.keys
        return ((up, max(0.0, y)), (left, max(0.0, -x)), (down, max(0.0, -y)),
                (right, max(0.0, x)))


class _TouchButton:
    __slots__ = ("key", "label", "fingers", "center", "radius")

    def __init__(self, key, label):
        self.key = key
        self.label = label
        self.fingers = set()
        self.center = (0.0, 0.0)
        self.radius = 1.0


class TouchControls:
    """``ctx.input.touch_controls``: thumbsticks and buttons on the screen
    that hold keys, so a keyboard game plays on a phone unchanged.

    A game's ``build.ron`` sets them up (``touch_controls``), or a script
    does with :meth:`set`::

        ctx.input.touch_controls.set(
            sticks=[{"side": "left", "keys": ["forward", "left", "back", "right"]}],
            buttons=[{"key": "jump", "label": "Jump"}],
        )

    A stick holds its keys (up, left, down, right; or just left, right) as
    it's pushed, and appears where the thumb lands on its half of the
    screen. ``ctx.input.axis`` reads how far it's pushed, so walking speeds
    up smoothly. A button holds its key while a finger is on it. Keys may
    be key names (``"space"``) or actions (``"jump"``); an action also
    holds the keys bound to it. ``look`` makes
    dragging on the free part of one side move ``ctx.input.mouse_delta``,
    for mouse look.

    They show on touch screens (Android) by default; ``show="always"``
    shows them everywhere, where the mouse works them as a finger, and
    ``"never"`` waits for a script to set :attr:`visible`. Fingers on them
    aren't in ``ctx.input.touches`` and don't press the left mouse button.
    """

    def __init__(self, input_):
        self._input = input_
        self._sticks = []
        self._buttons = []
        self._look = None
        self._show = "auto"
        self._visible = None  # a script's choice
        self._size = (1280.0, 720.0)
        self._held = {}  # name -> strength (0..1), this frame
        self._now = set()  # names pressed (held hard enough) this frame
        self._prev = set()
        self._look_fingers = {}  # finger -> last position
        self._look_delta = (0.0, 0.0)
        self._left = False  # the primary finger is on a control
        self._owned = set()  # fingers on a control this frame

    def set(self, sticks=(), buttons=(), look=None, show=None) -> None:
        """Replaces the controls. ``sticks`` are ``{"side": "left",
        "keys": ["w", "a", "s", "d"]}`` (up, left, down, right; or two
        keys, left and right), one per side at most. ``buttons`` are
        ``{"key": "space", "label": "Jump"}`` (up to six, placed around the
        bottom-right corner, the first in the corner). ``look`` is a side,
        or None. ``show`` is ``"auto"`` (touch screens), ``"always"`` or
        ``"never"``."""
        parsed = []
        for stick in sticks or ():
            side = _side(stick.get("side", "left"), "a stick's side")
            keys = [str(k) for k in stick.get("keys", ())]
            if len(keys) not in (2, 4) or not all(k.strip() for k in keys):
                raise ValueError(f"a stick has four keys (up, left, down, right) or two "
                                 f"(left, right), not {keys!r}")
            if any(s.side == side for s in parsed):
                raise ValueError(f"there's already a stick on the {side}")
            parsed.append(_TouchStick(side, keys))
        made = []
        for button in buttons or ():
            key = str(button.get("key", "")).strip()
            if not key:
                raise ValueError(f"a button needs a key, like {{'key': 'space'}}: {button!r}")
            label = button.get("label")
            made.append(_TouchButton(key, str(label) if label else key))
        if len(made) > 6:
            raise ValueError(f"up to 6 touch buttons fit, not {len(made)}")
        side = None if look is None or look is False else _side(look, "look")
        if side is not None and any(s.side == side for s in parsed):
            raise ValueError(f"look and a stick can't share the {side} side")
        mode = "auto" if show is None else str(show).strip().lower()
        if mode not in ("auto", "always", "never"):
            raise ValueError(f'show is "auto", "always" or "never", not {show!r}')
        self._release()
        self._sticks, self._buttons, self._look, self._show = parsed, made, side, mode

    @property
    def configured(self) -> bool:
        """Whether there are any controls to show."""
        return bool(self._sticks or self._buttons or self._look)

    @property
    def visible(self) -> bool:
        """Whether they're on the screen and working. Set it to show or
        hide them (a settings screen's "Touch controls" switch)."""
        if not self.configured:
            return False
        if self._visible is not None:
            return self._visible
        return self._show == "always" or (self._show == "auto" and _on_touch_screen())

    @visible.setter
    def visible(self, value: bool) -> None:
        self._visible = bool(value)
        if not self._visible:
            self._release()

    def stick(self, side: str = "left") -> tuple[float, float]:
        """How far the stick on ``side`` is pushed: (x, y) from -1 to 1, +y
        up (away from the player), (0, 0) when no thumb is on it."""
        side = _side(side, "side")
        for s in self._sticks:
            if s.side == side:
                return s.vector
        return (0.0, 0.0)

    def __repr__(self):
        return (f"TouchControls(sticks={len(self._sticks)}, buttons={len(self._buttons)}, "
                f"look={self._look!r}, visible={self.visible})")

    # --- frames -----------------------------------------------------------

    def _release(self):
        self._owned = set()
        for s in self._sticks:
            s.finger, s.vector = None, (0.0, 0.0)
        for b in self._buttons:
            b.fingers.clear()
        self._look_fingers = {}
        self._held = {}
        self._now = set()
        self._left = False

    def _layout(self, size):
        w, h = float(size[0]), float(size[1])
        self._size = (w, h)
        m = min(w, h)
        margin, stick_r, button_r = 0.05 * m, 0.15 * m, 0.085 * m
        cluster = 0.0
        if self._buttons:
            first = self._buttons[0]
            first.radius = button_r * 1.2
            corner = (w - margin - first.radius, h - margin - first.radius)
            first.center = corner
            others = self._buttons[1:]
            gap = 0.035 * m
            dist = first.radius + button_r + gap
            if len(others) > 1:
                step = math.pi / 2 / (len(others) - 1)
                dist = max(dist, (2 * button_r + gap) / (2 * math.sin(step / 2)))
            for i, b in enumerate(others):
                angle = math.pi - (i * math.pi / 2 / max(1, len(others) - 1))
                b.radius = button_r
                b.center = (corner[0] + dist * math.cos(angle),
                            corner[1] - dist * math.sin(angle))
            cluster = (dist + button_r if others else 0.0) + first.radius + margin
        for s in self._sticks:
            s.radius = stick_r
            y = h - margin - stick_r
            if s.side == "left":
                s.rest = (margin + stick_r, y)
            else:
                s.rest = (w - max(margin, cluster) - stick_r, y)

    def _button_at(self, x, y):
        best, best_d = None, None
        for b in self._buttons:
            d = math.hypot(x - b.center[0], y - b.center[1])
            if d <= b.radius * 1.15 and (best_d is None or d < best_d):
                best, best_d = b, d
        return best

    def _claim(self, finger, x, y):
        """Gives a finger that just landed to the control under it."""
        button = self._button_at(x, y)
        if button is not None:
            button.fingers.add(finger)
            return True
        w, h = self._size
        side = "left" if x < w / 2 else "right"
        if y > h * 0.3:
            for s in self._sticks:
                if s.side == side and s.finger is None:
                    r = s.radius
                    # The base stays on the screen however close to an edge
                    # the thumb lands.
                    s.finger = finger
                    s.origin = (min(max(x, r), w - r), min(max(y, r), h - r))
                    return True
        if self._look == side and y > h * 0.15:
            self._look_fingers[finger] = (x, y)
            return True
        return False

    def _update(self, touches, size, ui_has_left):
        """Reads this frame's fingers (``KeySource.touches`` tuples) and
        decides which keys the controls hold."""
        self._prev = self._now
        self._look_delta = (0.0, 0.0)
        if not self.visible:
            if self._held or self._left:
                self._release()
            self._now = set()
            return
        self._layout(size)
        owned = set()
        tapped = set()  # buttons a finger landed on and left this frame
        dx = dy = 0.0
        for finger, x, y, _sx, _sy, started, ended, primary in touches:
            if started and not (primary and ui_has_left):
                for s in self._sticks:
                    if s.finger == finger:
                        s.finger = None  # a new touch reusing the number
                for b in self._buttons:
                    b.fingers.discard(finger)
                self._look_fingers.pop(finger, None)
                self._claim(finger, x, y)
            mine = False
            for s in self._sticks:
                if s.finger == finger:
                    mine = True
                    if ended:
                        s.finger, s.vector = None, (0.0, 0.0)
                    else:
                        ox, oy = s.origin
                        vx, vy = (x - ox) / s.radius, (oy - y) / s.radius
                        length = math.hypot(vx, vy)
                        if length < STICK_DEAD_ZONE:
                            vx = vy = 0.0
                        elif length > 1.0:
                            vx, vy = vx / length, vy / length
                        s.vector = (vx, vy)
            for b in self._buttons:
                if finger in b.fingers:
                    mine = True
                    if ended:
                        b.fingers.discard(finger)
                        if started:
                            tapped.add(id(b))
            if finger in self._look_fingers:
                mine = True
                lx, ly = self._look_fingers[finger]
                dx, dy = dx + x - lx, dy + y - ly
                if ended:
                    del self._look_fingers[finger]
                else:
                    self._look_fingers[finger] = (x, y)
            if mine:
                owned.add(finger)
                if primary:
                    self._left = not ended
            elif primary:
                self._left = False
        # Fingers that vanished without an end (focus lost) let go.
        present = {t[0] for t in touches}
        for s in self._sticks:
            if s.finger is not None and s.finger not in present:
                s.finger, s.vector = None, (0.0, 0.0)
        for b in self._buttons:
            b.fingers &= present
        if not present:
            self._left = False
        self._owned = owned
        self._look_delta = (dx, dy)
        held = {}
        for s in self._sticks:
            for name, strength in s.strengths():
                if strength > 0.0:
                    held[name] = max(held.get(name, 0.0), strength)
        for b in self._buttons:
            if b.fingers or id(b) in tapped:
                held[b.key] = 1.0
        # Each name also under the key names it stands for: "shift" is
        # either Shift, and an action holds the keys bound to it, as if the
        # player pressed them.
        self._held = {}
        settings = self._input._settings if self._input is not None else None
        for name, strength in held.items():
            names = [name, *keys_for(name)]
            if settings is not None and settings.is_action(name):
                for k in settings.keys(name):
                    names.extend(keys_for(k))
            for n in names:
                self._held[n] = max(self._held.get(n, 0.0), strength)
        self._now = {n for n, v in self._held.items() if v >= STICK_PRESS}

    def _owns(self, finger):
        return finger in self._owned

    @property
    def _live(self):
        return bool(self._now or self._prev or self._held)

    def _down(self, name):
        return name in self._now

    def _pressed(self, name):
        return name in self._now and name not in self._prev

    def _released(self, name):
        return name in self._prev and name not in self._now

    def _draw(self, hud):
        """Draws the controls over everything else this frame."""
        if not self.visible:
            return
        white = (1.0, 1.0, 1.0)
        for s in self._sticks:
            active = s.finger is not None
            ox, oy = s.origin if active else s.rest
            r = s.radius
            base = 2 * r
            hud._image("builtin:circle", ox, oy, (base, base), (*white, 0.14 if active else 0.08))
            hud._image("builtin:ring", ox, oy, (base, base), (*white, 0.45 if active else 0.25))
            vx, vy = s.vector
            knob = 0.9 * r
            hud._image("builtin:circle", ox + vx * r * 0.6, oy - vy * r * 0.6, (knob, knob),
                      (*white, 0.55 if active else 0.3))
        for b in self._buttons:
            down = bool(b.fingers)
            x, y = b.center
            d = 2 * b.radius
            hud._image("builtin:circle", x, y, (d, d), (*white, 0.4 if down else 0.15))
            hud._image("builtin:ring", x, y, (d, d), (*white, 0.7 if down else 0.4))
            size = min(0.5 * b.radius, 1.5 * b.radius / max(1.0, _text_ems(b.label)))
            hud._text(b.label, x, y, size, (*white, 0.95 if down else 0.8), "center",
                     shadow=True)


#: How long a press stays in the input buffer at most (real seconds).
_BUFFER_KEEP = 5.0


#: What scripts may set on an entity handle (the rest warn).
_ENTITY_FIELDS = frozenset(
    [n for n in dir(Entity) if not n.startswith("_")] + ["id", "name", "script", "state"])


class Input:
    """``ctx.input``: keys, mouse buttons, touches, mouse movement and
    capture; presses a moment early (``buffered``) and how long a button's
    been held (``held_for``)."""

    def __init__(self, source):
        self._src = source
        self._lock_request = None
        self._settings: Settings | None = None  # ctx.settings, for action names
        self._ui: Ui | None = None  # ctx.ui, which keeps clicks on widgets
        #: On-screen thumbsticks and buttons (see :class:`TouchControls`).
        self.touch_controls = TouchControls(self)
        self._device: str | None = None  # the last one used, once watched
        self._watch_device = False
        self._raw_touches: list = []
        # Input buffering: real seconds of play, each watched name's last
        # press ([time, used]) and when each watched held one went down.
        self._now = 0.0
        self._presses: dict = {}
        self._holds: dict = {}

    def _game(self, on_button):
        """``on_button`` minus the buttons ``ctx.ui`` took (pressed on a
        widget or panel, until released) and the left button while the
        first finger is on a touch control."""
        ui = self._ui
        captured = ui._captured if ui is not None else ()
        touch = self.touch_controls._left
        if not captured and not touch:
            return on_button
        return lambda b: (b not in captured and not (touch and b == "left")
                          and on_button(b))

    def _begin_touch(self):
        """Lets the touch controls take this frame's fingers (after
        ``ctx.ui`` has taken its own)."""
        fn = getattr(self._src, "touches", None)
        raw = list(fn()) if fn is not None else []
        self._raw_touches = raw
        ui = self._ui
        self.touch_controls._update(raw, ui._hud._pixels if ui is not None else (1280, 720),
                                    ui is not None and "left" in ui._captured)

    def _strength(self, name):
        """How hard the touch controls hold ``name`` (a key or an action),
        0 to 1."""
        held = self.touch_controls._held
        if not held:
            return 0.0
        best = max((held.get(n, 0.0) for n in keys_for(name)), default=0.0)
        best = max(best, held.get(name, 0.0))
        settings = self._settings
        if settings is not None and isinstance(name, str) and settings.is_action(name):
            for k in settings.keys(name):
                best = max(best, max((held.get(n, 0.0) for n in keys_for(k)), default=0.0))
        return best

    def _keys(self, on_key):
        """``on_key`` minus the keys ``ctx.ui`` used to navigate (until
        released)."""
        ui = self._ui
        if ui is None or not ui._taken:
            return on_key
        return lambda k: k not in ui._taken and on_key(k)

    def _any(self, key, on_key, on_button, on_touch=None):
        on_button = self._game(on_button)
        on_key = self._keys(on_key)
        if on_touch is not None and self.touch_controls._live:
            if on_touch(str(getattr(key, "value", key)).lower()):
                return True
            keys, buttons = on_key, on_button
            on_key = lambda k: keys(k) or on_touch(k)  # noqa: E731
            on_button = lambda b: buttons(b) or on_touch("mouse_" + b)  # noqa: E731
        settings = self._settings
        if settings is not None and isinstance(key, str) and settings.is_action(key):
            for k in settings.keys(key):
                button = MOUSE_BINDINGS.get(k)
                if button is not None:
                    if on_button(button):
                        return True
                elif any(on_key(n) for n in keys_for(k)):
                    return True
            return False
        return any(on_key(k) for k in keys_for(key))

    # --- buffering: presses a moment early, and how long held ---------------

    def _begin_buffer(self, real_delta):
        """Notes this frame's presses and releases of the names scripts
        asked about (``buffered``, ``held_for``)."""
        self._now += max(0.0, float(real_delta))
        now = self._now
        settings = self._settings
        if settings is not None:
            # Bound actions are watched from the start.
            for name in settings._defaults:
                self._presses.setdefault(name, None)
                self._holds.setdefault(name, None)
        for name, entry in self._presses.items():
            if self.just_pressed(name):
                self._presses[name] = [now, False]
            elif entry is not None and now - entry[0] > _BUFFER_KEEP:
                self._presses[name] = None
        for name in list(self._holds):
            if not self.pressed(name):
                self._holds[name] = None
            elif self._holds[name] is None:
                self._holds[name] = now

    def buffered(self, name: str, seconds: float = 0.15, use: bool = True) -> bool:
        """The key or action was pressed within the last ``seconds`` (real
        time), and that press hasn't been used yet. It's used up when this
        says True (``use=False`` only looks). For jump buffering and queued
        moves: a jump pressed just before landing still happens::

            if entity.grounded and ctx.input.buffered("jump", 0.15):
                jump()

        Actions bound with ``ctx.settings.bind`` are watched from the
        start; a plain key name (``"space"``) from the first time a script
        asks about it."""
        try:
            window = float(seconds)
        except (TypeError, ValueError):
            raise TypeError(f"buffered takes a number of seconds, not {seconds!r}") from None
        if not math.isfinite(window) or window < 0.0:
            raise ValueError(f"buffered takes a number of seconds from 0, not {seconds!r}")
        if name not in self._presses:
            self._presses[name] = [self._now, False] if self.just_pressed(name) else None
        entry = self._presses[name]
        if entry is None or entry[1] or self._now - entry[0] > window + 1e-9:
            return False
        if use:
            entry[1] = True
        return True

    def held_for(self, name: str) -> float:
        """How long the key or action has been held, in real seconds (0
        when it isn't): for charge-ups. 0 on the frame it goes down. Bound
        actions are timed from the start, a plain key name from the first
        time a script asks about it::

            power = min(ctx.input.held_for("fire") / 1.5, 1.0)
        """
        if name not in self._holds:
            self._holds[name] = self._now if self.pressed(name) else None
        start = self._holds[name]
        return 0.0 if start is None else self._now - start

    # --- which device, and what to call its buttons -----------------------

    def _begin_device(self):
        """Notes the device used this frame (once a script asked)."""
        if not self._watch_device:
            return
        src = self._src
        used = None
        if not getattr(src, "touch_from_mouse", False) and any(t[5] for t in self._raw_touches):
            used = "touch"
        elif any(src.key_pressed(k) for k in PAD_KEYS):
            used = "gamepad"
        elif (any(src.key_pressed(k) for k in _KEYBOARD)
              or any(src.button_pressed(b) for b in MOUSE_BINDINGS.values())):
            used = "keyboard"
        else:
            dx, dy = src.mouse_delta() if callable(getattr(src, "mouse_delta", None)) else (0, 0)
            if abs(dx) + abs(dy) > 2 and not src.mouse_locked():
                used = "keyboard"
        if used is not None:
            self._device = used

    def _gamepad_names(self) -> list[str]:
        fn = getattr(self._src, "gamepad_names", None)
        return list(fn()) if fn is not None else []

    @property
    def device(self) -> str:
        """What the player used last: ``"keyboard"`` (with the mouse),
        ``"gamepad"`` or ``"touch"``. Before any input: a gamepad if one is
        connected (or on a Steam Deck), touch on a touch screen, else the
        keyboard. Switch button prompts on it (see :meth:`prompt`)."""
        self._watch_device = True
        if self._device is not None:
            return self._device
        if self._gamepad_names() or os.environ.get("SteamDeck") == "1":
            return "gamepad"
        return "touch" if _on_touch_screen() else "keyboard"

    @property
    def controller(self) -> str | None:
        """The connected gamepad's family, for its button labels:
        ``"xbox"``, ``"playstation"``, ``"switch"``, ``"steam_deck"`` or
        ``"generic"``; None without one (``"steam_deck"`` on a Deck)."""
        names = self._gamepad_names()
        return controller_family(names[0] if names else None, os.environ.get("SteamDeck") == "1")

    def prompt(self, name: str, device: str | None = None) -> str:
        """What to show for a key or action on the device the player uses
        (:attr:`device`, or ``device``): ``ctx.input.prompt("jump")`` is
        ``"Space"`` at the keyboard, ``"A"`` on an Xbox pad or a Steam
        Deck, ``"×"`` on a PlayStation pad, ``"B"`` on a Switch pad (by
        position). It follows the player's rebinding. The action's first
        binding for that device wins, else its first binding; an action with
        no keys gives ``""``::

            ctx.hud.text(f"{ctx.input.prompt('jump')} to jump", 20, 20)
        """
        device = device or self.device
        settings = self._settings
        if settings is not None and isinstance(name, str) and settings.is_action(name):
            keys = list(settings.keys(name))
        else:
            keys = [str(getattr(name, "value", name)).strip().lower()]
        if not keys:
            return ""
        pads = [k for k in keys if k.startswith("pad_")]
        others = [k for k in keys if not k.startswith("pad_")]
        if device == "gamepad" and pads:
            return pad_label(pads[0], self.controller)
        if others:
            return key_label(others[0])
        return pad_label(pads[0], self.controller)

    def pressed(self, key: str) -> bool:
        """The key is held down. Takes a key name (``"space"``) or an
        action bound with ``ctx.settings.bind`` (``"jump"``)."""
        t = self.touch_controls
        return self._any(key, self._src.key_down, self._src.button_down, t._down)

    def just_pressed(self, key: str) -> bool:
        """The key (or action) went down this frame."""
        t = self.touch_controls
        return self._any(key, self._src.key_pressed, self._src.button_pressed, t._pressed)

    def just_released(self, key: str) -> bool:
        """The key (or action) came up this frame."""
        t = self.touch_controls
        return self._any(key, self._src.key_released, self._src.button_released, t._released)

    def axis(self, negative: str, positive: str) -> float:
        """-1, 0, or 1 from two keys (or actions). A touch thumbstick
        holding them gives how far it's pushed, in between."""
        if self.touch_controls._held:
            analog = self._strength(positive) - self._strength(negative)
            if analog:
                down = self._src.key_down
                keys = (float(self._any(positive, down, self._src.button_down))
                        - float(self._any(negative, down, self._src.button_down)))
                return max(-1.0, min(1.0, keys + analog))
        return float(self.pressed(positive)) - float(self.pressed(negative))

    def any_just_pressed(self) -> str | None:
        """The key that went down this frame (``"k"``, ``"space"``,
        ``"mouse_left"``...), or None: for "press a key" rebinding
        screens."""
        for k in KEY_NAMES:
            if self._src.key_pressed(k):
                return k
        for name, button in MOUSE_BINDINGS.items():
            if self._src.button_pressed(button):
                return name
        return None

    def mouse_pressed(self, button: str = "left") -> bool:
        """The mouse button is held. A press that began on ``ctx.ui``
        (a button, slider, panel…) belongs to the UI: it reads False
        here until it's released, so clicking a button doesn't also fire."""
        b = str(button).lower()
        return (self._game(self._src.button_down)(b)
                or self.touch_controls._down("mouse_" + b))

    def mouse_just_pressed(self, button: str = "left") -> bool:
        """The button went down this frame (not on ``ctx.ui``). A touch
        button holding ``"mouse_left"`` presses it too."""
        b = str(button).lower()
        return (self._game(self._src.button_pressed)(b)
                or self.touch_controls._pressed("mouse_" + b))

    def mouse_just_released(self, button: str = "left") -> bool:
        b = str(button).lower()
        return (self._game(self._src.button_released)(b)
                or self.touch_controls._released("mouse_" + b))

    @property
    def mouse_position(self) -> tuple[float, float] | None:
        """Where the cursor is, in screen pixels from the top-left (the
        same space as ``ctx.hud`` and ``ctx.ui``). None when it's outside
        the game view or captured (``lock_mouse``)."""
        fn = getattr(self._src, "mouse_position", None)
        pos = fn() if fn is not None else None
        if pos is None:
            return None
        return (float(pos[0]), float(pos[1]))

    @property
    def touches(self) -> list[Touch]:
        """The fingers on the screen, in the order they landed, plus any
        that lifted this frame (``just_ended``). On a computer the held
        left mouse button is finger 0, so touch controls work with a
        mouse too. A finger that landed on ``ctx.ui`` belongs to the UI
        and isn't listed, like a click on a button. Nor are fingers on the
        touch controls (``touch_controls``)."""
        fn = getattr(self._src, "touches", None)
        raw = fn() if fn is not None else ()
        ui = self._ui
        taken = ui is not None and "left" in ui._captured
        controls = self.touch_controls
        return [Touch(f, (x, y), (sx, sy), started, ended, primary)
                for f, x, y, sx, sy, started, ended, primary in raw
                if not (primary and taken) and not controls._owns(f)]

    @property
    def mouse_over_ui(self) -> bool:
        """The cursor is over ``ctx.ui`` drawn last frame (a widget or a
        panel), or dragging one of its sliders."""
        return self._ui is not None and self._ui._over

    @property
    def mouse_delta(self) -> tuple[float, float]:
        """Mouse movement since last frame (dx, dy) in pixels; +y is down.
        Dragging on the touch controls' ``look`` side adds to it."""
        dx, dy = self._src.mouse_delta()
        lx, ly = self.touch_controls._look_delta
        return (float(dx) + lx, float(dy) + ly)

    def lock_mouse(self, locked: bool = True) -> None:
        """Hides and captures the cursor for mouse look (False frees it).
        In Oberon, Esc gives the cursor back; click the view to recapture."""
        self._lock_request = bool(locked)

    @property
    def mouse_locked(self) -> bool:
        if self._lock_request is not None:
            return self._lock_request
        return bool(self._src.mouse_locked())

    if not TYPE_CHECKING:  # type checkers flag misspelt names instead
        def __getattr__(self, name):
            raw = getattr(self._src, "raw", None)
            if raw is None:
                raise AttributeError(f"ctx.input has no {name!r}")
            return getattr(raw, name)


class _Clock:
    """The world's time scale and freeze, for drivers that don't keep one
    (the engine and Oberon do: see :meth:`Backend.time_state`). The same
    rules as the engine's ``GameClock``."""

    __slots__ = ("scale", "freeze")

    def __init__(self):
        self.scale = 1.0
        self.freeze = 0.0

    def tick(self, real):
        real = max(0.0, float(real))
        game = (real - min(real, self.freeze)) * self.scale
        self.freeze = max(0.0, self.freeze - real)
        return game

    def apply(self, op):
        if op[0] == "scale":
            self.scale = float(op[1])
        elif op[0] == "freeze":
            self.freeze = max(self.freeze, min(float(op[1]), MAX_FREEZE))
        elif op[0] == "unfreeze":
            self.freeze = 0.0


#: The largest time scale (``ctx.time.scale``, ``entity.time_scale``).
MAX_TIME_SCALE = 20.0
#: The longest freeze (``ctx.time.freeze``), in real seconds.
MAX_FREEZE = 60.0


def _time_scale(value, what):
    """A time scale: a finite number from 0 (clamped to MAX_TIME_SCALE)."""
    if isinstance(value, bool):
        raise TypeError(f"{what} is a number, not {value!r}")
    try:
        v = float(value)
    except (TypeError, ValueError):
        raise TypeError(f"{what} is a number, not {value!r}") from None
    if not math.isfinite(v) or v < 0.0:
        raise ValueError(f"{what} is a number from 0 (0 stops, 1 is normal speed), not {value!r}")
    return min(v, MAX_TIME_SCALE)


class Time:
    """``ctx.time``: the frame's clock.

    ``delta`` is the seconds this frame in *game* time: real seconds
    through the world's time :attr:`scale`, minus any :meth:`freeze`. For
    an entity with its own ``time_scale`` it's that entity's seconds while
    its script runs. ``real_delta`` is the real seconds, for anything that
    should keep going in slow motion or a pause (a menu, a photo-mode
    camera). ``elapsed`` is real seconds since Play started, and ``frame``
    the frame number (starting at 1).

    ``ctx.time.scale = 0.2`` slows the game, ``0`` stops it,
    ``ctx.time.freeze(0.05)`` stops it for a moment (an impact). Timers,
    tweens, animation, particles, cutscenes, weather and physics all
    follow it. Changes take effect from the next frame.
    """

    def __init__(self):
        self.delta = 0.0
        self.real_delta = 0.0
        self.elapsed = 0.0
        self.frame = 0
        self.raw = None
        self._host = None
        self._scale = 1.0  # the world's, as the frame started
        self._frozen_for = 0.0
        self._world_delta = 0.0  # the world's game seconds this frame
        self._ops = []  # this frame's changes, for the driver

    @property
    def scale(self) -> float:
        """The world's time scale: 1 is normal speed, 0.2 slow motion, 0
        stopped, 2 twice as fast (up to 20). Set it to change it from the
        next frame. Entities with their own ``time_scale`` keep theirs."""
        for op in reversed(self._ops):
            if op[0] == "scale":
                return op[1]
        return self._scale

    @scale.setter
    def scale(self, value: float) -> None:
        self._ops.append(["scale", _time_scale(value, "ctx.time.scale")])

    def freeze(self, seconds: float) -> None:
        """Stops game time for ``seconds`` of real time, from the next
        frame: a hit-stop on an impact (0.03 to 0.1), a dramatic pause, a
        photo mode (a long one, ended with :meth:`unfreeze`). A longer
        freeze already running stays; freezes don't add up. Entities with
        their own ``time_scale`` aren't frozen."""
        if isinstance(seconds, bool):
            raise TypeError(f"freeze takes a number of seconds, not {seconds!r}")
        try:
            s = float(seconds)
        except (TypeError, ValueError):
            raise TypeError(f"freeze takes a number of seconds, not {seconds!r}") from None
        if not math.isfinite(s) or s < 0.0:
            raise ValueError(f"freeze takes a number of seconds from 0, not {seconds!r}")
        if s > 0.0:
            self._ops.append(["freeze", min(s, MAX_FREEZE)])

    def unfreeze(self) -> None:
        """Ends a freeze (from the next frame)."""
        self._ops = [op for op in self._ops if op[0] != "freeze"]
        self._ops.append(["unfreeze"])

    @property
    def frozen(self) -> bool:
        """A freeze is running (as the frame started, or asked for since)."""
        for op in reversed(self._ops):
            if op[0] == "freeze":
                return True
            if op[0] == "unfreeze":
                return False
        return self._frozen_for > 0.0

    @property
    def frozen_for(self) -> float:
        """Real seconds of freeze left as the frame started (0: none)."""
        return self._frozen_for

    if not TYPE_CHECKING:  # type checkers flag misspelt names instead
        def __getattr__(self, name):
            raw = self.__dict__.get("raw")
            if raw is None:
                raise AttributeError(f"ctx.time has no {name!r}")
            return getattr(raw, name)


class Hit:
    """A raycast hit: ``entity`` (or None), ``point``, ``normal``, ``distance``."""

    __slots__ = ("entity", "point", "normal", "distance")

    entity: Entity | None
    point: Vec3
    normal: Vec3
    distance: float

    def __init__(self, entity, point, normal, distance):
        self.entity = entity
        self.point = tuple(point)
        self.normal = tuple(normal)
        self.distance = float(distance)

    def __iter__(self):
        # ``entity, point, normal, distance = hit`` works too.
        return iter((self.entity, self.point, self.normal, self.distance))

    def __repr__(self):
        return f"Hit({getattr(self.entity, 'name', None)!r}, distance={self.distance:.2f})"


class PhysicsSnapshot:
    """A saved physics world from ``ctx.physics.snapshot()``: hand it to
    ``ctx.physics.restore`` to rewind. Opaque, in memory only, and good
    only for the run it came from.

    It's taken where the frame's physics changes land (just before them),
    so ``step`` is None until the frame ends; then it's the physics step
    number it holds."""

    __slots__ = ("_backend", "_token", "__weakref__")

    def __init__(self, backend, token):
        self._backend = backend
        self._token = token

    @property
    def step(self) -> int | None:
        """The physics step number it was taken at (None until the end
        of the frame that took it)."""
        return self._backend.physics_snapshot_step(self._token)

    def __repr__(self):
        return f"PhysicsSnapshot(step={self.step})"

    def __del__(self):
        try:
            self._backend.physics_forget(self._token)
        except Exception:  # noqa: BLE001 - shutting down
            pass


def _query_point(p, what):
    """A query position: ``(x, y, z)`` or ``(x, y)`` (z = 0), or anything
    with a position (an Entity)."""
    if isinstance(p, Entity):
        p = p.transform.position
    try:
        v = [float(c) for c in tuple(p)[:3]]
    except (TypeError, ValueError):
        raise TypeError(f"{what} must be (x, y, z) or (x, y)") from None
    if len(v) == 2:
        v.append(0.0)
    if len(v) != 3 or not all(math.isfinite(c) for c in v):
        raise ValueError(f"{what} must be 2 or 3 finite numbers")
    return tuple(v)


def _query_size(value, what):
    """A radius: a finite number >= 0."""
    try:
        r = float(value)
    except (TypeError, ValueError):
        raise TypeError(f"{what} must be a number") from None
    if not math.isfinite(r) or r < 0.0:
        raise ValueError(f"{what} must be a finite number >= 0")
    return r


def _query_box(size, rotation):
    """A box's ``(kind, half sizes, rotation)``: 3 sizes ask the 3D world
    (``rotation``: XYZ Euler radians), 2 the 2D one (``rotation``: the
    angle in radians)."""
    try:
        full = [float(c) for c in size]
    except (TypeError, ValueError):
        raise TypeError("size must be (x, y, z) for a 3D box or (w, h) for a 2D one") from None
    if len(full) not in (2, 3) or not all(math.isfinite(c) and c >= 0.0 for c in full):
        raise ValueError("size must be 3 (3D) or 2 (2D) finite numbers >= 0")
    half = [c / 2.0 for c in full]
    if len(full) == 2:
        angle = 0.0 if rotation is None else float(rotation)
        return "box2d", half, (0.0, 0.0, angle)
    rot = (0.0, 0.0, 0.0) if rotation is None else tuple(float(c) for c in tuple(rotation)[:3])
    if len(rot) != 3:
        raise ValueError("rotation must be (x, y, z) Euler angles in radians")
    return "box", half, rot


class Physics:
    """``ctx.physics``: ``grounded``, ``raycast``, ``cast_ray`` /
    ``ray_result``, shape casts (``cast_sphere``/``cast_box``/
    ``cast_circle``), overlaps (``overlap_sphere``/``overlap_box``/
    ``overlap_circle``), ``point``, bodies (``velocity``,
    ``set_velocity``, ``apply_impulse``, ``apply_force``), the world
    (``gravity()``, ``set_gravity``, ``body_count()``), what characters
    feel (``zone_force``, ``launch``, ``ground``), water, ``debug``, and
    determinism: ``step``, ``hash()``, ``snapshot()`` and ``restore()``.
    All of it works the same in Oberon's Play, ``run_scene`` and exports.

    Every question sees the colliders as they were at the start of the
    frame; sensors are skipped; ``ignore`` skips one entity (usually the
    asker) and ``layers`` (collision layer names, ``"Default"`` included)
    only sees colliders on those layers. Spheres and 3D boxes ask the 3D
    world; circles and 2D boxes (two sizes) the 2D one."""

    def __init__(self, host):
        self._host = host
        self._rays_cast = {}  # key -> Hit or None, cast this frame
        self._rays_ready = {}  # last frame's, for ray_result
        self._ray_key = 0

    def _new_frame(self):
        self._rays_ready, self._rays_cast = self._rays_cast, {}

    def _body(self, entity, what):
        """The driver's id of ``entity`` (an Entity or an id) for a body
        request, or None for an entity spawned this frame (no body yet)."""
        sid = getattr(entity, "id", entity)
        if sid is None:
            raise TypeError(f"ctx.physics.{what} needs an entity")
        driver = self._host._driver_id(int(sid))
        return None if driver < 0 else driver  # a stand-in: not made yet

    def _push(self, kind, entity, vector, n=3):
        driver = self._body(entity, kind)
        if driver is not None:
            self._host.backend.body_request([kind, driver, *_vec(vector, n)])

    def _ignore(self, ignore):
        ignore_id = getattr(ignore, "id", ignore)
        return None if ignore_id is None else self._host._driver_id(ignore_id)

    @staticmethod
    def _layers(layers):
        if layers is None:
            return None
        return [layers] if isinstance(layers, str) else [str(n) for n in layers]

    def _entities(self, ids):
        out = []
        for sid in ids or ():
            e = self._host.entities.get(self._host._script_id(sid))
            if e is not None and e not in out:
                out.append(e)
        return out

    def _cast(self, kind, half, rotation, origin, direction, max_distance, ignore, layers):
        o = _query_point(origin, "origin")
        d = _query_point(direction, "direction")
        length = math.sqrt(d[0] * d[0] + d[1] * d[1] + d[2] * d[2])
        if length < 1e-9:
            return None
        d = (d[0] / length, d[1] / length, d[2] / length)
        hit = self._host.backend.cast_shape(
            kind, list(half), tuple(rotation), o, d, float(max_distance), self._ignore(ignore),
            self._layers(layers),
        )
        if hit is None:
            return None
        sid, point, normal, distance = hit
        return Hit(self._host.entities.get(self._host._script_id(sid)), point, normal, distance)

    def _overlap(self, kind, half, rotation, center, ignore, layers):
        c = _query_point(center, "center")
        ids = self._host.backend.overlap(
            kind, list(half), tuple(rotation), c, self._ignore(ignore), self._layers(layers),
        )
        return self._entities(ids)

    def cast_sphere(
        self,
        origin: Iterable[float],
        radius: float,
        direction: Iterable[float],
        max_distance: float = 100.0,
        ignore: Entity | None = None,
        layers: Iterable[str] | str | None = None,
    ) -> Hit | None:
        """Sweeps a ball of ``radius`` from ``origin`` along ``direction``
        and returns the first collider it touches, or None. The hit's
        ``point`` is where it touches, ``normal`` that collider's surface
        there and ``distance`` how far the ball moved (0 when it starts
        touching something)."""
        r = _query_size(radius, "radius")
        return self._cast("sphere", [r], (0.0, 0.0, 0.0), origin, direction, max_distance,
                          ignore, layers)

    def cast_box(
        self,
        origin: Iterable[float],
        size: Iterable[float],
        direction: Iterable[float],
        max_distance: float = 100.0,
        ignore: Entity | None = None,
        layers: Iterable[str] | str | None = None,
        rotation: Iterable[float] | float | None = None,
    ) -> Hit | None:
        """Sweeps a box of ``size`` (full sizes: ``(x, y, z)`` in 3D,
        ``(w, h)`` in 2D) like :meth:`cast_sphere`. ``rotation`` turns it:
        XYZ Euler angles in radians in 3D, an angle in radians in 2D."""
        kind, half, rot = _query_box(size, rotation)
        return self._cast(kind, half, rot, origin, direction, max_distance, ignore, layers)

    def cast_circle(
        self,
        origin: Iterable[float],
        radius: float,
        direction: Iterable[float],
        max_distance: float = 100.0,
        ignore: Entity | None = None,
        layers: Iterable[str] | str | None = None,
    ) -> Hit | None:
        """:meth:`cast_sphere` in the 2D world (X and Y; Z is ignored and
        hits have z = 0)."""
        r = _query_size(radius, "radius")
        return self._cast("circle", [r], (0.0, 0.0, 0.0), origin, direction, max_distance,
                          ignore, layers)

    def overlap_sphere(
        self,
        center: Iterable[float],
        radius: float,
        ignore: Entity | None = None,
        layers: Iterable[str] | str | None = None,
    ) -> list[Entity]:
        """The entities whose colliders overlap a ball at ``center``,
        nearest first, each once."""
        r = _query_size(radius, "radius")
        return self._overlap("sphere", [r], (0.0, 0.0, 0.0), center, ignore, layers)

    def overlap_box(
        self,
        center: Iterable[float],
        size: Iterable[float],
        ignore: Entity | None = None,
        layers: Iterable[str] | str | None = None,
        rotation: Iterable[float] | float | None = None,
    ) -> list[Entity]:
        """The entities whose colliders overlap a box at ``center`` (sizes
        and ``rotation`` as for :meth:`cast_box`), nearest first."""
        kind, half, rot = _query_box(size, rotation)
        return self._overlap(kind, half, rot, center, ignore, layers)

    def overlap_circle(
        self,
        center: Iterable[float],
        radius: float,
        ignore: Entity | None = None,
        layers: Iterable[str] | str | None = None,
    ) -> list[Entity]:
        """:meth:`overlap_sphere` in the 2D world."""
        r = _query_size(radius, "radius")
        return self._overlap("circle", [r], (0.0, 0.0, 0.0), center, ignore, layers)

    def point(
        self,
        point: Iterable[float],
        ignore: Entity | None = None,
        layers: Iterable[str] | str | None = None,
    ) -> list[Entity]:
        """The entities whose colliders contain ``point``: 3D ones first,
        then 2D ones (by its X and Y). Mesh colliders, open polylines and
        segments only count their surface."""
        p = _query_point(point, "point")
        ids = self._host.backend.point(p, self._ignore(ignore), self._layers(layers))
        return self._entities(ids)

    @property
    def step(self) -> int:
        """The physics step number: how many fixed steps the world has
        taken (a restore rewinds it). Physics changes a frame makes land
        between this step and the next."""
        return int(self._host.backend.physics_step())

    def hash(self) -> str:
        """A fingerprint of the physics world at the start of the frame
        (16 hex digits): the step number and every body's pose and
        velocity, bit for bit. Physics is deterministic: two machines (or
        a replay and the run it recorded) fed the same inputs agree on it,
        on every platform."""
        return str(self._host.backend.physics_hash())

    def snapshot(self) -> PhysicsSnapshot:
        """Saves the whole physics world (bodies, colliders, joints,
        contacts, characters, vehicles, water) in memory, as it is where
        this frame's physics changes land. ``restore`` it to rewind. Scene
        state (script variables, a character's own velocity) is yours to
        save alongside."""
        return PhysicsSnapshot(self._host.backend, self._host.backend.physics_snapshot())

    def restore(self, snapshot: PhysicsSnapshot) -> None:
        """Rewinds the physics world to ``snapshot`` where this frame's
        physics changes land: bodies go back to where they were (their
        transforms too), and impulses and velocity changes made this frame
        apply on top. Entities made since keep existing and get fresh
        bodies; despawned ones stay gone."""
        if not isinstance(snapshot, PhysicsSnapshot):
            raise TypeError("restore() takes what ctx.physics.snapshot() returned")
        self._host.backend.physics_restore(snapshot._token)

    @property
    def debug(self) -> bool:
        """Show Colliders in the game: when True, every collider is drawn
        over the frame (colour by layer, shade by body type, sensors faint,
        sleeping bodies dimmed, contacts as red dots)."""
        return bool(self._host.backend.physics_debug())

    @debug.setter
    def debug(self, on: bool) -> None:
        self._host.backend.set_physics_debug(bool(on))

    def grounded(self, entity: Entity) -> bool:
        if isinstance(entity, Entity):
            return entity.grounded
        return bool(self._host.backend.grounded(entity))

    def raycast(
        self,
        origin: Iterable[float],
        direction: Iterable[float],
        max_distance: float = 100.0,
        ignore: Entity | None = None,
        layers: Iterable[str] | str | None = None,
        at: Any = None,
    ) -> Hit | None:
        """The first collider along a ray, right now, or None.

        ``ignore`` skips one entity (usually the caster). Sensors are skipped.
        ``layers`` (collision layer names from the scene's Physics Settings,
        ``"Default"`` included) only sees colliders on those layers.

        ``at`` checks a player's shot fairly in a network game (lag
        compensation): on the server, the network objects are where they
        were on that player's screen when they fired, up to half a second
        back. Pass the player (a ``NetPlayer``, their id, or an entity
        they own, such as the shooter); elsewhere it changes nothing.
        """
        o = _vec3_prefix(origin)
        dx, dy, dz = _vec3_prefix(direction)
        length = math.sqrt(dx * dx + dy * dy + dz * dz)
        if length < 1e-9:
            return None
        d = (dx / length, dy / length, dz / length)
        ignore_id = getattr(ignore, "id", ignore)
        if ignore_id is not None:
            ignore_id = self._host._driver_id(ignore_id)
        names = None
        if layers is not None:
            names = [layers] if isinstance(layers, str) else [str(n) for n in layers]
        player = _player_id(at)
        if player is not None:
            hit = self._host.backend.raycast(
                o, d, float(max_distance), ignore_id, names, at=player)
        elif names is None:
            hit = self._host.backend.raycast(o, d, float(max_distance), ignore_id)
        else:
            hit = self._host.backend.raycast(o, d, float(max_distance), ignore_id, names)
        if hit is None:
            return None
        sid, point, normal, distance = hit
        return Hit(self._host.entities.get(self._host._script_id(sid)), point, normal, distance)

    def cast_ray(
        self,
        origin: Iterable[float],
        direction: Iterable[float],
        max_distance: float = 1000.0,
        exclude: Entity | None = None,
        layers: Iterable[str] | str | None = None,
    ) -> int:
        """Casts a ray now and returns a key; :meth:`ray_result` with the
        key answers **next frame** (the engine's queued-ray style; most
        scripts want :meth:`raycast`, which answers straight away)."""
        self._ray_key += 1
        self._rays_cast[self._ray_key] = self.raycast(
            origin, direction, max_distance, ignore=exclude, layers=layers)
        return self._ray_key

    def ray_result(self, key: int) -> Hit | None:
        """The hit of a ray :meth:`cast_ray` cast last frame, or None (a
        miss, or a key that isn't from last frame)."""
        return self._rays_ready.get(key)

    _SHAPES = {"sphere": 1, "circle": 1, "box": 3, "box2d": 2}

    def _shape(self, shape, size, rotation):
        n = self._SHAPES.get(shape)
        if n is None:
            raise ValueError(f"shape is one of {sorted(self._SHAPES)}, not {shape!r}")
        half = [_query_size(c, "size") for c in tuple(size)[:n]]
        if len(half) != n:
            raise ValueError(f"a {shape} takes {n} half size(s)")
        rot = tuple(float(c) for c in tuple(rotation)[:3])
        return half, rot

    def cast_shape(
        self,
        shape: str,
        size: Iterable[float],
        origin: Iterable[float],
        direction: Iterable[float],
        max_distance: float = 1000.0,
        exclude: Entity | None = None,
        layers: Iterable[str] | str | None = None,
        rotation: Iterable[float] = (0.0, 0.0, 0.0),
    ) -> Hit | None:
        """The engine's general shape cast: ``shape`` ``"sphere"`` ``[r]``,
        ``"box"`` ``[hx, hy, hz]``, ``"circle"`` ``[r]`` or ``"box2d"``
        ``[hx, hy]`` (**half** sizes). :meth:`cast_sphere`,
        :meth:`cast_box` and :meth:`cast_circle` read better."""
        half, rot = self._shape(shape, size, rotation)
        return self._cast(shape, half, rot, origin, direction, max_distance, exclude, layers)

    def overlap(
        self,
        shape: str,
        size: Iterable[float],
        center: Iterable[float],
        exclude: Entity | None = None,
        layers: Iterable[str] | str | None = None,
        rotation: Iterable[float] = (0.0, 0.0, 0.0),
    ) -> list[Entity]:
        """The engine's general overlap (shapes and half sizes as for
        :meth:`cast_shape`), nearest first."""
        half, rot = self._shape(shape, size, rotation)
        return self._overlap(shape, half, rot, center, exclude, layers)

    def splash(self, position: Iterable[float], strength: float = 1.0) -> None:
        """``ctx.water.splash``: rings and foam in the water."""
        self._host.ctx.water.splash(position, strength)

    def velocity(self, entity: Entity) -> Vec3:
        """How fast a physics body (a dynamic or kinematic Rigid Body)
        moves, in m/s, as the frame starts; (0, 0, 0) without one.
        Characters read ``entity.character_velocity``."""
        e = entity if isinstance(entity, Entity) else self._host.entities.get(entity)
        v = None if e is None else e._read("bv")
        return (0.0, 0.0, 0.0) if v is None else (float(v[0]), float(v[1]), float(v[2]))

    def set_velocity(self, entity: Entity, velocity: Iterable[float]) -> None:
        """Sets a body's velocity (m/s) for the next physics step: a
        kinematic-velocity body moves at it; a dynamic one starts from it.
        Locked axes stay still."""
        self._push("velocity", entity, velocity)

    def apply_impulse(self, entity: Entity, impulse: Iterable[float]) -> None:
        """Shoves a dynamic body (kg·m/s, at its centre of mass) in the
        next physics step: its velocity changes by impulse ÷ mass."""
        self._push("impulse", entity, impulse)

    def apply_force(self, entity: Entity, force: Iterable[float]) -> None:
        """Pushes a dynamic body with ``force`` (newtons) through the next
        physics step only; call it every frame for a steady push."""
        self._push("force", entity, force)

    def _world(self):
        return self._host.backend.body_world()

    def gravity(self) -> Vec3:
        """The 3D world's gravity in m/s² (the scene's Physics Settings,
        or the last :meth:`set_gravity`), as the frame starts."""
        w = self._world()
        if w is None:
            return (0.0, -9.81, 0.0)
        g = w[0]
        return (float(g[0]), float(g[1]), float(g[2]))

    def set_gravity(self, gravity: Iterable[float]) -> None:
        """Changes the 3D world's gravity (m/s²) from the next physics
        step. Characters fall as their scripts say, so it moves bodies."""
        self._host.backend.body_request(["gravity", *_vec(gravity, 3)])

    def body_count(self) -> int:
        """How many bodies the 3D world simulates."""
        w = self._world()
        return 0 if w is None else int(w[1])

    def zone_force(self, entity: Entity) -> Vec3:
        """``entity.zone_force``: the push Force Zones give a character."""
        return self._entity(entity).zone_force

    def launch(self, entity: Entity) -> Vec3 | None:
        """``entity.launched``: a jump pad's take-off velocity this frame."""
        return self._entity(entity).launched

    def ground(self, entity: Entity) -> Entity | None:
        """``entity.ground``: what a character stands on, or None."""
        return self._entity(entity).ground

    def _entity(self, entity):
        if isinstance(entity, Entity):
            return entity
        e = self._host.entities.get(entity)
        if e is None:
            raise KeyError(f"no entity {entity!r}")
        return e

    def water_height(self, x: float, z: float) -> float | None:
        """The height of the water surface at world ``(x, z)``, waves
        included (what floating bodies ride), or None where there's no
        water."""
        h = self._host.backend.water_height(float(x), float(z))
        return None if h is None else float(h)

    if not TYPE_CHECKING:  # type checkers flag misspelt names instead
        def __getattr__(self, name):
            return self._host.backend.extra("physics", name)


class Physics2D:
    """``ctx.physics2d``: the 2D world's bodies and characters
    (``apply_impulse``, ``grounded``, ``zone_force``, ``launch``,
    ``ground``, ``body_count()``). Queries (rays, casts, overlaps) are on
    ``ctx.physics``: circles and 2D boxes ask the 2D world."""

    def __init__(self, physics):
        self._physics = physics

    def apply_impulse(self, entity: Entity, impulse: Iterable[float]) -> None:
        """Shoves a dynamic 2D body (``(x, y)`` in kg·m/s) in the next step."""
        self._physics._push("impulse2d", entity, tuple(impulse)[:2], 2)

    def grounded(self, entity: Entity) -> bool:
        """Whether a 2D character stands on something."""
        return self._physics.grounded(entity)

    def zone_force(self, entity: Entity) -> Vec3:
        return self._physics.zone_force(entity)

    def launch(self, entity: Entity) -> Vec3 | None:
        return self._physics.launch(entity)

    def ground(self, entity: Entity) -> Entity | None:
        return self._physics.ground(entity)

    def body_count(self) -> int:
        """How many bodies the 2D world simulates."""
        w = self._physics._world()
        return 0 if w is None else int(w[2])

    if not TYPE_CHECKING:
        def __getattr__(self, name):
            return self._physics._host.backend.extra("physics2d", name)


def _player_id(who):
    """A player's id from a ``NetPlayer``, an id, or an entity they own
    (its ``net.owner``); None for None or an entity that isn't networked."""
    if who is None:
        return None
    if isinstance(who, Entity):
        return who.net.owner
    if isinstance(who, bool) or not isinstance(who, int):
        who = getattr(who, "id", who)
    try:
        return int(who)
    except (TypeError, ValueError):
        raise TypeError(f"at= takes a player, a player id or an entity they own, got {who!r}") from None


def _nav_point(p, what="a point"):
    """A point from a point or anything with a position (an Entity)."""
    if isinstance(p, Entity):
        p = p.transform.position
    elif hasattr(p, "position") and not isinstance(p, (tuple, list)):
        p = p.position
    try:
        x, y, z = (float(v) for v in tuple(p)[:3])
    except (TypeError, ValueError):
        raise TypeError(f"expected {what}: (x, y, z) or an entity") from None
    if not all(math.isfinite(v) for v in (x, y, z)):
        raise ValueError(f"{what} must be finite")
    return (x, y, z)


class EntityNav:
    """``entity.nav``: a Nav Agent finds its own way around the navigation
    mesh. ``go(target)`` sends it to a point, an entity (followed as it
    moves) or an entity's name; it walks the shortest way, steering round
    corners and other agents and jumping the mesh's links, and stops
    ``stop_distance`` short. Reads show the start of the frame; changes
    apply after it."""

    __slots__ = ("_e",)

    def __init__(self, entity):
        self._e = entity

    def _rec(self):
        return self._e._record.get("nav") or {}

    def _set(self, key, value):
        e = self._e
        if e._nav_w is None:
            e._nav_w = {}
        e._nav_w[key] = value
        e._dirty.add("nav")

    def go(self, target) -> None:
        """Heads for ``target``: a point, an entity or its name (None
        stops). A new target finds the way afresh; the same one again
        changes nothing, so calling it every frame is fine."""
        if target is None:
            self._set("go", None)
        elif isinstance(target, str):
            self._set("go", target)
        elif isinstance(target, Entity) and target.name:
            self._set("go", target.name)
        else:
            self._set("go", list(_nav_point(target, "a target")))

    def stop(self) -> None:
        """Stops where it is (it slows to a halt)."""
        self._set("go", None)

    @property
    def target(self):
        """Where it's heading: a point, an entity name, or None."""
        w = self._e._nav_w
        if w is not None and "go" in w:
            t = w["go"]
        else:
            t = self._rec().get("t")
        return _tuple(t) if isinstance(t, list) else t

    @property
    def arrived(self) -> bool:
        """True once it's within ``stop_distance`` of its target (and
        while it has none)."""
        return bool(self._rec().get("arr", True))

    @property
    def moving(self) -> bool:
        """True while it's on its way somewhere."""
        return self.target is not None and not self.arrived

    @property
    def jumping(self) -> bool:
        """True in the middle of a jump link."""
        return bool(self._rec().get("jmp", False))

    @property
    def velocity(self) -> Vec3:
        """How it's moving (m/s)."""
        return _tuple(self._rec().get("vel") or (0.0, 0.0, 0.0))

    @property
    def path(self) -> list:
        """The corners still ahead, as points (the target last)."""
        return [tuple(p[:3]) for p in self._rec().get("path") or ()]

    @property
    def remaining_distance(self) -> float:
        """How far it still has to go along its path (m)."""
        pts = [self._e.transform.position, *self.path]
        return sum(math.dist(a, b) for a, b in zip(pts, pts[1:]))

    @property
    def speed(self) -> float:
        """Top speed (m/s)."""
        w = self._e._nav_w
        if w is not None and "speed" in w:
            return w["speed"]
        return float(self._rec().get("spd", 0.0))

    @speed.setter
    def speed(self, v: float) -> None:
        v = float(v)
        if not (math.isfinite(v) and v >= 0):
            raise ValueError("speed must be a finite number, 0 or more")
        self._set("speed", v)

    @property
    def stop_distance(self) -> float:
        """How near the target counts as arrived (m)."""
        w = self._e._nav_w
        if w is not None and "stop_distance" in w:
            return w["stop_distance"]
        return float(self._rec().get("stop", 0.0))

    @stop_distance.setter
    def stop_distance(self, v: float) -> None:
        v = float(v)
        if not (math.isfinite(v) and v >= 0):
            raise ValueError("stop_distance must be a finite number, 0 or more")
        self._set("stop_distance", v)

    @property
    def hover(self) -> float:
        """How high it floats above the mesh (m), if it isn't a character:
        change it every frame to bob."""
        w = self._e._nav_w
        if w is not None and "hover" in w:
            return w["hover"]
        return float(self._rec().get("hov", 0.0))

    @hover.setter
    def hover(self, v: float) -> None:
        v = float(v)
        if not math.isfinite(v):
            raise ValueError("hover must be a finite number")
        self._set("hover", v)

    def __repr__(self):
        return f"EntityNav({self._e.name!r}, target={self.target!r}, arrived={self.arrived})"


def _rag_number(name, v, lo, hi):
    v = float(v)
    if not (math.isfinite(v) and lo <= v <= hi):
        raise ValueError(f"{name} must be a number from {lo} to {hi}")
    return v


class EntityRagdoll:
    """``entity.ragdoll``: the animated model can go limp, its skeleton
    thrown about by physics (a capsule per big bone, joined at the knees,
    elbows, hips and so on). ``off()`` hands it back to the animation,
    which blends in over ``blend_time`` seconds with the entity standing
    where the hips came down. Reads show the start of the frame; changes
    apply after it::

        if hit:
            enemy.ragdoll.on(push=(0, 2, -6))   # knocked flying
        if enemy.ragdoll.resting:
            enemy.ragdoll.off()                 # back on its feet
    """

    __slots__ = ("_e",)

    def __init__(self, entity):
        self._e = entity

    def _rec(self):
        return self._e._record.get("rag") or {}

    def _set(self, key, value):
        e = self._e
        if e._rag_w is None:
            e._rag_w = {}
        e._rag_w[key] = value
        e._dirty.add("rag")

    def _get(self, key, rec_key, default):
        w = self._e._rag_w
        if w is not None and key in w:
            return w[key]
        return self._rec().get(rec_key, default)

    def on(self, push=None, bone: str | None = None) -> None:
        """Goes limp (from the next physics step), keeping the motion it
        had. ``push`` (an impulse in kg·m/s, ``(x, y, z)``) shoves it as
        it goes: on ``bone`` if named, else the whole body."""
        self._set("on", True)
        if push is not None:
            self.push(push, bone)

    def off(self) -> None:
        """Gets back to the animation: it blends in over ``blend_time``
        seconds, the entity standing where the hips came down."""
        self._set("on", False)

    def push(self, impulse, bone: str | None = None) -> None:
        """Shoves the limp body with ``impulse`` (kg·m/s, ``(x, y, z)``):
        on ``bone`` (a bone's name, like ``"Head"``) or, by default, the
        whole body. Pushes while it isn't limp do nothing."""
        x, y, z = _vec(impulse, 3)
        if not all(math.isfinite(v) for v in (x, y, z)):
            raise ValueError("a push must be finite")
        pushes = (self._e._rag_w or {}).get("push") or []
        self._set("push", [*pushes, [[x, y, z], None if bone is None else str(bone)]])

    @property
    def active(self) -> bool:
        """Whether it's switched on (limp, or about to be). Settable."""
        return bool(self._get("on", "on", False))

    @active.setter
    def active(self, on: bool) -> None:
        self._set("on", bool(on))

    @property
    def limp(self) -> bool:
        """Whether physics has the skeleton right now."""
        return bool(self._rec().get("limp", False))

    @property
    def resting(self) -> bool:
        """Whether it's limp and has come to rest: a good time for
        ``off()``."""
        return bool(self._rec().get("rest", False))

    @property
    def weight(self) -> float:
        """How much of the pose is the ragdoll's: 1 limp, falling to 0 as
        the animation takes over again."""
        return float(self._rec().get("w", 0.0))

    @property
    def blending(self) -> bool:
        """Whether the animation is taking over again right now."""
        return not self.limp and self.weight > 0.0

    @property
    def hips(self) -> Vec3 | None:
        """Where the hips are while it's limp or blending back (cameras
        follow this), else None."""
        h = self._rec().get("hips")
        return None if h is None else _tuple(h)

    @property
    def mass(self) -> float:
        """The whole body's mass (kg). Settable (from the next time it
        goes limp)."""
        return float(self._get("mass", "mass", 70.0))

    @mass.setter
    def mass(self, v: float) -> None:
        self._set("mass", _rag_number("mass", v, 1.0, 10000.0))

    @property
    def stiffness(self) -> float:
        """How hard the joints hold the pose it went limp in: 0 a rag
        doll, 1 stiff. Settable, even while limp."""
        return float(self._get("stiffness", "stiff", 0.0))

    @stiffness.setter
    def stiffness(self, v: float) -> None:
        self._set("stiffness", _rag_number("stiffness", v, 0.0, 1.0))

    @property
    def blend_time(self) -> float:
        """Seconds the animation takes to take over again. Settable."""
        return float(self._get("blend_time", "blend", 0.5))

    @blend_time.setter
    def blend_time(self, v: float) -> None:
        self._set("blend_time", _rag_number("blend_time", v, 0.0, 10.0))

    def __repr__(self):
        return f"EntityRagdoll({self._e.name!r}, limp={self.limp})"


class EntitySprite:
    """``entity.sprite``: the entity's 2D image. Sprite sheets play their
    clips (named in the Inspector or ``at.Sprite(clips=...)``). Reads show
    the start of the frame (or what this frame set); changes apply after
    it::

        if abs(vx) > 0.1:
            entity.sprite.play("run")
            entity.sprite.flip_x = vx < 0
        else:
            entity.sprite.play("idle")
    """

    __slots__ = ("_e",)

    def __init__(self, entity):
        self._e = entity

    def _rec(self):
        return self._e._record.get("spr") or {}

    def _set(self, key, value):
        e = self._e
        if e._spr_w is None:
            e._spr_w = {}
        e._spr_w[key] = value
        e._dirty.add("spr")

    def _get(self, key, rec_key, default):
        w = self._e._spr_w
        if w is not None and key in w:
            return w[key]
        return self._rec().get(rec_key, default)

    def play(self, clip: str, restart: bool = False) -> None:
        """Plays the clip called ``clip``. Asking for the clip that's
        already playing carries on with it (call it every frame), unless
        ``restart``."""
        clip = str(clip)
        clips = self.clips
        if clips and clip not in clips:
            raise ValueError(f"no clip {clip!r}; the sprite has {', '.join(clips)}")
        w = self._e._spr_w
        if w is not None:
            w.pop("stop", None)
            w.pop("frame", None)
        self._set("play", [clip, bool(restart)])

    def stop(self) -> None:
        """Stops the clip, holding the frame it's on."""
        w = self._e._spr_w
        if w is not None:
            w.pop("play", None)
        self._set("stop", True)

    @property
    def clip(self) -> str | None:
        """The clip playing (None when stopped)."""
        w = self._e._spr_w or {}
        if "play" in w:
            return w["play"][0]
        if "stop" in w or "frame" in w:
            return None
        return self._rec().get("clip")

    @property
    def clips(self) -> tuple[str, ...]:
        """The names of the sprite's clips."""
        return tuple(self._rec().get("clips") or ())

    @property
    def finished(self) -> bool:
        """Whether a clip that doesn't loop has reached its end."""
        return bool(self._rec().get("done", False))

    @property
    def frame(self) -> int:
        """The frame shown (counting left to right, top to bottom).
        Setting it stops the clip."""
        return int(self._get("frame", "frame", 0))

    @frame.setter
    def frame(self, v: int) -> None:
        v = int(v)
        if v < 0:
            raise ValueError("frame must be 0 or more")
        w = self._e._spr_w
        if w is not None:
            w.pop("play", None)
        self._set("frame", v)

    @property
    def flip_x(self) -> bool:
        """Mirrored left to right (face the way you walk). Settable."""
        return bool(self._get("flip_x", "fx", False))

    @flip_x.setter
    def flip_x(self, on: bool) -> None:
        self._set("flip_x", bool(on))

    @property
    def flip_y(self) -> bool:
        """Mirrored top to bottom. Settable."""
        return bool(self._get("flip_y", "fy", False))

    @flip_y.setter
    def flip_y(self, on: bool) -> None:
        self._set("flip_y", bool(on))

    @property
    def color(self) -> tuple:
        """The tint ``(r, g, b, a)``; lower ``a`` to fade it. Settable."""
        return tuple(self._get("color", "color", (1.0, 1.0, 1.0, 1.0)))

    @color.setter
    def color(self, c) -> None:
        c = [float(v) for v in c]
        if len(c) == 3:
            c.append(1.0)
        if len(c) != 4:
            raise ValueError("color is (r, g, b) or (r, g, b, a)")
        self._set("color", c)

    @property
    def layer(self) -> int:
        """Drawing order (higher on top). Settable."""
        return int(self._get("layer", "layer", 0))

    @layer.setter
    def layer(self, v: int) -> None:
        self._set("layer", int(v))

    @property
    def image(self) -> str:
        """The image file. Settable (another file from the project)."""
        return str(self._get("image", "image", ""))

    @image.setter
    def image(self, path: str) -> None:
        self._set("image", str(path))

    @property
    def size(self) -> tuple:
        """Width and height in world units. Settable."""
        return tuple(self._get("size", "size", (1.0, 1.0)))

    @size.setter
    def size(self, wh) -> None:
        w, h = (float(v) for v in wh)
        if not (w > 0 and h > 0 and math.isfinite(w) and math.isfinite(h)):
            raise ValueError("a sprite's size must be positive")
        self._set("size", [w, h])

    def __repr__(self):
        return f"EntitySprite({self._e.name!r}, clip={self.clip!r}, frame={self.frame})"


class Nav:
    """``ctx.nav``: questions about the navigation mesh, which is baked
    from the level's static colliders (Oberon's Bake button, or when the
    game starts). Points may be entities."""

    def __init__(self, host):
        self._host = host

    @property
    def ready(self) -> bool:
        """True when the scene has a navigation mesh."""
        return bool(self._host.backend.nav_ready())

    def path(self, start, end, partial: bool = False) -> list | None:
        """The shortest walkable way from ``start`` to ``end`` as a list
        of corner points, both ends included (snapped onto the mesh), or
        None when there's no way. With ``partial``, an unreachable
        ``end`` gives the way to the nearest point that can be reached."""
        a = _nav_point(start, "start")
        b = _nav_point(end, "end")
        found = self._host.backend.nav_path(a, b, bool(partial))
        if found is None:
            return None
        return [tuple(float(v) for v in p[:3]) for p in found]

    def path_length(self, start, end) -> float | None:
        """How far it is to walk from ``start`` to ``end``, or None."""
        p = self.path(start, end)
        if p is None:
            return None
        return sum(math.dist(a, b) for a, b in zip(p, p[1:]))

    def nearest(self, point, max_distance: float = 5.0) -> Vec3 | None:
        """The nearest point on the mesh to ``point``, within
        ``max_distance`` metres, or None."""
        p = self._host.backend.nav_nearest(_nav_point(point), float(max_distance))
        return None if p is None else tuple(float(v) for v in p[:3])

    def reachable(self, start, end) -> bool:
        """True when there's a walkable way from ``start`` to ``end``."""
        return self.path(start, end) is not None


class NavGraph:
    """Path finding over a navigation mesh given as plain numbers (what
    Oberon sends its script bridge; the engine answers ``ctx.nav`` itself).

    ``data`` is ``{"polys": [[x0, z0, x1, z1, y0, dx, dz], ...], "edges":
    [[[to, ax, ay, az, bx, by, bz, link], ...], ...]}``: rectangles with
    sloping planes, and each one's ways out (shared edges, or links from
    ``a`` to ``b``). It matches the engine's search: A* over polygons, then
    the funnel pulled tight between links."""

    BELOW, ABOVE, SNAP, LINK_PENALTY = 4.0, 1.0, 2.0, 1.0

    def __init__(self, data):
        self.polys = [tuple(float(v) for v in p) for p in data.get("polys", ())]
        self.edges = [[(int(e[0]), tuple(e[1:4]), tuple(e[4:7]), bool(e[7])) for e in es]
                      for es in data.get("edges", ())]
        while len(self.edges) < len(self.polys):
            self.edges.append([])

    def _h(self, i, x, z):
        x0, z0, _, _, y0, dx, dz = self.polys[i]
        return y0 + dx * (x - x0) + dz * (z - z0)

    def locate(self, p, below=BELOW, above=ABOVE, snap=SNAP):
        """``(polygon, point on it)`` under ``p`` (or within ``snap``
        metres sideways), or None."""
        x, y, z = p
        best = None
        for i, (x0, z0, x1, z1, *_rest) in enumerate(self.polys):
            if x0 <= x < x1 and z0 <= z < z1:
                h = self._h(i, x, z)
                if y - below <= h <= y + above:
                    score = y - h if h <= y else (h - y) * 3.0
                    if best is None or score < best[0]:
                        best = (score, i, (x, h, z))
        if best is not None:
            return best[1], best[2]
        if snap <= 0:
            return None
        near = None
        for i, (x0, z0, x1, z1, *_rest) in enumerate(self.polys):
            inset = min(0.002, (x1 - x0) * 0.25)
            cx = min(max(x, x0 + inset), x1 - inset)
            cz = min(max(z, z0 + inset), z1 - inset)
            d = math.hypot(cx - x, cz - z)
            if d > snap:
                continue
            h = self._h(i, cx, cz)
            if not (y - below <= h <= y + above):
                continue
            dist = d + abs(y - h) * 0.25
            if near is None or dist < near[0]:
                near = (dist, i, (cx, h, cz))
        return None if near is None else (near[1], near[2])

    def nearest(self, p, max_distance=5.0):
        r = max(0.0, max_distance)
        found = self.locate(p, max(self.BELOW, r), max(self.ABOVE, r), r)
        return None if found is None else found[1]

    @staticmethod
    def _closest_on(p, a, b):
        ab = [b[k] - a[k] for k in range(3)]
        n = sum(v * v for v in ab)
        if n <= 1e-12:
            return a
        t = min(1.0, max(0.0, sum((p[k] - a[k]) * ab[k] for k in range(3)) / n))
        return tuple(a[k] + ab[k] * t for k in range(3))

    def _center(self, i):
        x0, z0, x1, z1, *_rest = self.polys[i]
        x, z = (x0 + x1) * 0.5, (z0 + z1) * 0.5
        return (x, self._h(i, x, z), z)

    def path(self, start, end, partial=False):
        """Corners from ``start`` to ``end`` as ``(x, y, z, link)``, or None."""
        import heapq

        s = self.locate(start)
        if s is None:
            return None
        g = self.locate(end)
        if g is None and not partial:
            return None
        target = end if g is None else g[1]
        goal = -1 if g is None else g[0]
        n = len(self.polys)
        cost = [math.inf] * n
        entry = [None] * n
        parent = [(-1, -1)] * n
        closed = [False] * n
        si, a = s
        cost[si], entry[si] = 0.0, a
        heap = [(math.dist(a, target), si)]
        best = (si, math.dist(a, target))
        reached = False
        while heap:
            _, i = heapq.heappop(heap)
            if closed[i]:
                continue
            closed[i] = True
            if i == goal:
                reached = True
                best = (i, 0.0)
                break
            here = entry[i]
            hd = math.dist(here, target)
            if hd < best[1]:
                best = (i, hd)
            for k, (j, ea, eb, link) in enumerate(self.edges[i]):
                if closed[j]:
                    continue
                if link:
                    e, c = eb, math.dist(here, ea) + math.dist(ea, eb) + self.LINK_PENALTY
                else:
                    e = self._closest_on(here, ea, eb)
                    c = math.dist(here, e)
                if cost[i] + c < cost[j]:
                    cost[j], entry[j], parent[j] = cost[i] + c, e, (i, k)
                    heapq.heappush(heap, (cost[j] + math.dist(e, target), j))
        if not reached and not partial:
            return None
        end_poly = best[0]
        if reached:
            fin = target
        else:
            x0, z0, x1, z1, *_rest = self.polys[end_poly]
            cx, cz = min(max(target[0], x0), x1), min(max(target[2], z0), z1)
            fin = (cx, self._h(end_poly, cx, cz), cz)
        chain = []
        at = end_poly
        while at >= 0 and len(chain) <= n:
            chain.append((at, parent[at][1]))
            at = parent[at][0]
        chain.reverse()
        return self._pull(chain, a, fin)

    def _pull(self, chain, start, end):
        out = []
        portals = [(start, start)]

        def flush(to):
            portals.append((to, to))
            for k, c in enumerate(_string_pull(portals)):
                if k == 0 and out:
                    continue
                out.append((*c, False))
            portals.clear()

        for (frm, _), (to, edge) in zip(chain, chain[1:]):
            _, ea, eb, link = self.edges[frm][edge]
            if link:
                flush(ea)
                out.append((*eb, True))
                portals.append((eb, eb))
                continue
            c0, c1 = self._center(frm), self._center(to)
            dx, dz = c1[0] - c0[0], c1[2] - c0[2]
            mx, mz = (ea[0] + eb[0]) * 0.5, (ea[2] + eb[2]) * 0.5
            side = dx * (ea[2] - mz) - dz * (ea[0] - mx)
            portals.append((ea, eb) if side > 0 else (eb, ea))
        flush(end)
        return out


def _string_pull(portals):
    """The funnel algorithm over ``(left, right)`` portals (seen from
    above), the first and last being the ends."""

    def area(a, b, c):
        return (c[0] - a[0]) * (b[2] - a[2]) - (b[0] - a[0]) * (c[2] - a[2])

    def same(a, b):
        return (a[0] - b[0]) ** 2 + (a[2] - b[2]) ** 2 < 1e-8

    start = portals[0][0]
    apex = left = right = start
    li = ri = 0
    out = [start]
    i = 1
    while i < len(portals):
        lp, rp = portals[i]
        if area(apex, right, rp) <= 0.0:
            if same(apex, right) or area(apex, left, rp) > 0.0:
                right, ri = rp, i
            else:
                apex = left
                out.append(apex)
                left = right = apex
                ri = li
                i = li + 1
                continue
        if area(apex, left, lp) >= 0.0:
            if same(apex, left) or area(apex, right, lp) < 0.0:
                left, li = lp, i
            else:
                apex = right
                out.append(apex)
                left = right = apex
                li = ri
                i = ri + 1
                continue
        i += 1
    end = portals[-1][0]
    last = out[-1]
    if not same(last, end) or abs(last[1] - end[1]) > 1e-3:
        out.append(end)
    return out


# --------------------------------------------------------------------------
# AI helpers: state machines, behaviour trees, sight and hearing (ctx.ai)
# --------------------------------------------------------------------------

#: A behaviour tree node finished well.
SUCCESS = "success"
#: A behaviour tree node finished badly (or its condition is false).
FAILURE = "failure"
#: A behaviour tree node isn't done yet: tick it again next frame.
RUNNING = "running"
_STATUSES = (SUCCESS, FAILURE, RUNNING)


def _call_state_fn(fn, entity, ctx, machine):
    """Calls a state's function with as many of (entity, ctx, machine) as
    it takes."""
    if fn is None:
        return None
    try:
        code = fn.__code__
        n = 3 if code.co_flags & 0x04 else code.co_argcount  # *args: all three
        if hasattr(fn, "__self__"):
            n -= 1
    except AttributeError:
        n = 3
    if n >= 3:
        return fn(entity, ctx, machine)
    if n == 2:
        return fn(entity, ctx)
    if n == 1:
        return fn(entity)
    return fn()


class StateMachine:
    """A finite state machine for one entity: it's always in exactly one
    state, and each state has its own ``update`` (plus optional ``enter``
    and ``exit``). Make one per entity in ``start`` and keep it in
    ``entity.state``::

        def patrol(entity, ctx):
            ...
            if ctx.ai.can_see(entity, "Player"):
                return "chase"          # returning a name switches state

        def chase(entity, ctx):
            entity.nav.go("Player")

        def start(entity, ctx):
            entity.state["brain"] = ctx.ai.state_machine(
                {"patrol": patrol, "chase": chase}, initial="patrol")

        def update(entity, ctx):
            entity.state["brain"].update(entity, ctx)

    A state is a function (its ``update``), or a dict or object with
    ``enter``, ``update`` and ``exit`` (any may be missing). Each is called
    with ``(entity, ctx)``, or ``(entity, ctx, machine)`` if it takes three
    arguments. Whatever ``update`` returns that's a state name switches to
    it (``exit`` of the old, then ``enter`` of the new, in the same frame).
    """

    def __init__(self, states: dict | None = None, initial: str | None = None,
                 on_change: Callable | None = None):
        self._states = {}
        self._transitions = []
        for name, spec in (states or {}).items():
            self.add(name, spec)
        if initial is not None and initial not in self._states:
            raise KeyError(f"no state named {initial!r}{_did_you_mean(initial, self._states)}")
        self._initial = initial if initial is not None else next(iter(self._states), None)
        #: Called as ``on_change(entity, ctx, old, new)`` on every switch.
        self.on_change = on_change
        self._state = None
        self._previous = None
        self._since = 0.0
        self._entered = False
        self._pending = None
        self._entity = None
        self._ctx = None
        self._history = []

    def add(self, name: str, spec=None, *, enter=None, update=None, exit=None) -> "StateMachine":
        """Adds (or replaces) a state. ``spec`` is a function (the state's
        update), or a dict or object with ``enter``/``update``/``exit``.
        Returns the machine, so adds chain."""
        if not isinstance(name, str) or not name:
            raise TypeError(f"state names are non-empty strings, not {name!r}")
        parts = {"enter": None, "update": None, "exit": None}
        if callable(spec) and not isinstance(spec, type):
            parts["update"] = spec
        elif isinstance(spec, dict):
            unknown = set(spec) - set(parts)
            if unknown:
                raise KeyError(f"state {name!r}: unknown keys {sorted(unknown)} "
                               "(use enter, update, exit)")
            parts.update(spec)
        elif spec is not None:
            for k in parts:
                parts[k] = getattr(spec, k, None)
        for k, v in (("enter", enter), ("update", update), ("exit", exit)):
            if v is not None:
                parts[k] = v
        self._states[name] = parts
        if getattr(self, "_initial", None) is None:
            self._initial = name
        return self

    def when(self, source: str, target: str, condition: Callable) -> "StateMachine":
        """Switches from ``source`` (``"*"``: any state) to ``target``
        whenever ``condition(entity, ctx)`` is true, checked in order before
        the state's update. Returns the machine."""
        for s in (source, target):
            if s != "*" and s not in self._states:
                raise KeyError(f"no state named {s!r}{_did_you_mean(s, self._states)}")
        if target == "*":
            raise ValueError("a transition's target must be a state, not '*'")
        self._transitions.append((source, target, condition))
        return self

    @property
    def state(self) -> str | None:
        """The current state's name (None before the first update)."""
        return self._state if self._entered else self._initial

    @property
    def previous(self) -> str | None:
        """The state before this one, or None."""
        return self._previous

    @property
    def time(self) -> float:
        """Seconds spent in the current state."""
        return self._since

    @property
    def states(self) -> list[str]:
        return list(self._states)

    @property
    def history(self) -> list[str]:
        """The last few states entered, oldest first (for debugging)."""
        return list(self._history)

    def is_in(self, *names: str) -> bool:
        """True when the current state is one of ``names``."""
        return self.state in names

    def go(self, name: str) -> None:
        """Switches to ``name`` now (from inside a state, or from outside
        after the first update); before the first update, starts there."""
        if name not in self._states:
            raise KeyError(f"no state named {name!r}{_did_you_mean(name, self._states)}")
        if not self._entered:
            self._initial = name
            return
        self._switch(name)

    def _switch(self, name):
        entity, ctx = self._entity, self._ctx
        old = self._state
        _call_state_fn(self._states[old]["exit"], entity, ctx, self)
        self._previous, self._state, self._since = old, name, 0.0
        self._history = (self._history + [name])[-16:]
        if self.on_change is not None:
            self.on_change(entity, ctx, old, name)
        _call_state_fn(self._states[name]["enter"], entity, ctx, self)

    def update(self, entity, ctx) -> str | None:
        """Runs one frame: the first update enters the initial state, then
        the transitions are checked and the current state's ``update``
        runs. Returns the state it's in afterwards."""
        self._entity, self._ctx = entity, ctx
        if not self._states:
            return None
        if not self._entered:
            self._entered = True
            self._state = self._initial
            self._history = [self._initial]
            _call_state_fn(self._states[self._state]["enter"], entity, ctx, self)
        else:
            self._since += float(getattr(getattr(ctx, "time", None), "delta", 0.0) or 0.0)
        for source, target, condition in self._transitions:
            if (source == "*" or source == self._state) and target != self._state:
                if condition(entity, ctx):
                    self._switch(target)
                    break
        result = _call_state_fn(self._states[self._state]["update"], entity, ctx, self)
        if isinstance(result, str) and result != self._state:
            if result not in self._states:
                raise KeyError(f"state {self._state!r} returned {result!r}, which isn't a state"
                               f"{_did_you_mean(result, self._states)}")
            self._switch(result)
        return self._state

    def __repr__(self):
        return f"StateMachine(state={self.state!r}, states={self.states!r})"


def _status(value, where):
    if value is True or value is None:
        return SUCCESS
    if value is False:
        return FAILURE
    if value in _STATUSES:
        return value
    raise ValueError(f"{where} returned {value!r}: return SUCCESS, FAILURE, RUNNING, "
                     "True/False or nothing")


class Node:
    """A behaviour tree node. ``tick(entity, ctx)`` runs it for a frame and
    returns ``SUCCESS``, ``FAILURE`` or ``RUNNING``; ``reset()`` forgets
    anything half done. Nodes remember what they were doing, so build one
    tree per entity (in ``start``)."""

    def tick(self, entity, ctx) -> str:
        raise NotImplementedError

    def reset(self) -> None:
        """Forgets running children and timers."""

    #: The status of the last tick (None before the first).
    status: str | None = None

    def _done(self, status):
        self.status = status
        return status

    def describe(self, depth=0) -> str:
        """The tree as indented text, with each node's last status."""
        return "  " * depth + f"{self!r} -> {self.status}"


def _node(x):
    if isinstance(x, Node):
        return x
    if callable(x):
        return Action(x)
    raise TypeError(f"behaviour tree children are nodes or functions, not {x!r}")


class Action(Node):
    """Calls ``fn(entity, ctx)``, which returns ``SUCCESS``, ``FAILURE``
    or ``RUNNING`` (or True / False, or nothing for success)."""

    def __init__(self, fn: Callable, name: str | None = None):
        if not callable(fn):
            raise TypeError(f"Action needs a function, not {fn!r}")
        self.fn = fn
        self.name = name or getattr(fn, "__name__", "action")

    def tick(self, entity, ctx):
        return self._done(_status(self.fn(entity, ctx), f"action {self.name!r}"))

    def __repr__(self):
        return f"Action({self.name})"


class Condition(Action):
    """``fn(entity, ctx)`` is a yes/no question: true is ``SUCCESS``,
    false ``FAILURE``. It never runs over frames."""

    def tick(self, entity, ctx):
        return self._done(SUCCESS if self.fn(entity, ctx) else FAILURE)

    def __repr__(self):
        return f"Condition({self.name})"


class _Composite(Node):
    def __init__(self, *children):
        if len(children) == 1 and isinstance(children[0], (list, tuple)):
            children = tuple(children[0])
        self.children = [_node(c) for c in children]
        self._index = 0

    def reset(self):
        self._index = 0
        for c in self.children:
            c.reset()

    def describe(self, depth=0):
        lines = [super().describe(depth)]
        lines += [c.describe(depth + 1) for c in self.children]
        return "\n".join(lines)

    def __repr__(self):
        return type(self).__name__


class Sequence(_Composite):
    """Runs its children in order while they succeed: ``FAILURE`` as soon
    as one fails, ``SUCCESS`` when all have. A child that's ``RUNNING``
    carries on from there next frame ("do this, then that")."""

    def tick(self, entity, ctx):
        while self._index < len(self.children):
            s = self.children[self._index].tick(entity, ctx)
            if s == RUNNING:
                return self._done(RUNNING)
            if s == FAILURE:
                self.reset()
                return self._done(FAILURE)
            self._index += 1
        self.reset()
        return self._done(SUCCESS)


class Selector(_Composite):
    """Tries its children in order until one doesn't fail: ``SUCCESS``
    with the first that succeeds, ``FAILURE`` if all fail ("try this, or
    else that"). Each frame it starts again from the first child, so a
    higher-priority branch (attack) interrupts a lower one (patrol)."""

    def tick(self, entity, ctx):
        for i, child in enumerate(self.children):
            s = child.tick(entity, ctx)
            if s != FAILURE:
                # Whatever was running further down is interrupted.
                for other in self.children[i + 1:]:
                    other.reset()
                return self._done(s)
        return self._done(FAILURE)


class Parallel(_Composite):
    """Ticks every child each frame. ``need="all"``: ``SUCCESS`` once all
    have succeeded, ``FAILURE`` as soon as one fails. ``need="one"``:
    ``SUCCESS`` as soon as one succeeds, ``FAILURE`` once all have failed.
    Otherwise ``RUNNING``."""

    def __init__(self, *children, need: str = "all"):
        super().__init__(*children)
        if need not in ("all", "one"):
            raise ValueError(f"need is 'all' or 'one', not {need!r}")
        self.need = need
        self._finished = {}

    def reset(self):
        super().reset()
        self._finished = {}

    def tick(self, entity, ctx):
        for i, child in enumerate(self.children):
            if i in self._finished:
                continue
            s = child.tick(entity, ctx)
            if s != RUNNING:
                self._finished[i] = s
        results = list(self._finished.values())
        if self.need == "all":
            if FAILURE in results:
                self.reset()
                return self._done(FAILURE)
            if len(results) == len(self.children):
                self.reset()
                return self._done(SUCCESS)
        else:
            if SUCCESS in results:
                self.reset()
                return self._done(SUCCESS)
            if len(results) == len(self.children):
                self.reset()
                return self._done(FAILURE)
        return self._done(RUNNING)


class _Decorator(Node):
    def __init__(self, child):
        self.child = _node(child)

    def reset(self):
        self.child.reset()

    def describe(self, depth=0):
        return super().describe(depth) + "\n" + self.child.describe(depth + 1)

    def __repr__(self):
        return type(self).__name__


class Invert(_Decorator):
    """Swaps its child's ``SUCCESS`` and ``FAILURE`` ("not")."""

    def tick(self, entity, ctx):
        s = self.child.tick(entity, ctx)
        return self._done({SUCCESS: FAILURE, FAILURE: SUCCESS}.get(s, s))


class Succeed(_Decorator):
    """Runs its child but always succeeds once it's done (an optional
    step in a sequence)."""

    def tick(self, entity, ctx):
        s = self.child.tick(entity, ctx)
        return self._done(RUNNING if s == RUNNING else SUCCESS)


class Repeat(_Decorator):
    """Runs its child again and again: ``times`` successes in a row for
    ``SUCCESS`` (forever with None), ``FAILURE`` as soon as it fails. One
    repeat per frame at most."""

    def __init__(self, child, times: int | None = None):
        super().__init__(child)
        if times is not None and int(times) < 1:
            raise ValueError("times must be at least 1 (or None for forever)")
        self.times = None if times is None else int(times)
        self._count = 0

    def reset(self):
        super().reset()
        self._count = 0

    def tick(self, entity, ctx):
        s = self.child.tick(entity, ctx)
        if s == FAILURE:
            self.reset()
            return self._done(FAILURE)
        if s == SUCCESS:
            self._count += 1
            self.child.reset()
            if self.times is not None and self._count >= self.times:
                self._count = 0
                return self._done(SUCCESS)
        return self._done(RUNNING)


def _now(ctx):
    return float(getattr(getattr(ctx, "time", None), "elapsed", 0.0) or 0.0)


class Wait(Node):
    """``RUNNING`` for ``seconds`` of game time, then ``SUCCESS``."""

    def __init__(self, seconds: float):
        self.seconds = float(seconds)
        self._until = None

    def reset(self):
        self._until = None

    def tick(self, entity, ctx):
        now = _now(ctx)
        if self._until is None:
            self._until = now + self.seconds
        if now + 1e-9 >= self._until:
            self._until = None
            return self._done(SUCCESS)
        return self._done(RUNNING)

    def __repr__(self):
        return f"Wait({self.seconds:g}s)"


class Cooldown(_Decorator):
    """Runs its child at most once every ``seconds``: after the child
    succeeds, it fails straight away until the time is up (a shot, a
    shout)."""

    def __init__(self, seconds: float, child):
        super().__init__(child)
        self.seconds = float(seconds)
        self._ready_at = -math.inf

    def tick(self, entity, ctx):
        now = _now(ctx)
        if now < self._ready_at:
            return self._done(FAILURE)
        s = self.child.tick(entity, ctx)
        if s == SUCCESS:
            self._ready_at = now + self.seconds
        return self._done(s)

    def __repr__(self):
        return f"Cooldown({self.seconds:g}s)"


def _rotate_euler(v, euler):
    """``v`` turned by an XYZ Euler rotation (radians), as transforms use."""
    rx, ry, rz = euler
    x, y, z = v
    c, s = math.cos(rz), math.sin(rz)
    x, y = x * c - y * s, x * s + y * c
    c, s = math.cos(ry), math.sin(ry)
    x, z = x * c + z * s, -x * s + z * c
    c, s = math.cos(rx), math.sin(rx)
    y, z = y * c - z * s, y * s + z * c
    return (x, y, z)


class Noise:
    """A sound an AI can hear (``ctx.ai.noise``): ``position``, ``radius``
    (how far it carries, m), ``kind`` (your label: "shot", "footstep"),
    ``source`` (the entity's name, or None), ``time`` (``ctx.time.elapsed``
    when made) and, from ``hear``, ``distance`` from the listener."""

    __slots__ = ("position", "radius", "kind", "source", "time", "distance", "_id", "_frame",
                 "_heard")

    def __init__(self, position, radius, kind, source, time_, frame, nid):
        self.position = position
        self.radius = radius
        self.kind = kind
        self.source = source
        self.time = time_
        self.distance = 0.0
        self._id = nid
        self._frame = frame
        self._heard = set()

    def _for(self, distance):
        n = Noise(self.position, self.radius, self.kind, self.source, self.time, self._frame,
                  self._id)
        n.distance = distance
        return n

    def __repr__(self):
        return (f"Noise({self.kind!r}, position={tuple(round(v, 2) for v in self.position)}, "
                f"radius={self.radius:g}, source={self.source!r})")


class AI:
    """``ctx.ai``: helpers for enemies and other characters that think for
    themselves.

    - **Senses:** ``can_see`` (a cone of vision blocked by walls),
      ``visible``, ``noise`` and ``hear``.
    - **Brains:** ``state_machine`` and behaviour tree nodes
      (``selector``, ``sequence``, ``action``, ``condition``, ``wait``,
      ...), with ``SUCCESS``, ``FAILURE`` and ``RUNNING``.

    The same classes are ``automata.ai`` in Python games.
    """

    SUCCESS = SUCCESS
    FAILURE = FAILURE
    RUNNING = RUNNING
    StateMachine = StateMachine
    Node = Node

    def __init__(self, ctx):
        self._ctx = ctx
        self._noises = []
        self._next_noise = 1

    # -- Brains -------------------------------------------------------------

    def state_machine(self, states: dict | None = None, initial: str | None = None,
                      on_change: Callable | None = None) -> StateMachine:
        """A new :class:`StateMachine` (one per entity: keep it in
        ``entity.state``)."""
        return StateMachine(states, initial, on_change)

    def sequence(self, *children) -> Sequence:
        """Children in order while they succeed (see :class:`Sequence`)."""
        return Sequence(*children)

    def selector(self, *children) -> Selector:
        """The first child that doesn't fail (see :class:`Selector`)."""
        return Selector(*children)

    def parallel(self, *children, need: str = "all") -> Parallel:
        """Every child at once (see :class:`Parallel`)."""
        return Parallel(*children, need=need)

    def action(self, fn: Callable, name: str | None = None) -> Action:
        return Action(fn, name)

    def condition(self, fn: Callable, name: str | None = None) -> Condition:
        return Condition(fn, name)

    def wait(self, seconds: float) -> Wait:
        return Wait(seconds)

    def invert(self, child) -> Invert:
        return Invert(child)

    def succeed(self, child) -> Succeed:
        return Succeed(child)

    def repeat(self, child, times: int | None = None) -> Repeat:
        return Repeat(child, times)

    def cooldown(self, seconds: float, child) -> Cooldown:
        return Cooldown(seconds, child)

    # -- Sight --------------------------------------------------------------

    def _entity(self, x, what):
        if isinstance(x, str):
            e = self._ctx.scene.find(x)
            if e is None:
                return None
            return e
        return x

    @staticmethod
    def _position(x):
        if isinstance(x, (tuple, list)):
            return _vec(tuple(x)[:3], 3)
        return tuple(x.transform.position)

    def can_see(self, viewer, target, fov: float = 120.0, distance: float = 20.0,
                eye: float = 1.6, aim: float = 1.0, forward: Iterable[float] = (0.0, 0.0, -1.0),
                walls: bool = True) -> bool:
        """True when ``viewer`` (an entity) can see ``target`` (an entity,
        its name, or a point): within ``distance`` metres, inside a cone
        ``fov`` degrees wide around the way it faces, and (with ``walls``)
        no collider in between.

        ``eye`` is the eyes' height above the viewer's origin and ``aim``
        the height looked at on the target (both m; ignored for a point).
        ``forward`` is the way the viewer's model faces before it's
        turned: ``(0, 0, -1)`` for most models and cameras, ``(0, 0, 1)``
        for models that face +Z."""
        return self._sight(viewer, target, fov, distance, eye, aim, forward, walls) is not None

    def _sight(self, viewer, target, fov, distance, eye, aim, forward, walls):
        viewer = self._entity(viewer, "viewer")
        target = self._entity(target, "target")
        if viewer is None or target is None:
            return None
        vx, vy, vz = self._position(viewer)
        origin = (vx, vy + float(eye), vz)
        if isinstance(target, (tuple, list)):
            point = self._position(target)
            target_id = None
        else:
            if getattr(target, "id", None) == getattr(viewer, "id", None):
                return None
            tx, ty, tz = self._position(target)
            point = (tx, ty + float(aim), tz)
            target_id = target.id
        d = tuple(p - o for p, o in zip(point, origin))
        dist = math.sqrt(sum(c * c for c in d))
        if dist > float(distance):
            return None
        if dist > 1e-6 and float(fov) < 360.0:
            rot = getattr(viewer.transform, "rotation_euler", (0.0, 0.0, 0.0))
            f = _rotate_euler(_vec(tuple(forward)[:3], 3), rot)
            fl = math.sqrt(sum(c * c for c in f))
            if fl < 1e-9:
                return None
            cos = sum(a * b for a, b in zip(f, d)) / (fl * dist)
            if cos < math.cos(math.radians(min(float(fov), 360.0)) / 2.0):
                return None
        if walls and dist > 1e-6:
            direction = tuple(c / dist for c in d)
            hit = self._ctx.physics.raycast(origin, direction, dist, ignore=viewer)
            if hit is not None and hit.distance < dist - 0.25:
                if target_id is None:
                    return None
                if hit.entity is not None:
                    if hit.entity.id != target_id:
                        return None
                elif math.dist(hit.point, point) > 0.75:
                    # Something unnamed, not at the target: a wall.
                    return None
        return dist

    def visible(self, viewer, targets=None, fov: float = 120.0, distance: float = 20.0,
                eye: float = 1.6, aim: float = 1.0, forward: Iterable[float] = (0.0, 0.0, -1.0),
                walls: bool = True) -> list:
        """The entities in ``targets`` (names or entities; None: every
        entity in the scene) that ``viewer`` can see, nearest first (see
        ``can_see``)."""
        viewer = self._entity(viewer, "viewer")
        if viewer is None:
            return []
        if targets is None:
            pool = list(self._ctx.scene)
        elif isinstance(targets, str):
            pool = [targets]
        else:
            pool = list(targets)
        seen = []
        for t in pool:
            t = self._entity(t, "target")
            if t is None or getattr(t, "id", None) == getattr(viewer, "id", None):
                continue
            d = self._sight(viewer, t, fov, distance, eye, aim, forward, walls)
            if d is not None:
                seen.append((d, t))
        seen.sort(key=lambda p: p[0])
        return [t for _, t in seen]

    # -- Hearing ------------------------------------------------------------

    def _frame(self):
        return int(getattr(getattr(self._ctx, "time", None), "frame", 0) or 0)

    def noise(self, position, radius: float = 10.0, kind: str = "noise", source=None) -> Noise:
        """Makes a sound AIs can ``hear``: at ``position`` (a point or an
        entity), carrying ``radius`` metres. ``kind`` labels it, ``source``
        (an entity or name) says who made it, so they don't hear
        themselves. Every listener in range hears it once, this frame or
        the next."""
        if not isinstance(position, (tuple, list)) and source is None:
            source = position
        p = self._position(self._entity(position, "position")) if position is not None else None
        if p is None:
            raise ValueError("a noise needs a position")
        r = float(radius)
        if not math.isfinite(r) or r < 0:
            raise ValueError(f"radius must be a positive number, not {radius!r}")
        name = source if isinstance(source, str) or source is None else getattr(source, "name", None)
        n = Noise(p, r, str(kind), name, _now(self._ctx), self._frame(), self._next_noise)
        self._next_noise += 1
        self._noises.append(n)
        return n

    def _live_noises(self):
        frame = self._frame()
        self._noises = [n for n in self._noises if n._frame >= frame - 1]
        return self._noises

    @property
    def noises(self) -> list:
        """Every noise made this frame or the last."""
        return list(self._live_noises())

    def hear(self, listener, hearing: float = 1.0, kinds=None) -> list:
        """The noises ``listener`` hasn't heard yet that reach it, loudest
        (nearest for its radius) first. A noise reaches when the listener
        is within its radius times ``hearing`` (2.0: sharp ears).
        ``kinds`` keeps only those labels."""
        listener = self._entity(listener, "listener")
        if listener is None:
            return []
        here = self._position(listener)
        name = getattr(listener, "name", None)
        lid = getattr(listener, "id", id(listener))
        if isinstance(kinds, str):
            kinds = (kinds,)
        out = []
        for n in self._live_noises():
            if lid in n._heard or (name and n.source == name):
                continue
            if kinds is not None and n.kind not in kinds:
                continue
            d = math.dist(here, n.position)
            if d <= n.radius * float(hearing):
                n._heard.add(lid)
                out.append(n._for(d))
        out.sort(key=lambda n: n.distance / max(n.radius, 1e-6))
        return out

    def __repr__(self):
        return f"AI(noises={len(self._noises)})"


class Water:
    """``ctx.water``: the scene's water."""

    def __init__(self, host):
        self._host = host

    def height(self, x: float, z: float) -> float | None:
        """The height of the water surface at world ``(x, z)``, waves
        included, or None where there's no water (same as
        ``ctx.physics.water_height``)."""
        h = self._host.backend.water_height(float(x), float(z))
        return None if h is None else float(h)

    def splash(self, position: Iterable[float], strength: float = 1.0) -> None:
        """Makes a splash at ``position`` (a point or an entity; its X and
        Z): rings spread out from it and foam gathers. ``strength`` 1 is
        about a crate dropped from a couple of metres (0 to 10). Things
        that fall in or move through the water make their own ripples;
        this is for everything else (a cannonball, a jumping fish)."""
        if hasattr(position, "transform"):
            position = position.transform.position
        pos = _vec(tuple(position)[:3], 3)
        strength = min(max(float(strength), 0.0), 10.0)
        if strength > 0.0:
            self._host.backend.splash(pos, strength)

    if not TYPE_CHECKING:  # type checkers flag misspelt names instead
        def __getattr__(self, name):
            return self._host.backend.extra("water", name)


PARTICLE_PRESETS = (
    "fire", "smoke", "sparks", "dust", "splash", "magic", "motes", "embers",
    "fireworks", "starburst", "debris", "swirl", "waterfall", "spell",
)

PARTICLE_FIELDS = (
    "emitting", "rate", "burst", "duration", "one_shot", "max_particles",
    "lifetime", "shape", "shape_size", "cone_angle", "speed", "gravity",
    "drag", "size", "size_spread", "color", "color_end", "fade_in",
    "fade_out", "spin", "stretch", "blend", "lit", "soft", "sprite",
    "texture", "sheet", "world_space", "follow_camera", "size_curve",
    "gradient", "opacity_curve", "speed_curve", "sheet_fps", "sheet_random",
    "wind", "turbulence", "turbulence_scale", "vortex", "attract",
    "collision", "bounce", "friction", "floor", "sub_emitters", "trail",
    "trail_width", "ribbon", "mesh", "lights", "light_intensity",
    "light_range", "simulation", "lod_distance", "cull_distance",
)


def _particle_value(v):
    """A field's value as plain data: numbers as floats, tuples as lists,
    dicts (sub-emitters) with their values converted too."""
    if isinstance(v, (bool, str)) or v is None:
        return v
    if isinstance(v, (int, float)):
        return float(v)
    if isinstance(v, dict):
        return {str(k): _particle_value(x) for k, x in v.items()}
    return [_particle_value(x) for x in v]


class Particles:
    """``ctx.particles``: one-off particle effects."""

    def __init__(self, host):
        self._host = host

    def burst(
        self,
        effect: str,
        position: Iterable[float],
        direction: Iterable[float] | None = None,
        count: int | None = None,
        **fields: Any,
    ) -> None:
        """A one-off effect at ``position`` (a point or an entity) that
        cleans up after itself: sparks where a shot hits, a puff of dust
        where something lands.

        ``effect`` is a preset name (``"fire"``, ``"smoke"``, ``"sparks"``,
        ``"dust"``, ``"splash"``, ``"magic"``, ``"motes"``, ``"embers"``,
        ``"fireworks"``, ``"starburst"``, ``"debris"``, ``"swirl"``,
        ``"waterfall"``, ``"spell"``), a ``.particles`` effect file (relative
        to the scene's folder, as the Particle editor saves it) or an
        ``at.ParticleEmitter``;
        ``fields`` change it (``color=(0.3, 1, 0.4, 1)``). ``direction``
        turns it to fly that way (a hit's normal) instead of up. ``count``
        is how many particles (default: the effect's own burst, or a second's
        worth of a continuous one like fire).
        """
        if hasattr(position, "transform"):
            position = position.transform.position
        pos = _vec(tuple(position)[:3], 3)
        d = None
        if direction is not None:
            d = _vec(tuple(direction)[:3], 3)
            if d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < 1e-12:
                d = None
        name, base = self._effect(effect, self._host.backend.base_dir())
        base.update({k: _particle_value(v) for k, v in fields.items()})
        for k in base:
            if k not in PARTICLE_FIELDS:
                raise KeyError(f"ParticleEmitter has no field {k!r}")
        n = None if count is None else max(0, int(count))
        if n == 0:
            return
        self._host.backend.burst(name, base, pos, d, n)

    def emit(self, entity: Entity | str, count: int) -> None:
        """``count`` extra particles from ``entity``'s own emitter (its
        Particle Emitter component), on top of its rate."""
        n = max(0, int(count))
        if n:
            self._host.backend.burst_emitter(self._host._driver_id(getattr(entity, "id", entity)), n)

    @staticmethod
    def _effect(effect, base_dir="."):
        if isinstance(effect, str) and effect.strip().lower().endswith(".particles"):
            # An effect file: the backend reads it (from the scene's folder).
            rel = effect.strip()
            path = rel if os.path.isabs(rel) else os.path.join(base_dir, *rel.replace("\\", "/").split("/"))
            if not os.path.isfile(path):
                raise FileNotFoundError(f"no particle effect file {rel!r} (looked for {path})")
            return os.path.abspath(path), {}
        if isinstance(effect, str):
            name = effect.lower()
            if name not in PARTICLE_PRESETS:
                raise ValueError(
                    f"unknown particle preset {effect!r}; expected one of "
                    + ", ".join(PARTICLE_PRESETS)
                )
            return name, {}
        preset = getattr(effect, "preset_name", None)
        if preset:
            return preset, {}
        if hasattr(effect, "rate"):
            return None, {k: _particle_value(getattr(effect, k)) for k in PARTICLE_FIELDS}
        raise TypeError("burst() wants a preset name or an at.ParticleEmitter")

    if not TYPE_CHECKING:  # type checkers flag misspelt names instead
        def __getattr__(self, name):
            return self._host.backend.extra("particles", name)


class Audio:
    """``ctx.audio``: one-shot sounds by file name."""

    def __init__(self, host):
        self._host = host
        self._queue = []

    def play(
        self,
        path: str,
        volume: float = 1.0,
        pitch: float = 1.0,
        position: Iterable[float] | None = None,
    ) -> None:
        """Plays a sound file once (relative to the scene folder). With a
        ``position`` (a point or an entity) it fades with distance."""
        if hasattr(position, "transform"):
            position = position.transform.position
        pos = list(_vec(tuple(position)[:3], 3)) if position is not None else None
        self._queue.append([str(path), float(volume), float(pitch), pos])

    if not TYPE_CHECKING:  # type checkers flag misspelt names instead
        def __getattr__(self, name):
            return self._host.backend.extra("audio", name)


class Hud:
    """``ctx.hud``: draw images and rectangles over the game this frame.

    Coordinates are HUD units from the top-left; shapes are placed by
    their centre. Call every frame you want them shown.

    A HUD unit is ``scale`` screen pixels: the player's
    ``ctx.settings.ui_scale`` (1 unless they change it, in a settings menu
    or with Ctrl+= / Ctrl+- / Ctrl+0), so everything drawn here grows and
    shrinks with it, like ``ctx.ui``. ``size`` and ``center`` are in HUD
    units too, and ``mouse_position`` gives the cursor in them.
    """

    def __init__(self):
        self._items = []
        #: The screen in pixels.
        self._pixels = (1280, 720)
        self._strings = None
        self._settings = None
        self._input = None
        self._scale = None
        #: Where drawing shows now, in pixels (x, y, w, h), or None: see
        #: :meth:`clip`.
        self._clip = None

    def _add(self, item):
        """Records an item, clipped to the current :meth:`clip`."""
        if self._clip is not None:
            item["clip"] = list(self._clip)
        self._items.append(item)

    @property
    def scale(self) -> float:
        """Screen pixels per HUD unit: ``ctx.settings.ui_scale`` unless set
        here. Assign a number to fix it (``ctx.hud.scale = 1`` draws in
        raw pixels whatever the player picks), or None to follow the
        setting again."""
        if self._scale is not None:
            return self._scale
        if self._settings is not None:
            return max(float(self._settings.ui_scale), 0.05)
        return 1.0

    @scale.setter
    def scale(self, v: float | None) -> None:
        if v is None:
            self._scale = None
            return
        v = float(v)
        if not (v > 0 and math.isfinite(v)):
            raise ValueError(f"hud scale must be a positive number, not {v!r}")
        self._scale = v

    @property
    def size(self) -> tuple[float, float]:
        """The screen in HUD units (in pixels at scale 1)."""
        s = self.scale
        w, h = self._pixels
        if s == 1.0:
            return (w, h)
        return (w / s, h / s)

    @size.setter
    def size(self, v) -> None:
        s = self.scale
        self._pixels = (v[0] * s, v[1] * s) if s != 1.0 else (v[0], v[1])

    @property
    def pixel_size(self) -> tuple[int, int]:
        """The screen in pixels, whatever the scale."""
        return (int(self._pixels[0]), int(self._pixels[1]))

    @property
    def center(self) -> tuple[float, float]:
        w, h = self.size
        return (w / 2.0, h / 2.0)

    @property
    def mouse_position(self) -> tuple[float, float] | None:
        """The cursor in HUD units, or None (see
        ``ctx.input.mouse_position``, which is in pixels)."""
        pos = self._input.mouse_position if self._input is not None else None
        if pos is None:
            return None
        s = self.scale
        return (pos[0] / s, pos[1] / s)

    def measure(self, text: Any, size: float = 24.0) -> tuple[float, float]:
        """About how big ``text`` draws at ``size``, in HUD units:
        ``(width, height)``. An estimate — text can't be measured on every
        runner — but close enough to put a panel behind a label::

            w, h = ctx.hud.measure(line, 32)
            ctx.hud.rect(x + w / 2, y, w + 24, h + 12, (0, 0, 0, 0.6))

        Lines are split on ``\\n``, and full-width characters count as
        twice as wide.
        """
        size = float(size)
        if not (size > 0 and math.isfinite(size)):
            raise ValueError("text size must be a positive number")
        lines = str(text).split("\n")
        widest = max((_text_ems(line) for line in lines), default=0.0)
        return (widest * size, size * 1.2 * len(lines))

    def image(
        self,
        path: str,
        x: float,
        y: float,
        size: float | tuple[float, float] | None = None,
        color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0),
        rotation: float = 0.0,
        *,
        region: tuple[float, float, float, float] | None = None,
        fit: str = "stretch",
        slice: float | tuple[float, float, float, float] | None = None,
    ) -> None:
        """Draws an image file centred at ``(x, y)`` this frame. ``size``
        is ``(width, height)`` (None: the image's own size, in pixels at
        scale 1). ``rotation`` is in radians.

        ``region`` draws part of the file: ``(x, y, width, height)`` in its
        pixels from its top-left corner (one frame of a sprite sheet, one
        icon of an atlas). ``fit`` says how it fills ``size``:

        - ``"stretch"``: to the box (the default);
        - ``"contain"``: as big as fits, keeping its shape;
        - ``"cover"``: filling the box, keeping its shape (cutting the edges);
        - ``"slice"``: nine-slice. The corners keep their size, the edges
          and middle stretch: give ``slice``, the border in the image's
          pixels (one number, or left, top, right, bottom). A frame for a
          panel or button of any size;
        - ``"tile"``: repeated at its own size.
        """
        s = self.scale
        if size is not None:
            size = (float(size[0]) * s, float(size[1]) * s)
        self._image(path, float(x) * s, float(y) * s, size, color, rotation, s, region, fit,
                    slice)

    def _image(self, path, x, y, size=None, color=(1.0, 1.0, 1.0, 1.0), rotation=0.0,
               own_scale=1.0, region=None, fit="stretch", slice=None):
        """``image`` in screen pixels (``own_scale`` sizes an image drawn at
        its own size, and nine-slice borders and tiles)."""
        item = {"k": "img", "path": str(path), "x": float(x), "y": float(y),
                "c": list(_rgba(color)), "rot": float(rotation)}
        if size is not None:
            item["w"], item["h"] = float(size[0]), float(size[1])
        elif own_scale != 1.0:
            item["s"] = float(own_scale)
        fit = _image_fit(fit)
        if fit != "stretch":
            item["fit"] = fit
            if own_scale != 1.0:
                item["px"] = float(own_scale)
        if region is not None:
            item["region"] = [float(v) for v in _vec(region, 4)]
            if item["region"][2] <= 0 or item["region"][3] <= 0:
                raise ValueError(f"region is (x, y, width, height) with a size, not {region!r}")
        if slice is not None:
            item["slice"] = _slice_borders(slice)
            if fit == "stretch":
                item["fit"] = "slice"
                if own_scale != 1.0:
                    item["px"] = float(own_scale)
        self._add(item)

    def rect(
        self,
        x: float,
        y: float,
        width: float,
        height: float,
        color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0),
    ) -> None:
        """Draws a solid rectangle centred at ``(x, y)`` this frame."""
        s = self.scale
        self._rect(float(x) * s, float(y) * s, float(width) * s, float(height) * s, color)

    def _rect(self, x, y, width, height, color=(1.0, 1.0, 1.0, 1.0)):
        """``rect`` in screen pixels."""
        self._add({"k": "rect", "x": float(x), "y": float(y), "w": float(width),
                   "h": float(height), "c": list(_rgba(color))})

    def text(
        self,
        text: str,
        x: float,
        y: float,
        size: float = 24.0,
        color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0),
        align: str = "left",
        shadow: Any = None,
        outline: Any = None,
        font: str | None = None,
    ) -> None:
        """Draws ``text`` this frame.

        ``size`` is the line height in HUD units (pixels at ``scale`` 1),
        like ``x`` and ``y``. ``align`` says where ``x``
        sits on each line: ``"left"`` (its left edge), ``"center"`` or
        ``"right"``. Lines (split on ``\\n``) are centred vertically on
        ``y``. ``shadow`` and ``outline`` take a colour, or True for
        translucent / solid black. ``font`` is a ``.ttf`` or ``.otf`` file
        relative to the scene folder, like ``"fonts/Pixel.ttf"`` (None:
        the built-in font). Characters the font lacks are drawn with the
        language's font (``ctx.tr.font()``), then the built-in font.
        """
        size = float(size)
        if not (size > 0 and math.isfinite(size)):
            raise ValueError("text size must be a positive number")
        s = self.scale
        self._text(text, float(x) * s, float(y) * s, size * s, color, align, shadow, outline,
                   font)

    def _text(self, text, x, y, size=24.0, color=(1.0, 1.0, 1.0, 1.0), align="left",
              shadow=None, outline=None, font=None):
        """``text`` in screen pixels."""
        a = str(align).lower()
        if a == "centre":
            a = "center"
        if a not in ("left", "center", "right"):
            raise ValueError(f'align must be "left", "center" or "right", not {align!r}')
        size = float(size)
        if not (size > 0 and math.isfinite(size)):
            raise ValueError("text size must be a positive number")
        item = {"k": "text", "text": str(text), "x": float(x), "y": float(y), "size": size,
                "c": list(_rgba(color)), "align": a}
        if font is not None:
            item["font"] = _font_path(font)
        if self._strings is not None:
            # The language's font draws what the text's own font lacks.
            fallback = self._strings.font()
            if fallback and fallback != item.get("font"):
                item["fallback"] = fallback
        for key, value, default in (("shadow", shadow, (0.0, 0.0, 0.0, 0.6)),
                                    ("outline", outline, (0.0, 0.0, 0.0, 1.0))):
            if value is True:
                value = default
            if value is not None and value is not False:
                item[key] = list(_rgba(value, key))
        self._add(item)

    # -- shapes (HUD units in; tessellated into quads in pixels) --

    def _quads(self, x, y, points, color):
        """Solid quads in screen pixels: ``points`` relative to ``(x, y)``,
        eight numbers a quad."""
        if points:
            self._add({"k": "quads", "x": float(x), "y": float(y), "q": points,
                       "c": list(_rgba(color))})

    def line(self, x1: float, y1: float, x2: float, y2: float,
             color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0),
             width: float = 2.0) -> None:
        """Draws a straight line from ``(x1, y1)`` to ``(x2, y2)``, ``width``
        thick, this frame."""
        self.polyline(((x1, y1), (x2, y2)), color, width)

    def polyline(self, points, color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0),
                 width: float = 2.0, closed: bool = False) -> None:
        """Draws lines through ``points`` (``[(x, y), ...]``), ``width``
        thick; ``closed`` joins the last back to the first. A graph, a path,
        an outline."""
        s = self.scale
        pts = _points(points, s)
        ox, oy = pts[0] if pts else (0.0, 0.0)
        self._quads(ox, oy, _q_polyline(pts, _positive(width, "width") * s, closed, ox, oy),
                    color)

    def circle(self, x: float, y: float, radius: float,
               color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0),
               width: float | None = None) -> None:
        """Draws a filled circle centred at ``(x, y)`` this frame, or a ring
        ``width`` thick."""
        self.arc(x, y, radius, 0.0, 360.0, color, width)

    def arc(self, x: float, y: float, radius: float, start: float, end: float,
            color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0),
            width: float | None = None) -> None:
        """Draws part of a circle centred at ``(x, y)``: from angle ``start``
        to ``end`` in degrees, clockwise from the top like a clock's hand
        (``arc(x, y, 40, 0, 90)`` is the quarter from 12 to 3 o'clock).
        Filled, it's a pie slice; with ``width``, a curved band that thick:
        a cooldown dial, a gauge, a loading ring."""
        s = self.scale
        r = _positive(radius, "radius", zero=True) * s
        w = None if width is None else _positive(width, "width") * s
        self._quads(float(x) * s, float(y) * s,
                    _q_arc(r, float(start), float(end), w), color)

    def polygon(self, points, color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0)
                ) -> None:
        """Draws a filled polygon through ``points`` (``[(x, y), ...]``, in
        order around it; it may be concave, but not cross itself)."""
        s = self.scale
        pts = _points(points, s)
        if len(pts) < 3:
            return
        ox, oy = pts[0]
        self._quads(ox, oy, _q_polygon([(px - ox, py - oy) for px, py in pts]), color)

    def rounded_rect(self, x: float, y: float, width: float, height: float, radius: float,
                     color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0),
                     border: float | None = None) -> None:
        """Draws a rectangle with rounded corners centred at ``(x, y)``, like
        :meth:`rect`: filled, or just its edge ``border`` thick."""
        s = self.scale
        w, h = float(width) * s, float(height) * s
        if w <= 0 or h <= 0:
            return
        b = None if border is None else _positive(border, "border") * s
        self._quads(float(x) * s, float(y) * s,
                    _q_rounded(w, h, _positive(radius, "radius", zero=True) * s, b), color)

    def shape(self, kind: str = "rect", x: float = 0.0, y: float = 0.0, width: float = 0.0,
              height: float = 0.0, *, fill: Any = (1.0, 1.0, 1.0, 1.0), gradient: Any = None,
              radius: Any = 0.0, border: float = 0.0,
              border_color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0),
              shadow: Any = None, blur: float = 0.0, opacity: float = 1.0,
              points: Any = None) -> None:
        """Draws a vector shape centred at ``(x, y)`` this frame, the way a
        design tool does::

            ctx.hud.shape("rect", 640, 360, 320, 80, radius=16,
                          gradient={"angle": 90, "stops": [(0, (0.9, 0.3, 0.5, 1)),
                                                           (1, (0.3, 0.4, 1.0, 1))]},
                          shadow={"y": 6, "blur": 18, "color": (0, 0, 0, 0.5)})

        ``kind`` is ``"rect"`` (corners rounded by ``radius``: one number or
        top-left, top-right, bottom-right, bottom-left), ``"ellipse"``,
        ``"path"`` (a closed shape through ``points``, which may be concave)
        or ``"line"`` (an open line through ``points``, ``border`` thick, in
        ``border_color``, else 2 thick in ``fill``). ``points`` are
        ``[(x, y), ...]`` from the box's top-left corner. ``fill`` is a
        colour (None: no fill); ``gradient`` replaces it:
        ``{"kind": "linear" | "radial", "angle": degrees, "stops": [(position,
        colour), ...]}`` (angle as CSS: 90 runs left to right, 180, the
        default, top to bottom). ``border`` is an inside edge that thick.
        ``shadow`` is ``{"x", "y", "blur", "spread", "color"}`` (any left
        out: 0, and translucent black). ``blur`` softens the shape's edge
        over that many units; ``opacity`` fades all of it. Colours are
        linear, like the rest of ``ctx.hud``."""
        s = self.scale
        w, h = max(float(width), 0.0) * s, max(float(height), 0.0) * s
        cx, cy = float(x) * s, float(y) * s
        style = _vector_style(fill=fill, gradient=gradient, radius=radius, border=border,
                              border_color=border_color, shadow=shadow, blur=blur,
                              opacity=opacity)
        self._shape(kind, cx - w / 2, cy - h / 2, w, h, style, points, s, srgb=False)

    def _shape(self, kind, x, y, w, h, style, points=None, scale=1.0, srgb=True):
        """A vector shape in screen pixels: ``(x, y)`` its top-left,
        ``style`` from :func:`_vector_style` in units ``scale`` pixels big."""
        kind = str(kind).lower()
        if kind not in _HUD_SHAPES:
            raise ValueError(f"shape kind must be one of {', '.join(_HUD_SHAPES)}, not {kind!r}"
                             f"{_did_you_mean(kind, _HUD_SHAPES)}")
        item = {"k": "shape", "shape": kind, "x": float(x), "y": float(y), "w": float(w),
                "h": float(h), "c": [1.0, 1.0, 1.0, 1.0]}
        s = float(scale)
        if kind == "rect":
            item["r"] = [r * s for r in style["radius"]]
        if kind in ("path", "line"):
            flat = []
            for p in points or ():
                px, py = _vec(p, 2)
                flat += [px * s, py * s]
            item["pts"] = flat
        if style["fill"] is not None:
            item["fill"] = list(style["fill"])
        if style["gradient"] is not None:
            item["grad"] = style["gradient"]
        if style["border"] > 0:
            item["bw"] = style["border"] * s
            item["bc"] = list(style["border_color"])
        sh = style["shadow"]
        if sh is not None:
            item["sh"] = [sh[0] * s, sh[1] * s, sh[2] * s, sh[3] * s] + list(sh[4])
        if style["blur"] > 0:
            item["blur"] = style["blur"] * s
        if style["opacity"] != 1.0:
            item["o"] = style["opacity"]
        if srgb:
            item["srgb"] = True
        self._add(item)

    def warp(self, width: float, height: float, corners: Any) -> "_HudWarp":
        """Bends what's drawn inside the ``with`` the way a flat picture in
        3D looks: the rectangle from (0, 0) to (``width``, ``height``) is
        stretched onto the four ``corners`` (top-left, top-right,
        bottom-right, bottom-left, in HUD units). With the camera's
        ``to_screen`` it puts a sign on a wall::

            cam = ctx.camera
            pts = [cam.to_screen(p) for p in wall_corners]
            if None not in pts:
                with ctx.hud.warp(400, 200, pts):
                    ctx.hud.shape("rect", 200, 100, 400, 200, radius=20)
                    ctx.hud.text("EXIT", 200, 100, 80)

        (UI documents placed in the world do this for you.)"""
        pts = [tuple(_vec(c, 2)) for c in corners]
        if len(pts) != 4:
            raise TypeError("corners are four (x, y) points: top-left, top-right, "
                            "bottom-right, bottom-left")
        s = self.scale
        m = _warp_from_rect(float(width) * s, float(height) * s,
                            [(x * s, y * s) for x, y in pts])
        return _HudWarp(self, m)

    def clip(self, x: float, y: float, width: float, height: float) -> "_HudClip":
        """Only what's drawn inside the rectangle (``x, y`` its top-left
        corner) shows, while the ``with`` lasts; the rest is cut away::

            with ctx.hud.clip(20, 20, 200, 100):
                ctx.hud.text(long_text, 20 + scroll, 70)

        Clips inside clips show only where both do."""
        s = self.scale
        return _HudClip(self, (float(x) * s, float(y) * s, max(float(width), 0.0) * s,
                               max(float(height), 0.0) * s))


#: What ``ctx.hud.shape`` draws.
_HUD_SHAPES = ("rect", "ellipse", "path", "line")


class _HudWarp:
    """What :meth:`Hud.warp` returns: use it with ``with``."""

    __slots__ = ("_hud", "_m", "_start")

    def __init__(self, hud, m):
        self._hud = hud
        self._m = m
        self._start = 0

    def __enter__(self):
        self._start = len(self._hud._items)
        return self

    def __exit__(self, *exc):
        if self._m is not None:
            for item in self._hud._items[self._start:]:
                had = item.get("warp")
                item["warp"] = list(self._m) if had is None else _warp_compose(self._m, had)
        else:
            del self._hud._items[self._start:]  # flat: nothing to see
        return False


def _ui_bound(entity, attr, kind, fallback):
    """A bound widget's value from an entity: its name, or an attribute
    (as the widget takes it)."""
    if attr == "name":
        v = entity.name
    else:
        v = entity.attributes.get(attr, fallback)
    if kind in ("slider", "progress", "custom"):
        try:
            return float(v)
        except (TypeError, ValueError):
            return fallback
    if kind == "toggle":
        return bool(v)
    if isinstance(v, float) and v.is_integer() and kind in ("label", "button"):
        return str(int(v))
    return str(v) if kind in ("label", "button", "image") else v


def _warp_from_rect(w, h, quad):
    """The projective map (3×3, row by row) taking the rectangle (0, 0,
    w, h)'s corners to ``quad`` (top-left, top-right, bottom-right,
    bottom-left), or None (as the renderer's ``warp_from_rect``)."""
    src = ((0.0, 0.0), (w, 0.0), (w, h), (0.0, h))
    a = []
    for (sx, sy), (dx, dy) in zip(src, quad):
        a.append([sx, sy, 1.0, 0.0, 0.0, 0.0, -dx * sx, -dx * sy, dx])
        a.append([0.0, 0.0, 0.0, sx, sy, 1.0, -dy * sx, -dy * sy, dy])
    for col in range(8):
        pivot = max(range(col, 8), key=lambda i: abs(a[i][col]))
        if abs(a[pivot][col]) < 1e-12:
            return None
        a[col], a[pivot] = a[pivot], a[col]
        for row in range(8):
            if row != col and a[row][col]:
                f = a[row][col] / a[col][col]
                a[row] = [x - f * y for x, y in zip(a[row], a[col])]
    return [a[i][8] / a[i][i] for i in range(8)] + [1.0]


def _warp_point(m, x, y):
    w = m[6] * x + m[7] * y + m[8]
    if abs(w) < 1e-12:
        return None
    return ((m[0] * x + m[1] * y + m[2]) / w, (m[3] * x + m[4] * y + m[5]) / w)


def _warp_invert(m):
    a, b, c, d, e, f, g, h, i = m
    co = [e * i - f * h, c * h - b * i, b * f - c * e,
          f * g - d * i, a * i - c * g, c * d - a * f,
          d * h - e * g, b * g - a * h, a * e - b * d]
    det = a * co[0] + b * co[3] + c * co[6]
    if abs(det) < 1e-12:
        return None
    return [v / det for v in co]


def _warp_compose(m, n):
    """``m`` after ``n``."""
    return [sum(m[r * 3 + k] * n[k * 3 + col] for k in range(3))
            for r in range(3) for col in range(3)]


def _ui_radii(style):
    """A document style's corner radii: top-left, top-right, bottom-right,
    bottom-left."""
    radii = style.get("radii")
    if radii:
        return [max(float(r), 0.0) for r in radii][:4]
    return [max(float(style.get("radius") or 0.0), 0.0)] * 4


def _ui_gradient(g, convert):
    """A document style's gradient as ``ctx.hud.shape`` takes it."""
    stops = []
    for stop in g.get("stops") or ():
        if isinstance(stop, dict):
            stops.append((float(stop.get("position", 0.0)), stop.get("color")))
        else:
            stops.append(tuple(stop))
    stops = [(t, convert(c)) for t, c in stops if _color_or_none(c, "a gradient stop") is not None]
    return {"kind": g.get("kind") or "linear", "angle": g.get("angle", 180.0), "stops": stops}


def _color_or_none(c, what):
    if c is None or c is False:
        return None
    try:
        return _rgba(c, what)
    except ValueError as e:
        raise TypeError(str(e)) from None


def _gradient_spec(g, convert=None):
    """A gradient as the HUD sends it: ``{"kind", "angle", "stops": [[t, r,
    g, b, a], ...]}``. ``convert`` maps each colour first."""
    if g is None or g is False:
        return None
    if not isinstance(g, dict):
        raise TypeError(f"a gradient is {{'kind': 'linear', 'angle': 180, 'stops': [(0, colour), "
                        f"(1, colour)]}}, not {g!r}")
    kind = str(g.get("kind") or "linear").lower()
    if kind not in ("linear", "radial"):
        raise ValueError(f"gradient kind must be 'linear' or 'radial', not {kind!r}")
    stops = []
    for stop in g.get("stops") or ():
        if isinstance(stop, dict):
            t, c = stop.get("position", stop.get("at", 0.0)), stop.get("color")
        else:
            t, c = stop
        c = _color_or_none(c, "a gradient stop's colour")
        if c is None:
            continue
        if convert is not None:
            c = convert(c)
        stops.append([float(t)] + list(c))
    if not stops:
        raise ValueError("a gradient needs stops: [(0, colour), (1, colour)]")
    return {"kind": kind, "angle": float(g.get("angle", 180.0)), "stops": stops}


def _vector_style(fill=None, gradient=None, radius=0.0, border=0.0,
                  border_color=(1.0, 1.0, 1.0, 1.0), shadow=None, blur=0.0, opacity=1.0):
    """Checked shape style values (units, colours as given)."""
    if isinstance(radius, (int, float)):
        radii = [max(float(radius), 0.0)] * 4
    else:
        radii = [max(float(r), 0.0) for r in radius]
        if len(radii) != 4:
            raise TypeError("radius is one number or four (top-left, top-right, bottom-right, "
                            "bottom-left)")
    sh = None
    if shadow is not None and shadow is not False:
        if isinstance(shadow, dict):
            c = _color_or_none(shadow.get("color", (0.0, 0.0, 0.0, 0.5)), "shadow color")
            sh = (float(shadow.get("x", 0.0)), float(shadow.get("y", 0.0)),
                  max(float(shadow.get("blur", 0.0)), 0.0), float(shadow.get("spread", 0.0)),
                  c or (0.0, 0.0, 0.0, 0.5))
        else:
            v = list(shadow)
            if len(v) != 4:
                raise TypeError("shadow is {'x', 'y', 'blur', 'spread', 'color'} or "
                                "(x, y, blur, colour)")
            sh = (float(v[0]), float(v[1]), max(float(v[2]), 0.0), 0.0,
                  _color_or_none(v[3], "shadow color") or (0.0, 0.0, 0.0, 0.5))
    return {"fill": _color_or_none(fill, "fill"), "gradient": _gradient_spec(gradient),
            "radius": radii, "border": max(float(border or 0.0), 0.0),
            "border_color": _color_or_none(border_color, "border_color") or (1.0, 1.0, 1.0, 1.0),
            "shadow": sh, "blur": max(float(blur or 0.0), 0.0),
            "opacity": max(0.0, min(1.0, float(opacity)))}


def _shift_items(items, dx, dy):
    """Moves HUD items (pixels), with their clips and turning points."""
    for item in items:
        item["x"] += dx
        item["y"] += dy
        clip = item.get("clip")
        if clip is not None:
            item["clip"] = [clip[0] + dx, clip[1] + dy, clip[2], clip[3]]
        turn = item.get("turn")
        if turn is not None:
            item["turn"] = [turn[0], turn[1] + dx, turn[2] + dy]


class _HudClip:
    """What :meth:`Hud.clip` returns: use it with ``with``."""

    __slots__ = ("_hud", "_rect", "_before")

    def __init__(self, hud, rect):
        self._hud = hud
        self._rect = rect
        self._before = None

    def __enter__(self):
        hud = self._hud
        self._before = hud._clip
        hud._clip = _clip_meet(hud._clip, self._rect)
        return self

    def __exit__(self, *exc):
        self._hud._clip = self._before
        return False


def _clip_meet(a, b):
    """Where two clip rectangles (x, y, w, h) overlap (None: no clip)."""
    if a is None:
        return tuple(b)
    if b is None:
        return tuple(a)
    x0, y0 = max(a[0], b[0]), max(a[1], b[1])
    x1, y1 = min(a[0] + a[2], b[0] + b[2]), min(a[1] + a[3], b[1] + b[3])
    return (x0, y0, max(x1 - x0, 0.0), max(y1 - y0, 0.0))


#: How a HUD or UI image fills its box (see :meth:`Hud.image`).
IMAGE_FITS = ("stretch", "contain", "cover", "slice", "tile")


def _image_fit(fit):
    name = str(fit or "stretch").strip().lower().replace("-", "_").replace(" ", "_")
    name = {"fill": "stretch", "fit": "contain", "nine_slice": "slice", "9_slice": "slice",
            "repeat": "tile"}.get(name, name)
    if name not in IMAGE_FITS:
        raise ValueError(f"fit must be one of {', '.join(IMAGE_FITS)}, not {fit!r}"
                         f"{_did_you_mean(name, IMAGE_FITS)}")
    return name


def _slice_borders(slice):
    """``slice=``: one border for every side, or (left, top, right, bottom)."""
    if isinstance(slice, (int, float)):
        b = float(slice)
        out = [b, b, b, b]
    else:
        out = [float(v) for v in _vec(slice, 4)]
    if not all(math.isfinite(v) and v >= 0 for v in out):
        raise ValueError(f"slice borders are numbers of pixels, 0 or more, not {slice!r}")
    return out


def _positive(v, what, zero=False):
    v = float(v)
    if not math.isfinite(v) or v < 0 or (v == 0 and not zero):
        raise ValueError(f"{what} must be a positive number, not {v!r}")
    return v


def _points(points, s):
    """``[(x, y), ...]`` in HUD units, in pixels."""
    try:
        out = [(float(p[0]) * s, float(p[1]) * s) for p in points]
    except (TypeError, IndexError, ValueError):
        raise TypeError(f"points are [(x, y), ...], not {points!r}") from None
    if not all(math.isfinite(a) and math.isfinite(b) for a, b in out):
        raise ValueError("points must be finite numbers")
    return out


def _segments(radius, span):
    """How many straight pieces draw an arc ``span`` radians round at
    ``radius`` pixels smoothly (more for bigger circles; at least 32 for a
    whole one)."""
    n = max(abs(span) / (math.pi / 16), abs(span) * math.sqrt(max(radius, 1.0)))
    return max(3, min(256, int(math.ceil(n))))


def _on_circle(r, a):
    """The point ``r`` from the centre at ``a`` radians clockwise from the
    top (y down)."""
    return (r * math.sin(a), -r * math.cos(a))


def _q_fan(cx, cy, ring):
    """A convex outline filled from ``(cx, cy)``: quads of two slices."""
    out = []
    n = len(ring)
    i = 0
    while i + 1 < n:
        a, b = ring[i], ring[i + 1]
        c = ring[i + 2] if i + 2 < n else b
        out += (cx, cy, a[0], a[1], b[0], b[1], c[0], c[1])
        i += 2
    return out


def _q_band(outer, inner):
    """The band between two outlines with as many points: a quad a step."""
    out = []
    for i in range(len(outer) - 1):
        o0, o1, i1, i0 = outer[i], outer[i + 1], inner[i + 1], inner[i]
        out += (o0[0], o0[1], o1[0], o1[1], i1[0], i1[1], i0[0], i0[1])
    return out


def _q_arc(r, start, end, width):
    """A pie slice (``width`` None) or band from ``start`` to ``end``
    degrees, about the origin."""
    if r <= 0 or start == end:
        return []
    span = math.radians(max(-360.0, min(360.0, end - start)))
    a0 = math.radians(start)
    n = _segments(r, span)
    outer = [_on_circle(r, a0 + span * i / n) for i in range(n + 1)]
    if width is None or width >= r:
        return _q_fan(0.0, 0.0, outer)
    ri = r - width
    inner = [_on_circle(ri, a0 + span * i / n) for i in range(n + 1)]
    return _q_band(outer, inner)


def _q_polyline(pts, width, closed, ox, oy):
    """Lines ``width`` thick through ``pts`` (pixels), relative to
    ``(ox, oy)``: a quad a segment, and round-ish joins where they meet."""
    if len(pts) < 2:
        return []
    pts = [(x - ox, y - oy) for x, y in pts]
    if closed and pts[0] != pts[-1]:
        pts.append(pts[0])
    half = width / 2.0
    out = []
    for (x1, y1), (x2, y2) in zip(pts, pts[1:]):
        dx, dy = x2 - x1, y2 - y1
        length = math.hypot(dx, dy)
        if length < 1e-9:
            continue
        nx, ny = -dy / length * half, dx / length * half
        out += (x1 + nx, y1 + ny, x2 + nx, y2 + ny, x2 - nx, y2 - ny, x1 - nx, y1 - ny)
    if width > 2.5:
        joins = pts[1:-1] if not closed else pts[:-1]
        for jx, jy in joins:
            ring = [(jx + a, jy + b) for a, b in
                    (_on_circle(half, 2 * math.pi * i / 8) for i in range(9))]
            out += _q_fan(jx, jy, ring)
    return out


def _q_polygon(pts):
    """A simple polygon (convex or not) as triangles, by ear clipping; a
    convex one as a fan of quads."""
    pts = [p for i, p in enumerate(pts) if p != pts[i - 1]]
    n = len(pts)
    if n < 3:
        return []
    area = sum(pts[i][0] * pts[(i + 1) % n][1] - pts[(i + 1) % n][0] * pts[i][1]
               for i in range(n))
    if abs(area) < 1e-12:
        return []
    sign = 1.0 if area > 0 else -1.0

    def cross(o, a, b):
        return (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])

    if all(cross(pts[i - 1], pts[i], pts[(i + 1) % n]) * sign >= 0 for i in range(n)):
        return _q_fan(pts[0][0], pts[0][1], pts[1:])
    out = []
    idx = list(range(n))
    guard = 0
    while len(idx) > 3 and guard < n * n:
        guard += 1
        m = len(idx)
        for k in range(m):
            a, b, c = pts[idx[k - 1]], pts[idx[k]], pts[idx[(k + 1) % m]]
            if cross(a, b, c) * sign <= 0:
                continue  # a reflex corner
            if any(_in_triangle(pts[j], a, b, c, sign) for j in idx
                   if j not in (idx[k - 1], idx[k], idx[(k + 1) % m])):
                continue
            out += (a[0], a[1], b[0], b[1], c[0], c[1], c[0], c[1])
            del idx[k]
            break
        else:
            break  # it crosses itself: draw what was found
    if len(idx) == 3:
        a, b, c = (pts[j] for j in idx)
        out += (a[0], a[1], b[0], b[1], c[0], c[1], c[0], c[1])
    return out


def _in_triangle(p, a, b, c, sign):
    def cross(o, u, v):
        return (u[0] - o[0]) * (v[1] - o[1]) - (u[1] - o[1]) * (v[0] - o[0])
    return (cross(a, b, p) * sign >= 0 and cross(b, c, p) * sign >= 0
            and cross(c, a, p) * sign >= 0)


def _rounded_outline(w, h, r, k=None):
    """A rounded box's outline about its centre, clockwise from the top
    left corner's left end: ``k`` steps a corner (by default, enough for
    its radius)."""
    r = max(0.0, min(r, w / 2.0, h / 2.0))
    if k is None:
        k = _corner_steps(r)
    hw, hh = w / 2.0, h / 2.0
    out = []
    # (corner centre, start angle clockwise from the top)
    for cx, cy, a0 in ((-hw + r, -hh + r, 270.0), (hw - r, -hh + r, 0.0),
                       (hw - r, hh - r, 90.0), (-hw + r, hh - r, 180.0)):
        for i in range(k + 1):
            px, py = _on_circle(r, math.radians(a0 + 90.0 * i / k))
            out.append((cx + px, cy + py))
    return out


def _corner_steps(r):
    return max(2, min(24, int(math.ceil(math.sqrt(max(r, 0.0)) * 2.0))))


def _q_rounded(w, h, r, border):
    """A rounded box ``w`` × ``h`` about the origin: filled, or its edge
    ``border`` thick."""
    k = _corner_steps(max(0.0, min(r, w / 2.0, h / 2.0)))
    outer = _rounded_outline(w, h, r, k)
    if border is None or border * 2 >= min(w, h):
        return _q_fan(0.0, 0.0, outer + outer[:1])
    inner = _rounded_outline(w - 2 * border, h - 2 * border, max(r - border, 0.0), k)
    return _q_band(outer + outer[:1], inner + inner[:1])


Color = tuple[float, float, float, float]


def _text_ems(line):
    """About how wide ``line`` draws, in multiples of the text size (the
    text can't be measured on every runner): full-width characters, such as
    Japanese and Chinese, take about twice a Latin letter's room."""
    return sum(1.0 if unicodedata.east_asian_width(c) in "WF" else 0.55 for c in line)


def _font_path(font):
    """A ``font=`` argument: a .ttf / .otf path, with forward slashes."""
    if not isinstance(font, str) or not font.strip():
        raise TypeError(f'font is a path like "fonts/Pixel.ttf", not {font!r}')
    path = font.strip().replace("\\", "/")
    if not path.lower().endswith((".ttf", ".otf")):
        raise ValueError(f"font must be a .ttf or .otf file, not {font!r}")
    return path


class UiTheme:
    """``ctx.ui.theme``: the widgets' colours and text size. Change any
    field, at any time; it applies from the next widget drawn. Colours
    are RGB or RGBA from 0 to 1 as a paint program shows them (sRGB), like
    every colour given to ``ctx.ui`` (without an alpha, it's opaque)::

        ctx.ui.theme.accent = (1.0, 0.75, 0.2, 1.0)
        ctx.ui.theme.text_size = 24
    """

    __slots__ = ("text", "text_dim", "panel", "button", "hover", "press", "accent",
                 "on_accent", "track", "border", "focus", "text_size", "font")

    def __init__(self):
        #: Labels and button text.
        self.text: Color = (0.95, 0.94, 0.92, 1.0)
        #: Disabled text and hints.
        self.text_dim: Color = (0.6, 0.6, 0.6, 1.0)
        #: Panel backgrounds.
        self.panel: Color = (0.05, 0.05, 0.06, 0.9)
        #: Buttons at rest, hovered and held.
        self.button: Color = (0.15, 0.15, 0.17, 0.94)
        self.hover: Color = (0.24, 0.24, 0.27, 0.96)
        self.press: Color = (0.09, 0.09, 0.1, 0.98)
        #: Filled parts: progress, slider, a toggle that's on.
        self.accent: Color = (0.95, 0.94, 0.92, 1.0)
        #: Text drawn on the accent.
        self.on_accent: Color = (0.03, 0.03, 0.03, 1.0)
        #: Empty progress bars, slider tracks and toggle boxes.
        self.track: Color = (0.0, 0.0, 0.0, 0.6)
        #: The thin edge around buttons and panels.
        self.border: Color = (1.0, 1.0, 1.0, 0.16)
        #: The ring around the widget keys and gamepads have focused.
        self.focus: Color = (1.0, 0.78, 0.3, 1.0)
        #: Text height in pixels when a widget isn't given a ``size``.
        self.text_size: float = 20.0
        #: A ``.ttf`` / ``.otf`` file for every widget's text, relative to
        #: the scene folder (None: the built-in font).
        self.font: str | None = None

    def __setattr__(self, name, value):
        # (r, g, b) colours get alpha 1, so every widget can read a, too.
        if name not in ("text_size", "font") and value is not None:
            value = _rgba(value, f"theme.{name}")
        object.__setattr__(self, name, value)


def _dim(c, k=0.45):
    return (c[0], c[1], c[2], c[3] * k)


#: Where ``anchor=`` puts a box on the screen: (x, y) as fractions.
ANCHORS = {
    "top_left": (0.0, 0.0), "top": (0.5, 0.0), "top_right": (1.0, 0.0),
    "left": (0.0, 0.5), "center": (0.5, 0.5), "right": (1.0, 0.5),
    "bottom_left": (0.0, 1.0), "bottom": (0.5, 1.0), "bottom_right": (1.0, 1.0),
}


def _anchor(name):
    key = str(name).strip().lower().replace("-", "_").replace(" ", "_")
    key = {"centre": "center", "middle": "center", "top_center": "top",
           "bottom_center": "bottom", "center_left": "left", "center_right": "right"}.get(key, key)
    if key not in ANCHORS:
        raise ValueError(f"there's no anchor {name!r}{_did_you_mean(key, ANCHORS)} "
                         f"(anchors: {', '.join(ANCHORS)})")
    return ANCHORS[key]


def _margins(margin):
    if isinstance(margin, (tuple, list)):
        return float(margin[0]), float(margin[1])
    return float(margin), float(margin)


# Keys and gamepad buttons the UI navigates with.
_NAV = {
    "up": ("arrow_up", "pad_up"),
    "down": ("arrow_down", "pad_down"),
    "left": ("arrow_left", "pad_left"),
    "right": ("arrow_right", "pad_right"),
}
_ACTIVATE = ("enter", "space", "pad_south")
_CANCEL = ("escape", "pad_east")


class Screen:
    """One shown screen in :attr:`Ui.screens` (read-only)."""

    __slots__ = ("name", "modal", "pause", "escape")

    def __init__(self, name, modal, pause, escape):
        self.name = name
        self.modal = modal
        self.pause = pause
        self.escape = escape

    def __repr__(self):
        return f"Screen({self.name!r}, modal={self.modal}, pause={self.pause})"


class Screens:
    """``ctx.ui.screens``: which screens are shown, newest on top.

    A screen is a name: a script draws it when ``ctx.ui.screen(name)``
    says it's shown. A **modal** screen (the default) takes all the UI's
    clicks and keys: widgets under it still draw but don't react, and
    arrow keys / the gamepad move focus between its widgets. Escape (or the
    gamepad's east button) closes the top screen unless it was shown with
    ``escape=False``::

        if ctx.input.just_pressed("pause"):
            ctx.ui.screens.show("pause", pause=True)
        if ctx.ui.screen("pause"):
            ...  # draw the pause menu
    """

    def __init__(self, ui):
        self._ui = ui
        self._stack: list[Screen] = []

    def show(self, name: str, *, modal: bool | None = None, pause: bool | None = None,
             escape: bool | None = None) -> None:
        """Shows ``name`` on top of the others (moving it up if it's already
        shown). ``pause=True`` sets :attr:`paused` while it's shown, for
        game scripts to check. ``escape=False``: Escape doesn't close it.
        Options left out come from the screen's ``ui/<name>.ui.ron`` if it
        has one, else modal, not paused, closed by Escape."""
        if not isinstance(name, str) or not name:
            raise TypeError(f"a screen is a name like 'pause', not {name!r}")
        doc = self._ui._document(name)
        if modal is None:
            modal = doc.modal if doc is not None else True
        if pause is None:
            pause = doc.pause if doc is not None else False
        if escape is None:
            escape = doc.escape if doc is not None else True
        self._stack = [s for s in self._stack if s.name != name]
        self._stack.append(Screen(name, bool(modal), bool(pause), bool(escape)))
        self._ui._opened(modal)

    def hide(self, name: str) -> None:
        """Hides ``name`` (nothing happens if it isn't shown)."""
        self._stack = [s for s in self._stack if s.name != name]

    def toggle(self, name: str, **options: Any) -> bool:
        """Hides ``name`` if it's shown, otherwise shows it (``options`` as
        for :meth:`show`). Returns whether it's shown now."""
        if self.shown(name):
            self.hide(name)
            return False
        self.show(name, **options)
        return True

    def back(self) -> str | None:
        """Hides the top screen and returns its name (None if none)."""
        if not self._stack:
            return None
        return self._stack.pop().name

    def clear(self) -> None:
        """Hides every screen."""
        self._stack = []

    def shown(self, name: str) -> bool:
        return any(s.name == name for s in self._stack)

    @property
    def top(self) -> str | None:
        """The newest shown screen's name, or None."""
        return self._stack[-1].name if self._stack else None

    @property
    def names(self) -> list[str]:
        """The shown screens, bottom first."""
        return [s.name for s in self._stack]

    @property
    def paused(self) -> bool:
        """A screen shown with ``pause=True`` is up: game scripts should
        hold still (``if ctx.ui.screens.paused: return``)."""
        return any(s.pause for s in self._stack)

    @property
    def modal(self) -> str | None:
        """The top modal screen's name: the one taking input (or None)."""
        for s in reversed(self._stack):
            if s.modal:
                return s.name
        return None

    def _layer(self, name):
        """Draw order of a screen's widgets: 0 below every screen."""
        for i, s in enumerate(self._stack):
            if s.name == name:
                return i + 1
        return 0

    def __contains__(self, name):
        return self.shown(name)

    def __repr__(self):
        return f"Screens({self.names!r})"


class UiScreen:
    """What :meth:`Ui.screen` returns: truthy while the screen is shown.

    Use it in an ``if`` or a ``with`` to draw a screen yourself. If the
    screen was made in Oberon's UI editor (``ui/<name>.ui.ron``), it also
    talks to that document's widgets by their names::

        hud = ctx.ui.screen("hud")
        hud.set("health", player.health)      # a progress bar's value
        hud.set("score", f"Score {score}")    # a label's text
        if ctx.ui.screen("menu").clicked("play"):
            ctx.ui.screens.hide("menu")
    """

    __slots__ = ("_ui", "_shown", "_before", "_name")

    def __init__(self, ui, shown, before, name=None):
        self._ui = ui
        self._shown = shown
        self._before = before
        self._name = name

    def __bool__(self):
        return self._shown

    def __enter__(self):
        return self._shown

    def __exit__(self, *exc):
        self._ui._screen_ctx = self._before
        return False

    def __repr__(self):
        return f"UiScreen({self._name!r}, shown={self._shown})"

    @property
    def name(self) -> str | None:
        """The screen's name."""
        return self._name

    @property
    def document(self) -> UiDocument | None:
        """Its ``ui/<name>.ui.ron`` (or ``.ui.json``) from Oberon's UI editor,
        if there is one."""
        return None if self._name is None else self._ui._document(self._name)

    def _doc(self):
        doc = self.document
        if doc is None:
            raise LookupError(f"there's no UI document ui/{self._name}.ui.ron (or .ui.json) to bind to "
                              f"(make one in Oberon: File ▸ New UI Screen…)")
        return doc

    def set(self, widget: str, value: Any) -> None:
        """Sets a widget of the document by its name: a label's or button's
        text, a toggle's on/off, a slider's or progress bar's value, or an
        image's path. It stays until set again."""
        doc = self._doc()
        node = doc.node(widget)
        kind = node["kind"]
        if kind == "toggle":
            value = bool(value)
        elif kind in ("slider", "progress"):
            try:
                value = float(value)
            except (TypeError, ValueError):
                raise TypeError(f"{widget!r} is a {kind}: set it to a number, not {value!r}") from None
            if not math.isfinite(value):
                raise ValueError(f"{widget!r}: {value} isn't a finite number")
        elif kind in ("column", "row", "stack", "space", "frame") + _UI_SHAPES:
            raise TypeError(f"{widget!r} is a {kind}, which has no value; use "
                            "set_visible() to show or hide it")
        elif kind == "custom":
            pass  # anything: its on_draw function reads it as canvas.value
        else:
            value = str(value)
        doc.values[widget] = value

    def get(self, widget: str) -> Any:
        """A widget's value now: what :meth:`set` gave it, what the player
        changed it to (sliders, toggles), or what the editor gave it."""
        doc = self._doc()
        return doc.value(doc.node(widget))

    def clicked(self, widget: str) -> bool:
        """The button was clicked (or a toggle or slider was used) the
        last time the screen was drawn."""
        doc = self._doc()
        doc.node(widget)
        return widget in doc.clicked

    def clicked_on(self, widget: str) -> Entity | None:
        """In a document following entities (or on panels in the world):
        the entity whose copy of the widget was clicked the last time it
        was drawn, or None::

            foe = ctx.ui.screen("nameplate").clicked_on("target")
            if foe:
                player.attack(foe)
        """
        doc = self._doc()
        doc.node(widget)
        return doc.clicked_on.get(widget)

    def fired(self, event: str) -> bool:
        """An ``@event`` key of one of the document's animations called
        ``event`` was passed the last time it was drawn (they're also
        published on the channel ``ui:<event>``)::

            if ctx.ui.screen("title").fired("logo_landed"):
                ctx.audio.play("sounds/boom.ogg")
        """
        return str(event) in self._doc().fired

    def changed(self, widget: str) -> bool:
        """The player changed this slider or toggle the last time the
        screen was drawn; :meth:`get` has the new value."""
        doc = self._doc()
        doc.node(widget)
        return widget in doc.changed

    def set_visible(self, widget: str, visible: bool = True) -> None:
        """Shows or hides one widget (or a whole column, row or stack)."""
        doc = self._doc()
        doc.node(widget)
        doc.hidden[widget] = not visible

    def set_enabled(self, widget: str, enabled: bool = True) -> None:
        """Enables or disables (dims) a widget."""
        doc = self._doc()
        doc.node(widget)
        doc.disabled[widget] = not enabled

    @property
    def widgets(self) -> list[str]:
        """The names of the document's widgets."""
        return sorted(self._doc().by_name)

    @property
    def visible(self) -> bool:
        """Whether the screen shows. For a HUD document, set it False to
        hide it (True to bring it back); for others it's the same as
        ``ctx.ui.screens.shown(name)``."""
        doc = self.document
        if doc is not None and doc.hud:
            return doc.visible
        return self._name is not None and self._ui.screens.shown(self._name)

    @visible.setter
    def visible(self, on: bool) -> None:
        doc = self.document
        if doc is not None and doc.hud:
            doc.visible = bool(on)
        elif self._name is not None:
            if on:
                self._ui.screens.show(self._name)
            else:
                self._ui.screens.hide(self._name)

    # -- animation --

    @property
    def animations(self) -> list[str]:
        """The names of the document's animations (made in the UI editor's
        Animation bar)."""
        return sorted(self._doc().animations)

    def play(self, animation: str, speed: float = 1.0) -> None:
        """Plays one of the document's animations from the start
        (``speed=-1`` plays it backwards from the end). It moves the
        widgets it has tracks for; when it ends it holds its last frame
        (a looping one goes round until :meth:`stop`). Several can play at
        once; the last one played wins where they move the same thing::

            ctx.ui.screen("hud").play("coin_pop")
        """
        self._doc().play(animation, speed)

    def stop(self, animation: str | None = None) -> None:
        """Stops an animation (None: every animation and tween), putting
        what it moved back as it was."""
        doc = self._doc()
        if animation is None:
            doc.playing_now.clear()
            doc.tweens.clear()
            return
        doc.animation(animation)
        doc.playing_now.pop(animation, None)

    def playing(self, animation: str | None = None) -> bool:
        """Whether that animation is still running (None: any animation
        or tween)."""
        doc = self._doc()
        if animation is not None:
            doc.animation(animation)
        return doc.is_playing(animation)

    def animate(self, widget: str, property: str, to: Any, duration: float = 0.3,
                ease: str | Callable[[float], float] = "out_cubic", *, delay: float = 0.0,
                start: Any = None) -> None:
        """Moves one property of a widget to ``to`` over ``duration``
        seconds, then keeps it there::

            hud = ctx.ui.screen("hud")
            hud.animate("health", "value", player.health, 0.4)   # the bar slides
            hud.animate("title", "y", 0, 0.6, ease="out_back", start=-80)
            hud.animate("panel", "opacity", 0, 0.25)

        ``property`` is one of :data:`UI_ANIM_PROPERTIES`: ``"x"`` and
        ``"y"`` move it (UI units from where the layout puts it),
        ``"scale"`` grows it about its centre, ``"rotation"`` turns it
        (degrees, clockwise), ``"opacity"`` fades it, and ``"value"`` /
        ``"color"`` change its value or colour. ``ease`` is a curve name
        (see :data:`EASINGS`) or a function. It starts from where the
        property is now (or ``start``), after ``delay`` seconds; a new
        tween of the same property replaces the old one. UI animations run
        in real time, so they move while the game is paused.
        """
        doc = self._doc()
        if widget != "":
            doc.node(widget)
        prop = str(property)
        if prop not in UI_ANIM_PROPERTIES:
            raise ValueError(f"can't animate {prop!r}: try one of "
                             f"{', '.join(UI_ANIM_PROPERTIES)}"
                             f"{_did_you_mean(prop, UI_ANIM_PROPERTIES)}")
        if callable(ease):
            fn = ease
        else:
            fn = EASINGS.get(_ease_name(str(ease)))
            if fn is None:
                raise ValueError(f"there's no ease {ease!r}"
                                 f"{_did_you_mean(_ease_name(str(ease)), list(EASINGS))}")
        to = _ui_anim_value(to, prop, f"animate({widget!r}, {prop!r})")
        if start is not None:
            start = _ui_anim_value(start, prop, f"animate({widget!r}, {prop!r})")
        duration = float(duration)
        if not (duration >= 0 and math.isfinite(duration)):
            raise ValueError(f"duration must be 0 or more seconds, not {duration!r}")
        if start is None:
            # From where it shows now (an animation, or the last tween).
            start = doc.props.get(widget, {}).get(prop)
        doc.tweens[(widget, prop)] = {"from": start, "to": to, "duration": duration,
                                      "ease": fn, "delay": max(0.0, float(delay)), "t": 0.0,
                                      "done": False, "fresh": True}

    def on_draw(self, widget: str, fn: Any = ...):
        """Draws a Custom widget of the document yourself: ``fn(canvas)``
        runs each frame it's shown, with a :class:`UiCanvas` the widget's
        size to draw on (its ``value`` is what :meth:`set` gave it)::

            def gauge(c):
                c.arc(c.width / 2, c.height / 2, 40, -120, 120, (0.2, 0.2, 0.2, 1), width=8)
                c.arc(c.width / 2, c.height / 2, 40, -120, -120 + 240 * c.value,
                      c.color, width=8)

            ctx.ui.screen("hud").on_draw("speed", gauge)

        Works as a decorator too (``@screen.on_draw("speed")``). Give None
        to stop drawing it.
        """
        doc = self._doc()
        node = doc.node(widget)
        if node["kind"] != "custom":
            raise TypeError(f"{widget!r} is a {node['kind']}; on_draw is for Custom widgets "
                            "(add one in the UI editor: + Add > Custom)")
        if fn is ...:
            def register(f):
                doc.drawers[widget] = f
                return f
            return register
        if fn is None:
            doc.drawers.pop(widget, None)
            return None
        if not callable(fn):
            raise TypeError(f"on_draw takes a function of the canvas, not {fn!r}")
        doc.drawers[widget] = fn
        return fn


class RonError(ValueError):
    """A ``.ron`` file that couldn't be read: where, and why."""


def _ron_parse(text, where="<ron>"):
    """Reads RON (Rusty Object Notation) into Python values: structs become
    dicts, tuples and lists become lists, ``Some(x)`` is ``x``, ``None`` is
    None, and bare names (enum variants) become strings."""
    return _Ron(text, where).document()


class _Ron:
    _NUMBER = None

    def __init__(self, text, where):
        self.s = text
        self.i = 0
        self.where = where

    def fail(self, msg):
        line = self.s.count("\n", 0, self.i) + 1
        col = self.i - (self.s.rfind("\n", 0, self.i) + 1) + 1
        raise RonError(f"{self.where}:{line}:{col}: {msg}")

    def skip(self):
        s, n = self.s, len(self.s)
        while self.i < n:
            c = s[self.i]
            if c in " \t\r\n":
                self.i += 1
            elif s.startswith("//", self.i):
                end = s.find("\n", self.i)
                self.i = n if end < 0 else end + 1
            elif s.startswith("/*", self.i):
                end = s.find("*/", self.i + 2)
                if end < 0:
                    self.fail("a /* comment never ends")
                self.i = end + 2
            else:
                break

    def peek(self):
        self.skip()
        return self.s[self.i] if self.i < len(self.s) else ""

    def expect(self, c):
        if self.peek() != c:
            got = self.s[self.i] if self.i < len(self.s) else "the end"
            self.fail(f"expected {c!r}, found {got!r}")
        self.i += 1

    def document(self):
        self.skip()
        while self.s.startswith("#!", self.i):  # #![enable(...)] headers
            end = self.s.find("]", self.i)
            if end < 0:
                self.fail("an attribute never ends")
            self.i = end + 1
            self.skip()
        value = self.value()
        if self.peek():
            self.fail("unexpected text after the value")
        return value

    def ident(self):
        self.skip()
        start = self.i
        s = self.s
        while self.i < len(s) and (s[self.i].isalnum() or s[self.i] == "_"):
            self.i += 1
        return s[start:self.i]

    def value(self):
        c = self.peek()
        if c == "(":
            return self.group()
        if c == "[":
            self.i += 1
            out = []
            while self.peek() != "]":
                out.append(self.value())
                if self.peek() == ",":
                    self.i += 1
                elif self.peek() != "]":
                    self.fail("expected ',' or ']' in a list")
            self.i += 1
            return out
        if c == "{":
            self.i += 1
            out = {}
            while self.peek() != "}":
                key = self.value()
                self.expect(":")
                out[key if isinstance(key, (str, int, float, bool)) else str(key)] = self.value()
                if self.peek() == ",":
                    self.i += 1
                elif self.peek() != "}":
                    self.fail("expected ',' or '}' in a map")
            self.i += 1
            return out
        if c == '"':
            return self.string()
        if c == "r" and self.s.startswith(('r"', 'r#'), self.i):
            return self.raw_string()
        if c == "'":
            return self.char()
        if c and (c.isdigit() or c in "+-."):
            return self.number()
        if c and (c.isalpha() or c == "_"):
            name = self.ident()
            if name == "true":
                return True
            if name == "false":
                return False
            if name in ("None",):
                return None
            if name in ("inf", "NaN"):
                return float(name.replace("NaN", "nan"))
            if self.peek() == "(":
                inner = self.group()
                if name == "Some":
                    return inner[0] if isinstance(inner, list) and len(inner) == 1 else inner
                if isinstance(inner, list) and len(inner) == 1:
                    return inner[0]
                return inner
            return name
        if not c:
            self.fail("the file ends where a value should be")
        self.fail(f"unexpected {c!r}")
        return None

    def group(self):
        """``( ... )``: a struct (``field: value``) or a tuple."""
        self.expect("(")
        save = self.i
        name = self.ident()
        is_struct = bool(name) and self.peek() == ":" and not self.s.startswith("::", self.i)
        self.i = save
        if is_struct:
            out = {}
            while self.peek() != ")":
                key = self.ident()
                if not key:
                    self.fail("expected a field name")
                self.expect(":")
                out[key] = self.value()
                if self.peek() == ",":
                    self.i += 1
                elif self.peek() != ")":
                    self.fail("expected ',' or ')' after a field")
            self.i += 1
            return out
        items = []
        while self.peek() != ")":
            items.append(self.value())
            if self.peek() == ",":
                self.i += 1
            elif self.peek() != ")":
                self.fail("expected ',' or ')' in a tuple")
        self.i += 1
        return items

    _ESCAPES = {"n": "\n", "t": "\t", "r": "\r", "0": "\0", "\\": "\\", '"': '"', "'": "'"}

    def string(self):
        self.expect('"')
        s, out = self.s, []
        while True:
            if self.i >= len(s):
                self.fail("a string never ends")
            c = s[self.i]
            self.i += 1
            if c == '"':
                return "".join(out)
            if c != "\\":
                out.append(c)
                continue
            e = s[self.i:self.i + 1]
            self.i += 1
            if e in self._ESCAPES:
                out.append(self._ESCAPES[e])
            elif e == "u" and s.startswith("{", self.i):
                end = s.find("}", self.i)
                out.append(chr(int(s[self.i + 1:end], 16)))
                self.i = end + 1
            elif e == "x":
                out.append(chr(int(s[self.i:self.i + 2], 16)))
                self.i += 2
            elif e == "\n":
                while self.i < len(s) and s[self.i] in " \t\r\n":
                    self.i += 1
            else:
                self.fail(f"unknown escape \\{e}")

    def raw_string(self):
        self.i += 1
        hashes = 0
        while self.s[self.i] == "#":
            hashes += 1
            self.i += 1
        self.expect('"')
        end = self.s.find('"' + "#" * hashes, self.i)
        if end < 0:
            self.fail("a raw string never ends")
        out = self.s[self.i:end]
        self.i = end + 1 + hashes
        return out

    def char(self):
        self.expect("'")
        if self.s[self.i] == "\\":
            self.i += 1
            c = self._ESCAPES.get(self.s[self.i], self.s[self.i])
        else:
            c = self.s[self.i]
        self.i += 1
        self.expect("'")
        return c

    def number(self):
        s = self.s
        start = self.i
        if s[self.i] in "+-":
            self.i += 1
        if s.startswith(("inf", "NaN"), self.i):
            word = s[self.i:self.i + 3]
            self.i += 3
            v = float("inf") if word == "inf" else float("nan")
            return -v if s[start] == "-" else v
        if s.startswith(("0x", "0b", "0o"), self.i):
            base = {"x": 16, "b": 2, "o": 8}[s[self.i + 1]]
            self.i += 2
            begin = self.i
            while self.i < len(s) and (s[self.i].isalnum() or s[self.i] == "_"):
                self.i += 1
            digits = s[begin:self.i].replace("_", "")
            v = int(digits, base)
            return -v if s[start] == "-" else v
        while self.i < len(s) and (s[self.i].isdigit() or s[self.i] in "._eE" or (
                s[self.i] in "+-" and s[self.i - 1] in "eE")):
            self.i += 1
        text = s[start:self.i].replace("_", "")
        # Type suffixes such as 1u8 or 2.0f32.
        while self.i < len(s) and s[self.i].isalnum():
            self.i += 1
        try:
            if any(ch in text for ch in ".eE") and not text.lstrip("+-").startswith("0x"):
                return float(text)
            return int(text)
        except ValueError:
            self.fail(f"{text!r} isn't a number")
            return 0


#: Node kinds a UI document holds, and the ones that hold other nodes.
UI_NODE_KINDS = ("column", "row", "stack", "label", "button", "toggle", "slider", "progress",
                 "image", "space", "custom", "frame", "rect", "ellipse", "line", "path",
                 "instance")
_UI_LAYOUTS = ("column", "row", "stack")
#: Version 2's vector shapes, drawn from their style.
_UI_SHAPES = ("rect", "ellipse", "line", "path")
#: What a node is when its file leaves a field out (Oberon writes only
#: what differs).
_UI_NODE_DEFAULTS: dict[str, Any] = {
    "name": "", "text": "", "anchor": "", "x": 0.0, "y": 0.0, "width": None, "height": None,
    "gap": 10.0, "padding": 0.0, "columns": 0, "panel": False, "title": "", "size": None,
    "color": None, "align": "left", "font": "", "value": 0.0, "min": 0.0, "max": 1.0,
    "step": 0.0, "enabled": True, "visible": True, "children": (), "fit": "", "region": None,
    "slice": 0.0, "style": None, "points": (), "component": "", "overrides": None, "bind": "",
}
_UI_THEME_FIELDS = ("text", "text_dim", "panel", "button", "hover", "press", "accent",
                    "on_accent", "track", "border", "focus", "text_size", "font")


#: What a UI document's ``format`` says, and the newest version this reads
#: (Oberon's ``uidoc::FORMAT`` / ``FORMAT_VERSION``).
UI_FORMAT = "automata-ui"
UI_FORMAT_VERSION = 2
#: The two spellings of a UI document; when a screen has both, the first
#: wins.
UI_DOC_EXTENSIONS = (".ui.ron", ".ui.json")


def _ui_doc_parse(text, path):
    """A UI document's text as plain values, from either spelling. Checks
    its ``format`` and ``version``."""
    where = os.path.basename(path)
    if path.lower().endswith(".ui.json"):
        try:
            raw = json.loads(text)
        except ValueError as exc:
            raise RonError(f"{where}: not JSON: {exc}") from None
        if not isinstance(raw, dict):
            raise RonError(f"{where}: a UI document is a JSON object ({{ ... }})")
    else:
        raw = _ron_parse(text, where)
        if not isinstance(raw, dict):
            raise RonError(f"{where}: expected a (...) document")
    fmt = raw.get("format")
    if fmt not in (None, UI_FORMAT):
        raise RonError(f"{where}: format is {fmt!r}: the engine reads {UI_FORMAT!r} documents")
    version = raw.get("version", 1)
    if not isinstance(version, (int, float)) or version > UI_FORMAT_VERSION:
        raise RonError(f"{where}: written in version {version} of the UI format; this engine "
                       f"reads up to version {UI_FORMAT_VERSION} (update it to load this)")
    return raw


def _ui_node(raw, where):
    if not isinstance(raw, dict):
        raise RonError(f"{where}: a node is a (kind: ..., ...) struct, not {raw!r}")
    node: dict[str, Any] = dict(_UI_NODE_DEFAULTS)
    node.update(raw)
    # Other tools' data: kept in the file, never drawn.
    node.pop("extensions", None)
    kind = str(node.get("kind", "")).lower()
    if kind not in UI_NODE_KINDS:
        raise RonError(f"{where}: there's no node kind {raw.get('kind')!r}"
                       f"{_did_you_mean(kind, UI_NODE_KINDS)}")
    node["kind"] = kind
    node["children"] = [_ui_node(c, f"{where} > {kind}") for c in node["children"] or ()]
    return node


#: How deep instances may nest inside components (Oberon's
#: ``MAX_INSTANCE_DEPTH``).
_UI_MAX_INSTANCE_DEPTH = 8


def _ui_named(node, name):
    """The node called ``name`` in ``node``'s tree (``""``: ``node``)."""
    if not name:
        return node
    stack = list(node["children"])
    while stack:
        n = stack.pop(0)
        if n["name"] == name:
            return n
        stack.extend(n["children"])
    return None


def _ui_copy(node):
    copy = dict(node)
    copy["children"] = [_ui_copy(c) for c in node["children"]]
    return copy


def _ui_resolve(node, components, depth=0, problems=None):
    """``node`` with its instances replaced by copies of their components:
    overrides applied, inner names ``<instance>.<name>`` (Oberon's
    ``resolve_instance``). A missing component (or one nested too deep)
    leaves nothing; ``problems`` collects why."""
    if node["kind"] == "instance":
        comp = components.get(node["component"])
        if comp is None or depth >= _UI_MAX_INSTANCE_DEPTH:
            if problems is not None:
                problems.append(f"instance {node['name'] or '(unnamed)'} uses component "
                                f"{node['component']!r}, which "
                                + ("nests too deep" if comp is not None else
                                   "the document doesn't have"))
            return None
        root = _ui_copy(comp)
        for target, ov in (node["overrides"] or {}).items():
            hit = _ui_named(root, target)
            if hit is None or not isinstance(ov, dict):
                continue
            for key in ("text", "color", "value", "visible", "enabled", "style"):
                if ov.get(key) is not None:
                    hit[key] = ov[key]
        if node["name"]:
            def prefix(n):
                for c in n["children"]:
                    if c["name"]:
                        c["name"] = f"{node['name']}.{c['name']}"
                    prefix(c)
            prefix(root)
        root["name"] = node["name"]
        root["anchor"] = node["anchor"]
        root["x"], root["y"] = node["x"], node["y"]
        for key in ("width", "height", "style"):
            if node[key] is not None:
                root[key] = node[key]
        if not node["visible"]:
            root["visible"] = False
        root["instance_of"] = node["component"]
        return _ui_resolve(root, components, depth + 1, problems)
    out = dict(node)
    kids = []
    for c in node["children"]:
        r = _ui_resolve(c, components, depth, problems)
        if r is not None:
            kids.append(r)
    out["children"] = kids
    return out


#: Where a document is shown when its ``placement`` leaves a field out.
_UI_PLACEMENT_DEFAULTS: dict[str, Any] = {
    "mode": "screen", "entity": "", "attribute": "", "offset": (0.0, 0.0, 0.0),
    "rotation": (0.0, 0.0, 0.0), "width": 0.0, "billboard": False, "reach": 0.0, "scale": 1.0,
    "pivot": (0.5, 1.0),
}
UI_PLACEMENTS = ("screen", "world", "follow")


def _ui_placement(raw, where):
    """A document's placement with its defaults filled in, or None when
    it's shown on the screen."""
    if raw is None:
        return None
    if not isinstance(raw, dict):
        raise RonError(f"{where}: placement is (mode: \"world\", ...), not {raw!r}")
    p = dict(_UI_PLACEMENT_DEFAULTS)
    p.update({k: v for k, v in raw.items() if v is not None and k != "extensions"})
    mode = str(p["mode"]).lower()
    if mode not in UI_PLACEMENTS:
        raise RonError(f"{where}: placement mode is screen, world or follow, not {p['mode']!r}"
                       f"{_did_you_mean(mode, UI_PLACEMENTS)}")
    if mode == "screen":
        return None
    try:
        p["offset"] = tuple(float(v) for v in p["offset"])
        p["rotation"] = tuple(float(v) for v in p["rotation"])
        p["pivot"] = tuple(float(v) for v in p["pivot"])
        if len(p["offset"]) != 3 or len(p["rotation"]) != 3 or len(p["pivot"]) != 2:
            raise ValueError
        for key in ("width", "reach", "scale"):
            p[key] = float(p[key])
    except (TypeError, ValueError):
        raise RonError(f"{where}: placement has a bad value: offset and rotation are (x, y, z), "
                       f"pivot (x, y), width, reach and scale numbers") from None
    p["mode"], p["entity"], p["attribute"] = mode, str(p["entity"]), str(p["attribute"])
    p["billboard"] = bool(p["billboard"])
    return p


def _ui_format(text, value, top):
    """A progress bar's text: ``{value}``, ``{max}`` and ``{percent}``
    filled in (the same as Oberon's preview)."""
    if "{" not in text:
        return text
    def num(v):
        return str(int(v)) if float(v).is_integer() else f"{v:.1f}"
    k = 0.0 if top <= 0 else max(0.0, min(1.0, value / top))
    return (text.replace("{value}", num(value)).replace("{max}", num(top))
            .replace("{percent}", str(round(k * 100))))


#: What a UI animation track can move, and its value at rest: an offset
#: (``x``, ``y``, UI units), ``scale`` (about the widget's centre),
#: ``rotation`` (degrees, clockwise), ``opacity``, and the widget's own
#: ``value`` and ``color`` (rest: what the document or a script gave it).
UI_ANIM_PROPERTIES = ("x", "y", "scale", "rotation", "opacity", "value", "color")
_UI_ANIM_REST = {"x": 0.0, "y": 0.0, "scale": 1.0, "rotation": 0.0, "opacity": 1.0}
#: Version 2's scene tracks: (target, property, keys are names). Their
#: targets start with ``@``; ``@entity/<name>`` names an entity.
UI_SCENE_TRACKS = (("@camera", "shot", True), ("@camera", "fov", False),
                   ("@sound", "play", True), ("@event", "emit", True),
                   ("@entity/", "animation", True), ("@entity/", "visible", False))


def _ui_scene_track(target, prop):
    """Whether a scene track's keys are names (None: there's no such
    track)."""
    for t, p, named in UI_SCENE_TRACKS:
        hit = target.startswith(t) and len(target) > len(t) if t.endswith("/") else target == t
        if hit and p == prop:
            return named
    return None


def _ui_ease(name, where):
    """A key's ease: ``("step"|"linear"|"smooth", None)`` or
    ``("tween", fn)``."""
    n = _ease_name(str(name or "linear"))
    if n in ("step", "constant"):
        return ("step", None)
    if n in ("linear", "smooth", "auto"):
        return ("smooth" if n != "linear" else "linear", None)
    fn = EASINGS.get(n)
    if fn is None:
        raise RonError(f"{where}: there's no ease {name!r} (step, linear, smooth, or a "
                       f"curve like out_cubic){_did_you_mean(n, list(EASINGS))}")
    return ("tween", fn)


def _ui_anim_value(v, prop, where):
    if isinstance(v, bool):
        return float(v)
    if isinstance(v, (int, float)):
        if prop == "color":
            raise RonError(f"{where}: a color key is (r, g, b, a), not {v!r}")
        return float(v)
    if isinstance(v, (list, tuple)) and prop == "color" and len(v) in (3, 4):
        c = [float(x) for x in v]
        return tuple(c + [1.0] * (4 - len(c)))
    raise RonError(f"{where}: {prop} keys are numbers{' or colours' if prop == 'color' else ''}, "
                   f"not {v!r}")


def _ui_anim(raw, where):
    """One animation of a UI document, ready to sample."""
    if not isinstance(raw, dict):
        raise RonError(f"{where}: an animation is (name: ..., tracks: [...]), not {raw!r}")
    name = str(raw.get("name") or "")
    if not name:
        raise RonError(f"{where}: an animation needs a name")
    here = f"{where} > animation {name!r}"
    tracks = []
    for t in raw.get("tracks") or ():
        if not isinstance(t, dict):
            raise RonError(f"{here}: a track is (target: ..., property: ..., keys: [...])")
        prop = str(t.get("property") or "")
        target = str(t.get("target") or "")
        if target.startswith("@"):
            named = _ui_scene_track(target, prop)
            if named is None:
                known = ", ".join(f"{a}{'<name>' if a.endswith('/') else ''} {b}"
                                  for a, b, _ in UI_SCENE_TRACKS)
                raise RonError(f"{here}: there's no scene track {target} {prop} (there are "
                               f"{known})")
            keys = []
            for k in t.get("keys") or ():
                if not isinstance(k, dict) or "time" not in k or "value" not in k:
                    raise RonError(f"{here}: a key is (time: ..., value: ...)")
                v = k["value"]
                if named:
                    if not isinstance(v, str):
                        raise RonError(f"{here}: {target} {prop} keys are names, not {v!r}")
                else:
                    v = _ui_anim_value(v, prop, here)
                keys.append((float(k["time"]), v, _ui_ease("step" if named else k.get("ease"), here),
                             str(k.get("ease") or "")))
            keys.sort(key=lambda k: k[0])
            if keys:
                tracks.append({"target": target, "property": prop, "keys": keys,
                               "times": [k[0] for k in keys], "scene": True, "named": named})
            continue
        if prop not in UI_ANIM_PROPERTIES:
            raise RonError(f"{here}: can't animate {prop!r} (it can move "
                           f"{', '.join(UI_ANIM_PROPERTIES)}){_did_you_mean(prop, UI_ANIM_PROPERTIES)}")
        keys = []
        for k in t.get("keys") or ():
            if not isinstance(k, dict) or "time" not in k or "value" not in k:
                raise RonError(f"{here}: a key is (time: ..., value: ...)")
            keys.append((float(k["time"]), _ui_anim_value(k["value"], prop, here),
                         _ui_ease(k.get("ease"), here)))
        keys.sort(key=lambda k: k[0])
        if keys:
            tracks.append({"target": target, "property": prop,
                           "keys": keys, "times": [k[0] for k in keys]})
    length = float(raw.get("length") or 0.0)
    ends = [tr["times"][-1] for tr in tracks]
    return {"name": name, "looping": bool(raw.get("looping", False)), "tracks": tracks,
            "duration": length if length > 0 else max(ends, default=0.0)}


def _lerp_value(a, b, w):
    if isinstance(a, tuple):
        return tuple(x + (y - x) * w for x, y in zip(a, b))
    return a + (b - a) * w


def _key_tangent(keys, k):
    """Key ``k``'s slope for smooth keys: Catmull-Rom, flat at the ends and
    at peaks (as Oberon's keyframe clips)."""
    if k == 0 or k + 1 >= len(keys):
        return None
    before, here, after = keys[k - 1][1], keys[k][1], keys[k + 1][1]
    span = keys[k + 1][0] - keys[k - 1][0]

    def one(b, h, a):
        if (h - b) * (a - h) <= 0 or span <= 1e-9:
            return 0.0
        return (a - b) / span
    if isinstance(here, tuple):
        return tuple(one(b, h, a) for b, h, a in zip(before, here, after))
    return one(before, here, after)


def _sample_keys(keys, times, t):
    """A track's value at ``t`` seconds (``Track::sample`` in Oberon)."""
    first, last = keys[0], keys[-1]
    if len(keys) == 1 or t <= first[0]:
        return first[1]
    if t >= last[0]:
        return last[1]
    k = bisect.bisect_right(times, t) - 1
    a, b = keys[k], keys[k + 1]
    span = b[0] - a[0]
    f = (t - a[0]) / span if span > 1e-9 else 1.0
    mode, fn = a[2]
    if mode == "step":
        return a[1]
    if mode == "smooth":
        m0, m1 = _key_tangent(keys, k), _key_tangent(keys, k + 1)
        f2, f3 = f * f, f * f * f
        h00, h10 = 2 * f3 - 3 * f2 + 1, f3 - 2 * f2 + f
        h01, h11 = -2 * f3 + 3 * f2, f3 - f2

        def one(p0, p1, t0, t1):
            return h00 * p0 + h10 * span * (t0 or 0.0) + h01 * p1 + h11 * span * (t1 or 0.0)
        if isinstance(a[1], tuple):
            z = (0.0,) * len(a[1])
            return tuple(one(p0, p1, t0, t1) for p0, p1, t0, t1 in
                         zip(a[1], b[1], m0 or z, m1 or z))
        return one(a[1], b[1], m0, m1)
    w = fn(f) if mode == "tween" else f
    return _lerp_value(a[1], b[1], w)


class UiDocument:
    """A UI screen made in Oberon's UI editor (or any tool that writes the
    format): ``ui/<name>.ui.ron`` or ``ui/<name>.ui.json``.

    Scripts don't make these; :meth:`Ui.screen` finds them by name and
    draws them. A HUD document (``hud: true``) shows from the start, under
    every screen; any other is drawn while its screen is shown."""

    def __init__(self, name, path, log):
        self.name = name
        self.path = path
        self._log = log
        self.hud = False
        self.modal, self.pause, self.escape = True, False, True
        self.design_size = (1280.0, 720.0)
        self.theme = {}
        self.nodes = []
        self.by_name = {}
        self.mtime = None
        self.error = None
        #: Values scripts set or players changed, by widget name.
        self.values = {}
        self.hidden = {}
        self.disabled = {}
        #: Set by the last draw, read by scripts the frame after.
        self.clicked = set()
        self.changed = set()
        #: A HUD document's own switch (``ctx.ui.screen("hud").visible``).
        self.visible = True
        #: Its animations by name, and those played when it shows / hides.
        self.animations = {}
        self.show_animation = ""
        self.hide_animation = ""
        #: Animations playing (or holding their last frame): name ->
        #: [seconds in, speed, finished, fresh].
        self.playing_now = {}
        #: Tweens on widgets: (widget, property) -> state.
        self.tweens = {}
        #: Animated properties this frame: widget name ("" = the whole
        #: screen) -> {property: value}.
        self.props = {}
        #: Custom widgets' drawing functions, by name.
        self.drawers = {}
        #: Version 2: components by name (instances are already resolved
        #: in ``nodes``), and where the document is shown.
        self.components = {}
        self.placement = None
        #: Scene keys passed this frame: (target, property, value, key
        #: time, ease, next key's time); and scene tracks' values now.
        self.scene_events = []
        self.scene_values = {}
        #: Names of ``@event`` keys passed in the last frame.
        self.fired = set()
        #: Follow and world documents: the entity each named widget was
        #: last clicked on.
        self.clicked_on = {}
        self.load()

    def load(self):
        try:
            self.mtime = os.path.getmtime(self.path)
            with open(self.path, encoding="utf-8") as f:
                raw = _ui_doc_parse(f.read(), self.path)
            where = os.path.basename(self.path)
            components = {}
            for c in raw.get("components") or ():
                if not isinstance(c, dict) or not c.get("name"):
                    raise RonError(f"{where}: a component is (name: ..., node: (...))")
                components[str(c["name"])] = _ui_node(c.get("node") or {}, f"{where} > "
                                                      f"component {c['name']!r}")
            problems = []
            nodes = [_ui_resolve(_ui_node(n, where), components, 0, problems)
                     for n in raw.get("nodes") or ()]
            nodes = [n for n in nodes if n is not None]
            placement = _ui_placement(raw.get("placement"), where)
            anims = {}
            for a in raw.get("animations") or ():
                anim = _ui_anim(a, where)
                anims[anim["name"]] = anim
        except (OSError, RonError, TypeError, ValueError) as exc:
            if str(exc) != self.error:
                self._log("error", f"UI document {self.path}: {exc}")
            self.error = str(exc)
            return False
        self.error = None
        for problem in problems:
            self._log("warn", f"UI document {self.path}: {problem}")
        self.nodes = nodes
        self.components = components
        self.placement = placement
        self.hud = bool(raw.get("hud", False))
        self.modal = bool(raw.get("modal", True))
        self.pause = bool(raw.get("pause", False))
        self.escape = bool(raw.get("escape", True))
        size = raw.get("design_size") or (1280.0, 720.0)
        self.design_size = (float(size[0]), float(size[1]))
        theme = raw.get("theme") or {}
        self.theme = {k: v for k, v in theme.items() if k in _UI_THEME_FIELDS and v is not None}
        self.animations = anims
        self.show_animation = str(raw.get("show_animation") or "")
        self.hide_animation = str(raw.get("hide_animation") or "")
        for gone in [n for n in self.playing_now if n not in anims]:
            del self.playing_now[gone]
        self.by_name = {}
        stack = list(nodes)
        while stack:
            node = stack.pop(0)
            if node["name"] and node["name"] not in self.by_name:
                self.by_name[node["name"]] = node
            stack.extend(node["children"])
        return True

    @property
    def file(self):
        """Its path from the project, for messages: ``ui/hud.ui.json``."""
        ext = ".ui.json" if self.path.lower().endswith(".ui.json") else ".ui.ron"
        return f"ui/{self.name}{ext}"

    def stale(self):
        try:
            return os.path.getmtime(self.path) != self.mtime
        except OSError:
            return False

    def node(self, name):
        node = self.by_name.get(name)
        if node is None:
            names = sorted(self.by_name)
            known = f" (it has {', '.join(names)})" if names else " (none of its widgets has a name)"
            raise KeyError(f"{self.file} has no widget named {name!r}"
                           f"{_did_you_mean(name, names)}{known}")
        return node

    def value(self, node):
        name = node["name"]
        if name and name in self.values:
            return self.values[name]
        kind = node["kind"]
        if kind == "toggle":
            return bool(node["value"])
        if kind in ("slider", "progress", "custom"):
            return float(node["value"])
        return node["text"]

    # -- animation --

    def animation(self, name):
        anim = self.animations.get(name)
        if anim is None:
            names = sorted(self.animations)
            known = f" (it has {', '.join(names)})" if names else " (it has none yet)"
            raise KeyError(f"{self.file} has no animation {name!r}"
                           f"{_did_you_mean(name, names)}{known}")
        return anim

    def play(self, name, speed=1.0):
        anim = self.animation(name)
        speed = float(speed)
        start = anim["duration"] if speed < 0 else 0.0
        self.playing_now.pop(name, None)  # played again: on top of the others
        # [seconds in, speed, finished, fresh: shows its first frame first]
        self.playing_now[name] = [start, speed, False, True]

    def is_playing(self, name=None):
        if name is not None:
            st = self.playing_now.get(name)
            return st is not None and not st[2]
        return (any(not st[2] for st in self.playing_now.values())
                or any(not tw["done"] for tw in self.tweens.values()))

    def rest_value(self, widget, prop):
        """A property's value with nothing animating it."""
        if prop in _UI_ANIM_REST:
            return _UI_ANIM_REST[prop]
        node = self.by_name.get(widget)
        if prop == "color":
            c = node["color"] if node is not None else None
            return tuple(float(v) for v in c) if c else (1.0, 1.0, 1.0, 1.0)
        if node is None:
            return 0.0
        try:
            return float(self.value(node))
        except (TypeError, ValueError):
            return 0.0

    def advance(self, dt):
        """Moves animations and tweens on ``dt`` real seconds and works out
        this frame's animated properties."""
        props = {}
        events, scene = [], {}
        for name, st in list(self.playing_now.items()):
            anim = self.animations.get(name)
            if anim is None:
                del self.playing_now[name]
                continue
            dur = anim["duration"]
            prev, fresh, wrapped = st[0], st[3], False
            if st[3]:
                st[3] = False
            elif not st[2]:
                st[0] += dt * st[1]
                if anim["looping"] and dur > 0:
                    wrapped = st[0] >= dur or st[0] < 0.0
                    st[0] %= dur
                elif st[0] >= dur or st[0] <= 0.0 and st[1] < 0:
                    st[0] = max(0.0, min(st[0], dur))
                    st[2] = True  # holds its last frame
            now, forward = st[0], st[1] >= 0
            for tr in anim["tracks"]:
                if tr.get("scene"):
                    if not tr["named"]:
                        scene[(tr["target"], tr["property"])] = _sample_keys(
                            tr["keys"], tr["times"], now)
                        continue
                    keys = tr["keys"]
                    for i, key in enumerate(keys):
                        kt = key[0]
                        if fresh:
                            hit = kt <= now + 1e-9 if forward else kt >= now - 1e-9
                        elif prev == now and not wrapped:
                            hit = False
                        elif forward:
                            hit = (kt > prev or kt <= now) if wrapped else prev < kt <= now
                        else:
                            hit = (kt < prev or kt >= now) if wrapped else now <= kt < prev
                        if hit:
                            after = keys[i + 1][0] if i + 1 < len(keys) else None
                            events.append((tr["target"], tr["property"], key[1], kt, key[3],
                                           after))
                    continue
                props.setdefault(tr["target"], {})[tr["property"]] = _sample_keys(
                    tr["keys"], tr["times"], st[0])
        self.scene_events = events
        self.scene_values = scene
        self.fired = {e[2] for e in events if e[0] == "@event"}
        for (widget, prop), tw in self.tweens.items():
            if tw.pop("fresh", False):
                pass  # its first frame shows where it starts
            else:
                tw["t"] += dt
            run = tw["t"] - tw["delay"]
            if run < 0 and tw["from"] is None:
                continue
            here = props.setdefault(widget, {})
            if tw["from"] is None:
                tw["from"] = here.get(prop, self.rest_value(widget, prop))
            f = 1.0 if tw["duration"] <= 0 else max(0.0, min(1.0, run / tw["duration"]))
            tw["done"] = f >= 1.0
            here[prop] = _lerp_value(tw["from"], tw["to"], tw["ease"](f))
        self.props = props

    def __repr__(self):
        return f"UiDocument({self.name!r}, hud={self.hud})"


class _Layout:
    """A column, row or stack being filled (see :meth:`Ui.column`)."""

    def __init__(self, ui, kind, key, x, y, w, h, gap, pad, columns, anchor, margin, panel,
                 title):
        self.ui, self.kind, self.key = ui, kind, key
        self.gap, self.pad, self.columns = gap, pad, columns
        self.anchor, self.margin, self.panel, self.title = anchor, margin, panel, title
        self.w, self.h = w, h  # outer size, None: fit the contents
        self.x, self.y = x, y  # outer top-left
        self.parent: _Layout | None = None
        self.top = 0.0  # title space
        if title:
            self.top = ui._size(None) + 12.0
        self.used_w = 0.0
        self.used_h = 0.0
        self.count = 0
        self.items0 = 0
        self.rects0 = 0
        self.focus0 = 0

    @property
    def inner_w(self):
        return None if self.w is None else max(self.w - 2 * self.pad, 0.0)

    @property
    def inner_h(self):
        return None if self.h is None else max(self.h - 2 * self.pad - self.top, 0.0)

    def peek(self, w, h):
        """Where the next child would go, and the size this layout would
        give it (None: its own), without taking the slot."""
        gap = self.gap if self.count else 0.0
        x0, y0 = self.x + self.pad, self.y + self.pad + self.top
        if self.kind == "column":
            return x0, y0 + self.used_h + gap, (w if w is not None else self.inner_w), h
        if self.kind == "row":
            if w is None and self.columns and self.inner_w is not None:
                w = (self.inner_w - self.gap * (self.columns - 1)) / self.columns
            return x0 + self.used_w + gap, y0, w, (h if h is not None else self.inner_h)
        return (x0, y0, w if w is not None else self.inner_w,
                h if h is not None else self.inner_h)

    def next(self, w, h, dw, dh):
        """The next child's (x, y, width, height)."""
        gap = self.gap if self.count else 0.0
        self.count += 1
        x0, y0 = self.x + self.pad, self.y + self.pad + self.top
        if self.kind == "column":
            cw = w if w is not None else (self.inner_w if self.inner_w is not None else dw)
            ch = h if h is not None else dh
            x, y = x0, y0 + self.used_h + gap
            self.used_h += gap + ch
            self.used_w = max(self.used_w, cw)
        elif self.kind == "row":
            if w is not None:
                cw = w
            elif self.columns and self.inner_w is not None:
                cw = (self.inner_w - self.gap * (self.columns - 1)) / self.columns
            else:
                cw = dw
            ch = h if h is not None else (self.inner_h if self.inner_h is not None else dh)
            x, y = x0 + self.used_w + gap, y0
            self.used_w += gap + cw
            self.used_h = max(self.used_h, ch)
        else:  # stack: everything at the same spot
            cw = w if w is not None else (self.inner_w if self.inner_w is not None else dw)
            ch = h if h is not None else (self.inner_h if self.inner_h is not None else dh)
            x, y = x0, y0
            self.used_w = max(self.used_w, cw)
            self.used_h = max(self.used_h, ch)
        return float(x), float(y), float(cw), float(ch)

    def size(self):
        w = self.w if self.w is not None else self.used_w + 2 * self.pad
        h = self.h if self.h is not None else self.used_h + 2 * self.pad + self.top
        return w, h


class Ui:
    """``ctx.ui``: buttons, labels, toggles, sliders, progress bars, panels
    and images over the game, drawn by calling them every frame
    (immediate mode)::

        def update(entity, ctx):
            ctx.ui.panel(20, 20, 220, 170)
            if ctx.ui.button("Restart", 40, 40, 180, 44):
                restart()
            entity.state["music"] = ctx.ui.toggle("Music", entity.state["music"], 40, 100)
            entity.state["vol"] = ctx.ui.slider(entity.state["vol"], 40, 140, 180)

    Or let a layout place them, against any edge of any screen::

        ctx.ui.design_size = (1280, 720)
        with ctx.ui.column(width=300, anchor="center", panel=True, padding=24):
            if ctx.ui.button("Play"):
                start_game()
            ctx.ui.button("Quit")

    Positions are in UI units: screen pixels, unless :attr:`design_size`
    is set. ``x, y`` is a widget's **top-left** corner (``ctx.hud`` shapes
    are placed by their centre). A press that starts on a widget or panel
    belongs to the UI: ``ctx.input`` doesn't see it, so clicking a button
    doesn't also fire a weapon. The UI decides that from where things were
    drawn the frame before, so a widget takes clicks from the second frame
    it's shown. On a touch screen the first finger down is the left button.

    A widget is known from frame to frame by its text (and which entity's
    script draws it). Give ``id=`` when the text changes while it's held,
    or when two widgets share a text.
    """

    def __init__(self, host, hud, input):
        self._host = host
        self._hud = hud
        self._input = input
        input._ui = self
        self._settings: Settings | None = None
        # ctx.tr: document text that's a string-table key is translated.
        self._strings: Strings | None = None
        #: Colours and text size (see :class:`UiTheme`).
        self.theme = UiTheme()
        #: Ctrl+= / Ctrl+- / Ctrl+0 (Cmd on a Mac) make the game's UI and
        #: HUD bigger, smaller, or 100% again: they change and save
        #: ``ctx.settings.ui_scale``. Set False if the game uses those keys.
        #: (In Oberon's Play the editor keeps Ctrl+=; use Ctrl+Alt+= there.)
        self.scale_keys = True
        #: The screen size the UI is laid out for, like ``(1280, 720)``:
        #: UI units are scaled so that size fits the real screen (the other
        #: side gets more room). None: UI units are screen pixels.
        self.design_size: tuple[float, float] | None = None
        #: Arrow keys and the gamepad move focus between widgets even with
        #: no modal screen shown (they always do while one is). That
        #: includes UI documents in the world (in reach) and over entities:
        #: the arrows step to the widget nearest that way on screen.
        self.keyboard_navigation = False
        #: Shown screens (see :class:`Screens`).
        self.screens = Screens(self)
        self._rects = []  # this frame's widgets and panels, in pixels: (x, y, w, h)
        self._prev = []  # last frame's: what the mouse is over
        self._active = None  # the widget being pressed or dragged
        self._live = False  # it was drawn this frame
        self._seen = {}
        self._pos = None
        self._over = False
        self._captured = set()
        self._down = False
        self._pressed = False
        self._released = False
        self._layouts: list[_Layout] = []
        self._sizes = {}  # anchored layouts' sizes last frame, by id
        # UI documents from Oberon's UI editor (ui/<name>.ui.ron), by name;
        # None: looked for and not there.
        self._documents: dict[str, UiDocument | None] = {}
        self._docs_scanned = False
        self._docs_checked = 0.0
        self._screen_ctx = None  # (owner id, screen name) widgets belong to
        self._frozen = False  # drawing a screen on its way out: no clicks
        self._leaving = {}  # documents playing their hide animation, by name
        self._docs_shown = set()  # documents drawn last frame, by name
        self._now = 0.0  # real seconds the UI has run (UiCanvas.time)
        self._layered = []  # (item, layer) for HUD items drawn in screens
        # Drawing a document: the frame its free nodes sit in (x, y, w, h,
        # UI units), and the room it has (world panels: the design size).
        self._frame = None
        self._room = None
        self._scale_fix = None
        self._prepared = None
        # Follow and world documents: the entity drawn for (widget ids and
        # bound values), its tag in widget ids.
        self._bind_entity = None
        # A camera shot gliding: see _apply_scene.
        self._shot = None
        # Focus: keys and gamepads.
        self._focus = None
        self._focusables = []  # this frame's: (id, rect)
        self._prev_focusables = []
        self._focus_drawn = False
        self._autofocus = False
        self._key_mode = False  # the last input was keys / a gamepad: show the ring
        self._taken = set()  # keys the UI used, hidden from ctx.input until released
        self._activate = False
        self._slide = 0
        self._repeat = None  # (direction, seconds to the next repeat)
        self._last_pos = None

    # -- frame bookkeeping (the host calls these) --

    def _begin(self):
        src = self._input._src
        fn = getattr(src, "mouse_position", None)
        self._pos = fn() if fn is not None else None
        self._down = bool(src.button_down("left"))
        self._pressed = bool(src.button_pressed("left"))
        self._released = bool(src.button_released("left"))
        pos = self._pos
        self._over = self._active is not None or (
            pos is not None and any(_inside(pos, r) for r in self._prev))
        for b in ("left", "right", "middle"):
            if src.button_pressed(b):
                # Each press is decided where it starts.
                if self._over:
                    self._captured.add(b)
                else:
                    self._captured.discard(b)
            elif b in self._captured and not src.button_down(b) and not src.button_released(b):
                self._captured.discard(b)
        self._layouts = []
        self._screen_ctx = None
        ctx = self._host.ctx
        if ctx is not None:
            self._now += max(0.0, float(ctx.time.real_delta))
        self._keys(src)

    def _keys(self, src):
        """Keyboard / gamepad navigation, decided before scripts run."""
        # A used key stays the UI's until it's released; each new press is
        # decided again below.
        self._taken = {k for k in self._taken
                       if not src.key_pressed(k) and (src.key_down(k) or src.key_released(k))}
        self._activate = False
        self._slide = 0
        if self._pressed or (self._pos is not None and self._last_pos is not None
                             and self._pos != self._last_pos):
            self._key_mode = False
            if self._pressed:
                self._focus = None
        self._last_pos = self._pos

        def hit(names):
            return [k for k in names if src.key_pressed(k)]

        # Escape / the gamepad's east button closes the top screen.
        top = self.screens._stack[-1] if self.screens._stack else None
        cancel = hit(_CANCEL)
        if cancel and top is not None and top.escape:
            self.screens.back()
            self._taken.update(cancel)
            self._focus = None
            self._autofocus = self._key_mode or cancel[0].startswith("pad_")
            return
        if not (self.keyboard_navigation or self.screens.modal is not None):
            self._repeat = None
            return
        items = self._prev_focusables
        # Directions, repeating while held.
        fired, keys = None, []
        dt = float(self._host.ctx.time.delta) if self._host.ctx is not None else 0.0
        for d, names in _NAV.items():
            pressed = hit(names)
            if pressed:
                fired, keys = d, pressed
                self._repeat = (d, 0.4)
                break
        if fired is None and self._repeat is not None:
            d, left = self._repeat
            held = [k for k in _NAV[d] if src.key_down(k)]
            if not held:
                self._repeat = None
            else:
                left -= dt
                if left <= 0:
                    fired, keys, left = d, held, 0.08
                self._repeat = (d, left)
                self._taken.update(held)
        tab = src.key_pressed("tab")
        if tab and items:
            back = src.key_down("shift_left") or src.key_down("shift_right")
            self._taken.add("tab")
            self._key_mode = True
            ids = [i for i, _ in items]
            if self._focus in ids:
                k = ids.index(self._focus) + (-1 if back else 1)
                self._focus = ids[k % len(ids)]
            else:
                self._focus = ids[-1 if back else 0]
        if fired is not None and items:
            self._taken.update(keys)
            woke = not self._key_mode and self._focus is not None
            self._key_mode = True
            ids = [i for i, _ in items]
            if self._focus not in ids:
                self._focus = ids[-1] if fired == "up" else ids[0]
            elif woke:
                pass  # the first key press after the mouse just shows the ring
            elif self._focus_kind() == "slider" and fired in ("left", "right"):
                self._slide = -1 if fired == "left" else 1
            else:
                self._focus = self._step(fired, items)
        act = hit(_ACTIVATE)
        if act and self._focus is not None and self._focus in [i for i, _ in items]:
            self._activate = True
            self._key_mode = True
            self._taken.update(act)

    def _focus_kind(self):
        return self._focus[1] if self._focus is not None else None

    def _step(self, d, items):
        """The focusable nearest the focused one in direction ``d``."""
        rects = dict(items)
        x, y, w, h = rects[self._focus]
        cx, cy = x + w / 2, y + h / 2
        best, best_score = None, None
        for wid, (ox, oy, ow, oh) in items:
            if wid == self._focus:
                continue
            dx, dy = ox + ow / 2 - cx, oy + oh / 2 - cy
            main, cross = {"down": (dy, dx), "up": (-dy, dx),
                           "right": (dx, dy), "left": (-dx, dy)}[d]
            if main <= 1.0:
                continue
            score = main + 2.0 * abs(cross)
            if best_score is None or score < best_score:
                best, best_score = wid, score
        if best is None and d in ("up", "down"):
            # Wrap around a menu: the far end, nearest in line.
            def key(item):
                ox, oy, ow, oh = item[1]
                return ((oy if d == "down" else -oy), abs(ox + ow / 2 - cx))
            others = [it for it in items if it[0] != self._focus]
            if others:
                best = min(others, key=key)[0]
        return self._focus if best is None else best

    def _opened(self, modal):
        """A screen was shown: keys and gamepads focus its first widget."""
        if modal:
            self._focus = None
            self._autofocus = self._key_mode

    def _layer_items(self, items):
        """Puts HUD items drawn inside screens above the rest, in screen
        order (the host calls this before sending the frame's HUD)."""
        if self._layered:
            layer = {id(item): n for item, n in self._layered}
            items.sort(key=lambda item: layer.get(id(item), 0))
            self._layered = []

    def _end(self):
        self._prev, self._rects = self._rects, []
        self._prev_focusables, self._focusables = self._focusables, []
        self._seen.clear()
        if not self._live:
            self._active = None
        self._live = False
        if not self._focus_drawn:
            # The focused widget is gone (its screen closed): the next
            # direction starts over.
            self._focus = None
        self._focus_drawn = False
        self._layouts = []
        self._layered = []

    def _id(self, kind, label, given):
        running = self._host._running
        owner = running[1].id if running else None
        base = (owner, kind, label if given is None else ("id", given))
        n = self._seen.get(base, 0)
        self._seen[base] = n + 1
        return base + (n,)

    # -- scale, screens, layers --

    @property
    def scale(self) -> float:
        """Screen pixels per UI unit: from :attr:`design_size` and the
        player's ``ctx.settings.ui_scale``."""
        if self._scale_fix is not None:
            return self._scale_fix
        s = 1.0
        if self.design_size is not None:
            dw, dh = float(self.design_size[0]), float(self.design_size[1])
            if dw > 0 and dh > 0:
                w, h = self._hud._pixels
                s = min(w / dw, h / dh)
        if self._settings is not None:
            s *= self._settings.ui_scale
        return max(s, 0.05)

    @property
    def size(self) -> tuple[float, float]:
        """The screen in UI units: ``design_size`` stretched to the
        screen's shape (or the screen in pixels)."""
        if self._room is not None:
            return self._room
        s = self.scale
        w, h = self._hud._pixels
        return (w / s, h / s)

    @property
    def mouse_position(self) -> tuple[float, float] | None:
        """The cursor in UI units, or None (see ``ctx.input.mouse_position``)."""
        if self._pos is None:
            return None
        s = self.scale
        return (self._pos[0] / s, self._pos[1] / s)

    def place(self, anchor: str, width: float, height: float,
              margin: float | tuple[float, float] = 0.0) -> tuple[float, float]:
        """The top-left of a ``width × height`` box at ``anchor`` on the
        screen (``"top_left"``, ``"top"``, ``"top_right"``, ``"left"``,
        ``"center"``, ``"right"``, ``"bottom_left"``, ``"bottom"``,
        ``"bottom_right"``), ``margin`` units in from the edges::

            if ctx.ui.button("Menu", *ctx.ui.place("top_right", 120, 44, margin=20)):
                ...
        """
        fx, fy = _anchor(anchor)
        mx, my = _margins(margin)
        if self._frame is not None:  # a document's frame
            ox, oy, sw, sh = self._frame
        else:
            ox, oy = 0.0, 0.0
            sw, sh = self.size
        w, h = float(width), float(height)
        x = ox + mx + (sw - 2 * mx - w) * fx
        y = oy + my + (sh - 2 * my - h) * fy
        return (x, y)

    def screen(self, name: str) -> UiScreen:
        """Whether screen ``name`` is shown (see :attr:`screens`). Widgets
        this script draws after it belong to that screen: they draw above
        the screens under it, and take input only when no modal screen is
        above it. Use it as ``if ctx.ui.screen("pause"):`` or as
        ``with ctx.ui.screen("hud"):``."""
        before = self._screen_ctx
        running = self._host._running
        owner = running[1].id if running else None
        self._screen_ctx = (owner, name)
        shown = self.screens.shown(name)
        if not shown and name is not None:
            doc = self._document(name)
            shown = doc is not None and doc.hud and doc.visible
        return UiScreen(self, shown, before, name)

    # -- UI documents (Oberon's UI editor) --

    def _document(self, name):
        """The ``ui/<name>.ui.ron`` (or ``.ui.json``) document, loaded
        once (None: there's none)."""
        if name in self._documents:
            return self._documents[name]
        doc = None
        path = self._document_file(name)
        if path is not None:
            doc = UiDocument(name, path, self._log)
        self._documents[name] = doc
        return doc

    def _document_file(self, name):
        """The file of screen ``name``: ``ui/<name>.ui.ron``, else
        ``ui/<name>.ui.json`` (None: neither)."""
        base = self._document_path(name)
        found = [] if base is None else [base + ext for ext in UI_DOC_EXTENSIONS
                                         if os.path.isfile(base + ext)]
        if len(found) > 1:
            self._log("warn", f"UI screen {name!r} has both {os.path.basename(found[0])} and "
                              f"{os.path.basename(found[1])}: using the first; delete one")
        return found[0] if found else None

    def _document_path(self, name):
        rel = str(name).replace("\\", "/").strip("/")
        if not rel or ".." in rel.split("/"):
            return None
        return os.path.join(self._host.backend.base_dir(), "ui", *rel.split("/"))

    def _log(self, level, message):
        self._host.backend.log(level, message)

    def _scan_documents(self):
        """Finds every document under ``ui/`` (HUD ones show by themselves)."""
        root = os.path.join(self._host.backend.base_dir(), "ui")
        if not os.path.isdir(root):
            return
        for folder, dirs, files in os.walk(root):
            dirs.sort()
            for file in sorted(files):
                ext = next((e for e in UI_DOC_EXTENSIONS if file.lower().endswith(e)), None)
                if ext is None:
                    continue
                rel = os.path.relpath(os.path.join(folder, file), root)
                name = rel[: -len(ext)].replace(os.sep, "/")
                if self._documents.get(name) is None:
                    self._documents.pop(name, None)
                    self._document(name)

    def _check_documents(self):
        """Reloads documents whose files changed (Oberon's hot reload)."""
        self._docs_checked = time.monotonic()
        for name, doc in list(self._documents.items()):
            if doc is None:
                del self._documents[name]
            elif doc.stale():
                doc.load()
            elif not os.path.isfile(doc.path):
                # Converted to the other spelling (hud.ui.ron -> hud.ui.json):
                # carry on from the new file, keeping what scripts set.
                path = self._document_file(name)
                if path is not None:
                    doc.path = path
                    doc.load()
        self._scan_documents()

    def _prepare_documents(self):
        """Moves the documents' animations on and does what their scene
        keys say (the host calls this after every script's ``update``,
        before it gathers the frame's writes); :meth:`_draw_documents`
        draws them."""
        self._prepared = None
        if not self._docs_scanned:
            self._docs_scanned = True
            self._scan_documents()
        elif self._host.hot_reload and time.monotonic() - self._docs_checked > 0.5:
            self._check_documents()
        docs = [d for d in self._documents.values() if d is not None]
        if not docs:
            self._glide_shot(0.0)
            return
        ctx = self._host.ctx
        dt = max(0.0, float(ctx.time.real_delta)) if ctx is not None else 0.0
        for doc in docs:
            doc.clicked = set()
            doc.changed = set()
        shown = self.screens.names
        hud = [d for d in docs if d.hud and d.visible and d.name not in shown]
        screens = [self._documents[n] for n in shown if self._documents.get(n) is not None]
        now = {d.name for d in hud} | {d.name for d in screens}
        # Show and hide animations.
        for doc in hud + screens:
            if doc.name not in self._docs_shown:
                self._leaving.pop(doc.name, None)
                if doc.hide_animation:
                    doc.playing_now.pop(doc.hide_animation, None)
                if doc.show_animation in doc.animations:
                    doc.play(doc.show_animation)
        for name in self._docs_shown - now:
            doc = self._documents.get(name)
            if doc is not None and doc.hide_animation in doc.animations:
                doc.play(doc.hide_animation)
                self._leaving[name] = doc
        self._docs_shown = now
        leaving = [d for n, d in self._leaving.items() if n not in now]
        for doc in docs:
            doc.advance(dt)
        for doc in hud + screens + leaving:
            if doc.scene_events or doc.scene_values:
                self._apply_scene(doc)
        self._glide_shot(dt)
        self._prepared = (hud, screens, leaving)

    def _draw_documents(self):
        """Draws the HUD documents and those of the shown screens, as
        :meth:`_prepare_documents` left them."""
        prepared, self._prepared = getattr(self, "_prepared", None), None
        if prepared is None:
            return
        hud, screens, leaving = prepared
        before = self._screen_ctx
        try:
            # In the world and over entities first: under the screens.
            for doc in hud + screens:
                if doc.placement is not None:
                    self._draw_placed(doc, None if doc.hud else doc.name)
            for doc in hud:
                if doc.placement is None:
                    self._draw_document(doc, None)
            for doc in screens:
                if doc.placement is None:
                    self._draw_document(doc, doc.name)
            # On their way out: drawn on top, taking no clicks.
            self._frozen = True
            for doc in leaving:
                if doc.placement is not None:
                    self._draw_placed(doc, None)
                else:
                    self._draw_document(doc, None)
                if not doc.is_playing(doc.hide_animation):
                    del self._leaving[doc.name]
                    doc.playing_now.clear()
        finally:
            self._frozen = False
            self._screen_ctx = before

    # -- version 2: scene tracks and placement --

    def _apply_scene(self, doc):
        """What a document's scene keys do: camera shots, sounds, events,
        entities' animations and visibility."""
        ctx = self._host.ctx
        if ctx is None:
            return
        for target, prop, value, at, ease, after in doc.scene_events:
            try:
                if target == "@event":
                    ctx.publish(f"ui:{value}", doc.name)
                elif target == "@sound":
                    ctx.audio.play(value)
                elif target == "@camera":
                    self._start_shot(doc, value, ease, (after - at) if after is not None else 1.0)
                elif prop == "animation":
                    e = self._scene_entity(doc, target)
                    if e is not None:
                        e.play(value)
            except (KeyError, ValueError, TypeError, AttributeError) as exc:
                self._scene_warn(doc, f"{target} {prop} {value!r}: {exc}")
        for (target, prop), v in doc.scene_values.items():
            if target == "@camera" and prop == "fov":
                cam = ctx.camera
                if cam is not None:
                    cam.fov = float(v)
            elif prop == "visible":
                e = self._scene_entity(doc, target)
                if e is not None and e.visible != (float(v) > 0.5):
                    e.visible = float(v) > 0.5

    def _scene_warn(self, doc, message):
        said = doc.__dict__.setdefault("_scene_said", set())
        if message not in said:
            said.add(message)
            self._log("warn", f"UI document {doc.file}: {message}")

    def _scene_entity(self, doc, target):
        name = target[len("@entity/"):]
        e = self._host._by_name.get(name)
        if e is None:
            self._scene_warn(doc, f"{target}: there's no entity named {name!r}"
                             f"{_entity_suggestion(name, self._host._by_name)}")
        return e

    def _start_shot(self, doc, name, ease, span):
        """Moves the scene camera to the shot entity ``name``'s view: its
        camera's, or looking along its -Z. A key with a curve ease
        (``smooth``, ``out_cubic``...) glides there until the next key;
        others cut."""
        ctx = self._host.ctx
        cam = ctx.camera
        shot = self._host._by_name.get(name)
        if cam is None or shot is None:
            self._scene_warn(doc, f"@camera shot {name!r}: " + (
                "the scene has no camera" if cam is None else
                f"there's no entity named {name!r}"
                f"{_entity_suggestion(name, self._host._by_name)}"))
            return
        if shot.camera is not None and shot.camera._e is cam._e:
            self._shot = None
            return
        if shot.camera is not None:
            sc = shot.camera
            to = (tuple(sc.position), tuple(sc.target), float(sc.fov))
        else:
            pos = tuple(float(v) for v in shot.transform.position)
            f = _rotate_euler((0.0, 0.0, -1.0), shot.transform.rotation_euler)
            to = (pos, tuple(p + d for p, d in zip(pos, f)), float(cam.fov))
        n = _ease_name(ease or "")
        fn = EASINGS.get(n) if n not in ("", "step", "constant", "linear") else None
        if n in ("smooth", "auto"):
            fn = EASINGS.get("in_out_sine")
        start = (tuple(cam.position), tuple(cam.target), float(cam.fov))
        self._shot = {"cam": cam, "from": start, "to": to, "t": 0.0,
                      "span": max(float(span), 1e-3) if fn is not None else 0.0,
                      "fn": fn or (lambda f: 1.0)}
        self._glide_shot(0.0)

    def _glide_shot(self, dt):
        shot = self._shot
        if shot is None:
            return
        shot["t"] += dt
        f = 1.0 if shot["span"] <= 0 else min(shot["t"] / shot["span"], 1.0)
        w = shot["fn"](f) if f < 1.0 else 1.0
        (p0, t0, v0), (p1, t1, v1) = shot["from"], shot["to"]
        cam = shot["cam"]
        cam.position = tuple(a + (b - a) * w for a, b in zip(p0, p1))
        cam.target = tuple(a + (b - a) * w for a, b in zip(t0, t1))
        cam.fov = v0 + (v1 - v0) * w
        if f >= 1.0:
            self._shot = None

    def _placed_entities(self, p):
        """The entities a follow or world document is shown on."""
        pat, attr = p["entity"], p["attribute"]
        if not pat and not attr:
            return []
        hit = []
        for e in self._host.entities.values():
            if pat and not fnmatch.fnmatchcase(e.name, pat):
                continue
            if attr and attr not in e.attributes:
                continue
            hit.append(e)
        return hit

    def _draw_placed(self, doc, screen):
        p = doc.placement
        ctx = self._host.ctx
        cam = ctx.camera if ctx is not None else None
        if cam is None:
            return
        pw, ph = self._hud._pixels
        if pw <= 0 or ph <= 0:
            return
        doc.clicked_on = {}
        axes = cam._axes()
        eye = cam.position
        if p["mode"] == "follow":
            spots = []
            for e in self._placed_entities(p):
                if not e.visible:
                    continue
                at = tuple(a + b for a, b in zip(e.transform.position, p["offset"]))
                dist = math.dist(at, eye)
                if p["reach"] > 0 and dist > p["reach"]:
                    continue
                v = cam._view(at, pw / ph, axes)
                if v is None:
                    continue
                spots.append((dist, e, ((v[0] + 1.0) * 0.5 * pw, (1.0 - v[1]) * 0.5 * ph)))
            # Far ones first, so near ones draw over them.
            for _, e, (sx, sy) in sorted(spots, key=lambda t: -t[0]):
                self._draw_follow(doc, screen, e, sx, sy, p)
            return
        ents = self._placed_entities(p) if p["entity"] else [None]
        for e in ents:
            if e is not None and not e.visible:
                continue
            self._draw_world(doc, screen, e, p, cam, axes)

    def _draw_bound(self, doc, screen, entity, scale, pos):
        """Draws ``doc`` at the origin in design units, ``scale`` pixels
        each, with the cursor at ``pos``; returns the marks before it."""
        saved = (self._room, self._scale_fix, self._bind_entity, self._pos)
        self._room = (float(doc.design_size[0]), float(doc.design_size[1]))
        self._scale_fix, self._bind_entity, self._pos = scale, entity, pos
        clicked = set(doc.clicked)
        marks = self._marks()
        try:
            self._draw_document(doc, screen)
        finally:
            self._room, self._scale_fix, self._bind_entity, self._pos = saved
        if entity is not None:
            for name in doc.clicked - clicked:
                doc.clicked_on[name] = entity
        return marks

    def _draw_follow(self, doc, screen, entity, sx, sy, p):
        s = self._screen_scale() * p["scale"]
        dw, dh = doc.design_size
        ox, oy = sx - p["pivot"][0] * dw * s, sy - p["pivot"][1] * dh * s
        pos = self._pos
        local = None if pos is None else (pos[0] - ox, pos[1] - oy)
        n0, r0, f0 = self._draw_bound(doc, screen, entity, s, local)
        _shift_items(self._hud._items[n0:], ox, oy)
        rects = self._rects
        for i in range(r0, len(rects)):
            r = rects[i]
            rects[i] = (r[0] + ox, r[1] + oy, r[2], r[3])
        # Keys and gamepads reach its widgets where they're drawn.
        focus = self._focusables
        for i in range(f0, len(focus)):
            wid, r = focus[i]
            focus[i] = (wid, (r[0] + ox, r[1] + oy, r[2], r[3]))

    def _screen_scale(self):
        """Pixels per unit of a follow document at scale 1: as a 1280 × 720
        design on this screen."""
        w, h = self._hud._pixels
        s = min(w / 1280.0, h / 720.0)
        if self._settings is not None:
            s *= self._settings.ui_scale
        return max(s, 0.05)

    def _draw_world(self, doc, screen, entity, p, cam, axes):
        dw, dh = float(doc.design_size[0]), float(doc.design_size[1])
        width = p["width"] if p["width"] > 0 else 2.0
        height = width * dh / max(dw, 1e-6)
        base = (0.0, 0.0, 0.0)
        turn = tuple(math.radians(v) for v in p["rotation"])
        if entity is not None:
            base = tuple(float(v) for v in entity.transform.position)
            turn = tuple(a + b for a, b in zip(turn, entity.transform.rotation_euler))
        centre = tuple(a + b for a, b in zip(base, p["offset"]))
        f, cr, cu = axes
        if p["billboard"]:
            right, up = cr, cu
        else:
            right = _rotate_euler((1.0, 0.0, 0.0), turn)
            up = _rotate_euler((0.0, 1.0, 0.0), turn)
        eye = cam.position
        normal = (right[1] * up[2] - right[2] * up[1], right[2] * up[0] - right[0] * up[2],
                  right[0] * up[1] - right[1] * up[0])
        to_eye = tuple(e - c for e, c in zip(eye, centre))
        if sum(n * t for n, t in zip(normal, to_eye)) <= 0:
            return  # seen from behind
        pw, ph = self._hud._pixels
        quad = []
        for sx, sy in ((-0.5, 0.5), (0.5, 0.5), (0.5, -0.5), (-0.5, -0.5)):
            pt = tuple(c + r * sx * width + u * sy * height
                       for c, r, u in zip(centre, right, up))
            v = cam._view(pt, pw / ph, axes)
            if v is None:
                return  # partly behind the camera
            quad.append(((v[0] + 1.0) * 0.5 * pw, (1.0 - v[1]) * 0.5 * ph))
        across = max(math.dist(quad[0], quad[1]), math.dist(quad[3], quad[2]))
        s = max(0.25, min(4.0, across / max(dw, 1e-6)))
        m = _warp_from_rect(dw * s, dh * s, quad)
        if m is None:
            return
        inv = _warp_invert(m)
        reach = p["reach"] <= 0 or math.dist(eye, centre) <= p["reach"]
        local = None
        if self._pos is not None and inv is not None and reach:
            local = _warp_point(inv, *self._pos)
            if local is not None and not (0 <= local[0] <= dw * s and 0 <= local[1] <= dh * s):
                local = None
        frozen = self._frozen
        self._frozen = frozen or not reach
        try:
            n0, r0, f0 = self._draw_bound(doc, screen, entity, s, local)
        finally:
            self._frozen = frozen
        for item in self._hud._items[n0:]:
            had = item.get("warp")
            item["warp"] = list(m) if had is None else _warp_compose(m, had)
        del self._rects[r0:]
        # Keys and gamepads reach its widgets (in reach only: out of it
        # they took no input), stepping between them where they're seen.
        focus = self._focusables
        for i in range(f0, len(focus)):
            wid, (x, y, w, h) = focus[i]
            pts = [_warp_point(m, px, py) for px, py in
                   ((x, y), (x + w, y), (x + w, y + h), (x, y + h))]
            if any(pt is None for pt in pts):
                focus[i] = None
                continue
            xs, ys = [pt[0] for pt in pts], [pt[1] for pt in pts]
            focus[i] = (wid, (min(xs), min(ys), max(xs) - min(xs), max(ys) - min(ys)))
        focus[f0:] = [f for f in focus[f0:] if f is not None]
        if local is not None:
            xs, ys = [q[0] for q in quad], [q[1] for q in quad]
            self._rects.append((min(xs), min(ys), max(xs) - min(xs), max(ys) - min(ys)))

    def _draw_document(self, doc, screen):
        self._screen_ctx = None if screen is None else (None, screen)
        design, layouts = self.design_size, self._layouts
        saved = {}
        self.design_size = doc.design_size
        self._layouts = []
        try:
            for key, value in doc.theme.items():
                saved[key] = getattr(self.theme, key)
                if isinstance(value, list):
                    value = tuple(value)
                setattr(self.theme, key, value if value != "" else None)
            marks = self._marks()
            for i, node in enumerate(doc.nodes):
                self._draw_node(doc, node, (i,), True)
            whole = doc.props.get("")
            if whole:
                self._animate_items(marks, whole)
            # A widget inside an instance clicks the instance too
            # ("play.label" -> "play").
            for got in (doc.clicked, doc.changed):
                for name in [n for n in got if "." in n]:
                    parts = name.split(".")
                    got.update(".".join(parts[:i]) for i in range(1, len(parts)))
            doc.draw_error = None
        except (TypeError, ValueError, KeyError) as exc:
            if getattr(exc, "automata_error", None) is not None:
                raise  # a script's (an on_draw function), already reported
            if str(exc) != getattr(doc, "draw_error", None):
                self._log("error", f"UI document {doc.path}: {exc}")
            doc.draw_error = str(exc)
        finally:
            for key, value in saved.items():
                setattr(self.theme, key, value)
            self.design_size = design
            self._layouts = layouts

    def _marks(self):
        """Where this frame's HUD items, hit boxes and focus stops are up to."""
        return (len(self._hud._items), len(self._rects), len(self._focusables))

    def _draw_node(self, doc, node, path, top):
        props = doc.props.get(node["name"]) if node["name"] else None
        style = node["style"]
        if style and style.get("opacity", 1.0) is not None and float(
                style.get("opacity", 1.0)) != 1.0:
            # A style's opacity fades the node and everything in it.
            props = dict(props or {})
            props["opacity"] = float(props.get("opacity", 1.0)) * max(
                0.0, min(1.0, float(style["opacity"])))
        if not props:
            self._draw_node_now(doc, node, path, top, None)
            return
        marks = self._marks()
        self._draw_node_now(doc, node, path, top, props)
        self._animate_items(marks, props)

    def _animate_items(self, marks, props):
        """Moves, grows, turns and fades what was drawn since ``marks``."""
        n0, r0, f0 = marks
        items = self._hud._items[n0:]
        if not items:
            return
        s = self.scale
        dx, dy = float(props.get("x", 0.0)) * s, float(props.get("y", 0.0)) * s
        k = float(props.get("scale", 1.0))
        turn = math.radians(float(props.get("rotation", 0.0)))
        fade = float(props.get("opacity", 1.0))
        pivot = _items_middle(items) if (k != 1.0 or turn) else (0.0, 0.0)
        rects, focus = self._rects, self._focusables

        def box(r):
            px, py = pivot
            return (px + (r[0] - px) * k + dx, py + (r[1] - py) * k + dy, r[2] * k, r[3] * k)
        if k != 1.0:
            k = max(k, 0.0)
            for item in items:
                _scale_item(item, pivot, k)
        if dx or dy:
            _shift_items(items, dx, dy)
        if k != 1.0 or dx or dy:
            for i in range(r0, len(rects)):
                rects[i] = box(rects[i])
            for i in range(f0, len(focus)):
                focus[i] = (focus[i][0], box(focus[i][1]))
        if turn:
            centre = (pivot[0] + dx, pivot[1] + dy)
            for item in items:
                _turn_item(item, turn, centre)
        if fade != 1.0:
            fade = max(0.0, min(1.0, fade))
            for item in items:
                if item["k"] == "shape":
                    item["o"] = item.get("o", 1.0) * fade
                    continue
                for key in ("c", "shadow", "outline"):
                    c = item.get(key)
                    if c is not None:
                        item[key] = [c[0], c[1], c[2], c[3] * fade]
            if fade <= 0.01:
                # Gone: nothing of it takes clicks.
                del rects[r0:]
                del focus[f0:]

    def _draw_node_now(self, doc, node, path, top, props):
        name = node["name"]
        key = name or path
        hidden = doc.hidden.get(name) if name in doc.hidden else not node["visible"]
        if hidden:
            return
        if props and ("color" in props or "value" in props):
            node = dict(node)
            if "color" in props:
                node["color"] = list(props["color"])
        kind = node["kind"]
        bound = self._bind_entity
        wid = (doc.name, key) if bound is None else (doc.name, key, bound.id)
        w, h = node["width"], node["height"]
        anchor = (node["anchor"] or None) if top else None
        margin = (float(node["x"]), float(node["y"]))
        # Free nodes in a frame sit at their x, y from its corner.
        ox, oy = (self._frame[0], self._frame[1]) if top and self._frame else (0.0, 0.0)
        style = node["style"] or None
        x = y = None
        if kind in _UI_LAYOUTS:
            if top and anchor is None:
                x, y = margin[0] + ox, margin[1] + oy
            panel = node["panel"]
            if panel and node["color"]:
                panel = tuple(node["color"])
            title = self._doc_text(node["title"]) or None
            options = {"padding": float(node["padding"]), "anchor": anchor,
                       "margin": margin if anchor else 0.0,
                       "panel": False if style else panel, "id": wid}
            if kind != "stack":
                options["gap"] = float(node["gap"])
                options["title"] = title
            if kind == "row":
                options["columns"] = int(node["columns"]) or None
            n0 = len(self._hud._items)
            with getattr(self, kind)(x, y, w, h, **options) as scope:
                for i, child in enumerate(node["children"]):
                    self._draw_node(doc, child, path + (i,), False)
            if style:
                lay = scope._layout
                lw, lh = lay.size()
                fill = None
                if panel:
                    fill = _linear(self.theme.panel if panel is True else panel)
                back = self._style_item(node, lay.x, lay.y, lw, lh, fill)
                if back is not None:
                    s = self.scale
                    self._rects.append((lay.x * s, lay.y * s, lw * s, lh * s))
                    if title and kind != "stack":
                        size_ = self._size(None)
                        m = len(self._hud._items)
                        self._text(title, lay.x + 14, lay.y + 10 + size_ / 2, size_,
                                   self.theme.text_dim, "left")
                        back = [back] + self._hud._items[m:]
                        del self._hud._items[m:]
                    self._insert_items(n0, back if isinstance(back, list) else [back])
            return
        if kind == "frame":
            self._draw_frame(doc, node, path, top, anchor, margin, (ox, oy))
            return
        size = node["size"]
        if top:
            bw, bh = self._node_box(doc, node)
            if anchor is not None:
                x, y = self.place(anchor, bw, bh, margin)
            else:
                x, y = margin[0] + ox, margin[1] + oy
            if kind == "label":
                a = str(node["align"]).lower()
                x += bw / 2 if a in ("center", "centre") else bw if a == "right" else 0.0
        if kind in _UI_SHAPES:
            dw, dh = (120.0, 8.0) if kind == "line" else (100.0, 100.0)
            if top:
                bx, by, bw, bh = x, y, bw, bh
            elif self._layouts:
                bx, by, bw, bh = self._place(kind, None, None, w, h, dw, dh)
            else:
                return
            fill = _linear(self.theme.text if kind == "line" else self.theme.accent)
            item = self._style_item(node, bx, by, bw, bh, fill)
            if item is not None:
                self._insert_items(len(self._hud._items), [item])
            return
        # A style behind any other widget: where it will go.
        n0 = len(self._hud._items)
        styled_box = None
        if style:
            if top:
                lx = x - (bw / 2 if kind == "label" and str(node["align"]).lower() in (
                    "center", "centre") else bw if kind == "label" and str(
                        node["align"]).lower() == "right" else 0.0)
                styled_box = (lx, y, bw, bh)
            elif self._layouts:
                px, py, pw, ph = self._layouts[-1].peek(
                    None if w is None else float(w), None if h is None else float(h))
                nw, nh = self._node_box(doc, node)
                styled_box = (px, py, nw if pw is None else pw, nh if ph is None else ph)
        enabled = bool(node["enabled"]) and not doc.disabled.get(name, False)
        value = doc.values[key] if key in doc.values else doc.value(node)
        if bound is not None and node["bind"]:
            value = _ui_bound(bound, node["bind"], kind, value)
        if props and "value" in props:
            value = props["value"]
        if kind in ("label", "button"):
            value = self._doc_text(str(value))
        if kind == "label":
            self.label(str(value), x, y, size=size, color=node["color"], align=node["align"],
                       font=node["font"] or None)
        elif kind == "button":
            if self.button(str(value), x, y, w, h, id=wid, enabled=enabled, size=size) and name:
                doc.clicked.add(name)
        elif kind == "toggle":
            new = self.toggle(self._doc_text(node["text"]), bool(value), x, y, id=wid,
                              enabled=enabled, size=size)
            if new != bool(value):
                doc.values[key] = new
                if name:
                    doc.clicked.add(name)
                    doc.changed.add(name)
        elif kind == "slider":
            step = float(node["step"]) or None
            new = self.slider(float(value), x, y, w, h, min=float(node["min"]),
                              max=float(node["max"]), step=step, id=wid, enabled=enabled)
            if abs(new - float(value)) > 1e-9:
                doc.values[key] = new
                if name:
                    doc.changed.add(name)
        elif kind == "progress":
            top_value = float(node["max"])
            text = _ui_format(self._doc_text(node["text"]), float(value), top_value) or None
            self.progress(float(value), x, y, w, h, max=top_value, color=node["color"],
                          text=text)
        elif kind == "image":
            if value:
                slice_ = float(node["slice"] or 0.0)
                self.image(str(value), x, y, w, h,
                           color=tuple(node["color"]) if node["color"] else (1.0, 1.0, 1.0, 1.0),
                           fit=node["fit"] or ("slice" if slice_ > 0 else "stretch"),
                           region=node["region"] or None, slice=slice_ or None)
            elif self._layouts:
                self.space(w if w is not None else 64.0, h if h is not None else 64.0)
        elif kind == "space":
            if self._layouts:
                self.space(w, h)
        elif kind == "custom":
            c = self.canvas(w, h, x, y, id=wid, enabled=enabled)
            c.value = value
            c.label = self._doc_text(node["text"])
            c.name = name
            if node["color"]:
                c.color = tuple(node["color"])
            if c.clicked and name:
                doc.clicked.add(name)
            fn = doc.drawers.get(name) if name else None
            if fn is not None:
                try:
                    fn(c)
                except Exception as exc:  # the script's: report it, stop calling it
                    doc.drawers.pop(name, None)
                    code = getattr(fn, "__code__", None)
                    path_ = code.co_filename if code is not None else doc.path
                    self._host._failed(exc, path_, f"on_draw({name!r}) of ui/{doc.name}")
        if styled_box is not None:
            self._restyle(node, kind, n0, styled_box)

    def _restyle(self, node, kind, n0, box):
        """Draws a widget's style: in place of a button's or progress
        bar's box (keeping the colour it had: hovered, pressed...), behind
        anything else."""
        items = self._hud._items
        bx, by, bw, bh = box
        boxed = (kind in ("button", "progress") and len(items) >= n0 + 2
                 and items[n0]["k"] == "rect" and items[n0 + 1]["k"] == "rect")
        if boxed:
            inner = items[n0 + 1]
            s = self.scale
            # The box as drawn (pixels, centred) is the truth in a layout.
            bw, bh = items[n0]["w"] / s, items[n0]["h"] / s
            bx, by = items[n0]["x"] / s - bw / 2, items[n0]["y"] / s - bh / 2
            item = self._style_item(node, bx, by, bw, bh, tuple(inner["c"]))
            if item is None:
                return
            items[n0].clear()
            items[n0].update(item)
            del items[n0 + 1]
            if kind == "progress" and len(items) > n0 + 1 and items[n0 + 1]["k"] == "rect":
                # The fill, rounded to fit inside the style's corners.
                bar = items[n0 + 1]
                st = node["style"] or {}
                inset = 2.0 + max(float(st.get("border") or 0.0), 0.0)
                fx = bx + inset
                fw = max((bw - 2 * inset) * (bar["w"] / s) / max(bw - 4.0, 1e-6), 0.0)
                radii = [max(r - inset, 0.0) for r in _ui_radii(st)]
                fill = self._style_item({"kind": "rect", "style": {"radii": radii,
                                                                  "fill": None},
                                         "points": ()},
                                        fx, by + inset, fw, max(bh - 2 * inset, 0.0),
                                        tuple(bar["c"]), linear=True)
                if fill is not None:
                    bar.clear()
                    bar.update(fill)
            return
        item = self._style_item(node, bx, by, bw, bh, None)
        if item is not None:
            self._insert_items(n0, [item])

    def _insert_items(self, at, new):
        """Puts HUD items in at index ``at`` (behind what's after it),
        marked with the current screen's layer."""
        self._hud._items[at:at] = new
        name = self._current_screen()
        if name is not None:
            layer = self.screens._layer(name)
            if layer:
                self._layered.extend((item, layer) for item in new)

    def _style_item(self, node, x, y, w, h, fill, linear=False):
        """The HUD item drawing ``node``'s style in a box (UI units), or
        None when it paints nothing. ``fill`` (linear) is used when the
        style has none; its opacity is left to the node's fade."""
        st = node.get("style") or {}
        if not st and fill is None:
            return None
        conv = (lambda c: c) if linear else _linear
        own = _color_or_none(st.get("fill"), "a style's fill")
        grad = st.get("gradient")
        if grad and not grad.get("stops"):
            grad = None
        shadow = st.get("shadow")
        if shadow:
            shadow = dict(shadow)
            shadow["color"] = conv(_color_or_none(shadow.get("color"), "shadow color")
                                   or (0.0, 0.0, 0.0, 0.5))
        border_c = _color_or_none(st.get("border_color"), "border_color")
        style = _vector_style(
            fill=conv(own) if own is not None else fill,
            gradient=_ui_gradient(grad, conv) if grad else None,
            radius=_ui_radii(st), border=float(st.get("border") or 0.0),
            border_color=conv(border_c) if border_c is not None else _linear(self.theme.border),
            shadow=shadow or None, blur=float(st.get("blur") or 0.0))
        if (style["fill"] is None and style["gradient"] is None and style["border"] <= 0
                and style["shadow"] is None):
            return None
        kind = node.get("kind")
        pts = [tuple(p) for p in node.get("points") or ()]
        shape = ("ellipse" if kind == "ellipse" else "path" if kind == "path" and len(pts) >= 3
                 else "line" if kind == "line" and len(pts) >= 2 else "rect")
        s = self.scale
        hud = self._hud
        n = len(hud._items)
        hud._shape(shape, x * s, y * s, max(w, 0.0) * s, max(h, 0.0) * s, style,
                   pts if shape in ("path", "line") else None, s, srgb=False)
        return hud._items.pop() if len(hud._items) > n else None

    def _draw_frame(self, doc, node, path, top, anchor, margin, origin):
        """A frame: its style (or panel) behind children placed where they
        say inside it."""
        w, h = node["width"], node["height"]
        if top:
            fw = 320.0 if w is None else float(w)
            fh = 200.0 if h is None else float(h)
            if anchor is not None:
                fx, fy = self.place(anchor, fw, fh, margin)
            else:
                fx, fy = margin[0] + origin[0], margin[1] + origin[1]
        elif self._layouts:
            fx, fy, fw, fh = self._place("frame", None, None, w, h, 320.0, 200.0)
        else:
            return
        fill = None
        if node["panel"]:
            fill = _linear(tuple(node["color"]) if node["color"] else self.theme.panel)
        back = self._style_item(node, fx, fy, fw, fh, fill)
        if back is not None:
            self._insert_items(len(self._hud._items), [back])
            s = self.scale
            self._rects.append((fx * s, fy * s, fw * s, fh * s))
        frame, layouts = self._frame, self._layouts
        self._frame, self._layouts = (fx, fy, fw, fh), []
        try:
            for i, child in enumerate(node["children"]):
                self._draw_node(doc, child, path + (i,), True)
        finally:
            self._frame, self._layouts = frame, layouts

    def _node_box(self, doc, node):
        """The size of a widget placed on its own (anchored or at x, y)."""
        kind, w, h = node["kind"], node["width"], node["height"]
        size = self._size(node["size"])
        if kind == "label":
            text = self._doc_text(str(doc.value(node)))
            lines = text.split("\n")
            return max(_text_ems(line) for line in lines) * size, size * len(lines)
        if kind == "toggle":
            box = size * 1.2
            return box + size * 0.5 + _text_ems(self._doc_text(node["text"])) * size, box
        dw, dh = {"button": (160.0, 44.0), "slider": (200.0, 24.0), "progress": (200.0, 18.0),
                  "image": (64.0, 64.0), "custom": (100.0, 100.0), "rect": (100.0, 100.0),
                  "ellipse": (100.0, 100.0), "path": (100.0, 100.0), "line": (120.0, 8.0),
                  "frame": (320.0, 200.0)}.get(kind, (0.0, 0.0))
        return (float(dw if w is None else w), float(dh if h is None else h))

    def _doc_text(self, text):
        """A document's text in the player's language when it's a key of
        the string tables (``menu.play``), else as written."""
        strings = self._strings
        if text and strings is not None and strings.has(text):
            return strings(text)
        return text

    def space(self, width: float | None = None, height: float | None = None) -> None:
        """Empty room in a layout: ``height`` in a column, ``width`` in a
        row (a column's spacer fills its width)."""
        if not self._layouts:
            raise TypeError("ui.space only works inside ui.column(), ui.row() or ui.stack()")
        lay = self._layouts[-1]
        w = None if width is None else float(width)
        h = None if height is None else float(height)
        if lay.kind == "row":
            lay.next(w if w is not None else 0.0, h, 0.0, 0.0)
        else:
            lay.next(w, h if h is not None else 0.0, 0.0, 0.0)

    def _current_screen(self):
        ctx = self._screen_ctx
        if ctx is None:
            return None
        running = self._host._running
        owner = running[1].id if running else None
        return ctx[1] if ctx[0] == owner else None

    def _blocked(self):
        """Widgets drawn now are under a modal screen."""
        modal = self.screens.modal
        if modal is None:
            return False
        name = self._current_screen()
        return name is None or self.screens._layer(name) < self.screens._layer(modal)

    def _tag(self, start):
        """Marks HUD items from ``start`` on with the current screen's layer."""
        name = self._current_screen()
        if name is None:
            return
        layer = self.screens._layer(name)
        if layer:
            items = self._hud._items
            for item in items[start:]:
                self._layered.append((item, layer))

    # -- layouts --

    def column(self, x: float | None = None, y: float | None = None,
               width: float | None = None, height: float | None = None, *,
               gap: float = 10.0, padding: float = 0.0, anchor: str | None = None,
               margin: float | tuple[float, float] = 0.0, panel: bool | Color = False,
               title: str | None = None, id: Any = None) -> _LayoutScope:
        """Places the widgets drawn inside it one under another::

            with ctx.ui.column(width=300, anchor="center", panel=True, padding=24):
                ctx.ui.label("PAUSED", align="center")
                resume = ctx.ui.button("Resume")

        Widgets inside take no ``x, y`` and fill its ``width``. It goes at
        ``x, y``, or at ``anchor`` on the screen, or (inside another layout)
        where that one puts it. ``panel=True`` (or a colour) draws a backdrop
        that fits it, with an optional ``title``."""
        return self._layout("column", x, y, width, height, gap, padding, None, anchor,
                            margin, panel, title, id)

    def row(self, x: float | None = None, y: float | None = None,
            width: float | None = None, height: float | None = None, *,
            gap: float = 10.0, padding: float = 0.0, columns: int | None = None,
            anchor: str | None = None, margin: float | tuple[float, float] = 0.0,
            panel: bool | Color = False, title: str | None = None,
            id: Any = None) -> _LayoutScope:
        """Places the widgets drawn inside it side by side, left to right.
        With ``columns=n`` (and a width, given or from the layout around
        it) each widget gets an equal share."""
        return self._layout("row", x, y, width, height, gap, padding, columns, anchor,
                            margin, panel, title, id)

    def stack(self, x: float | None = None, y: float | None = None,
              width: float | None = None, height: float | None = None, *,
              padding: float = 0.0, anchor: str | None = None,
              margin: float | tuple[float, float] = 0.0, panel: bool | Color = False,
              id: Any = None) -> _LayoutScope:
        """Places the widgets drawn inside it on top of each other (an
        image with a label over it)."""
        return self._layout("stack", x, y, width, height, 0.0, padding, None, anchor,
                            margin, panel, None, id)

    def _layout(self, kind, x, y, w, h, gap, pad, columns, anchor, margin, panel, title, id):
        if (x is None) != (y is None):
            raise TypeError(f"ui.{kind}: give both x and y, or neither")
        if columns is not None and int(columns) < 1:
            raise ValueError("columns must be 1 or more")
        # Unnamed layouts are told apart by screen and anchor too, so one
        # appearing or going elsewhere doesn't hand its size to another.
        key = self._id(kind, (self._current_screen(), anchor), id)
        parent = self._layouts[-1] if self._layouts else None
        w = None if w is None else float(w)
        h = None if h is None else float(h)
        if anchor is not None:
            known = self._sizes.get(key, (0.0, 0.0))
            ox, oy = self.place(anchor, w if w is not None else known[0],
                                h if h is not None else known[1], margin)
        elif x is not None:
            ox, oy = float(x), float(y)
        elif parent is not None:
            # Inside another layout: its next slot (taken when this closes).
            ox, oy, w, h = parent.peek(w, h)
        else:
            ox, oy = 0.0, 0.0
        lay = _Layout(self, kind, key, ox, oy, w, h, float(gap), float(pad),
                      None if columns is None else int(columns), anchor, margin, panel, title)
        lay.parent = parent
        lay.items0 = len(self._hud._items)
        lay.rects0 = len(self._rects)
        lay.focus0 = len(self._focusables)
        self._layouts.append(lay)
        return _LayoutScope(self, lay)

    def _close(self, lay):
        if self._layouts and self._layouts[-1] is lay:
            self._layouts.pop()
        w, h = lay.size()
        if lay.anchor is not None:
            self._sizes[lay.key] = (w, h)
            x, y = self.place(lay.anchor, w, h, lay.margin)
            dx, dy = x - lay.x, y - lay.y
            if dx or dy:
                # The guess (last frame's size) was off: move what was drawn.
                s = self.scale
                _shift_items(self._hud._items[lay.items0:], dx * s, dy * s)
                rects = self._rects
                for i in range(lay.rects0, len(rects)):
                    rx, ry, rw, rh = rects[i]
                    rects[i] = (rx + dx * s, ry + dy * s, rw, rh)
                for i in range(lay.focus0, len(self._focusables)):
                    wid, (rx, ry, rw, rh) = self._focusables[i]
                    self._focusables[i] = (wid, (rx + dx * s, ry + dy * s, rw, rh))
                lay.x, lay.y = x, y
        if lay.panel is not False and lay.panel is not None:
            items = self._hud._items
            n = len(items)
            fill = self.theme.panel if lay.panel is True else lay.panel
            self._box(lay.x, lay.y, w, h, fill)
            if lay.title:
                size = self._size(None)
                self._text(lay.title, lay.x + 14, lay.y + 10 + size / 2, size,
                           self.theme.text_dim, "left")
            backdrop = items[n:]
            del items[n:]
            items[lay.items0:lay.items0] = backdrop
            s = self.scale
            self._rects.append((lay.x * s, lay.y * s, w * s, h * s))
        if lay.parent is not None and lay.anchor is None:
            lay.parent.next(w, h, w, h)

    def _place(self, kind, x, y, w, h, dw, dh):
        """A widget's (x, y, width, height) in UI units: as given, or from
        the layout it's drawn in."""
        if x is None or y is None:
            if x is not None or y is not None:
                raise TypeError(f"ui.{kind}: give both x and y, or neither")
            if not self._layouts:
                raise TypeError(f"ui.{kind} needs x and y, or to be inside ui.column(), "
                                "ui.row() or ui.stack()")
            return self._layouts[-1].next(None if w is None else float(w),
                                          None if h is None else float(h), dw, dh)
        return (float(x), float(y), float(dw if w is None else w), float(dh if h is None else h))

    def _press(self, wid, rect, enabled, focusable=True):
        """Hover / press tracking for one widget (``rect`` in UI units):
        (hovered, held, clicked, focused)."""
        if self._frozen:
            return False, False, False, False
        s = self.scale
        rect = (rect[0] * s, rect[1] * s, rect[2] * s, rect[3] * s)
        self._rects.append(rect)
        blocked = self._blocked()
        focused = False
        if focusable and enabled and not blocked:
            self._focusables.append((wid, rect))
            if self._autofocus and self._focus is None:
                self._focus, self._autofocus = wid, False
            focused = self._focus == wid
            if focused:
                self._focus_drawn = True
        pos = self._pos
        free = self._active is None or self._active == wid
        hot = enabled and not blocked and free and pos is not None and _inside(pos, rect)
        clicked = False
        if hot and self._pressed:
            self._active = wid
        if self._active == wid:
            self._live = True
            if not self._down:
                clicked = hot
                self._active = None
        if focused and self._activate:
            clicked = True
            self._activate = False
        return hot, self._active == wid, clicked, focused

    # -- drawing helpers (UI units in, pixels out) --

    def _ring(self, x, y, w, h):
        """The focus ring around a widget."""
        t, gap, c = 2.0, 1.0, self.theme.focus
        if self._scale_fix is not None and self._scale_fix < 1.0:
            # A document drawn small (a panel far off in the world, a
            # plate over an entity): the ring stays 2 pixels on screen.
            t, gap = 2.0 / self._scale_fix, 1.0 / self._scale_fix
        self._rect(x + w / 2, y - t / 2 - gap, w + 2 * t + 2 * gap, t, c)
        self._rect(x + w / 2, y + h + t / 2 + gap, w + 2 * t + 2 * gap, t, c)
        self._rect(x - t / 2 - gap, y + h / 2, t, h + 2 * gap, c)
        self._rect(x + w + t / 2 + gap, y + h / 2, t, h + 2 * gap, c)

    def _box(self, x, y, w, h, fill, border=True):
        if border:
            self._rect(x + w / 2, y + h / 2, w, h, self.theme.border)
            self._rect(x + w / 2, y + h / 2, max(w - 2, 0), max(h - 2, 0), fill)
        else:
            self._rect(x + w / 2, y + h / 2, w, h, fill)

    def _size(self, size, height=None):
        if size is not None:
            return float(size)
        t = float(self.theme.text_size)
        return t if height is None else min(t, height * 0.5)

    def _rect(self, x, y, w, h, color):
        s = self.scale
        n = len(self._hud._items)
        self._hud._rect(x * s, y * s, w * s, h * s, _linear(color))
        self._tag(n)

    def _text(self, text, x, y, size, color, align, shadow=None, outline=None, font=None):
        if shadow is not None and shadow is not True and shadow is not False:
            shadow = _linear(shadow)
        if outline is not None and outline is not True and outline is not False:
            outline = _linear(outline)
        if font is None:
            font = self.theme.font
        s = self.scale
        n = len(self._hud._items)
        self._hud._text(text, x * s, y * s, size * s, _linear(color), align, shadow, outline,
                        font)
        self._tag(n)

    # -- widgets --

    @property
    def mouse_over(self) -> bool:
        """The cursor is over a widget or panel (as drawn last frame), or
        a slider is being dragged. Same as ``ctx.input.mouse_over_ui``."""
        return self._over

    @property
    def focused(self) -> bool:
        """A widget has keyboard / gamepad focus."""
        return self._focus is not None

    def label(
        self,
        text: str,
        x: float | None = None,
        y: float | None = None,
        size: float | None = None,
        color: Color | None = None,
        align: str = "left",
        shadow: Any = None,
        font: str | None = None,
    ) -> None:
        """Text whose first line's top is at ``y``. ``align`` says where
        ``x`` is: ``"left"``, ``"center"`` or ``"right"`` (in a layout:
        where in its slot). ``font`` is a ``.ttf`` / ``.otf`` file (None:
        ``theme.font``). Labels don't take clicks."""
        size = self._size(size)
        text = str(text)
        lines = text.split("\n")
        if x is None or y is None:
            # The text can't be measured on every runner; estimate its width.
            est = max(_text_ems(line) for line in lines) * size
            x0, y, w, _ = self._place("label", x, y, None, None, est, size * len(lines))
            a = str(align).lower()
            x = x0 + (w / 2 if a in ("center", "centre") else w if a == "right" else 0.0)
        self._text(text, float(x), float(y) + size * len(lines) / 2.0, size,
                   self.theme.text if color is None else color, align, shadow, font=font)

    def button(
        self,
        text: str,
        x: float | None = None,
        y: float | None = None,
        width: float | None = None,
        height: float | None = None,
        *,
        id: Any = None,
        enabled: bool = True,
        size: float | None = None,
    ) -> bool:
        """A button (160 × 44 unless told otherwise, or as wide as its
        layout); True on the frame it's clicked (pressed and released on
        it) or activated with Enter / Space / the gamepad's south button
        while focused. Disabled buttons are dimmed and never click."""
        x, y, w, h = self._place("button", x, y, width, height, 160.0, 44.0)
        hot, held, clicked, focused = self._press(self._id("button", text, id), (x, y, w, h),
                                                  bool(enabled))
        t = self.theme
        if not enabled:
            fill = _dim(t.button, 0.6)
        elif held and hot:
            fill = t.press
        elif hot or held or (focused and self._key_mode):
            fill = t.hover
        else:
            fill = t.button
        self._box(x, y, w, h, fill)
        if focused and self._key_mode:
            self._ring(x, y, w, h)
        size = self._size(size, h)
        nudge = 1.0 if held and hot else 0.0
        self._text(text, x + w / 2, y + h / 2 + nudge, size,
                   t.text if enabled else t.text_dim, "center")
        return clicked

    def toggle(
        self,
        text: str,
        value: bool,
        x: float | None = None,
        y: float | None = None,
        *,
        id: Any = None,
        enabled: bool = True,
        size: float | None = None,
    ) -> bool:
        """A checkbox with ``text`` beside it. Returns the value after this
        frame: flipped when it's clicked (on the box or the text) or
        activated while focused."""
        size = self._size(size)
        box = size * 1.2
        # The text can't be measured on every runner; estimate its width.
        est = box + size * 0.5 + _text_ems(str(text)) * size
        x, y, w, h = self._place("toggle", x, y, None, None, est, box)
        hot, held, clicked, focused = self._press(self._id("toggle", text, id), (x, y, w, box),
                                                  bool(enabled))
        value = bool(value) != clicked
        t = self.theme
        if focused and self._key_mode:
            self._ring(x, y, w, box)
        edge = t.hover if hot else t.border
        self._rect(x + box / 2, y + box / 2, box, box, edge if enabled else _dim(edge))
        self._rect(x + box / 2, y + box / 2, box - 2, box - 2, t.track)
        if value:
            inner = box * 0.6
            self._rect(x + box / 2, y + box / 2, inner, inner,
                       t.accent if enabled else _dim(t.accent))
        self._text(text, x + box + size * 0.5, y + box / 2, size,
                   t.text if enabled else t.text_dim, "left")
        return value

    def slider(
        self,
        value: float,
        x: float | None = None,
        y: float | None = None,
        width: float | None = None,
        height: float | None = None,
        *,
        min: float = 0.0,
        max: float = 1.0,
        step: float | None = None,
        id: Any = None,
        enabled: bool = True,
    ) -> float:
        """A horizontal slider from ``min`` to ``max`` (200 × 24 unless
        told otherwise): press or drag on it, or focus it and press left /
        right, to set the value. Returns the value after this frame,
        clamped (and rounded to ``step`` if given). Label it with
        :meth:`label`."""
        lo, hi = float(min), float(max)
        if not hi > lo:
            raise ValueError("slider max must be more than min")
        x, y, w, h = self._place("slider", x, y, width, height, 200.0, 24.0)
        knob = h * 0.6
        hot, held, _, focused = self._press(self._id("slider", None, id), (x, y, w, h),
                                            bool(enabled))
        v = float(value)
        mouse = self.mouse_position
        if held and mouse is not None:
            span = w - knob
            k = 0.0 if span <= 0 else (mouse[0] - x - knob / 2) / span
            v = lo + (hi - lo) * k
        if focused and self._slide:
            v += self._slide * (float(step) if step else (hi - lo) / 20.0)
            self._slide = 0
        if step:
            v = lo + round((v - lo) / float(step)) * float(step)
        v = lo if v < lo else hi if v > hi else v
        t = self.theme
        k = (v - lo) / (hi - lo)
        if focused and self._key_mode:
            self._ring(x, y, w, h)
        track_h = h / 4
        cy = y + h / 2
        self._rect(x + w / 2, cy, w, track_h, t.track)
        fill = (w - knob) * k + knob / 2
        accent = t.accent if enabled else _dim(t.accent)
        self._rect(x + fill / 2, cy, fill, track_h, accent)
        kx = x + knob / 2 + (w - knob) * k
        self._rect(kx, cy, knob, h, t.hover if (hot or held) and enabled else t.border)
        self._rect(kx, cy, knob - 2, h - 2, accent)
        return v

    def progress(
        self,
        value: float,
        x: float | None = None,
        y: float | None = None,
        width: float | None = None,
        height: float | None = None,
        *,
        max: float = 1.0,
        color: Color | None = None,
        text: Any = None,
    ) -> None:
        """A bar filled ``value / max`` of the way (a health bar, a loading
        bar), 200 × 18 unless told otherwise. ``text`` is drawn on it;
        True shows the percentage. Progress bars don't take clicks."""
        x, y, w, h = self._place("progress", x, y, width, height, 200.0, 18.0)
        top = float(max)
        k = 0.0 if top <= 0 else float(value) / top
        k = 0.0 if k < 0 else 1.0 if k > 1 else k
        t = self.theme
        self._box(x, y, w, h, t.track)
        if k > 0:
            fw = (w - 4) * k
            self._rect(x + 2 + fw / 2, y + h / 2, fw, h - 4,
                       t.accent if color is None else color)
        if text is True:
            text = f"{round(k * 100)}%"
        if text:
            self._text(str(text), x + w / 2, y + h / 2, self._size(None, h * 1.5),
                       t.text, "center", outline=(0.0, 0.0, 0.0, 0.85))

    def panel(
        self,
        x: float,
        y: float,
        width: float,
        height: float,
        *,
        color: Color | None = None,
        title: str | None = None,
    ) -> None:
        """A backdrop for a group of widgets (draw it first). Clicks on it
        belong to the UI, like clicks on its widgets. Layouts draw their
        own with ``panel=True``."""
        x, y, w, h = float(x), float(y), float(width), float(height)
        s = self.scale
        self._rects.append((x * s, y * s, w * s, h * s))
        t = self.theme
        self._box(x, y, w, h, t.panel if color is None else color)
        if title:
            size = self._size(None)
            self._text(title, x + 14, y + 10 + size / 2, size, t.text_dim, "left")

    def image(
        self,
        path: str,
        x: float | None = None,
        y: float | None = None,
        width: float | None = None,
        height: float | None = None,
        color: Color = (1.0, 1.0, 1.0, 1.0),
        *,
        fit: str = "stretch",
        region: tuple[float, float, float, float] | None = None,
        slice: float | tuple[float, float, float, float] | None = None,
    ) -> None:
        """An image (project-relative path) over the rectangle (64 × 64
        unless told otherwise, or as wide as its layout), tinted by
        ``color``. ``fit``, ``region`` and ``slice`` are as for
        :meth:`Hud.image`: ``fit="contain"`` keeps its shape,
        ``fit="slice", slice=12`` makes a frame of any size from a small
        image, ``region=(0, 0, 32, 32)`` draws one icon of a sheet. Images
        don't take clicks; put a :meth:`button` behind one for that."""
        x, y, w, h = self._place("image", x, y, width, height, 64.0, 64.0)
        s = self.scale
        n = len(self._hud._items)
        self._hud._image(path, (x + w / 2) * s, (y + h / 2) * s, (w * s, h * s), _linear(color),
                         0.0, s, region, fit, slice)
        self._tag(n)

    def canvas(self, width: float | None = None, height: float | None = None,
               x: float | None = None, y: float | None = None, *, id: Any = None,
               enabled: bool = True, clip: bool = True) -> UiCanvas:
        """Room for a widget you draw yourself, placed like any other
        (at ``x, y``, or by the layout it's in; 100 × 100 unless told
        otherwise). Draw on the :class:`UiCanvas` it returns, in UI units
        from its top-left corner; it also says if it's hovered, held or
        clicked::

            c = ctx.ui.canvas(120, 120)
            c.circle(60, 60, 50, (0.1, 0.1, 0.1, 0.8))
            c.arc(60, 60, 50, 0, 360 * cooldown, (1, 0.8, 0.2, 1), width=8)
            if c.clicked:
                use_ability()

        What's drawn outside it is cut away (``clip=False`` lets it show).
        """
        x, y, w, h = self._place("canvas", x, y, width, height, 100.0, 100.0)
        wid = self._id("canvas", None, id)
        hot, held, clicked, _ = self._press(wid, (x, y, w, h), enabled, focusable=False)
        s = self.scale
        return UiCanvas(self, x, y, w, h, hot, held, clicked,
                        (x * s, y * s, w * s, h * s) if clip else None)


class UiCanvas:
    """A widget you draw yourself: what :meth:`Ui.canvas` returns, and what
    a UI document's Custom widget hands its :meth:`UiScreen.on_draw`
    function.

    Coordinates are UI units from its top-left corner (``width`` and
    ``height`` are its size); colours are like the other widgets'
    (sRGB, 0 to 1). ``color`` is the widget's colour (the theme's accent
    unless the document sets one), the default for shapes.
    """

    def __init__(self, ui, x, y, w, h, hovered=False, pressed=False, clicked=False, clip=None):
        self._ui = ui
        self.x, self.y = float(x), float(y)
        #: Its size in UI units.
        self.width, self.height = float(w), float(h)
        #: The cursor is over it / the mouse is held on it / it was clicked.
        self.hovered, self.pressed, self.clicked = hovered, pressed, clicked
        #: A Custom widget's value (what ``screen.set`` gave it), its text
        #: (``label``) and name; None / "" for :meth:`Ui.canvas`.
        self.value: Any = None
        self.label = ""
        self.name = ""
        self.color: Color = tuple(ui.theme.accent)
        #: Real seconds the UI has run: for things that move by themselves.
        self.time = ui._now
        self._clip = clip

    def __repr__(self):
        return f"UiCanvas({self.width:g} × {self.height:g})"

    @property
    def size(self) -> tuple[float, float]:
        return (self.width, self.height)

    @property
    def center(self) -> tuple[float, float]:
        return (self.width / 2.0, self.height / 2.0)

    @property
    def mouse(self) -> tuple[float, float] | None:
        """The cursor in the canvas's units (from its top-left), or None."""
        pos = self._ui._pos
        if pos is None:
            return None
        s = self._ui.scale
        return (pos[0] / s - self.x, pos[1] / s - self.y)

    def _draw(self, fn):
        ui = self._ui
        hud = ui._hud
        n = len(hud._items)
        before = hud._clip
        if self._clip is not None:
            hud._clip = _clip_meet(before, self._clip)
        try:
            fn(ui.scale, (self.x + 0.0) * ui.scale, (self.y + 0.0) * ui.scale)
        finally:
            hud._clip = before
        ui._tag(n)

    def _colour(self, color):
        return _linear(self.color if color is None else color)

    def rect(self, x: float, y: float, width: float, height: float, color: Color | None = None,
             radius: float = 0.0, border: float | None = None) -> None:
        """A rectangle with its top-left corner at ``(x, y)``: filled, or
        its edge ``border`` thick; ``radius`` rounds its corners."""
        def go(s, ox, oy):
            w, h = float(width) * s, float(height) * s
            if w <= 0 or h <= 0:
                return
            cx, cy = ox + (float(x) + float(width) / 2) * s, oy + (float(y) + float(height) / 2) * s
            b = None if border is None else _positive(border, "border") * s
            r = _positive(radius, "radius", zero=True) * s
            if r <= 0 and b is None:
                self._ui._hud._rect(cx, cy, w, h, self._colour(color))
            else:
                self._ui._hud._quads(cx, cy, _q_rounded(w, h, r, b), self._colour(color))
        self._draw(go)

    def line(self, x1: float, y1: float, x2: float, y2: float, color: Color | None = None,
             width: float = 2.0) -> None:
        """A straight line ``width`` thick."""
        self.polyline(((x1, y1), (x2, y2)), color, width)

    def polyline(self, points, color: Color | None = None, width: float = 2.0,
                 closed: bool = False) -> None:
        """Lines through ``points`` (``[(x, y), ...]``); ``closed`` joins the
        ends. A graph, a path, an outline."""
        def go(s, ox, oy):
            pts = [(ox + px, oy + py) for px, py in _points(points, s)]
            if len(pts) < 2:
                return
            q = _q_polyline(pts, _positive(width, "width") * s, closed, pts[0][0], pts[0][1])
            self._ui._hud._quads(pts[0][0], pts[0][1], q, self._colour(color))
        self._draw(go)

    def circle(self, x: float, y: float, radius: float, color: Color | None = None,
               width: float | None = None) -> None:
        """A filled circle centred at ``(x, y)``, or a ring ``width`` thick."""
        self.arc(x, y, radius, 0.0, 360.0, color, width)

    def arc(self, x: float, y: float, radius: float, start: float, end: float,
            color: Color | None = None, width: float | None = None) -> None:
        """Part of a circle from ``start`` to ``end`` degrees, clockwise
        from the top: a pie slice, or a band ``width`` thick (see
        :meth:`Hud.arc`)."""
        def go(s, ox, oy):
            r = _positive(radius, "radius", zero=True) * s
            w = None if width is None else _positive(width, "width") * s
            self._ui._hud._quads(ox + float(x) * s, oy + float(y) * s,
                                 _q_arc(r, float(start), float(end), w), self._colour(color))
        self._draw(go)

    def polygon(self, points, color: Color | None = None) -> None:
        """A filled polygon through ``points`` (may be concave, but not
        cross itself)."""
        def go(s, ox, oy):
            pts = [(ox + px, oy + py) for px, py in _points(points, s)]
            if len(pts) < 3:
                return
            bx, by = pts[0]
            self._ui._hud._quads(bx, by, _q_polygon([(px - bx, py - by) for px, py in pts]),
                                 self._colour(color))
        self._draw(go)

    def image(self, path: str, x: float = 0.0, y: float = 0.0, width: float | None = None,
              height: float | None = None, color: Color = (1.0, 1.0, 1.0, 1.0), *,
              fit: str = "stretch", region: tuple[float, float, float, float] | None = None,
              slice: float | tuple[float, float, float, float] | None = None,
              rotation: float = 0.0) -> None:
        """An image with its top-left corner at ``(x, y)``, ``width`` ×
        ``height`` (None: the rest of the canvas). ``fit``, ``region`` and
        ``slice`` as for :meth:`Hud.image`; ``rotation`` in degrees,
        clockwise, about its centre."""
        def go(s, ox, oy):
            w = self.width - float(x) if width is None else float(width)
            h = self.height - float(y) if height is None else float(height)
            if w <= 0 or h <= 0:
                return
            self._ui._hud._image(path, ox + (float(x) + w / 2) * s, oy + (float(y) + h / 2) * s,
                                 (w * s, h * s), _linear(color), math.radians(float(rotation)),
                                 s, region, fit, slice)
        self._draw(go)

    def text(self, text: Any, x: float, y: float, size: float | None = None,
             color: Color | None = None, align: str = "left", font: str | None = None) -> None:
        """Text with ``align`` saying where ``x`` is on it (``"left"``,
        ``"center"``, ``"right"``), centred on ``y``; ``size`` the theme's
        unless given, ``color`` the theme's text colour unless given."""
        ui = self._ui

        def go(s, ox, oy):
            ui._hud._text(str(text), ox + float(x) * s, oy + float(y) * s,
                          ui._size(size) * s, _linear(ui.theme.text if color is None else color),
                          align, None, None, font if font is not None else ui.theme.font)
        self._draw(go)

    def clip(self, x: float, y: float, width: float, height: float) -> "_CanvasClip":
        """Only what's drawn inside this part of the canvas shows, while the
        ``with`` lasts."""
        s = self._ui.scale
        rect = ((self.x + float(x)) * s, (self.y + float(y)) * s, max(float(width), 0.0) * s,
                max(float(height), 0.0) * s)
        return _CanvasClip(self, rect)


class _CanvasClip:
    __slots__ = ("_canvas", "_rect", "_before")

    def __init__(self, canvas, rect):
        self._canvas, self._rect, self._before = canvas, rect, None

    def __enter__(self):
        self._before = self._canvas._clip
        self._canvas._clip = _clip_meet(self._before, self._rect)
        return self._canvas

    def __exit__(self, *exc):
        self._canvas._clip = self._before
        return False


def _items_middle(items):
    """The middle of what HUD items cover (pixels), roughly for text."""
    x0 = y0 = math.inf
    x1 = y1 = -math.inf

    def take(ax, ay, bx, by):
        nonlocal x0, y0, x1, y1
        x0, y0, x1, y1 = min(x0, ax), min(y0, ay), max(x1, bx), max(y1, by)
    for it in items:
        x, y, k = it["x"], it["y"], it["k"]
        if k in ("rect", "img") and "w" in it:
            take(x - it["w"] / 2, y - it["h"] / 2, x + it["w"] / 2, y + it["h"] / 2)
        elif k == "shape":
            take(x, y, x + it["w"], y + it["h"])
        elif k == "quads" and it["q"]:
            q = it["q"]
            take(x + min(q[0::2]), y + min(q[1::2]), x + max(q[0::2]), y + max(q[1::2]))
        elif k == "text":
            lines = it["text"].split("\n")
            size = it["size"]
            w = max(_text_ems(line) for line in lines) * size
            a = it.get("align", "left")
            left = x - w / 2 if a == "center" else x - w if a == "right" else x
            take(left, y - size * len(lines) / 2, left + w, y + size * len(lines) / 2)
        else:
            take(x, y, x, y)
    if x0 > x1:
        return (0.0, 0.0)
    return ((x0 + x1) / 2, (y0 + y1) / 2)


def _scale_item(item, pivot, k):
    """Grows a HUD item ``k`` times about ``pivot`` (pixels)."""
    px, py = pivot
    item["x"] = px + (item["x"] - px) * k
    item["y"] = py + (item["y"] - py) * k
    kind = item["k"]
    if kind == "rect":
        item["w"] *= k
        item["h"] *= k
    elif kind == "img":
        if "w" in item:
            item["w"] *= k
            item["h"] *= k
        else:
            item["s"] = item.get("s", 1.0) * k
        if "fit" in item:
            item["px"] = item.get("px", 1.0) * k
    elif kind == "text":
        item["size"] = max(item["size"] * k, 1e-3)
    elif kind == "quads":
        item["q"] = [v * k for v in item["q"]]
    elif kind == "shape":
        item["w"] *= k
        item["h"] *= k
        for key in ("r", "pts"):
            if key in item:
                item[key] = [v * k for v in item[key]]
        for key in ("bw", "blur"):
            if key in item:
                item[key] *= k
        if "sh" in item:
            sh = item["sh"]
            item["sh"] = [sh[0] * k, sh[1] * k, sh[2] * k, sh[3] * k] + sh[4:]
    clip = item.get("clip")
    if clip is not None:
        item["clip"] = [px + (clip[0] - px) * k, py + (clip[1] - py) * k, clip[2] * k,
                        clip[3] * k]
    turn = item.get("turn")
    if turn is not None:
        item["turn"] = [turn[0], px + (turn[1] - px) * k, py + (turn[2] - py) * k]


def _turn_item(item, angle, centre):
    """Turns a HUD item ``angle`` radians (clockwise) about ``centre``; one
    already turned keeps its turn on top."""
    turn = item.get("turn")
    if turn is None:
        item["turn"] = [angle, centre[0], centre[1]]
        return
    a, tx, ty = turn
    sin, cos = math.sin(angle), math.cos(angle)
    ddx, ddy = tx - centre[0], ty - centre[1]
    nx, ny = centre[0] + ddx * cos - ddy * sin, centre[1] + ddx * sin + ddy * cos
    _shift_items((item,), nx - tx, ny - ty)
    item["turn"] = [a + angle, nx, ny]


class _LayoutScope:
    """What :meth:`Ui.column`, :meth:`Ui.row` and :meth:`Ui.stack` return:
    use it with ``with``."""

    __slots__ = ("_ui", "_layout")

    def __init__(self, ui, layout):
        self._ui = ui
        self._layout = layout

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self._ui._close(self._layout)
        return False

    @property
    def width(self) -> float | None:
        """The layout's inside width (None: fits its contents)."""
        return self._layout.inner_w


def _linear(c):
    """An sRGB colour as the linear one the HUD blends with."""
    r, g, b, a = _rgba(c)

    def ch(v):
        return v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4

    return (ch(r), ch(g), ch(b), a)


def _inside(pos, rect):
    x, y, w, h = rect
    return x <= pos[0] < x + w and y <= pos[1] < y + h


def _prefab_path(prefab):
    """``ctx.scene.spawn``'s prefab argument as a ``/``-separated path."""
    path = getattr(prefab, "path", prefab) if not isinstance(prefab, str) else prefab
    try:
        path = os.fspath(path)
    except TypeError:
        raise TypeError(
            f"spawn takes a prefab file's path like 'prefabs/coin.prefab', not {prefab!r}"
        ) from None
    if not isinstance(path, str) or not path:
        raise TypeError(f"spawn takes a prefab file's path like 'prefabs/coin.prefab', not {prefab!r}")
    return path.replace("\\", "/")


class SceneView:
    """``ctx.scene``: entities by name, by id, or all of them."""

    def __init__(self, host):
        self._host = host

    def find(self, name: str) -> Entity | None:
        """The entity with this name, or None."""
        return self._host._by_name.get(name)

    def __getitem__(self, name):
        e = self.find(name)
        if e is None:
            raise KeyError(f"no entity named {name!r}{_entity_suggestion(name, self._host._by_name)}")
        return e

    def __iter__(self):
        return iter(list(self._host.entities.values()))

    def __len__(self):
        return len(self._host.entities)

    def __contains__(self, name):
        return name in self._host._by_name

    def names(self) -> list[str]:
        return [e.name for e in self._host.entities.values()]

    def by_id(self, entity_id: int) -> Entity | None:
        """The entity with this id (as in ``Hit.entity.id``), or None."""
        return self._host.entities.get(entity_id)

    def spawn(
        self,
        prefab: Any,
        position: Iterable[float] | None = None,
        rotation: Iterable[float] | None = None,
        scale: Iterable[float] | None = None,
        name: str | None = None,
        attributes: dict[str, Any] | None = None,
        owner: Any = None,
    ) -> Entity:
        """Adds a prefab's entities to the running scene and returns the
        root's handle right away.

        ``prefab`` is a ``.prefab`` file's path, relative to the scene's
        folder (``"prefabs/coin.prefab"``); ``run_scene`` also takes an
        ``at.Prefab`` or ``at.Entity``. ``position`` places the root (the
        other entities keep their offsets from it); ``rotation`` (Euler
        radians), ``scale`` and ``name`` set the root's, and
        ``attributes`` are set on it over the prefab's own.

        The new entity exists from the next frame: then its script starts,
        it shows in ``ctx.scene`` with all of the prefab's values, and
        writes made to the handle this frame are applied. Until then the
        handle reads back what you gave here. Its ``id`` stays the same for
        its whole life. A missing prefab file raises ``FileNotFoundError``.

        In a network game, the server's spawns of a prefab file whose
        first entity has a Network Object appear for every player, and
        ``owner`` (a player, or their id) is who simulates an ``"owner"``
        one: ``ctx.scene.spawn("prefabs/player.prefab", owner=msg.sender)``.
        """
        return self._host.spawn(prefab, position, rotation, scale, name, attributes, owner)

    @property
    def entity_count(self) -> int:
        return len(self._host.entities)

    if not TYPE_CHECKING:  # type checkers flag misspelt names instead
        def __getattr__(self, name):
            return self._host.backend.extra("scene", name)


class Message:
    """What a channel subscriber receives.

    ``channel`` is the full channel name, ``data`` what was published and
    ``ctx`` the usual ``ctx``. Animation events also set ``entity`` (whose
    animation it was), ``event`` (the event's name) and ``clip``. Network
    messages (``net:<name>``) set ``sender``: the id of the player who sent
    it (see :class:`Net`).
    """

    __slots__ = ("channel", "data", "entity", "event", "clip", "ctx", "sender")

    channel: str
    data: Any
    entity: Entity | None
    event: str | None
    clip: str | None
    ctx: Context | None
    sender: int | None

    def __init__(self, channel, data=None, entity=None, event=None, clip=None, sender=None):
        self.channel = channel
        self.data = data
        self.entity = entity
        self.event = event
        self.clip = clip
        self.ctx = None
        self.sender = sender

    def __repr__(self):
        extra = f", data={self.data!r}" if self.data is not None else ""
        return f"Message({self.channel!r}{extra})"


def _fn_key(fn):
    """What makes two subscriptions the same function: plain functions by
    where they're written (so subscribing again after a hot reload, or from
    ``update`` every frame, doesn't add another), anything else by
    equality."""
    code = getattr(fn, "__code__", None)
    if code is not None and isinstance(fn, types.FunctionType) and fn.__closure__ is None:
        return (fn.__module__, fn.__qualname__, code.co_firstlineno)
    return fn


class Subscription:
    """A ``ctx.subscribe`` registration; ``cancel()`` ends it."""

    __slots__ = ("pattern", "fn", "key", "script", "owner", "active", "_host", "_wild")

    def __init__(self, host, pattern, fn, script, owner):
        self._host = host
        self.pattern = pattern
        self.fn = fn
        self.key = _fn_key(fn)
        self.script = script
        self.owner = owner
        self.active = True
        self._wild = any(c in pattern for c in "*?[")

    def matches(self, channel: str) -> bool:
        if self._wild:
            return fnmatch.fnmatchcase(channel, self.pattern)
        return channel == self.pattern

    def cancel(self) -> None:
        """Stops delivering to this subscriber."""
        if self.active:
            self.active = False
            self._host._subs = [s for s in self._host._subs if s is not self]

    def __repr__(self):
        name = getattr(self.fn, "__qualname__", repr(self.fn))
        return f"Subscription({self.pattern!r}, {name})"



# --------------------------------------------------------------------------
# Keys: ctx.get / set / scan / keys / ref
# --------------------------------------------------------------------------


def _wild(text):
    return any(c in text for c in "*?[")


def _entity_suggestion(name, names):
    """``; did you mean 'Player'?`` for a scene lookup that found nothing."""
    if not isinstance(name, str):
        return ""
    starting = sorted(n for n in names if n.startswith(name))
    if starting:
        shown = ", ".join(repr(n) for n in starting[:3]) + (", ..." if len(starting) > 3 else "")
        return (f"; there are {shown}: get them all with "
                f"[e for e in ctx.scene if e.name.startswith({name!r})]")
    return _did_you_mean(name, names)


_ENTITY_WARNED: set = set()


def _unknown_entity_attribute(entity, name):
    """Warns that a script set ``entity.<name>``, which isn't an entity's."""
    frame = sys._getframe(2)
    key = (frame.f_code.co_filename, frame.f_lineno, name)
    if key in _ENTITY_WARNED:
        return
    _ENTITY_WARNED.add(key)
    if name in ("position", "rotation", "rotation_euler", "scale"):
        tip = f"use entity.transform.{name}"
    else:
        near = difflib.get_close_matches(name, sorted(_ENTITY_FIELDS), n=1, cutoff=0.7)
        tip = (f"did you mean entity.{near[0]}?" if near else
               f"keep your own values in entity.state[{name!r}] (this script's) or "
               f"entity.attributes[{name!r}] (every script's, shown in the Inspector)")
    message = (f"{os.path.basename(frame.f_code.co_filename)}:{frame.f_lineno}: entities have "
               f"no {name!r}, so setting entity.{name} changes nothing in the game; {tip}")
    host = entity.__dict__.get("_host")
    backend = getattr(host, "backend", None)
    if backend is not None:
        backend.log("warn", message)
    else:
        print(message, file=sys.stderr)


def _did_you_mean(word, options):
    near = difflib.get_close_matches(word, sorted(set(options)), n=1, cutoff=0.6)
    return f"; did you mean {near[0]!r}?" if near else ""


def _play_clip(anim, clip):
    anim.play(clip)


def _set_attr(anim, name, value):
    setattr(anim, name, value)


# component -> (handle getter, what's missing, {field: (getter, setter or None)})
_ANIMATION_FIELDS = {
    "clip": (lambda a: a.clip, _play_clip),
    "time": (lambda a: a.time, lambda a, v: _set_attr(a, "time", v)),
    "speed": (lambda a: a.speed, lambda a, v: _set_attr(a, "speed", v)),
    "root_motion": (lambda a: a.root_motion, lambda a, v: _set_attr(a, "root_motion", v)),
    "playing": (lambda a: a.playing, None),
    "looping": (lambda a: a.looping, None),
    "duration": (lambda a: a.duration, None),
    "clips": (lambda a: a.clips, None),
    "springs": (lambda a: a.springs, None),
    "graph": (lambda a: a.graph, lambda a, v: _set_attr(a, "graph", v)),
    "state": (lambda a: a.state, None),
}
_TRANSFORM_FIELDS = {
    "position": (lambda t: t.position, lambda t, v: _set_attr(t, "position", v)),
    "rotation": (lambda t: t.rotation_euler, lambda t, v: _set_attr(t, "rotation_euler", v)),
    "scale": (lambda t: t.scale, lambda t, v: _set_attr(t, "scale", v)),
}
_FIELD_ALIASES = {("transform", "rotation_euler"): "rotation"}
_JOINT_FIELDS = {
    "angle": (lambda j: j.angle, None),
    "value": (lambda j: j.value, None),
    "attached": (lambda j: j.attached, None),
    "broken": (lambda j: j.broken, None),
    "force": (lambda j: j.force, None),
    "kind": (lambda j: j.kind, None),
    "connected": (lambda j: j.connected, lambda j, v: _set_attr(j, "connected", v)),
    "enabled": (lambda j: j.enabled, lambda j, v: _set_attr(j, "enabled", v)),
    "motor_speed": (lambda j: j.motor_speed, lambda j, v: _set_attr(j, "motor_speed", v)),
    "motor_target": (lambda j: j.motor_target, lambda j, v: _set_attr(j, "motor_target", v)),
    "limits": (lambda j: j.limits, lambda j, v: _set_attr(j, "limits", v)),
    "break_force": (lambda j: j.break_force, lambda j, v: _set_attr(j, "break_force", v)),
}
_ZONE_FIELDS = {
    "kind": (lambda z: z.kind, None),
    "falloff": (lambda z: z.falloff, None),
    "enabled": (lambda z: z.enabled, lambda z, v: _set_attr(z, "enabled", v)),
    "strength": (lambda z: z.strength, lambda z, v: _set_attr(z, "strength", v)),
    "direction": (lambda z: z.direction, lambda z, v: _set_attr(z, "direction", v)),
}
_HIT_VOLUME_FIELDS = {
    "active": (lambda h: h.active, lambda h, v: _set_attr(h, "active", v)),
    "activations": (lambda h: h.activations, None),
}
_MOTOR_FIELDS = {
    name: (lambda m, n=name: getattr(m, n), lambda m, v, n=name: _set_attr(m, n, v))
    for name in (
        "speed", "acceleration", "deceleration", "air_control", "turn_speed",
        "jump_speed", "gravity", "max_fall_speed", "coyote_time", "jump_buffer",
    )
}
_MOTOR_FIELDS["grounded"] = (lambda m: m.grounded, None)
_MOTOR_FIELDS["velocity"] = (lambda m: m.velocity, lambda m, v: _set_attr(m, "velocity", v))
_VEHICLE_FIELDS = {
    "throttle": (lambda v: v.throttle, lambda v, x: _set_attr(v, "throttle", x)),
    "steer": (lambda v: v.steer, lambda v, x: _set_attr(v, "steer", x)),
    "brake": (lambda v: v.brake, lambda v, x: _set_attr(v, "brake", x)),
    "controls": (lambda v: v.controls, lambda v, x: _set_attr(v, "controls", x)),
    "speed": (lambda v: v.speed, None),
    "grounded": (lambda v: v.grounded, None),
    "steering": (lambda v: v.steering, None),
}
COMPONENTS = {
    "animation": (lambda e: e.animation, "no Animation (or its model isn't animated)",
                  _ANIMATION_FIELDS),
    "transform": (lambda e: e.transform, "no Transform", _TRANSFORM_FIELDS),
    "joint": (lambda e: e.joint, "no Joint", _JOINT_FIELDS),
    "zone": (lambda e: e.zone, "no ForceZone", _ZONE_FIELDS),
    "motor": (lambda e: e.motor, "no CharacterMotor", _MOTOR_FIELDS),
    "hit_volume": (lambda e: e.hit_volume, "no HitVolume", _HIT_VOLUME_FIELDS),
    "vehicle": (lambda e: e.vehicle, "no Vehicle", _VEHICLE_FIELDS),
    "attr": (lambda e: e.attributes, "no attributes", None),  # fields: its attributes
}


class FieldRef:
    """``ctx.ref("Player:animation:speed")``: one value, looked up again on
    every read. ``value`` (or ``get()`` / ``set(v)``) reads and writes it."""

    __slots__ = ("key", "_store", "_entity", "_component", "_field")

    def __init__(self, store, key, entity, component, field):
        self._store = store
        self.key = key
        self._entity = entity
        self._component = component
        self._field = field

    def get(self) -> Any:
        return self._store._read_field(self.key, self._entity, self._component, self._field)

    def set(self, value: Any) -> None:
        self._store._write_field(self.key, self._entity, self._component, self._field, value)

    @property
    def value(self) -> Any:
        return self.get()

    @value.setter
    def value(self, v: Any) -> None:
        self.set(v)

    def __repr__(self):
        return f"FieldRef({self.key!r})"


class ComponentRef:
    """``ctx.ref("Player:animation")``: the component's handle, looked up
    again on every use, so it's safe to keep from ``start``. Use it like
    the handle itself (``ref.play("Run")``, ``ref.position``)."""

    __slots__ = ("key", "_store", "_entity", "_component")

    def __init__(self, store, key, entity, component):
        object.__setattr__(self, "_store", store)
        object.__setattr__(self, "key", key)
        object.__setattr__(self, "_entity", entity)
        object.__setattr__(self, "_component", component)

    def resolve(self) -> Any:
        """The component's handle this frame."""
        return self._store._component_of(self.key, self._entity, self._component)

    def __getattr__(self, name):
        return getattr(self.resolve(), name)

    def __setattr__(self, name, value):
        setattr(self.resolve(), name, value)

    def __getitem__(self, name):
        return self.resolve()[name]

    def __setitem__(self, name, value):
        self.resolve()[name] = value

    def __repr__(self):
        return f"ComponentRef({self.key!r})"


class KeyStore:
    """Engine state by key, Redis style: ``entity:component:field``.

    Components are ``animation``, ``transform`` and ``attr``::

        ctx.get("Player:animation:clip")           # "Run"
        ctx.set("Player:animation:speed", 1.5)
        ctx.get("Player:attr:health")
        ctx.get("Player:transform:position")
        for anim in ctx.scan("Enemy_*:animation"):
            anim.play("Dance", fade=0.3)
        speed = ctx.ref("Player:animation:speed")   # keep it from start()

    ``get`` / ``set`` / ``ref`` take one exact key; ``scan`` and ``keys``
    take ``*`` and ``?`` wildcards. A name two entities share is an error
    for ``get`` (``scan`` returns both), and a wrong key's error suggests
    the nearest right one.
    """

    def __init__(self, host):
        self._host = host
        self._parsed = {}

    # --- parsing and lookup -----------------------------------------------

    def _split(self, key, exact):
        parts = self._parsed.get(key)
        if parts is None:
            if not isinstance(key, str):
                raise TypeError(f"keys are strings like 'Player:animation:clip', not {key!r}")
            parts = tuple(key.split(":"))
            if len(parts) > 3 or not all(parts):
                raise KeyError(
                    f"{key!r} isn't a key: keys are 'entity', 'entity:component' or "
                    f"'entity:component:field' (components: {', '.join(COMPONENTS)})")
            if len(self._parsed) < 4096:
                self._parsed[key] = parts
        if exact and _wild(key):
            raise ValueError(f"{key!r} has a wildcard; get, set and ref take one exact key "
                             "(use ctx.scan or ctx.keys for patterns)")
        return parts

    def _entity(self, key, name):
        host = self._host
        count = host._name_count.get(name, 0)
        if count == 1:
            found = host._by_name.get(name)
            if found is None:  # the first of two was despawned
                found = next(e for e in host.entities.values() if e.name == name)
                host._by_name[name] = found
            return found
        if count > 1:
            raise KeyError(f"{key!r}: {count} entities are called {name!r}; give them "
                           "different names, or use ctx.scan to get them all")
        names = [n for n in host._name_count if n]
        raise KeyError(f"{key!r}: no entity is called {name!r}{_did_you_mean(name, names)}")

    def _component_info(self, key, component):
        info = COMPONENTS.get(component)
        if info is None:
            raise KeyError(f"{key!r}: there's no component {component!r}"
                           f"{_did_you_mean(component, COMPONENTS)} "
                           f"(keys know {', '.join(COMPONENTS)})")
        return info

    def _field_name(self, key, component, field, fields):
        field = _FIELD_ALIASES.get((component, field), field)
        if fields is not None and field not in fields:
            raise KeyError(f"{key!r}: {component} has no field {field!r}"
                           f"{_did_you_mean(field, fields)} (it has {', '.join(fields)})")
        return field

    def _component_of(self, key, entity, component):
        if self._host.entities.get(entity.id) is not entity:
            raise KeyError(f"{key!r}: {entity.name!r} is gone")
        getter, missing, _ = COMPONENTS[component]
        handle = getter(entity)
        if handle is None:
            raise KeyError(f"{key!r}: {entity.name!r} has {missing}")
        return handle

    def _read_field(self, key, entity, component, field):
        handle = self._component_of(key, entity, component)
        fields = COMPONENTS[component][2]
        if fields is None:
            if field not in handle:
                raise KeyError(f"{key!r}: {entity.name!r} has no attribute {field!r}"
                               f"{_did_you_mean(field, handle)}")
            return handle[field]
        return fields[field][0](handle)

    def _write_field(self, key, entity, component, field, value):
        handle = self._component_of(key, entity, component)
        fields = COMPONENTS[component][2]
        if fields is None:
            if field not in handle:
                raise KeyError(f"{key!r}: {entity.name!r} has no attribute {field!r}"
                               f"{_did_you_mean(field, handle)} (add new ones with "
                               "entity.attributes[...])")
            handle[field] = value
            return
        setter = fields[field][1]
        if setter is None:
            writable = [f for f, (_, s) in fields.items() if s is not None]
            raise AttributeError(f"{key!r} is read-only (you can set {', '.join(writable)})")
        setter(handle, value)

    def _resolve(self, key):
        """(entity, component or None, field or None) for an exact key."""
        parts = self._split(key, exact=True)
        entity = self._entity(key, parts[0])
        if len(parts) == 1:
            return entity, None, None
        component = parts[1]
        fields = self._component_info(key, component)[2]
        if len(parts) == 2:
            return entity, component, None
        return entity, component, self._field_name(key, component, parts[2], fields)

    # --- the API -----------------------------------------------------------

    def get(self, key: str) -> Any:
        entity, component, field = self._resolve(key)
        if component is None:
            return entity
        if field is None:
            return self._component_of(key, entity, component)
        return self._read_field(key, entity, component, field)

    def set(self, key: str, value: Any) -> None:
        entity, component, field = self._resolve(key)
        if field is None:
            raise KeyError(f"{key!r}: set needs a field, like '{key}:"
                           f"{'speed' if component == 'animation' else 'position'}'"
                           if component else f"{key!r}: set needs 'entity:component:field'")
        self._write_field(key, entity, component, field, value)

    def ref(self, key: str) -> Entity | ComponentRef | FieldRef:
        entity, component, field = self._resolve(key)
        if component is None:
            return entity  # entity handles already last the whole run
        self._component_of(key, entity, component)  # fail now, not later
        if field is None:
            return ComponentRef(self, key, entity, component)
        return FieldRef(self, key, entity, component, field)

    def _matches(self, pattern):
        """(key, entity, component, field) for every key ``pattern`` matches,
        in scene order. Exact segments that can't match anything raise."""
        parts = self._split(pattern, exact=False)
        name_pat = parts[0]
        if not _wild(name_pat) and name_pat not in self._host._name_count:
            self._entity(pattern, name_pat)  # raises with a suggestion
        comp_pat = parts[1] if len(parts) > 1 else None
        field_pat = parts[2] if len(parts) > 2 else None
        if comp_pat is not None and not _wild(comp_pat):
            fields = self._component_info(pattern, comp_pat)[2]
            if field_pat is not None and not _wild(field_pat):
                field_pat = self._field_name(pattern, comp_pat, field_pat, fields)
        out = []
        for e in self._host.entities.values():
            if not e.name or not fnmatch.fnmatchcase(e.name, name_pat):
                continue
            if comp_pat is None:
                out.append((e.name, e, None, None))
                continue
            for comp, (getter, _, fields) in COMPONENTS.items():
                if not fnmatch.fnmatchcase(comp, comp_pat):
                    continue
                handle = getter(e)
                if handle is None:
                    continue
                if field_pat is None:
                    out.append((f"{e.name}:{comp}", e, comp, None))
                    continue
                names = list(handle) if fields is None else list(fields)
                for f in names:
                    if fnmatch.fnmatchcase(f, field_pat):
                        out.append((f"{e.name}:{comp}:{f}", e, comp, f))
        if not out and field_pat is not None and not _wild(field_pat) and comp_pat == "attr":
            seen = set()
            for e in self._host.entities.values():
                if e.name and fnmatch.fnmatchcase(e.name, name_pat):
                    seen.update(e.attributes)
            hint = _did_you_mean(field_pat, seen)
            if hint:
                raise KeyError(f"{pattern!r}: no match has attribute {field_pat!r}{hint}")
        return out

    def keys(self, pattern: str = "*") -> list[str]:
        return [k for k, *_ in self._matches(pattern)]

    def scan(self, pattern: str) -> dict[str, Any]:
        out = []
        for key, entity, component, field in self._matches(pattern):
            if component is None:
                out.append(entity)
            elif field is None:
                out.append(self._component_of(key, entity, component))
            else:
                out.append(self._read_field(key, entity, component, field))
        return out


# --------------------------------------------------------------------------
# Easing, tweens and timers: ctx.tween / tween_value / after / every
# --------------------------------------------------------------------------


def _power(p):
    def ease_in(t):
        return t ** p

    def ease_out(t):
        return 1.0 - (1.0 - t) ** p

    def ease_in_out(t):
        return 2.0 ** (p - 1) * t ** p if t < 0.5 else 1.0 - (-2.0 * t + 2.0) ** p / 2.0

    return ease_in, ease_out, ease_in_out


def _expo_in(t):
    return 0.0 if t <= 0.0 else 2.0 ** (10.0 * t - 10.0)


def _expo_out(t):
    return 1.0 if t >= 1.0 else 1.0 - 2.0 ** (-10.0 * t)


def _expo_in_out(t):
    if t <= 0.0 or t >= 1.0:
        return min(max(t, 0.0), 1.0)
    return 2.0 ** (20.0 * t - 10.0) / 2.0 if t < 0.5 else (2.0 - 2.0 ** (-20.0 * t + 10.0)) / 2.0


def _circ_in(t):
    return 1.0 - math.sqrt(max(0.0, 1.0 - t * t))


def _circ_out(t):
    return math.sqrt(max(0.0, 1.0 - (t - 1.0) ** 2))


def _circ_in_out(t):
    if t < 0.5:
        return (1.0 - math.sqrt(max(0.0, 1.0 - (2.0 * t) ** 2))) / 2.0
    return (math.sqrt(max(0.0, 1.0 - (-2.0 * t + 2.0) ** 2)) + 1.0) / 2.0


_BACK = 1.70158


def _back_in(t):
    return (_BACK + 1.0) * t ** 3 - _BACK * t * t


def _back_out(t):
    return 1.0 + (_BACK + 1.0) * (t - 1.0) ** 3 + _BACK * (t - 1.0) ** 2


def _back_in_out(t):
    c = _BACK * 1.525
    if t < 0.5:
        return (2.0 * t) ** 2 * ((c + 1.0) * 2.0 * t - c) / 2.0
    return ((2.0 * t - 2.0) ** 2 * ((c + 1.0) * (2.0 * t - 2.0) + c) + 2.0) / 2.0


def _elastic_in(t):
    if t <= 0.0 or t >= 1.0:
        return min(max(t, 0.0), 1.0)
    return -(2.0 ** (10.0 * t - 10.0)) * math.sin((10.0 * t - 10.75) * math.tau / 3.0)


def _elastic_out(t):
    if t <= 0.0 or t >= 1.0:
        return min(max(t, 0.0), 1.0)
    return 2.0 ** (-10.0 * t) * math.sin((10.0 * t - 0.75) * math.tau / 3.0) + 1.0


def _elastic_in_out(t):
    if t <= 0.0 or t >= 1.0:
        return min(max(t, 0.0), 1.0)
    s = math.sin((20.0 * t - 11.125) * math.tau / 4.5)
    if t < 0.5:
        return -(2.0 ** (20.0 * t - 10.0)) * s / 2.0
    return 2.0 ** (-20.0 * t + 10.0) * s / 2.0 + 1.0


def _bounce_out(t):
    n, d = 7.5625, 2.75
    if t < 1.0 / d:
        return n * t * t
    if t < 2.0 / d:
        t -= 1.5 / d
        return n * t * t + 0.75
    if t < 2.5 / d:
        t -= 2.25 / d
        return n * t * t + 0.9375
    t -= 2.625 / d
    return n * t * t + 0.984375


def _bounce_in(t):
    return 1.0 - _bounce_out(1.0 - t)


def _bounce_in_out(t):
    return (1.0 - _bounce_out(1.0 - 2.0 * t)) / 2.0 if t < 0.5 else (1.0 + _bounce_out(2.0 * t - 1.0)) / 2.0


def _sine_in(t):
    return 1.0 - math.cos(t * math.pi / 2.0)


def _sine_out(t):
    return math.sin(t * math.pi / 2.0)


def _sine_in_out(t):
    return -(math.cos(math.pi * t) - 1.0) / 2.0


def _easing_table():
    table = {"linear": lambda t: t}
    families = {
        "sine": (_sine_in, _sine_out, _sine_in_out),
        "quad": _power(2),
        "cubic": _power(3),
        "quart": _power(4),
        "quint": _power(5),
        "expo": (_expo_in, _expo_out, _expo_in_out),
        "circ": (_circ_in, _circ_out, _circ_in_out),
        "back": (_back_in, _back_out, _back_in_out),
        "elastic": (_elastic_in, _elastic_out, _elastic_in_out),
        "bounce": (_bounce_in, _bounce_out, _bounce_in_out),
    }
    for family, (ease_in, ease_out, ease_in_out) in families.items():
        table[f"in_{family}"] = ease_in
        table[f"out_{family}"] = ease_out
        table[f"in_out_{family}"] = ease_in_out
    return table


#: The easing curves by name: ``"linear"``, and ``in_``, ``out_`` and
#: ``in_out_`` versions of ``sine``, ``quad``, ``cubic``, ``quart``,
#: ``quint``, ``expo``, ``circ``, ``back``, ``elastic`` and ``bounce``
#: (31 in all, the standard Penner set; see easings.net). Each maps 0 to 0
#: and 1 to 1; ``back`` and ``elastic`` overshoot on the way.
EASINGS: dict[str, Callable[[float], float]] = _easing_table()


def _ease_name(name):
    """``"easeOutCubic"``, ``"ease-out-cubic"`` and ``"OutCubic"`` all mean
    ``"out_cubic"``."""
    out = []
    for i, c in enumerate(name.strip()):
        if c.isupper() and i and out and out[-1] != "_":
            out.append("_")
        out.append("_" if c in "- " else c.lower())
    n = "".join(out)
    if n.startswith("ease_"):
        n = n[5:]
    elif n.startswith("ease") and n != "ease":
        n = n[4:]
    n = n.replace("inout", "in_out")
    return n


def easing(ease: str | Callable[[float], float]) -> Callable[[float], float]:
    """The curve called ``ease`` (see :data:`EASINGS`), or ``ease`` itself
    if it's already a function of ``t``. Raises ``ValueError`` with the
    nearest name for a misspelt one."""
    if callable(ease):
        return ease
    if not isinstance(ease, str):
        raise TypeError(f"ease is a curve name like 'out_cubic' or a function, not {ease!r}")
    fn = EASINGS.get(ease) or EASINGS.get(_ease_name(ease))
    if fn is None:
        raise ValueError(f"there's no easing curve {ease!r}{_did_you_mean(_ease_name(ease), EASINGS)} "
                         "(curves: linear, and in_/out_/in_out_ plus sine, quad, cubic, quart, "
                         "quint, expo, circ, back, elastic or bounce)")
    return fn


def ease(name: str | Callable[[float], float], t: float) -> float:
    """``t`` (0 to 1, clamped) through the easing curve ``name``:
    ``ease("out_cubic", 0.5)`` is 0.875."""
    return float(easing(name)(min(max(float(t), 0.0), 1.0)))


def _numbers(value, what):
    """``value`` as a float or a tuple of floats, for tweening."""
    if isinstance(value, bool) or isinstance(value, str):
        raise TypeError(f"can't tween {what} {value!r}: tweens move numbers, or tuples of numbers")
    if isinstance(value, (int, float)):
        return value
    try:
        items = tuple(value)
    except TypeError:
        raise TypeError(f"can't tween {what} {value!r}: tweens move numbers, or tuples of "
                        "numbers") from None
    for x in items:
        if isinstance(x, bool) or not isinstance(x, (int, float)):
            raise TypeError(f"can't tween {what} {value!r}: tweens move numbers, or tuples "
                            "of numbers")
    return items


def _lerp(a, b, t):
    if isinstance(a, tuple):
        return tuple(x + (y - x) * t for x, y in zip(a, b))
    v = a + (b - a) * t
    if isinstance(a, int) and isinstance(b, int):
        return int(round(v))
    return v


def _check_shapes(start, end, what):
    if isinstance(start, tuple) != isinstance(end, tuple) or (
            isinstance(start, tuple) and len(start) != len(end)):
        raise ValueError(f"can't tween {what} from {start!r} to {end!r}: they need the same shape")


def _live_fn(script, fn):
    """``fn``, or its latest version if it's a top-level function of
    ``script`` that a hot reload replaced."""
    if (script is not None and script.module is not None and isinstance(fn, types.FunctionType)
            and fn.__qualname__ == fn.__name__ and fn.__module__ == script.module.__name__):
        return getattr(script.module, fn.__name__, fn)
    return fn


_TRANSFORM_SHORTCUTS = {"position": "position", "rotation": "rotation",
                        "rotation_euler": "rotation", "scale": "scale"}


class _Scheduled:
    """What timers and tweens share: an owner, pausing and cancelling."""

    __slots__ = ("active", "paused", "script", "owner", "_host")

    def __init__(self, host):
        self._host = host
        self.script, self.owner = host._running or (None, None)
        self.active = True
        self.paused = False

    def cancel(self) -> None:
        """Stops it now, without calling anything."""
        self.active = False

    def pause(self) -> None:
        """Holds it where it is until :meth:`resume`."""
        self.paused = True

    def resume(self) -> None:
        self.paused = False

    @property
    def done(self) -> bool:
        """It finished or was cancelled."""
        return not self.active

    def __await__(self):
        """``await tween``: resumes when it finishes or is cancelled."""
        while self.active:
            yield None

    def _call(self, fn, args, during):
        """Runs a callback as its script, reporting errors like the script's."""
        script = self.script
        fn = _live_fn(script, fn)
        host = self._host
        outer = host._running
        if script is not None:
            host._running = (script, self.owner)
        try:
            fn(*args)
        except BaseException as exc:  # noqa: BLE001 - user code
            if script is None:
                raise
            script.broken = True
            who = self.owner.name if self.owner is not None else "?"
            host._failed(exc, script.path, f"{during} ({who})")
        finally:
            host._running = outer


class Timer(_Scheduled):
    """What ``ctx.after`` and ``ctx.every`` return.

    ``cancel()`` stops it; ``pause()`` and ``resume()`` hold it.
    ``remaining`` is the seconds until it next fires, ``count`` how many
    times it has, and ``done`` whether it's finished or cancelled.
    """

    __slots__ = ("interval", "remaining", "times", "count", "fn", "args", "repeat")

    def __init__(self, host, interval, fn, args, repeat, times):
        super().__init__(host)
        self.interval = interval
        self.remaining = interval
        self.repeat = repeat
        self.times = times
        self.count = 0
        self.fn = fn
        self.args = args

    def _tick(self, dt):
        self.remaining -= dt
        fired = 0
        while self.active and self.remaining <= 1e-9:
            self.count += 1
            if not self.repeat or (self.times is not None and self.count >= self.times):
                self.active = False
            self._call(self.fn, self.args, "every" if self.repeat else "after")
            if not self.active or (self.script is not None and self.script.broken):
                return
            self.remaining += self.interval
            fired += 1
            if fired >= 8:  # a long hitch: don't fire a backlog of hundreds
                self.remaining = max(self.remaining, self.interval)

    def __repr__(self):
        name = getattr(self.fn, "__qualname__", repr(self.fn))
        kind = "every" if self.repeat else "after"
        state = "done" if not self.active else f"in {self.remaining:.2f}s"
        return f"Timer({kind} {self.interval:g}s, {name}, {state})"


class Tween(_Scheduled):
    """What ``ctx.tween`` and ``ctx.tween_value`` return.

    ``value`` is where it is now, ``progress`` how far through it is (0 to
    1 over the whole run, loops included, or of the current play if it
    loops forever). ``cancel()`` stops it where it is, ``finish()`` jumps
    to the end (calling ``on_done``), ``pause()`` / ``resume()`` hold it,
    and ``done`` says whether it's over.
    """

    __slots__ = ("key", "start", "end", "duration", "curve", "delay", "plays", "yoyo",
                 "on_update", "on_done", "value", "elapsed", "_entity", "_component", "_field",
                 "_began", "_fixed_start")

    def __init__(self, host, entity, component, field, start, end, duration, curve, delay,
                 plays, yoyo, on_update, on_done, key):
        super().__init__(host)
        self.key = key
        self._entity = entity
        self._component = component
        self._field = field
        self._fixed_start = start is not None
        self.start = start
        self.end = end
        self.duration = duration
        self.curve = curve
        self.delay = delay
        self.plays = plays
        self.yoyo = yoyo
        self.on_update = on_update
        self.on_done = on_done
        self.elapsed = 0.0
        self.value = start
        self._began = False

    @property
    def progress(self) -> float:
        t = max(0.0, self.elapsed - self.delay)
        if self.duration <= 0.0:
            return 1.0 if self._began else 0.0
        if self.plays is None:
            return (t / self.duration) % 1.0
        return min(1.0, t / (self.duration * self.plays))

    def _target_alive(self):
        e = self._entity
        return e is None or self._host.entities.get(e.id) is e

    def _read(self):
        store = self._host.ctx._keys
        return _numbers(store._read_field(self.key, self._entity, self._component, self._field),
                        f"{self.key!r}, which is")

    def _apply(self, value):
        self.value = value
        if self._entity is not None:
            self._host.ctx._keys._write_field(self.key, self._entity, self._component,
                                              self._field, value)
        if self.on_update is not None:
            self._call(self.on_update, (value,), "tween on_update")

    def _tick(self, dt):
        if not self._target_alive():
            self.active = False
            return
        self.elapsed += dt
        t = self.elapsed - self.delay
        if t < 0.0:
            return
        if not self._began:
            self._began = True
            if not self._fixed_start:
                self.start = self._read()
                _check_shapes(self.start, self.end, self.key)
        if self.duration <= 0.0:
            leg, frac = (self.plays or 1) - 1, 1.0
        else:
            leg = int(t // self.duration)
            frac = t / self.duration - leg
        plays = self.plays
        finished = plays is not None and leg >= plays
        if plays is not None and finished:
            leg, frac = plays - 1, 1.0
        x = 1.0 - frac if self.yoyo and leg % 2 == 1 else frac
        self._apply(_lerp(self.start, self.end, self.curve(x)))
        if finished and self.active:
            self._end()

    def _end(self):
        self.active = False
        if self.on_done is not None:
            self._call(self.on_done, (), "tween on_done")

    def finish(self) -> None:
        """Jumps to where it ends and calls ``on_done``."""
        if not self.active:
            return
        if not self._began:
            self._began = True
            if not self._fixed_start and self._target_alive():
                self.start = self._read()
        backwards = self.yoyo and self.plays is not None and self.plays % 2 == 0
        if self._target_alive():
            self._apply(self.start if backwards else self.end)
        self._end()

    def __repr__(self):
        what = self.key or "value"
        state = "done" if not self.active else f"{self.progress:.0%}"
        return f"Tween({what} -> {self.end!r} over {self.duration:g}s, {state})"


# --------------------------------------------------------------------------
# Save games and player settings: ctx.save / ctx.settings
# --------------------------------------------------------------------------

_KEYBOARD = (
    tuple("abcdefghijklmnopqrstuvwxyz")
    + tuple("0123456789")
    + ("space", "enter", "escape", "tab", "backspace",
       "arrow_left", "arrow_right", "arrow_up", "arrow_down",
       "shift_left", "shift_right", "ctrl_left", "ctrl_right", "alt_left", "alt_right",
       "super_left", "super_right")
    + tuple(f"f{i}" for i in range(1, 13))
    + ("home", "end", "page_up", "page_down", "insert", "delete",
       "caps_lock", "num_lock", "scroll_lock",
       "minus", "equal", "comma", "period", "slash", "backslash", "semicolon", "quote",
       "backquote", "bracket_left", "bracket_right")
    + tuple(f"numpad_{i}" for i in range(10))
    + ("numpad_add", "numpad_subtract", "numpad_multiply", "numpad_divide", "numpad_decimal",
       "numpad_enter", "print_screen", "pause", "context_menu", "back_button")
)
#: Gamepad buttons as key names, on any connected pad. ``"pad_up"`` …
#: ``"pad_right"`` are the d-pad or the left stick pushed past halfway;
#: south / east / west / north are A / B / X / Y on an Xbox pad.
PAD_KEYS = ("pad_south", "pad_east", "pad_west", "pad_north", "pad_up", "pad_down",
            "pad_left", "pad_right", "pad_start", "pad_select", "pad_lb", "pad_rb",
            "pad_lt", "pad_rt", "pad_l3", "pad_r3")
#: The key names both runners know, in the order
#: ``ctx.input.any_just_pressed()`` checks them.
KEY_NAMES = _KEYBOARD + PAD_KEYS

#: The controller families ``ctx.input.controller`` tells apart.
CONTROLLERS = ("xbox", "playstation", "switch", "steam_deck", "generic")

_DPAD = {"pad_up": "↑", "pad_down": "↓", "pad_left": "←", "pad_right": "→"}
_XBOX = {"pad_south": "A", "pad_east": "B", "pad_west": "X", "pad_north": "Y",
         "pad_lb": "LB", "pad_rb": "RB", "pad_lt": "LT", "pad_rt": "RT",
         "pad_start": "☰", "pad_select": "⧉", "pad_l3": "LS", "pad_r3": "RS", **_DPAD}
#: What each ``pad_*`` key is labelled on each controller family, by the
#: button's position (``pad_south`` is the bottom face button: A on an Xbox
#: pad, × on a PlayStation one, B on a Switch one). The built-in font has
#: every symbol.
PAD_LABELS = {
    "xbox": _XBOX,
    "generic": _XBOX,
    "playstation": {"pad_south": "×", "pad_east": "○", "pad_west": "□", "pad_north": "△",
                    "pad_lb": "L1", "pad_rb": "R1", "pad_lt": "L2", "pad_rt": "R2",
                    "pad_start": "Options", "pad_select": "Create", "pad_l3": "L3",
                    "pad_r3": "R3", **_DPAD},
    "switch": {"pad_south": "B", "pad_east": "A", "pad_west": "Y", "pad_north": "X",
               "pad_lb": "L", "pad_rb": "R", "pad_lt": "ZL", "pad_rt": "ZR",
               "pad_start": "+", "pad_select": "−", "pad_l3": "LS", "pad_r3": "RS", **_DPAD},
    "steam_deck": {**_XBOX, "pad_lb": "L1", "pad_rb": "R1", "pad_lt": "L2", "pad_rt": "R2",
                   "pad_l3": "L3", "pad_r3": "R3"},
}

_KEY_LABELS = {
    "space": "Space", "enter": "Enter", "escape": "Esc", "tab": "Tab", "backspace": "Backspace",
    "arrow_left": "←", "arrow_right": "→", "arrow_up": "↑", "arrow_down": "↓",
    "left": "←", "right": "→", "up": "↑", "down": "↓",
    "shift": "Shift", "shift_left": "Shift", "shift_right": "Right Shift",
    "ctrl": "Ctrl", "ctrl_left": "Ctrl", "ctrl_right": "Right Ctrl",
    "alt": "Alt", "alt_left": "Alt", "alt_right": "Right Alt",
    "super_left": "Super", "super_right": "Right Super", "page_up": "Page Up",
    "page_down": "Page Down", "caps_lock": "Caps Lock", "num_lock": "Num Lock",
    "scroll_lock": "Scroll Lock", "minus": "-", "equal": "=", "comma": ",", "period": ".",
    "slash": "/", "backslash": "\\", "semicolon": ";", "quote": "'", "backquote": "`",
    "bracket_left": "[", "bracket_right": "]", "numpad_add": "Num +",
    "numpad_subtract": "Num -", "numpad_multiply": "Num *", "numpad_divide": "Num /",
    "numpad_decimal": "Num .", "numpad_enter": "Num Enter", "print_screen": "Print Screen",
    "context_menu": "Menu", "back_button": "Back",
    "mouse_left": "Left click", "mouse_right": "Right click", "mouse_middle": "Middle click",
}


def key_label(key: str) -> str:
    """How a keyboard key or mouse binding is written on screen:
    ``"space"`` → ``"Space"``, ``"w"`` → ``"W"``, ``"arrow_up"`` → ``"↑"``,
    ``"mouse_left"`` → ``"Left click"``."""
    k = str(getattr(key, "value", key)).strip().lower()
    if k in _KEY_LABELS:
        return _KEY_LABELS[k]
    if len(k) == 1:
        return k.upper()
    if k.startswith("numpad_") and k[7:].isdigit():
        return "Num " + k[7:]
    if k[:1] == "f" and k[1:].isdigit():
        return k.upper()
    return k.replace("_", " ").title()


def _clip(value, limit=48):
    """One line for a name or a value in a debug panel: strings as they
    are, anything else as its repr, cut at ``limit``."""
    s = value if isinstance(value, str) else repr(value)
    return s if len(s) <= limit else s[:limit - 1] + "…"


#: The console's typing: key name → character, US layout, unshifted.
_CONSOLE_CHARS = {
    "space": " ", "minus": "-", "equal": "=", "comma": ",", "period": ".",
    "slash": "/", "backslash": "\\", "semicolon": ";", "quote": "'",
    "backquote": "`", "bracket_left": "[", "bracket_right": "]",
}
#: The same keys with Shift held.
_CONSOLE_SHIFT = {
    "1": "!", "2": "@", "3": "#", "4": "$", "5": "%", "6": "^", "7": "&",
    "8": "*", "9": "(", "0": ")", "minus": "_", "equal": "+", "comma": "<",
    "period": ">", "slash": "?", "backslash": "|", "semicolon": ":",
    "quote": "\"", "backquote": "~", "bracket_left": "{",
    "bracket_right": "}",
}


def pad_label(key: str, controller: str | None = "xbox") -> str:
    """How a ``pad_*`` key is written for a controller family
    (:data:`PAD_LABELS`): ``pad_label("pad_south", "playstation")`` is
    ``"×"``."""
    labels = PAD_LABELS.get(controller or "xbox", _XBOX)
    k = str(getattr(key, "value", key)).strip().lower()
    return labels.get(k) or key_label(k.removeprefix("pad_"))


# Vendor ids in browser gamepad names ("054c-0ce6-Wireless Controller").
_VENDORS = {"045e": "xbox", "054c": "playstation", "057e": "switch", "28de": "steam_deck"}


def controller_family(name: str | None, steam_deck: bool = False) -> str | None:
    """The family (:data:`CONTROLLERS`) of a gamepad named ``name``, or
    None without one. On a Steam Deck, its own controls and Steam's
    virtual gamepads count as ``"steam_deck"``."""
    if not name:
        return "steam_deck" if steam_deck else None
    n = name.lower()
    family = "generic"
    for vendor, fam in _VENDORS.items():
        if vendor in n:
            family = fam
    # Most telling words first: "Xbox Wireless Controller" is an Xbox pad,
    # a bare "Wireless Controller" a PlayStation one.
    if "steam deck" in n or "valve" in n:
        family = "steam_deck"
    elif any(w in n for w in ("xbox", "x-box", "xinput", "microsoft")):
        family = "xbox"
    elif any(w in n for w in ("dualsense", "dualshock", "playstation", "ps3", "ps4", "ps5",
                              "sony")):
        family = "playstation"
    elif any(w in n for w in ("nintendo", "switch", "pro controller", "joy-con", "joycon")):
        family = "switch"
    elif family == "generic" and "wireless controller" in n:
        family = "playstation"
    if steam_deck and (family in ("generic", "xbox", "steam_deck") or "steam" in n):
        return "steam_deck"
    if family == "generic" and "steam" in n:
        return "xbox"  # Steam's virtual gamepad has an Xbox layout
    return family


#: Mouse buttons as bindings: ``"mouse_left"``, ``"mouse_right"``,
#: ``"mouse_middle"``.
MOUSE_BINDINGS = {"mouse_left": "left", "mouse_right": "right", "mouse_middle": "middle"}
#: The graphics presets, lowest first.
GRAPHICS_PRESETS = ("low", "medium", "high", "ultra", "beautiful")

_SAVE_FORMAT = 1
#: The save version this build writes, and the newest it reads. A slot from a
#: newer build is refused outright (:class:`SaveError`) rather than read with
#: half its fields missing. An envelope change bumps this and adds the step
#: below that upgrades the version before it.
_SAVE_VERSION = 1
#: Envelope migrations, keyed by the engine version they upgrade *from*: each
#: takes a slot's ``data`` dict and returns it in the next version. They run
#: first, and only the engine writes here; a game's own payload has its own
#: series (``ctx.save.version`` / ``on_migrate``) and runs after these.
_SAVE_MIGRATIONS: dict = {}


def _steam_running():
    """Whether this process connected to Steam (without importing it)."""
    for name in ((__package__ or "automata") + ".steam", "_automata_steam"):
        client = getattr(sys.modules.get(name), "_CLIENT", None)
        if client is not None and getattr(client, "_lib", None) is not None:
            return True
    return False


def _steam_client(log):
    """``ctx.steam``: the process's :class:`automata.steam.Steam`, logging
    through ``log``. In Oberon's Play this module runs on its own, next to
    ``_automata_steam.py``."""
    try:
        from . import steam
    except ImportError:
        try:
            import _automata_steam as steam  # type: ignore[import-not-found, no-redef]
        except ImportError:
            return None
    client = steam.client()
    # Into the game's log, unless the game passed its own to steam.init().
    if getattr(client, "_log", None) is getattr(steam, "_print_log", None):
        client._log = log
    return client


def user_data_dir(game: str) -> str:
    """Where an exported game keeps its saves and settings: a folder named
    after ``game`` in the platform's user-data folder (``%APPDATA%`` on
    Windows, ``~/Library/Application Support`` on macOS,
    ``$XDG_DATA_HOME`` or ``~/.local/share`` elsewhere; in the browser
    :data:`WEB_DATA_DIR`, which the web player keeps in IndexedDB).
    ``$AUTOMATA_SAVE_DIR`` overrides it."""
    override = os.environ.get("AUTOMATA_SAVE_DIR")
    if override:
        return os.path.abspath(override)
    name = "".join(c for c in str(game) if c not in '/\\:*?"<>|' and ord(c) >= 32)
    name = name.strip().rstrip(".") or "AUTOMATA game"
    if sys.platform == "win32":
        base = os.environ.get("APPDATA") or os.path.join(os.path.expanduser("~"), "AppData",
                                                         "Roaming")
    elif sys.platform == "darwin":
        base = os.path.join(os.path.expanduser("~"), "Library", "Application Support")
    elif os.environ.get("ANDROID_PRIVATE"):
        base = os.environ["ANDROID_PRIVATE"]
    elif sys.platform == "emscripten":
        base = WEB_DATA_DIR
    else:
        base = os.environ.get("XDG_DATA_HOME") or ""
        if not os.path.isabs(base):
            base = os.path.join(os.path.expanduser("~"), ".local", "share")
    return os.path.join(base, name)


def dev_save_dir(project: str) -> str:
    """Where saves go while developing (Oberon's Play mode and
    ``run_scene``): ``<project>/.oberon/save``, kept out of exports.
    ``$AUTOMATA_SAVE_DIR`` overrides it."""
    override = os.environ.get("AUTOMATA_SAVE_DIR")
    if override:
        return os.path.abspath(override)
    return os.path.join(os.path.abspath(project), ".oberon", "save")


def _plain(value, where):
    """A JSON-safe copy of ``value`` (tuples become lists), or TypeError."""
    if value is None or isinstance(value, (bool, str)):
        return value
    if isinstance(value, int):
        return int(value)
    if isinstance(value, float):
        if not math.isfinite(value):
            raise ValueError(f"{where}: {value!r} can't be saved (only finite numbers)")
        return value
    if isinstance(value, (list, tuple)):
        return [_plain(v, f"{where}[{i}]") for i, v in enumerate(value)]
    if isinstance(value, dict):
        out = {}
        for k, v in value.items():
            if not isinstance(k, str):
                raise TypeError(f"{where}: dictionary keys must be strings to save, not {k!r}")
            out[k] = _plain(v, f"{where}[{k!r}]")
        return out
    raise TypeError(f"{where}: can't save {type(value).__name__} {value!r}; saves hold numbers, "
                    "strings, True/False/None, and lists and dicts of them")


#: Where games keep saves and settings in the browser: the web player
#: mounts IndexedDB storage here (Emscripten's IDBFS) before the game starts.
WEB_DATA_DIR = "/data"

#: Called with the path after a save or settings file is written or removed.
#: The web player adds one that copies the change to IndexedDB.
store_hooks = []


#: How big a save slot's picture is: 16:9, and drawn straight at this size
#: by whoever can (so nothing here has to scale a frame down).
THUMBNAIL_SIZE = (320, 180)


def _png(rgba, size):
    """Tightly packed RGBA8 ``rgba`` as PNG bytes (8 bits a channel, no
    palette): what a slot's picture is written as."""
    width, height = size
    stride = width * 4

    def chunk(tag, body):
        return (struct.pack(">I", len(body)) + tag + body
                + struct.pack(">I", zlib.crc32(tag + body) & 0xFFFFFFFF))

    rows = b"".join(b"\x00" + bytes(rgba[y * stride:(y + 1) * stride])
                    for y in range(height))
    return (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows, 6))
            + chunk(b"IEND", b""))


def write_png(path, pixels, size):
    """Writes tightly packed RGBA8 ``pixels`` to ``path`` as a PNG, making
    folders: a temp file and a rename, so a reader sees all of it or none.

    This is what a driver with a frame in hand (a renderer's readback, a
    CPU rasterizer) uses to fill in :meth:`Backend.save_picture`."""
    folder = os.path.dirname(path)
    if folder:
        os.makedirs(folder, exist_ok=True)
    tmp = f"{path}.{os.getpid()}.tmp"
    with open(tmp, "wb") as f:
        f.write(_png(pixels, size))
    os.replace(tmp, path)
    _stored(path)


def _stored(path):
    for hook in list(store_hooks):
        try:
            hook(path)
        except Exception as exc:  # a broken hook mustn't lose the save
            print(f"automata: store hook failed: {exc}", file=sys.stderr)


class _Store:
    """JSON files in one folder, written atomically; or nothing at all
    (``folder=None``: kept in memory, for tests)."""

    def __init__(self, folder, log):
        self.folder = folder
        #: The game's log: the store reports unreadable files through it.
        self.log = log

    def path(self, rel):
        return None if self.folder is None else os.path.join(self.folder, rel)

    def read(self, rel):
        path = self.path(rel)
        if path is None or not os.path.isfile(path):
            return None
        try:
            with open(path, encoding="utf-8") as f:
                return json.load(f)
        except (OSError, ValueError) as exc:
            broken = path + ".broken"
            try:
                os.replace(path, broken)
                where = f"; kept it as {os.path.basename(broken)}"
            except OSError:
                where = ""
            self.log("warn", f"couldn't read {path} ({exc}); starting fresh{where}")
            return None

    def write(self, rel, data):
        path = self.path(rel)
        if path is None:
            return
        os.makedirs(os.path.dirname(path), exist_ok=True)
        tmp = f"{path}.{os.getpid()}.tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(data, f, indent=1, sort_keys=True, ensure_ascii=False)
            f.write("\n")
        os.replace(tmp, path)
        _stored(path)

    def write_bytes(self, rel, data):
        """Writes ``data`` (bytes) to ``rel`` the way :meth:`write` does:
        a temp file, then a rename, so a reader sees all of it or none."""
        path = self.path(rel)
        if path is None:
            return
        os.makedirs(os.path.dirname(path), exist_ok=True)
        tmp = f"{path}.{os.getpid()}.tmp"
        with open(tmp, "wb") as f:
            f.write(data)
        os.replace(tmp, path)
        _stored(path)

    def remove(self, rel):
        path = self.path(rel)
        if path is not None and os.path.isfile(path):
            os.remove(path)
            _stored(path)

    def has(self, rel):
        path = self.path(rel)
        return path is not None and os.path.isfile(path)

    def names(self, sub, suffix):
        path = self.path(sub)
        if path is None or not os.path.isdir(path):
            return []
        return sorted(n[: -len(suffix)] for n in os.listdir(path) if n.endswith(suffix))


def _slot_name(slot):
    if isinstance(slot, bool) or not isinstance(slot, (str, int)):
        raise TypeError(f"a save slot is a name or a number, not {slot!r}")
    name = str(slot).strip()
    if not name or len(name) > 64 or any(not (c.isalnum() or c in " _-") for c in name):
        raise ValueError(f"save slot {slot!r}: use up to 64 letters, digits, spaces, '_' or '-'")
    return name


class SaveError(ValueError):
    """A save slot this build cannot read as it stands: written in a newer
    save version than this build knows, or older with no migration that
    reaches the current one. The file is left untouched — a save we cannot
    read is never overwritten by guesses."""


class SaveSlot:
    """One save slot as ``ctx.save.slots()`` lists it: ``name``,
    ``saved_at`` (seconds since 1970, as ``time.time()``), ``keys``
    (how many values it holds), ``playtime`` (seconds played in it, None
    in a file written before playtime was kept), ``scene`` (the scene
    file it was written in, or None) and ``thumbnail`` (the PNG beside the
    slot, or None when there's no picture)."""

    __slots__ = ("name", "saved_at", "keys", "playtime", "scene", "thumbnail")

    def __init__(self, name, saved_at, keys, playtime=None, scene=None, thumbnail=None):
        self.name = name
        self.saved_at = saved_at
        self.keys = keys
        self.playtime = playtime
        self.scene = scene
        self.thumbnail = thumbnail

    def __repr__(self):
        return (f"SaveSlot({self.name!r}, saved_at={self.saved_at!r}, keys={self.keys}, "
                f"playtime={self.playtime!r}, scene={self.scene!r})")


class SaveData:
    """``ctx.save``: the current save slot, a dict that lasts between runs::

        ctx.save["coins"] = ctx.save.get("coins", 0) + 1
        if "checkpoint" in ctx.save:
            entity.transform.position = ctx.save["checkpoint"]

    Values are JSON: numbers, strings, True/False/None, and lists and
    dicts of them (tuples come back as lists). Changes are written at the
    end of the frame, nested ones too (``ctx.save["items"].append(...)``).
    Slots: ``use("2")`` switches, ``slots()`` lists them, ``delete(slot)``
    removes one and ``clear()`` empties the current one.

    Every slot carries the save ``version`` this build writes, the
    ``playtime`` it has seen and the ``scene`` it was written in. A slot from
    a newer build is refused (:class:`SaveError`) instead of being read with
    half its fields missing, and the file a save replaced is kept beside it as
    ``<slot>.json.bak``, so an unreadable slot falls back instead of starting
    empty.

    A game that renames or reshapes what it keeps raises :attr:`version` and
    registers how to bring the old slots forward with :meth:`on_migrate`; the
    engine's own envelope steps run before the game's.

    A slot that a driver with a frame to draw is writing gets a picture
    beside it, ``saves/<slot>.png``: :attr:`THUMBNAIL_SIZE`, taken at the
    end of the frame that saved. Headless runs have none, and neither has
    a slot written before the pictures existed.
    """

    def __init__(self, store, scene=None, thumbnail=None):
        self._store = store
        self._slot = "default"
        self._scene = scene
        self._thumbnail = thumbnail  # the driver's picture taker, or None
        self._data = None
        self._written = None  # the JSON last written (or read)
        self._touched = False
        self._saved_at = None
        self._version = _SAVE_VERSION
        self._game_version = None  # what the game says its own data is at
        self._migrations = {}  # version -> the game's step out of it
        self._playtime = 0.0  # the slot's playtime as it was read
        self._played = 0.0  # seconds played since, not written yet
        self._own_file = True  # the slot's own file read fine last time

    def _rel(self, slot=None):
        return os.path.join("saves", f"{slot or self._slot}.json")

    def _thumb_rel(self, slot=None):
        return os.path.join("saves", f"{slot or self._slot}.png")

    def _write_thumbnail(self):
        """Asks the driver to put a picture beside the slot.

        The driver writes it because the driver owns the renderer: an
        engine hands it to the frame it is drawing, a CPU rasterizer draws
        it on the spot, and a headless run says it has none. An old
        picture goes when this one can't be had: it showed a different
        moment, and a stale one is worse than an empty frame the screen
        can fill in."""
        rel = self._thumb_rel()
        path = self._store.path(rel)
        if path is None:
            return  # nothing is kept on disk, so neither is a picture
        drew = False
        if self._thumbnail is not None:
            try:
                drew = bool(self._thumbnail(path, THUMBNAIL_SIZE))
            except Exception as exc:  # noqa: BLE001 - a picture mustn't cost a save
                self._store.log("warn", f"couldn't take the picture for slot "
                                        f"{self._slot!r} ({exc})")
        if not drew:
            self._store.remove(rel)

    def _migrate(self, data, version, target, steps):
        """Carries ``data`` from ``version`` up to ``target`` through ``steps``
        (a version -> function dict), and returns ``(data, version)``."""
        while version < target:
            step = steps.get(version)
            if step is None:
                raise SaveError(f"slot {self._slot!r} is a version {version} save, and there is "
                                f"no migration from it to version {version + 1}")
            data = step(data)
            if not isinstance(data, dict):
                raise SaveError(f"the migration from save version {version} returned "
                                f"{type(data).__name__}, not a dict")
            version += 1
        return data, version

    def _envelope(self, raw):
        """The slot's ``(data, version, saved_at, playtime, migrated)``,
        brought to this build's version, or None when there is no slot. Falls
        back to the ``.bak`` beside it, and refuses a slot from a newer
        build."""
        if not isinstance(raw, dict):
            raw = self._store.read(self._rel() + ".bak")
            if not isinstance(raw, dict):
                return None
            self._store.log("warn", f"slot {self._slot!r} was unreadable; recovered it from "
                                    f"{os.path.basename(self._rel())}.bak")
        version = raw.get("version", 1)
        if isinstance(version, bool) or not isinstance(version, int) or version < 1:
            self._store.log("warn", f"slot {self._slot!r} says version {version!r}; "
                                    f"reading it as 1")
            version = 1
        target = self.version
        if version > target:
            raise SaveError(f"slot {self._slot!r} is a version {version} save; this build reads "
                            f"up to version {target} (update the game)")
        engine = raw.get("engine", 1)  # the envelope's own version, counted apart
        if isinstance(engine, bool) or not isinstance(engine, int) or engine < 1:
            engine = 1
        if engine > _SAVE_VERSION:
            raise SaveError(f"slot {self._slot!r} was written by a newer build (envelope version "
                            f"{engine}); this build reads up to {_SAVE_VERSION} (update the game)")
        data = raw.get("data")
        data = dict(data) if isinstance(data, dict) else {}
        payload = version  # where the game's own data started
        # The envelope counts its own versions, so its steps still apply to a
        # slot a game has stamped with a higher number; it comes first.
        if engine < _SAVE_VERSION:
            data, _ = self._migrate(data, engine, _SAVE_VERSION, _SAVE_MIGRATIONS)
            self._store.log("info", f"slot {self._slot!r} envelope moved from version "
                                    f"{engine} to {_SAVE_VERSION}")
        # The game owns its payload's versions; the engine's table is for the
        # envelope above, so no step is applied twice.
        data, version = self._migrate(data, version, target, self._migrations)
        if payload < version:
            self._store.log("info", f"slot {self._slot!r} moved from version {payload} to "
                                    f"{version}")
        playtime = raw.get("playtime")
        keeps_time = isinstance(playtime, (int, float)) and not isinstance(playtime, bool)
        saved_at = raw.get("saved_at")
        migrated = engine < _SAVE_VERSION or payload < version
        return data, version, saved_at, float(playtime) if keeps_time else 0.0, migrated

    def _load(self):
        if self._data is None:
            raw = self._store.read(self._rel())
            self._own_file = isinstance(raw, dict)
            opened = self._envelope(raw)
            data, version, saved_at, playtime, migrated = opened or (
                {}, _SAVE_VERSION, None, 0.0, False)
            self._data, self._version, self._saved_at = data, version, saved_at
            self._playtime = playtime
            # A migrated slot is written back at this build's version at the end
            # of the frame, even though its contents read the same.
            self._touched = self._touched or migrated
            self._written = None if migrated else json.dumps(self._data, sort_keys=True)
        return self._data

    def _keep_backup(self):
        """Keeps the file about to be replaced as ``<slot>.json.bak``, one
        save deep: that is what a half-written or corrupt slot costs."""
        path = self._store.path(self._rel())
        if path is None or not os.path.isfile(path):
            return
        try:
            shutil.copyfile(path, path + ".bak")
        except OSError as exc:  # a backup is a courtesy, not a requirement
            self._store.log("warn", f"couldn't back up {path} ({exc})")

    def _flush(self):
        """Writes the slot if anything in it changed."""
        if self._data is None or not self._touched:
            return
        text = json.dumps(self._data, sort_keys=True)
        if text != self._written:
            saved_at = time.time()
            playtime = round(self._playtime + self._played, 3)
            if self._own_file:
                self._keep_backup()
            self._store.write(self._rel(), {"format": _SAVE_FORMAT, "engine": _SAVE_VERSION,
                                            "version": self.version,
                                            "saved_at": saved_at, "playtime": playtime,
                                            "scene": self._scene, "data": self._data})
            self._written, self._saved_at = text, saved_at
            self._version = self.version
            self._write_thumbnail()
            self._playtime, self._played = playtime, 0.0
            self._own_file = True  # what we just wrote is there to back up next time
        self._touched = False

    def _tick(self, delta):
        """Adds a frame's ``delta`` seconds to the slot's playtime. The host
        calls it once a frame; it never reaches the disk on its own."""
        if delta > 0:
            self._played += float(delta)

    # --- the dict --------------------------------------------------------

    def __getitem__(self, key: str) -> Any:
        data = self._load()
        if key not in data:
            raise KeyError(f"{key!r} isn't saved in slot {self._slot!r}"
                           f"{_did_you_mean(str(key), data)} (use ctx.save.get(key, default))")
        value = data[key]
        if isinstance(value, (list, dict)):
            self._touched = True  # it may be changed in place
        return value

    def __setitem__(self, key: str, value: Any) -> None:
        if not isinstance(key, str):
            raise TypeError(f"save keys are strings, not {key!r}")
        self._load()[key] = _plain(value, f"ctx.save[{key!r}]")
        self._touched = True

    def __delitem__(self, key: str) -> None:
        del self._load()[key]
        self._touched = True

    def __contains__(self, key: object) -> bool:
        return key in self._load()

    def __iter__(self):
        return iter(list(self._load()))

    def __len__(self) -> int:
        return len(self._load())

    def get(self, key: str, default: Any = None) -> Any:
        """The saved value, or ``default`` when there's none."""
        return self[key] if key in self._load() else default

    def setdefault(self, key: str, default: Any = None) -> Any:
        if key not in self._load():
            self[key] = default
        return self[key]

    def pop(self, key: str, *default: Any) -> Any:
        data = self._load()
        if key in data:
            self._touched = True
        return data.pop(key, *default)

    def update(self, values: dict[str, Any] | None = None, **more: Any) -> None:
        for k, v in {**(values or {}), **more}.items():
            self[k] = v

    def keys(self) -> list[str]:
        return list(self._load())

    def items(self) -> list[tuple[str, Any]]:
        self._touched = True
        return list(self._load().items())

    def values(self) -> list[Any]:
        self._touched = True
        return list(self._load().values())

    def clear(self) -> None:
        """Empties the current slot."""
        self._load().clear()
        self._touched = True

    # --- slots -------------------------------------------------------------

    @property
    def slot(self) -> str:
        """The current slot's name (``"default"`` until :meth:`use`)."""
        return self._slot

    @property
    def saved_at(self) -> float | None:
        """When the current slot was last written (``time.time()``
        seconds), or None if it never was."""
        self._load()
        return self._saved_at

    @property
    def playtime(self) -> float:
        """Seconds played in this slot, this run's included."""
        self._load()
        return round(self._playtime + self._played, 3)

    @property
    def version(self) -> int:
        """The save version this build writes, and the newest it reads.

        A game whose own data has grown sets it (``ctx.save.version = 3``) and
        registers how to bring the old ones forward with :meth:`on_migrate`;
        the engine's envelope steps run first, then the game's."""
        declared = self._game_version or 1
        return max(_SAVE_VERSION, declared)

    @version.setter
    def version(self, value: int) -> None:
        if isinstance(value, bool) or not isinstance(value, int) or value < 1:
            raise ValueError(f"a save version is a whole number from 1, not {value!r}")
        self._game_version = value

    def on_migrate(self, version: int):
        """Registers the step that brings a version ``version`` slot to
        ``version + 1``::

            @ctx.save.on_migrate(1)
            def from_v1(data):
                data["credits"] = data.pop("coins", 0)
                return data

        Steps run in order on load (the engine's own first), each handed the
        dict and returning it, and the slot is written back at
        :attr:`version` once they all succeed."""
        if isinstance(version, bool) or not isinstance(version, int) or version < 1:
            raise ValueError(f"a save version is a whole number from 1, not {version!r}")

        def register(step):
            self._migrations[version] = step
            return step

        return register

    @property
    def path(self) -> str | None:
        """The current slot's file (None when saves are kept in memory)."""
        return self._store.path(self._rel())

    def use(self, slot: str | int) -> None:
        """Switches to ``slot`` (a name or number), writing the current
        one first. A slot that was never saved starts empty."""
        name = _slot_name(slot)
        if name == self._slot:
            return
        self._flush()
        self._slot, self._data, self._written, self._saved_at = name, None, None, None
        self._version, self._playtime, self._played, self._own_file = _SAVE_VERSION, 0.0, 0.0, True

    def exists(self, slot: str | int | None = None) -> bool:
        """Whether ``slot`` (default: the current one) has been saved."""
        name = self._slot if slot is None else _slot_name(slot)
        if name == self._slot and self._data is not None and (self._data or self._touched):
            return True
        return self._store.has(self._rel(name))

    def slots(self) -> list[SaveSlot]:
        """Every saved slot, by name."""
        self._flush()
        out = []
        names = self._store.names("saves", ".json")
        for name in names:
            picture = self._store.path(self._thumb_rel(name))
            picture = picture if picture and os.path.isfile(picture) else None
            if name == self._slot and self._data is not None:
                out.append(SaveSlot(name, self._saved_at, len(self._data), self.playtime,
                                    self._scene, picture))
                continue
            raw = self._store.read(self._rel(name))
            if isinstance(raw, dict) and isinstance(raw.get("data"), dict):
                time = raw.get("playtime")
                scene = raw.get("scene")
                out.append(SaveSlot(name, raw.get("saved_at"), len(raw["data"]),
                                    time if isinstance(time, (int, float)) else None,
                                    scene if isinstance(scene, str) else None,
                                    picture))
        if self._slot not in names and self._data:
            out.append(SaveSlot(self._slot, self._saved_at, len(self._data)))
        return out

    def delete(self, slot: str | int | None = None) -> None:
        """Deletes ``slot`` (default: the current one, which then starts
        empty)."""
        name = self._slot if slot is None else _slot_name(slot)
        self._store.remove(self._rel(name))
        self._store.remove(self._thumb_rel(name))
        if name == self._slot:
            self._data, self._touched, self._saved_at = {}, False, None
            self._written = json.dumps({})

    def flush(self) -> None:
        """Writes changes now instead of at the end of the frame."""
        self._touched = True
        self._flush()

    def __repr__(self):
        return f"SaveData(slot={self._slot!r}, {dict(self._load())!r})"


STRINGS_DIR = "lang"
"""The folder string tables live in, relative to the scene's folder."""


def _norm_language(code):
    """A language code made comparable: ``pt_BR`` and ``pt-br`` match."""
    return str(code).strip().lower().replace("_", "-")


def _system_language():
    """The player's language from the system (``"en-US"``), or None."""
    for var in ("LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"):
        value = os.environ.get(var, "").split(":")[0].split(".")[0].split("@")[0].strip()
        if value and value not in ("C", "POSIX"):
            return value.replace("_", "-")
    if sys.platform == "win32":
        try:
            import ctypes

            buf = ctypes.create_unicode_buffer(85)
            if ctypes.windll.kernel32.GetUserDefaultLocaleName(buf, 85):  # type: ignore[attr-defined]
                return buf.value
        except Exception:  # noqa: BLE001 - any failure: no system language
            pass
    try:
        import locale

        code = locale.getlocale()[0]
    except Exception:  # noqa: BLE001
        code = None
    if code and "_" in code and len(code.split("_")[0]) <= 3:
        return code.replace("_", "-")
    return None


class _Fill(dict):
    """``str.format_map`` values that leave unknown ``{names}`` in place."""

    def __init__(self, values):
        super().__init__(values)
        self.unknown = []

    def __missing__(self, name):
        self.unknown.append(name)
        return "{" + name + "}"


class Strings:
    """``ctx.tr``: text in the player's language, from the project's string
    tables (``lang/*.csv``)::

        ctx.ui.button(ctx.tr("menu.play"), x, y)
        ctx.hud.text(ctx.tr("hud.coins", count=coins), 24, 24)

    A table's first row names the languages (``key,en,es,ja``); each other
    row is a key and its text in each language. ``{name}`` in a text is
    filled from the keyword arguments. A missing key gives the key itself
    (with a warning), and an empty cell gives the first language's text.

    The language is ``ctx.settings.language``. ``languages``, ``name()``
    and ``font()`` describe the tables' languages, for a language picker.
    """

    def __init__(self, host, settings):
        self._host = host
        self._settings = settings
        self._loaded = False
        self._checked = 0.0
        self._stamp = None
        self._languages = []
        self._names = []
        self._fonts = []
        self._entries = {}
        self._warned = set()

    # -- reading the tables --

    def _dir(self):
        return os.path.join(self._host.backend.base_dir(), STRINGS_DIR)

    def _files(self):
        try:
            names = os.listdir(self._dir())
        except OSError:
            return []
        return sorted(n for n in names if n.lower().endswith(".csv")
                      and os.path.isfile(os.path.join(self._dir(), n)))

    def _signature(self):
        out = []
        for name in self._files():
            try:
                st = os.stat(os.path.join(self._dir(), name))
            except OSError:
                continue
            out.append((name, st.st_mtime_ns, st.st_size))
        return tuple(out)

    def _load(self):
        if not self._loaded:
            self._loaded = True
            self._checked = time.monotonic()
            self._read()
        elif getattr(self._host, "hot_reload", False) and time.monotonic() - self._checked > 0.5:
            self._checked = time.monotonic()
            if self._signature() != self._stamp:
                self._read()
                self._host.backend.log("info", "Reloaded the string tables (lang/*.csv)")
        return self

    def _read(self):
        self._stamp = self._signature()
        self._languages, self._names, self._fonts, self._entries = [], [], [], {}
        self._warned = set()
        for name in self._files():
            label = f"{STRINGS_DIR}/{name}"
            try:
                with open(os.path.join(self._dir(), name), encoding="utf-8-sig", newline="") as f:
                    text = f.read()
            except (OSError, UnicodeDecodeError) as exc:
                self._host.backend.log("warn", f"{label}: {exc}")
                continue
            for problem in self._add_file(label, text):
                self._host.backend.log("warn", problem)

    def _add_file(self, label, text):
        """Merges one CSV file; returns its problems (with lines)."""
        problems = []
        reader = csv.reader(text.splitlines(keepends=True))
        rows = []
        line = 1
        try:
            for cells in reader:
                rows.append((line, cells))
                line = reader.line_num + 1
        except csv.Error as exc:
            problems.append(f"{label}:{line}: {exc}")
        rows = [(n, c) for n, c in rows
                if any(x.strip() for x in c) and not c[0].lstrip().startswith("#")]
        if not rows:
            return [f"{label}: empty"]
        header = rows[0][1]
        columns = []
        for i, cell in enumerate(header[1:], start=2):
            code = cell.strip()
            if not code:
                columns.append(None)
                continue
            at = self._index_exact(code)
            if at is not None:
                if at in columns:
                    problems.append(f"{label}:1: column {i} repeats language {code}; ignoring it")
                    columns.append(None)
                    continue
            else:
                self._languages.append(code)
                self._names.append("")
                self._fonts.append("")
                for entry in self._entries.values():
                    entry[1].append(None)
                at = len(self._languages) - 1
            columns.append(at)
        if all(c is None for c in columns):
            return problems + [f"{label}:1: the first row should name the languages: key,en,es,…"]
        for n, cells in rows[1:]:
            key = cells[0].strip()
            source = f"{label}:{n}"
            if len(cells) > len(header) and any(cells[len(header):]):
                problems.append(f'{source}: more cells than languages (a comma inside text '
                                f'needs "quotes")')
            if not key:
                problems.append(f"{source}: text without a key in the first column")
                continue
            texts = [None] * len(self._languages)
            for col, cell in enumerate(cells[1:]):
                lang = columns[col] if col < len(columns) else None
                if lang is not None and cell:
                    texts[lang] = cell.replace("\\n", "\n")
            if key in ("@name", "@font"):
                target = self._names if key == "@name" else self._fonts
                for i, t in enumerate(texts):
                    if t is not None:
                        target[i] = t.strip()
            elif key.startswith("@"):
                problems.append(f"{source}: unknown row {key} (the special rows are @name and "
                                "@font)")
            elif key in self._entries:
                problems.append(f"{source}: {key} is already in {self._entries[key][0]}; "
                                "keeping that one")
            else:
                self._entries[key] = (source, texts)
        return problems

    def _index_exact(self, code):
        want = _norm_language(code)
        for i, lang in enumerate(self._languages):
            if _norm_language(lang) == want:
                return i
        return None

    def _index(self, language):
        """The column of ``language`` (``pt-BR`` also finds ``pt``)."""
        if not language:
            return None
        at = self._index_exact(language)
        if at is not None:
            return at
        base = _norm_language(language).split("-")[0]
        codes = [_norm_language(lang) for lang in self._languages]
        for i, c in enumerate(codes):
            if c == base:
                return i
        for i, c in enumerate(codes):
            if c.split("-")[0] == base:
                return i
        return None

    def _resolve(self, saved):
        """The language to use: the player's choice, else the system's,
        else the tables' first."""
        self._load()
        if not self._languages:
            return saved or self._system() or "en"
        for want in (saved, self._system()):
            i = self._index(want)
            if i is not None:
                return self._languages[i]
        return self._languages[0]

    def _system(self):
        backend = self._host.backend
        return backend.language() if hasattr(backend, "language") else _system_language()

    def _warn_once(self, tag, message):
        if tag not in self._warned:
            self._warned.add(tag)
            self._host.backend.log("warn", message)

    # -- the API --

    def __call__(self, key: str, /, language: str | None = None, **values: Any) -> str:
        """``key``'s text in the player's language (or ``language``), with
        ``{name}`` filled from ``values``: ``ctx.tr("hud.coins", count=3)``."""
        if not isinstance(key, str):
            raise TypeError(f"ctx.tr takes a key like 'menu.play', not {key!r}")
        self._load()
        lang = self.language if language is None else str(language)
        entry = self._entries.get(key)
        if entry is None:
            if not self._entries:
                self._warn_once(("none",), f"ctx.tr({key!r}): there are no string tables yet "
                                f"({STRINGS_DIR}/*.csv)")
            else:
                self._warn_once(("key", key), f"ctx.tr: there's no key {key!r} in "
                                f"{STRINGS_DIR}/*.csv{_did_you_mean(key, self._entries)}")
            text = key
        else:
            source, texts = entry
            i = self._index(lang)
            text = texts[i] if i is not None else None
            if text is None:
                text = next((t for t in texts[:1] if t is not None), None)
                if i is not None and i > 0:
                    self._warn_once(("gap", key, i),
                                    f"{source}: {key} has no {self._languages[i]} text; using "
                                    f"{self._languages[0]}")
                if text is None:
                    text = key
        if values:
            fill = _Fill(values)
            try:
                text = text.format_map(fill)
            except (ValueError, IndexError, KeyError, AttributeError, TypeError) as exc:
                self._warn_once(("fmt", key, lang), f"ctx.tr({key!r}): can't fill in "
                                f"{text!r} ({exc})")
                return text
            for name in fill.unknown:
                self._warn_once(("arg", key, name), f"ctx.tr({key!r}): the text has {{{name}}} "
                                f"but no {name}= was given")
        return text

    @property
    def language(self) -> str:
        """The language texts come in (``ctx.settings.language``)."""
        return self._settings.language

    @property
    def languages(self) -> tuple[str, ...]:
        """The tables' language codes, in column order (the first is the
        default): ``("en", "es", "ja")``."""
        return tuple(self._load()._languages)

    def name(self, language: str | None = None) -> str:
        """The language's name for a picker (the ``@name`` row:
        ``"Español"``), else its code. None: the current language."""
        self._load()
        lang = self.language if language is None else str(language)
        i = self._index(lang)
        return (self._names[i] if i is not None else "") or lang

    def font(self, language: str | None = None) -> str | None:
        """The language's font (the ``@font`` row), relative to the scene
        folder: it draws the characters other fonts lack. None: the
        current language."""
        self._load()
        i = self._index(self.language if language is None else str(language))
        return (self._fonts[i] if i is not None else "") or None

    def has(self, key: str) -> bool:
        """Whether a table has ``key``."""
        return key in self._load()._entries

    def __contains__(self, key: object) -> bool:
        return key in self._load()._entries

    def keys(self, prefix: str = "") -> list[str]:
        """Every key (starting with ``prefix``), sorted."""
        return sorted(k for k in self._load()._entries if k.startswith(prefix))

    def __repr__(self):
        return (f"Strings(language={self.language!r}, languages={self.languages!r}, "
                f"keys={len(self._entries)})")


class _StdoutBackend:
    """What `Strings` asks of a backend, for a game that has no script host:
    the project folder (the working one, as `Backend.base_dir` defaults to,
    which is the scene's in Oberon) and a warning on stderr."""

    def __init__(self, base=None):
        self._base = os.getcwd() if base is None else str(base)

    def base_dir(self):
        return self._base

    def log(self, level, message):
        print(f"automata: {level}: {message}", file=sys.stderr)


class _HostlessHost:
    """The host `Strings` expects of a script host, for `at.Game`, which has
    none: only the backend's folder and log are ever asked for."""

    def __init__(self, base=None):
        self.backend = _StdoutBackend(base)


def game_strings(settings, base=None):
    """`ctx.tr` for an `at.Game`: the tables under ``lang/`` in ``base`` (the
    working folder by default), text in ``settings.language`` — the same
    tables and the same language the scripts of the same project read."""
    return Strings(_HostlessHost(base), settings)


class TranslatedCutscene:
    """`ctx.cutscene` for an `at.Game`: the frame's cutscene, except that
    ``subtitle`` is the text the player reads. A line that is a key of
    ``lang/*.csv`` comes back in the player's language, as the engine's own
    overlay draws it for behaviour scripts (a line that is not a key, or a
    table without it, comes back as written). Everything else — ``playing``,
    ``time``, ``fade``, ``news``, ``skip()`` — is the cutscene's."""

    __slots__ = ("_cutscene", "_tr")

    def __init__(self, cutscene, tr):
        self._cutscene = cutscene
        self._tr = tr

    def __getattr__(self, name):
        return getattr(self._cutscene, name)

    @property
    def subtitle(self):
        """The subtitle showing, in the player's language when it is a key:
        ``ctx.hud.text(ctx.cutscene.subtitle, ...)``."""
        line = self._cutscene.subtitle
        if line is None or not self._tr.has(line):
            return line
        return self._tr(line)

    def __repr__(self):
        return f"TranslatedCutscene({self._cutscene!r})"


#: Characters a player reads in a second: how long a subtitle stays up.
SUBTITLE_CPS = 15.0


def subtitle_seconds(text: Any, cps: float = SUBTITLE_CPS) -> float:
    """How long ``text`` needs on screen to be read: about ``cps``
    characters a second, and never less than a second and a half. A game
    that draws its own subtitles can pace them the same way::

        line = ctx.tr("voice.greet")
        ctx.subtitles.say(line, seconds=subtitle_seconds(line))
    """
    cps = float(cps)
    if not (cps > 0 and math.isfinite(cps)):
        raise ValueError(f"cps is characters per second, not {cps!r}")
    return max(1.5, len("".join(str(text).split())) / cps + 0.4)


class Subtitles:
    """``ctx.subtitles``: what is spoken, shown as text.

    A game with voice acting, or one whose dialogue is not a cutscene, says
    each line and the engine draws it: large, centred near the bottom, over
    a dark band so it reads against any scene, and for at least as long as
    it takes to read (see :func:`subtitle_seconds`)::

        ctx.subtitles.say("voice.greet")                     # a key
        ctx.subtitles.say("The door is locked.", speaker="Mara")

    A line that is a key of ``lang/*.csv`` is translated when it is drawn,
    so a language change mid-line shows the new one. ``say`` while a line
    is showing queues the new one behind it; ``clear`` takes down both the
    line and what was waiting.

    How big it draws and how dark its band is come from the player's
    settings: ``ctx.settings.subtitle_size`` (0.75 to 2.5) and
    ``ctx.settings.subtitle_background`` (0 to 1). While a cutscene's own
    subtitle is up, that one is the subtitle, so this stays quiet.
    """

    def __init__(self, hud, settings, tr, cutscene=None):
        self._hud = hud
        self._settings = settings
        self._tr = tr
        self._cutscene = cutscene
        self._line = None  # [text, speaker, seconds left]
        self._queue = []

    def say(self, text: Any, seconds: float | None = None,
            speaker: str | None = None) -> None:
        """Says ``text``: a key of the string tables, or text as written.
        ``seconds`` is the least time it stays on screen — without it, the
        time it takes to read — and a line always stays at least that
        long. ``speaker``, when given, is named in front."""
        if not isinstance(text, str) or not text.strip():
            raise ValueError(f"a subtitle is a line of text, not {text!r}")
        if speaker is not None:
            speaker = str(speaker).strip() or None
        line = [text, speaker, 0.0]
        line[2] = self._seconds(line, seconds)
        if self._line is None:
            self._line = line
        else:
            self._queue.append(line)

    def clear(self) -> None:
        """Takes the line down and drops the ones waiting."""
        self._line = None
        self._queue = []

    @property
    def showing(self) -> str | None:
        """The text on screen now, in the player's language (None: nothing
        is showing)."""
        return None if self._line is None else self._text(self._line)

    @property
    def pending(self) -> int:
        """How many lines are waiting behind the one on screen."""
        return len(self._queue)

    def _text(self, line) -> str:
        text = line[0]
        tr = self._tr
        if tr is not None:
            try:
                if tr.has(text):
                    text = tr(text)
            except Exception:  # a table that can't be read: as written
                pass
        return text if line[1] is None else f"{line[1]}: {text}"

    def _seconds(self, line, seconds) -> float:
        read = subtitle_seconds(self._text(line))
        if seconds is None:
            return read
        s = float(seconds)
        if not math.isfinite(s) or s < 0:
            raise ValueError(f"seconds is a time in seconds, not {seconds!r}")
        return max(s, read)  # never less than the time it takes to read

    def _frame(self, dt: float) -> None:
        """Counts the frame and draws the line (the engine calls this, in
        real seconds: a paused game still reads)."""
        line = self._line
        if line is not None:
            line[2] -= max(float(dt), 0.0)
            if line[2] <= 0.0:
                self._line = self._queue.pop(0) if self._queue else None
        if self._line is not None and self._cutscene_line() is None:
            self._draw()

    def _cutscene_line(self):
        cutscene = self._cutscene
        if cutscene is None:
            return None
        try:
            return cutscene.subtitle
        except Exception:
            return None

    def _draw(self) -> None:
        hud = self._hud
        w, h = hud.size
        size = max(18.0, h / 22.0) * max(0.75, min(2.5, float(self._settings.subtitle_size)))
        text = self._text(self._line)
        width, height = hud.measure(text, size)
        y = h - size * 2.2
        alpha = max(0.0, min(1.0, float(self._settings.subtitle_background)))
        if alpha > 0:
            hud.rect(w / 2.0, y, width + size * 1.2, height + size * 0.6,
                     (0.0, 0.0, 0.0, alpha))
        hud.text(text, w / 2.0, y, size, align="center", outline=True)

    def __repr__(self):
        return f"Subtitles(showing={self.showing!r}, pending={self.pending})"


class Settings:
    """``ctx.settings``: the player's settings, kept between runs and
    shared by every save slot.

    - ``volume`` (0 to 1) sets the master volume.
    - ``graphics`` (``"low"`` … ``"beautiful"``) sets the graphics preset.
    - ``render_scale`` (0.5 to 1, native by default) draws the 3D scene
      smaller than the window and stretches it back: the setting for a GPU
      that can't fill the window. Only ``graphics = "beautiful"`` draws
      below native, so offer it there.
    - ``language`` (``"en"``, ``"ja"``…) picks the text ``ctx.tr`` gives.
    - Key bindings: ``bind("jump", "space")`` gives an action its default
      keys, ``rebind("jump", "k")`` changes them for good, and
      ``ctx.input.pressed("jump")`` checks them.
    - Anything else: ``ctx.settings["sensitivity"] = 0.4``.

    Changes apply and are written at the end of the frame.
    """

    def __init__(self, store, current_graphics, current_render_scale=None):
        self._store = store
        self._current_graphics = current_graphics
        self._current_render_scale = current_render_scale
        self._loaded = False
        self._volume = None
        self._ui_scale = None
        # Oberon's game UI scale preview: wins over the saved setting
        # without changing it.
        self._preview_ui_scale = None
        self._graphics = None
        self._render_scale = None
        self._language = None
        self._subtitle_size = None
        self._subtitle_background = None
        self._strings = None
        self._rebound = {}
        self._values = {}
        self._defaults = {}
        self._dirty = False
        self._apply = {}
        self._initial_graphics = None
        self._from_newer = False  # settings.json came from a newer build

    def _load(self):
        if not self._loaded:
            self._loaded = True
            self._initial_graphics = self._current_graphics()
            raw = self._store.read("settings.json")
            raw = raw if isinstance(raw, dict) else {}
            version = raw.get("version", 1)
            newer = isinstance(version, int) and not isinstance(version, bool)
            if newer and version > _SAVE_VERSION:
                # A newer build's settings: read what this one understands, and
                # write nothing back, so its file survives an older run.
                self._from_newer = True
                self._store.log("warn", f"settings.json is a version {version} file; this build "
                                        f"reads up to {_SAVE_VERSION} and keeps its own settings")
            v = raw.get("volume")
            if isinstance(v, (int, float)) and not isinstance(v, bool) and math.isfinite(v):
                self._volume = min(max(float(v), 0.0), 1.0)
                self._apply["volume"] = self._volume
            u = raw.get("ui_scale")
            if isinstance(u, (int, float)) and not isinstance(u, bool) and math.isfinite(u):
                self._ui_scale = min(max(float(u), 0.5), 3.0)
            lang = raw.get("language")
            if isinstance(lang, str) and lang.strip():
                self._language = lang.strip()
            size = raw.get("subtitle_size")
            if isinstance(size, (int, float)) and not isinstance(size, bool) \
                    and math.isfinite(size):
                self._subtitle_size = min(max(float(size), 0.75), 2.5)
            band = raw.get("subtitle_background")
            if isinstance(band, (int, float)) and not isinstance(band, bool) \
                    and math.isfinite(band):
                self._subtitle_background = min(max(float(band), 0.0), 1.0)
            g = raw.get("graphics")
            if g in GRAPHICS_PRESETS:
                self._graphics = g
                self._apply["graphics"] = g
            scale = raw.get("render_scale")
            if isinstance(scale, (int, float)) and not isinstance(scale, bool) \
                    and math.isfinite(scale):
                self._render_scale = min(max(float(scale), 0.5), 1.0)
                self._apply["render_scale"] = self._render_scale
            keys = raw.get("keys")
            if isinstance(keys, dict):
                self._rebound = {str(a): tuple(str(k) for k in ks)
                                 for a, ks in keys.items() if isinstance(ks, list)}
            values = raw.get("values")
            if isinstance(values, dict):
                self._values = values
        return self

    def _flush(self):
        if not self._dirty or self._from_newer:
            return
        data: dict[str, Any] = {"format": _SAVE_FORMAT, "version": _SAVE_VERSION,
                "values": self._values,
                "keys": {a: list(ks) for a, ks in self._rebound.items()}}
        if self._volume is not None:
            data["volume"] = self._volume
        if self._ui_scale is not None:
            data["ui_scale"] = self._ui_scale
        if self._graphics is not None:
            data["graphics"] = self._graphics
        if self._render_scale is not None:
            data["render_scale"] = self._render_scale
        if self._language is not None:
            data["language"] = self._language
        if self._subtitle_size is not None:
            data["subtitle_size"] = self._subtitle_size
        if self._subtitle_background is not None:
            data["subtitle_background"] = self._subtitle_background
        self._store.write("settings.json", data)
        self._dirty = False

    def _take_apply(self):
        self._load()
        out, self._apply = self._apply, {}
        return out or None

    @property
    def volume(self) -> float:
        """The master volume, 0 (silent) to 1 (full, the default)."""
        v = self._load()._volume
        return 1.0 if v is None else v

    @volume.setter
    def volume(self, v: float) -> None:
        v = float(v)
        if not math.isfinite(v):
            raise ValueError(f"volume is 0 to 1, not {v!r}")
        v = min(max(v, 0.0), 1.0)
        if self._load()._volume == v:
            return  # unchanged: safe to assign every frame (``ctx.ui.slider``)
        self._volume = v
        self._apply["volume"] = v
        self._dirty = True

    @property
    def ui_scale(self) -> float:
        """How big ``ctx.ui`` and ``ctx.hud`` draw, 0.5 to 3 (1, the
        default, is the size the game was made at): for players on phones
        or big screens. Players change it with Ctrl+= / Ctrl+- / Ctrl+0
        too (see ``ctx.ui.scale_keys``)."""
        if self._preview_ui_scale is not None:
            return self._preview_ui_scale
        v = self._load()._ui_scale
        return 1.0 if v is None else v

    @ui_scale.setter
    def ui_scale(self, v: float) -> None:
        v = float(v)
        if not math.isfinite(v):
            raise ValueError(f"ui_scale is 0.5 to 3, not {v!r}")
        v = min(max(v, 0.5), 3.0)
        if self._load()._ui_scale == v:
            return
        self._ui_scale = v
        self._dirty = True

    @property
    def subtitle_size(self) -> float:
        """How big ``ctx.subtitles`` draws, 0.75 to 2.5 (1, the default, is
        the size the game was made with): a player on a phone or across a
        room turns it up."""
        v = self._load()._subtitle_size
        return 1.0 if v is None else v

    @subtitle_size.setter
    def subtitle_size(self, v: float) -> None:
        v = float(v)
        if not math.isfinite(v):
            raise ValueError(f"subtitle_size is 0.75 to 2.5, not {v!r}")
        v = min(max(v, 0.75), 2.5)
        if self._load()._subtitle_size == v:
            return
        self._subtitle_size = v
        self._dirty = True

    @property
    def subtitle_background(self) -> float:
        """How dark the band behind a subtitle is: 0 is none, 1 is black,
        0.55 is the default. A band is what makes text over a bright or
        busy scene readable."""
        v = self._load()._subtitle_background
        return 0.55 if v is None else v

    @subtitle_background.setter
    def subtitle_background(self, v: float) -> None:
        v = float(v)
        if not math.isfinite(v):
            raise ValueError(f"subtitle_background is 0 to 1, not {v!r}")
        v = min(max(v, 0.0), 1.0)
        if self._load()._subtitle_background == v:
            return
        self._subtitle_background = v
        self._dirty = True

    @property
    def graphics(self) -> str:
        """The graphics preset: ``"low"``, ``"medium"``, ``"high"``,
        ``"ultra"`` or ``"beautiful"``. Until the player picks one it's
        whatever the game started with."""
        g = self._load()._graphics
        if g is None:
            g = self._current_graphics()
        return g if g in GRAPHICS_PRESETS else "high"

    @graphics.setter
    def graphics(self, quality: str) -> None:
        q = str(quality).strip().lower()
        if q not in GRAPHICS_PRESETS:
            raise ValueError(f"there's no graphics preset {quality!r}"
                             f"{_did_you_mean(q, GRAPHICS_PRESETS)} "
                             f"(presets: {', '.join(GRAPHICS_PRESETS)})")
        if self._load()._graphics == q:
            return
        self._graphics = q
        self._apply["graphics"] = q
        self._dirty = True

    @property
    def render_scale(self) -> float:
        """How much of the window's pixels the 3D scene is drawn at: 0.5
        to 1, native (the default). The last pass stretches the smaller
        frame back to fit, which is where the frame time comes back on a
        GPU that can't fill the window. Only ``graphics = "beautiful"``
        draws below native; the other presets ignore it."""
        v = self._load()._render_scale
        if v is None:
            v = self._current_render_scale() if self._current_render_scale else None
        return 1.0 if v is None else v

    @render_scale.setter
    def render_scale(self, v: float) -> None:
        v = float(v)
        if not math.isfinite(v):
            raise ValueError(f"render_scale is 0.5 to 1, not {v!r}")
        v = min(max(v, 0.5), 1.0)
        if self._load()._render_scale == v:
            return  # unchanged: safe to assign every frame
        self._render_scale = v
        self._apply["render_scale"] = v
        self._dirty = True

    @property
    def language(self) -> str:
        """The language ``ctx.tr`` gives text in: a code from the string
        tables' first row (``"en"``, ``"es"``, ``"ja"``). Until the player
        picks one it's the system's language if the tables have it, else
        their first language."""
        saved = self._load()._language
        if self._strings is None:
            return saved or "en"
        return self._strings._resolve(saved)

    @language.setter
    def language(self, code: str) -> None:
        if not isinstance(code, str):
            raise TypeError(f"ctx.settings.language takes a language code like 'en' or "
                            f"'pt-BR', not {type(code).__name__}")
        code = code.strip()
        strings = self._strings
        langs = strings.languages if strings is not None else ()
        if langs:
            i = strings._index(code)
            if i is None:
                raise ValueError(f"there's no language {code!r} in {STRINGS_DIR}/*.csv"
                                 f"{_did_you_mean(code, langs)} (languages: {', '.join(langs)})")
            code = langs[i]
        elif not code:
            raise ValueError("a language is a code like 'en' or 'pt-BR'")
        if self._load()._language == code:
            return
        self._language = code
        self._dirty = True

    # --- key bindings -----------------------------------------------------

    @staticmethod
    def _check_keys(action, keys):
        if not isinstance(action, str) or not action or ":" in action:
            raise ValueError(f"an action is a name like 'jump', not {action!r}")
        out = []
        for k in keys:
            if isinstance(k, (list, tuple)):
                out.extend(Settings._check_keys(action, k))
                continue
            name = str(getattr(k, "value", k)).strip().lower()
            if name not in KEY_NAMES and name not in KEY_ALIASES and name not in MOUSE_BINDINGS:
                options = (*KEY_NAMES, *KEY_ALIASES, *MOUSE_BINDINGS)
                raise ValueError(f"{action!r}: there's no key {k!r}{_did_you_mean(name, options)} "
                                 "(keys are like 'space', 'w', 'arrow_up', 'shift', "
                                 "'mouse_left' or 'pad_south')")
            out.append(name)
        return out

    def bind(self, action: str, *keys: str) -> None:
        """Gives ``action`` its default keys (``bind("jump", "space",
        "w")``). A player's :meth:`rebind` wins over it. Call it from
        ``start``; binding again replaces the defaults."""
        self._defaults[action] = tuple(self._check_keys(action, keys))

    def rebind(self, action: str, *keys: str) -> None:
        """Changes ``action``'s keys for good (saved). With no keys the
        action has none until :meth:`reset_keys`. A key another action has
        too is warned about once (`ctx.settings.conflicts` says which) — a
        rebinding screen can refuse it instead."""
        self._load()._rebound[action] = tuple(self._check_keys(action, keys))
        self._dirty = True
        for key, names in self.conflicts(action).items():
            others = ", ".join(name for name in names if name != action)
            self._store.log("warn", f"{action} and {others} both use {key!r}: "
                                    "both actions fire on it (rebind one, or "
                                    "check ctx.settings.conflicts())")

    def keys(self, action: str) -> tuple[str, ...]:
        """``action``'s keys now: the player's, else the defaults."""
        self._load()
        if action in self._rebound:
            return self._rebound[action]
        return self._defaults.get(action, ())

    def bindings(self) -> dict[str, tuple[str, ...]]:
        """Every action's keys, by action name."""
        self._load()
        return {a: self.keys(a) for a in sorted({*self._defaults, *self._rebound})}

    def conflicts(self, action: str | None = None) -> dict[str, tuple[str, ...]]:
        """The keys two actions share, sorted, by key — so a rebinding
        screen can say "that's jump too", or refuse it::

            if ctx.settings.conflicts("jump").get(key):
                ...
            for key, actions in ctx.settings.conflicts().items():
                print(key, "is", " and ".join(actions))

        ``{"space": ("crouch", "jump")}``. With ``action``, only the keys it
        has that another action has too."""
        by_key: dict[str, list[str]] = {}
        for name, keys in self.bindings().items():
            for key in keys:
                names = by_key.setdefault(key, [])
                if name not in names:
                    names.append(name)
        out = {}
        for key, names in by_key.items():
            if len(names) < 2:
                continue
            if action is not None and action not in names:
                continue
            out[key] = tuple(sorted(names))
        return dict(sorted(out.items()))

    def is_action(self, name: str) -> bool:
        """Whether ``name`` is a bound action."""
        return name in self._defaults or name in self._load()._rebound

    def reset_keys(self, action: str | None = None) -> None:
        """Puts ``action``'s keys (or every action's) back to the defaults."""
        self._load()
        if action is None:
            self._rebound = {}
        else:
            self._rebound.pop(action, None)
        self._dirty = True

    # --- anything else ----------------------------------------------------

    def __getitem__(self, key: str) -> Any:
        values = self._load()._values
        if key not in values:
            raise KeyError(f"there's no setting {key!r}{_did_you_mean(str(key), values)} "
                           "(use ctx.settings.get(key, default))")
        value = values[key]
        if isinstance(value, (list, dict)):
            self._dirty = True
        return value

    def __setitem__(self, key: str, value: Any) -> None:
        if not isinstance(key, str):
            raise TypeError(f"setting names are strings, not {key!r}")
        v = _plain(value, f"ctx.settings[{key!r}]")
        values = self._load()._values
        old = values.get(key, _MISSING)
        if type(old) is type(v) and old == v:
            return  # unchanged: nothing to save
        values[key] = v
        self._dirty = True

    def __delitem__(self, key: str) -> None:
        del self._load()._values[key]
        self._dirty = True

    def __contains__(self, key: object) -> bool:
        return key in self._load()._values

    def get(self, key: str, default: Any = None) -> Any:
        return self[key] if key in self._load()._values else default

    def reset(self) -> None:
        """Every setting back to the game's defaults: full volume, the
        starting graphics, default keys, no other values."""
        self._load()
        if self._volume is not None:
            self._apply["volume"] = 1.0
        if self._graphics is not None and self._initial_graphics in GRAPHICS_PRESETS:
            self._apply["graphics"] = self._initial_graphics
        if self._render_scale is not None:
            self._apply["render_scale"] = 1.0
        self._volume, self._graphics, self._rebound, self._values = None, None, {}, {}
        self._render_scale = None
        self._ui_scale = None
        self._language = None
        self._dirty = True

    @property
    def path(self) -> str | None:
        """The settings file (None when kept in memory)."""
        return self._store.path("settings.json")

    def __repr__(self):
        return (f"Settings(volume={self.volume:g}, ui_scale={self.ui_scale:g}, "
                f"graphics={self.graphics!r}, language={self.language!r}, "
                f"keys={self.bindings()!r}, values={self._values!r})")


# --------------------------------------------------------------------------
# Replays
# --------------------------------------------------------------------------

#: The ``.replay`` format version written and read here.
REPLAY_FORMAT = 1
#: Every this many frames a replay notes the physics fingerprint, so
#: playback can tell the frame it drifted at.
REPLAY_CHECK_EVERY = 60

#: What a build hash leaves out: tools, caches, saves, replays, output.
_BUILD_SKIP_DIRS = frozenset({"__pycache__", "replays", "build", "dist", "target",
                              "node_modules", "venv"})
_BUILD_SKIP_EXT = (".replay", ".pyc", ".pyo", ".log", ".tmp")
_build_file_cache: dict = {}  # path -> (size, mtime_ns, digest)

#: Tick fields that hold until they change (the rest are this frame's only).
_STICKY = ("k", "b", "p", "l", "n", "s", "dt", "x", "w", "c")
_PER_FRAME = {"kp": (), "kr": (), "bp": (), "br": (), "m": (0.0, 0.0), "t": ()}
_MOUSE_BUTTONS = ("left", "right", "middle", "back", "forward")


class ReplayError(ValueError):
    """A replay that can't play here: made by another build of the game,
    for another scene or runner, or not a replay at all. The message says
    which."""


def project_root(folder: str) -> str:
    """The project a scene folder belongs to: the nearest folder at or
    above it (up to 4 levels, not past a ``.git`` folder) holding a
    ``build.ron`` or an exported game's ``game.json``; else ``folder``."""
    here = os.path.abspath(folder)
    probe = here
    for _ in range(5):
        if any(os.path.isfile(os.path.join(probe, n)) for n in ("build.ron", "game.json")):
            return probe
        parent = os.path.dirname(probe)
        if parent == probe or os.path.isdir(os.path.join(probe, ".git")):
            break
        probe = parent
    return here


def build_hash(folder: str) -> str:
    """The game's build, as 16 hex digits: a fingerprint of every file in
    the project ``folder`` (scenes, scripts, prefabs, assets), leaving out
    hidden folders (``.oberon``, ``.venv``, ``.git``), ``replays``,
    caches and build output. A replay carries the build that made it and
    only plays on that build."""
    root = os.path.abspath(folder)
    total = hashlib.blake2b(digest_size=8)
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = sorted(d for d in dirnames
                             if not d.startswith(".") and d not in _BUILD_SKIP_DIRS)
        for name in sorted(filenames):
            if name.startswith(".") or name.endswith(_BUILD_SKIP_EXT):
                continue
            path = os.path.join(dirpath, name)
            try:
                st = os.stat(path)
            except OSError:
                continue
            cached = _build_file_cache.get(path)
            if cached is not None and cached[0] == st.st_size and cached[1] == st.st_mtime_ns:
                digest = cached[2]
            else:
                h = hashlib.blake2b(digest_size=16)
                try:
                    with open(path, "rb") as f:
                        for chunk in iter(lambda: f.read(1 << 20), b""):
                            h.update(chunk)
                except OSError:
                    continue
                digest = h.digest()
                # A file changed in the last moments may change again
                # within its timestamp's resolution: read it again next time.
                if time.time_ns() - st.st_mtime_ns > 2_000_000_000:
                    _build_file_cache[path] = (st.st_size, st.st_mtime_ns, digest)
            rel = os.path.relpath(path, root).replace(os.sep, "/")
            total.update(rel.encode("utf-8") + b"\0" + digest)
    return total.hexdigest()


def read_replay(path: str) -> dict:
    """Reads a ``.replay`` file (gzip-compressed JSON). Raises
    ``FileNotFoundError``, or :class:`ReplayError` for a file that isn't a
    replay this version can read."""
    path = os.fspath(path)
    if not os.path.isfile(path):
        raise FileNotFoundError(f"no replay file {path!r}")
    try:
        with gzip.open(path, "rt", encoding="utf-8") as f:
            data = json.load(f)
    except (OSError, ValueError, EOFError) as exc:
        raise ReplayError(f"{os.path.basename(path)} isn't a replay file ({exc})") from None
    if not isinstance(data, dict) or "automata_replay" not in data:
        raise ReplayError(f"{os.path.basename(path)} isn't a replay file")
    version = data.get("automata_replay")
    if version != REPLAY_FORMAT:
        raise ReplayError(f"{os.path.basename(path)} is a version {version} replay; this engine "
                          f"reads version {REPLAY_FORMAT}")
    for key, kind in (("ticks", list), ("checks", list), ("seed", int), ("frames", int),
                      ("build", str), ("runner", str), ("scene", str)):
        if not isinstance(data.get(key), kind):
            raise ReplayError(f"{os.path.basename(path)} is damaged (no {key!r})")
    if not isinstance(data.get("store"), dict):
        data["store"] = {}
    return data


def replay_info(path: str) -> dict:
    """What a replay holds, without playing it: ``frames``, ``seconds``
    (as recorded), ``scene``, ``build``, ``runner``, ``made`` (UTC, ISO
    8601) and ``windowed``."""
    data = read_replay(path)
    seconds = 0.0
    for tick in _decode_ticks(data["ticks"]):
        dt = tick.get("dt", 0)
        seconds += dt / 1e9 if isinstance(dt, int) else float(dt or 0.0)
    return {"frames": data["frames"], "seconds": seconds, "scene": data["scene"],
            "build": data["build"], "runner": data["runner"], "made": data.get("made"),
            "windowed": data.get("windowed")}


def _ns_seconds(ns):
    """Nanoseconds as seconds, exactly as the engine turns a duration into
    a float (whole seconds, plus the rest over 1e9)."""
    return float(ns // 1_000_000_000) + float(ns % 1_000_000_000) / 1e9


def _plain_tick(value):
    """Tuples to lists (what JSON gives back), recursively."""
    if isinstance(value, (list, tuple)):
        return [_plain_tick(v) for v in value]
    return value


def _encode_tick(state, prev):
    """One frame's state as the changes from the frame before."""
    out = {}
    for key in _STICKY:
        if key in state and state[key] != prev.get(key):
            out[key] = state[key]
    for key, empty in _PER_FRAME.items():
        value = state.get(key)
        if value and list(value) != list(empty):
            out[key] = value
    return out


def _decode_ticks(ticks):
    """Every frame's full state from the stored changes."""
    state = {}
    for item in ticks:
        if isinstance(item, int):
            frame = {k: v for k, v in state.items() if k in _STICKY}
            for _ in range(item):
                yield dict(frame)
            state = frame
            continue
        frame = {k: v for k, v in state.items() if k in _STICKY}
        frame.update(item)
        state = frame
        yield dict(frame)


def _sample_input(src):
    """What ``src`` (a key source) says this frame, as a tick's input
    fields: held keys and buttons (plus any pressed and released within
    the frame), mouse movement, position and capture, touches and pads."""
    sample = getattr(src, "sample_keys", None)
    if sample is not None:
        down, jp, jr, bdown, bjp, bjr = sample()
    else:
        down = [k for k in KEY_NAMES if src.key_down(k)]
        jp = [k for k in KEY_NAMES if src.key_pressed(k)]
        jr = [k for k in KEY_NAMES if src.key_released(k)]
        bdown = [b for b in _MOUSE_BUTTONS if src.button_down(b)]
        bjp = [b for b in _MOUSE_BUTTONS if src.button_pressed(b)]
        bjr = [b for b in _MOUSE_BUTTONS if src.button_released(b)]
    touches = getattr(src, "touches", None)
    names = getattr(src, "gamepad_names", None)
    pos = src.mouse_position()
    dx, dy = src.mouse_delta()
    return {
        "k": sorted(down), "jp": sorted(jp), "jr": sorted(jr),
        "b": sorted(bdown), "bjp": sorted(bjp), "bjr": sorted(bjr),
        "m": [float(dx), float(dy)],
        "p": None if pos is None else [float(pos[0]), float(pos[1])],
        "l": bool(src.mouse_locked()),
        "t": _plain_tick(list(touches())) if touches is not None else [],
        "n": [str(n) for n in names()] if names is not None else [],
    }


def _taps(state, prev):
    """Presses and releases within the frame that the held keys don't show
    (a key tapped between two frames): the tick's ``kp``/``kr``/``bp``/``br``."""
    pk, pb = set(prev.get("k") or ()), set(prev.get("b") or ())
    k, b = set(state["k"]), set(state["b"])
    state["kp"] = [x for x in state.pop("jp") if not (x in k and x not in pk)]
    state["kr"] = [x for x in state.pop("jr") if not (x in pk and x not in k)]
    state["bp"] = [x for x in state.pop("bjp") if not (x in b and x not in pb)]
    state["br"] = [x for x in state.pop("bjr") if not (x in pb and x not in b)]


def forget_project_modules(root: str) -> None:
    """Drops the modules imported from a project's own files (helpers its
    scripts import) so a run started over imports them fresh, with fresh
    globals. Hidden folders (``.venv``, ``.oberon``) are left alone."""
    root = os.path.abspath(root) + os.sep
    for name, module in list(sys.modules.items()):
        path = getattr(module, "__file__", None)
        if not path:
            continue
        path = os.path.abspath(path)
        if not path.startswith(root):
            continue
        parts = path[len(root):].split(os.sep)
        if any(p.startswith(".") or p == "site-packages" for p in parts[:-1]):
            continue
        del sys.modules[name]


class _ReplaySource:
    """A key source that plays back a replay's frames."""

    def __init__(self, live):
        #: Touches from the left mouse button, like the live source.
        self.touch_from_mouse = bool(getattr(live, "touch_from_mouse", False))
        self.raw = getattr(live, "raw", None)
        self._now: dict = {}
        self._prev: dict = {}

    def set(self, tick):
        self._prev, self._now = self._now, tick

    def sample_keys(self):
        n, p = self._now, self._prev
        k, pk, b, pb = (set(n.get("k") or ()), set(p.get("k") or ()), set(n.get("b") or ()),
                        set(p.get("b") or ()))
        return (sorted(k), sorted((k - pk) | set(n.get("kp") or ())),
                sorted((pk - k) | set(n.get("kr") or ())), sorted(b),
                sorted((b - pb) | set(n.get("bp") or ())), sorted((pb - b) | set(n.get("br") or ())))

    def key_down(self, k):
        return k in (self._now.get("k") or ())

    def key_pressed(self, k):
        return ((k in (self._now.get("k") or ()) and k not in (self._prev.get("k") or ()))
                or k in (self._now.get("kp") or ()))

    def key_released(self, k):
        return ((k in (self._prev.get("k") or ()) and k not in (self._now.get("k") or ()))
                or k in (self._now.get("kr") or ()))

    def button_down(self, b):
        return b in (self._now.get("b") or ())

    def button_pressed(self, b):
        return ((b in (self._now.get("b") or ()) and b not in (self._prev.get("b") or ()))
                or b in (self._now.get("bp") or ()))

    def button_released(self, b):
        return ((b in (self._prev.get("b") or ()) and b not in (self._now.get("b") or ()))
                or b in (self._now.get("br") or ()))

    def mouse_delta(self):
        m = self._now.get("m") or (0.0, 0.0)
        return (float(m[0]), float(m[1]))

    def mouse_locked(self):
        return bool(self._now.get("l"))

    def mouse_position(self):
        p = self._now.get("p")
        return None if p is None else (float(p[0]), float(p[1]))

    def touches(self):
        return [tuple(t) for t in self._now.get("t") or ()]

    def gamepad_names(self):
        return list(self._now.get("n") or ())


class _MemoryStore(_Store):
    """Saves and settings kept in memory, starting from a replay's copy of
    them: a replay plays back with the saves it was recorded with, and
    never writes the player's."""

    def __init__(self, files, log):
        super().__init__(None, log)
        self.files = {str(k).replace("\\", "/"): v for k, v in dict(files or {}).items()}

    @staticmethod
    def _key(rel):
        return str(rel).replace(os.sep, "/")

    def read(self, rel):
        data = self.files.get(self._key(rel))
        return None if data is None else json.loads(json.dumps(data))

    def write(self, rel, data):
        self.files[self._key(rel)] = json.loads(json.dumps(data))

    def remove(self, rel):
        self.files.pop(self._key(rel), None)

    def has(self, rel):
        return self._key(rel) in self.files

    def names(self, sub, suffix):
        prefix = self._key(sub).rstrip("/") + "/"
        return sorted(k[len(prefix):-len(suffix)] for k in self.files
                      if k.startswith(prefix) and k.endswith(suffix) and "/" not in k[len(prefix):])


def _store_files(folder):
    """Every save and settings file under ``folder``, by relative path
    (what a replay keeps, so it plays back with the same saves)."""
    out = {}
    if not folder or not os.path.isdir(folder):
        return out
    for dirpath, dirnames, filenames in os.walk(folder):
        dirnames[:] = sorted(d for d in dirnames if d != "replays" and not d.startswith("."))
        for name in sorted(filenames):
            if not name.endswith(".json"):
                continue
            path = os.path.join(dirpath, name)
            try:
                with open(path, encoding="utf-8") as f:
                    out[os.path.relpath(path, folder).replace(os.sep, "/")] = json.load(f)
            except (OSError, ValueError):
                continue
    return out


class Replays:
    """The runner's side of ``ctx.replay``: it keeps every run's input from
    its first frame (so a run can be saved at any time), saves ``.replay``
    files, and plays them back.

    A replay holds **input, not state**: per frame the keys, mouse buttons,
    mouse movement and position, touches, connected pads and screen size
    scripts saw, plus the runner's own values (the time step in
    nanoseconds and its controls, passed to :meth:`begin_frame`); and the
    run's random seed and the saves and settings it started with. Playing
    it starts the run over and feeds all of that back, so a deterministic
    game (H3a's physics, ``ctx.random``) plays out exactly as recorded. Every :data:`REPLAY_CHECK_EVERY` frames
    it notes the physics fingerprint, so playback says where it drifted.

    ``runner`` names the runner and its version (a replay only plays on
    the runner that made it); ``base`` is where relative paths start;
    ``folder`` where replays go by default; ``scene`` the scene's path
    relative to the project; ``save_dir`` where the run's saves are read
    from.
    """

    def __init__(self, backend, runner, base, scene, folder=None, save_dir=None, windowed=None):
        self.backend = backend
        self.runner = str(runner)
        self.base = os.path.abspath(base)
        self.root = project_root(self.base)
        self.scene = str(scene).replace(os.sep, "/")
        self.folder = folder or os.path.join(self.base, "replays")
        self.save_dir = save_dir
        self.windowed = windowed
        self.host = None
        self.seed = 0
        self.store_files: dict = {}
        self.ticks: list = []
        self.checks: list = []
        self.frames = 0
        self.record_path = None
        self.playing = None  # the replay being played (its data), or None
        self.length = None
        self.path = None
        self.drift = None
        self.reloaded = False
        self.pending = None  # a replay to play once this frame ends
        self._prev: dict = {}
        self._frames_iter = None
        self._next = None
        self._checks: dict = {}
        self._live_src = None
        self._source = None
        self._ended = False
        self._drift_news = None
        #: Whether the runner feeds the replay's time step back, so a live
        #: one that differs means playback went wrong (Oberon's Play steps
        #: with the replay's itself, so it turns this off).
        self.check_clock = True
        #: Mixed into the build hash: what the runner plays besides the
        #: project's files (Oberon's Play: the scene as edited, saved or not).
        self.salt = ""

    def build(self):
        """This build's fingerprint (:func:`build_hash`, with :attr:`salt`)."""
        build = build_hash(self.root)
        if not self.salt:
            return build
        return hashlib.blake2b(f"{build}:{self.salt}".encode(), digest_size=8).hexdigest()

    # --- the runner's calls ----------------------------------------------

    def new_run(self, playback=None):
        """Starts a run (the first, or over for ``playback``, a replay's
        data): picks the random seed and the saves it starts with. Returns
        the store the new host's ``ctx.save``/``ctx.settings`` use (None:
        the save folder as usual)."""
        self.ticks, self.checks, self.frames, self._prev = [], [], 0, {}
        self.drift, self.reloaded, self._ended, self._drift_news = None, False, False, None
        self.playing, self.length, self._frames_iter, self._next = None, None, None, None
        store = None
        if playback is not None:
            self.playing = playback
            self.length = int(playback["frames"])
            self.seed = int(playback["seed"])
            self.store_files = dict(playback.get("store") or {})
            self._frames_iter = _decode_ticks(playback["ticks"])
            self._next = next(self._frames_iter, None)
            self._checks = {int(c[0]): str(c[1]) for c in playback["checks"] if len(c) >= 2}
            store = _MemoryStore(self.store_files, self.backend.log)
            self.path = playback.get("_path")
        else:
            self.path = None
            self.seed = int.from_bytes(os.urandom(4), "little") & 0x7FFFFFFF
            self.store_files = _store_files(self.save_dir)
        random.seed(self.seed)
        return store

    def attach(self, host):
        """Joins a run's host: ``ctx.random`` gets the run's seed."""
        self.host = host
        host.replays = self
        host.ctx.random = random.Random(self.seed)
        self._live_src = host.ctx.input._src
        self._source = _ReplaySource(self._live_src) if self.playing is not None else None
        if self._source is not None:
            host.ctx.input._src = self._source

    def first_tick(self):
        """The first frame to play, before the run starts over (or None)."""
        return self._next

    def begin_frame(self, live, screen=None):
        """Starts a frame: picks this frame's input (the replay's, or the
        player's) and returns the runner's tick values to use (``live``,
        or the replay's), logging them for the run."""
        host = self.host
        self.frames += 1
        frame = self.frames
        state = None
        if self.playing is not None:
            state, self._next = self._next, next(self._frames_iter, None)
            if state is None:
                self._finish_playback()
        if state is not None:
            self._source.set(state)
            if frame in self._checks and self.drift is None:
                now = self.backend.physics_hash()
                if now != self._checks[frame]:
                    self._drifted(frame, f"physics {now} where the recording had "
                                         f"{self._checks[frame]}")
            ldt = live.get("dt")
            if (self.check_clock and self.drift is None and isinstance(ldt, int)
                    and isinstance(state.get("dt"), int) and ldt != state["dt"]):
                self._drifted(frame, "the frame's time step differs")
            log = dict(state)
        else:
            src = host.ctx.input._src
            log = _sample_input(src)
            _taps(log, self._prev)
            log.update({k: _plain_tick(v) for k, v in live.items()})
            if screen:
                log["s"] = [int(screen[0]), int(screen[1])]
        enc = _encode_tick(log, self._prev)
        if enc or not self.ticks or not isinstance(self.ticks[-1], int):
            self.ticks.append(enc if enc else 1)
        else:
            self.ticks[-1] += 1
        self._prev = {k: v for k, v in log.items() if k in _STICKY}
        if frame % REPLAY_CHECK_EVERY == 0:
            self.checks.append([frame, self.backend.physics_hash()])
        if state is None:
            return dict(live)
        return {k: state.get(k) for k in live}

    def screen(self, live):
        """The screen size scripts see: the recorded one while playing."""
        if self.playing is not None and self._source is not None:
            s = self._source._now.get("s")
            if s:
                return (int(s[0]), int(s[1]))
        return live

    def publish_news(self):
        """Tells scripts what happened as the frame began (``replay:ended``,
        ``replay:drifted``), once the frame's entities are in."""
        if self._ended:
            self._ended = False
            self.host.publish(Message("replay:ended", self.path))
        if self._drift_news is not None:
            frame, self._drift_news = self._drift_news, None
            self.host.publish(Message("replay:drifted", frame))

    def next_tick(self):
        """The frame after this one in the replay (None: not playing, or
        this was the last)."""
        return self._next if self.playing is not None else None

    def end_run(self):
        """The run is over: writes the replay being recorded. Returns its
        path, or None when none was being recorded."""
        if self.record_path is None:
            return None
        try:
            return self.save(self.record_path)
        finally:
            self.record_path = None

    # --- ctx.replay ------------------------------------------------------

    def _resolve(self, path):
        path = os.fspath(path)
        return path if os.path.isabs(path) else os.path.join(self.base, path)

    def default_path(self):
        stem = os.path.splitext(os.path.basename(self.scene))[0] or "run"
        stamp = time.strftime("%Y%m%d-%H%M%S", time.localtime())
        path = os.path.join(self.folder, f"{stem}-{stamp}.replay")
        n = 2
        while os.path.exists(path):
            path = os.path.join(self.folder, f"{stem}-{stamp}-{n}.replay")
            n += 1
        return path

    def record(self, path=None):
        path = self._resolve(path) if path is not None else self.default_path()
        self.record_path = path
        return path

    def save(self, path=None):
        """Writes the run so far; returns the file's path."""
        path = self._resolve(path) if path is not None else self.default_path()
        if self.reloaded:
            self.backend.log("warn", "scripts were reloaded during this run, so its replay "
                                     "may not play back the same")
        data = {
            "automata_replay": REPLAY_FORMAT,
            "build": self.build(),
            "runner": self.runner,
            "scene": self.scene,
            "windowed": self.windowed,
            "made": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
            "seed": self.seed,
            "frames": self.frames,
            "store": self.store_files,
            "checks": self.checks,
            "ticks": self.ticks,
        }
        folder = os.path.dirname(os.path.abspath(path))
        os.makedirs(folder, exist_ok=True)
        tmp = f"{path}.{os.getpid()}.tmp"
        with open(tmp, "wb") as raw, gzip.GzipFile(fileobj=raw, mode="wb", mtime=0) as f:
            f.write(json.dumps(data, separators=(",", ":")).encode("utf-8"))
        os.replace(tmp, path)
        self.path = path
        return path

    def check(self, data, name):
        """Raises :class:`ReplayError` unless ``data`` can play here."""
        if data["runner"].split(" ")[0] != self.runner.split(" ")[0]:
            raise ReplayError(f"{name} was recorded in {data['runner']}; it plays back there "
                              f"only (this is {self.runner})")
        if data["scene"] != self.scene:
            raise ReplayError(f"{name} is a replay of {data['scene']}, not {self.scene}")
        build = self.build()
        if data["build"] != build or data["runner"] != self.runner:
            raise ReplayError(
                f"{name} was recorded with another build of the game ({data['build']} on "
                f"{data['runner']}; this is {build} on {self.runner}). A replay holds input, "
                "not the game itself, so it only plays on the build that made it")
        if (self.windowed is not None and data.get("windowed") is not None
                and data["windowed"] != self.windowed):
            where = "in a window" if data["windowed"] else "headless"
            self.backend.log("warn", f"{name} was recorded {where}; it may drift here")

    def play(self, path):
        full = self._resolve(path)
        data = read_replay(full)
        self.check(data, os.path.basename(full))
        data["_path"] = full
        self.pending = data
        return full

    def stop(self):
        """Ends recording (writing the file) and playback; returns the
        written path or None."""
        written = None
        if self.record_path is not None:
            written = self.save(self.record_path)
            self.record_path = None
        if self.playing is not None:
            self._finish_playback(announce=False)
        self.pending = None
        return written

    # --- inside ----------------------------------------------------------

    def _finish_playback(self, announce=True):
        self.playing = None
        self._frames_iter = None
        self._next = None
        if self.host is not None and self._live_src is not None:
            self.host.ctx.input._src = self._live_src
        self._source = None
        self._ended = announce

    def _drifted(self, frame, why):
        self.drift = frame
        self.backend.log("warn", f"the replay drifted from the recording at frame {frame} "
                                 f"({why}): the game isn't deterministic there")
        self._drift_news = frame


class Replay:
    """``ctx.replay``: record a run's input to a ``.replay`` file and play
    it back exactly::

        def update(entity, ctx):
            if ctx.input.just_pressed("f5"):
                ctx.replay.save()                  # this run, from its start
            if ctx.input.just_pressed("f9"):
                ctx.replay.play("replays/best.replay")

    A replay always starts where the run started (the scene's first
    frame): it holds input, not state, so ``record`` and ``save`` can be
    called at any time and still keep everything since then. ``play``
    starts the run over and feeds the recorded input back; the player's
    own input returns when it ends (``replay:ended`` is published) or on
    ``stop()``. Replays from another build of the game (any changed scene,
    script or asset) are refused with :class:`ReplayError`.

    Plays back exactly when the game is deterministic: physics is (H3a);
    use ``ctx.random`` (or ``random``, which is seeded per run) for chance,
    not the clock or ``time.time()``, and iterate lists or dicts rather
    than sets of strings.
    """

    def __init__(self, host):
        self._host = host

    def _replays(self):
        r = getattr(self._host, "replays", None)
        if r is None:
            raise RuntimeError("replays need a runner (run_scene or Oberon's Play)")
        return r

    def record(self, path: str | None = None) -> str:
        """Saves this run when it ends, or on :meth:`stop`: everything from
        its first frame. ``path`` is relative to the scene's folder; by
        default ``replays/<scene>-<date>-<time>.replay`` (in an exported
        game, in the player's save folder). Returns the path."""
        return self._replays().record(path)

    def save(self, path: str | None = None) -> str:
        """Writes the run so far to a replay now (and keeps going).
        Returns the path."""
        return self._replays().save(path)

    def play(self, path: str) -> str:
        """Plays a replay: once this frame ends the run starts over and the
        recorded input drives it. Raises ``FileNotFoundError``, or
        :class:`ReplayError` for a replay of another build, scene or
        runner."""
        return self._replays().play(path)

    def stop(self) -> str | None:
        """Ends recording (writing the file, whose path it returns) and
        playback (the player's input takes over where the replay is)."""
        return self._replays().stop()

    @property
    def recording(self) -> bool:
        """Whether this run will be saved when it ends (see :meth:`record`)."""
        r = getattr(self._host, "replays", None)
        return r is not None and r.record_path is not None

    @property
    def playing(self) -> bool:
        """Whether a replay drives the run."""
        r = getattr(self._host, "replays", None)
        return r is not None and r.playing is not None

    @property
    def frame(self) -> int:
        """This frame's number in the run (and the replay), from 1."""
        r = getattr(self._host, "replays", None)
        return 0 if r is None else r.frames

    @property
    def length(self) -> int | None:
        """How many frames the replay being played has (None when none is)."""
        r = getattr(self._host, "replays", None)
        return None if r is None else r.length

    @property
    def path(self) -> str | None:
        """The replay last played or written."""
        r = getattr(self._host, "replays", None)
        return None if r is None else r.path

    @property
    def drift(self) -> int | None:
        """The frame where playback stopped matching the recording (its
        physics fingerprint differs), or None."""
        r = getattr(self._host, "replays", None)
        return None if r is None else r.drift

    def __repr__(self):
        state = "playing" if self.playing else "recording" if self.recording else "idle"
        return f"Replay({state}, frame={self.frame})"


class _HeldInput:
    """An input source that reports nothing held or pressed: what scripts
    see while a cutscene holds input. Where the cursor is, whether it's
    captured and which gamepads are connected still come through."""

    touch_from_mouse = True
    raw = None

    def __init__(self, live):
        self._live = live

    def __getattr__(self, name):
        return getattr(self._live, name)

    def touches(self):
        return []

    def key_down(self, k):
        return False

    key_pressed = key_released = button_down = button_pressed = button_released = key_down

    def mouse_delta(self):
        return (0.0, 0.0)


class Cutscene:
    """``ctx.cutscene``: plays ``.cutscene.ron`` files (made in Oberon's
    Cutscene editor or with :class:`automata.Cutscene`) and tells you about
    the one playing::

        def on_enter(self, other):
            if not self.entity.state.get("seen"):
                self.entity.state["seen"] = True
                ctx.cutscene.play("cutscenes/gate.cutscene.ron")

        ctx.subscribe("cutscene:finished", lambda msg: open_gate())
        ctx.subscribe("cutscene:door_slam", lambda msg: shake())  # an event

    A cutscene moves the camera through its shots, plays animations,
    sounds and videos, shows and hides entities, fades the screen and
    shows subtitles (keys of ``ctx.tr``'s tables, or plain text). While
    one plays that holds input, scripts see no keys, buttons or mouse
    movement, and Play's built-in controls rest. Enter, Space, or a
    gamepad's Start or A skips a skippable one to its end state.

    Its news comes on channels, with the file as the message's data:
    ``cutscene:started``, ``cutscene:<event>`` for each event on its Events
    track, ``cutscene:skipped`` (then ``cutscene:finished``),
    ``cutscene:stopped`` and ``cutscene:finished``.

    Requests apply after the frame's scripts have run, so ``playing``
    turns True in the next frame.
    """

    def __init__(self, host):
        self._host = host

    def _st(self):
        return self._host._cutscene

    def play(self, path: str, skippable: bool = True, hold_input: bool = True) -> None:
        """Plays the cutscene in ``path`` (relative to the scene's folder),
        stopping any playing. ``skippable=False`` ignores the skip keys;
        ``hold_input=False`` lets scripts and the built-in controls keep
        the input."""
        if not isinstance(path, (str, os.PathLike)):
            raise TypeError(f"play takes a cutscene file's path, not {path!r}")
        text = os.fspath(path).replace("\\", "/")
        if not text.endswith(".ron"):
            raise ValueError(f"cutscene files end in .cutscene.ron, not {text!r}")
        self._host.backend.cutscene_request(["play", text, bool(skippable), bool(hold_input)])

    def skip(self) -> None:
        """Jumps the playing cutscene to its end state (even an unskippable
        one): its last pose, camera, visibility and kept sounds; events
        it hadn't reached don't fire."""
        self._host.backend.cutscene_request(["skip"])

    def stop(self) -> None:
        """Stops the playing cutscene where it is, without its end state."""
        self._host.backend.cutscene_request(["stop"])

    @property
    def playing(self) -> bool:
        """Whether a cutscene is playing."""
        return self._st() is not None

    @property
    def path(self) -> str | None:
        """The file playing, or None."""
        st = self._st()
        return None if st is None else st.get("path")

    @property
    def time(self) -> float:
        """Seconds into the cutscene playing (0 when none is)."""
        st = self._st()
        return 0.0 if st is None else float(st.get("time", 0.0))

    @property
    def length(self) -> float:
        """How long the cutscene playing is, in seconds (0 when none is)."""
        st = self._st()
        return 0.0 if st is None else float(st.get("length", 0.0))

    @property
    def skippable(self) -> bool:
        """Whether the player may skip the cutscene playing."""
        st = self._st()
        return bool(st and st.get("skippable"))

    @property
    def holds_input(self) -> bool:
        """Whether the cutscene playing holds the input."""
        st = self._st()
        return bool(st and st.get("hold"))

    @property
    def letterbox(self) -> float:
        """How far the cutscene's letterbox bars are in, 0 to 1 (0 when
        none is playing): a HUD can move out of their way."""
        st = self._st()
        return 0.0 if st is None else float(st.get("bars") or 0.0)

    def __repr__(self):
        st = self._st()
        if st is None:
            return "Cutscene(none playing)"
        return f"Cutscene({st.get('path')!r} at {float(st.get('time', 0.0)):.2f}s)"


LETTERBOX_ASPECT = 2.39


def letterbox_bar(amount: float, width: float, height: float) -> float:
    """The height of each letterbox bar on a ``width`` x ``height`` screen
    with the bars ``amount`` (0 to 1) of the way in: at 1 the picture
    between them is 2.39:1 (none on a screen already wider)."""
    if width <= 0.0 or height <= 0.0 or amount != amount:
        return 0.0
    full = max(0.0, (height - width / LETTERBOX_ASPECT) * 0.5)
    return full * min(1.0, max(0.0, amount))


WEATHER_PRESETS = ("clear", "rain", "storm", "snow", "sandstorm", "fog", "windy")
WEATHER_FIELDS = (
    "rain", "snow", "dust", "wetness", "snow_cover", "wind", "gusts", "clouds",
    "haze", "haze_color", "fog_noise", "dim", "lightning",
)


def _vec3_or_none(value, what):
    """Two or three numbers as a 3-list (z 0), or None."""
    if value is None:
        return None
    v = [float(x) for x in value]
    if len(v) == 2:
        v.append(0.0)
    if len(v) != 3 or not all(math.isfinite(x) for x in v):
        raise ValueError(f"{what} is 2 or 3 numbers, not {value!r}")
    return v


class Projectiles:
    """``ctx.projectiles``: bullets, arrows, thrown things, balls and
    patterns of many shots, simulated by the engine::

        def update(entity, ctx):
            if ctx.input.just_pressed("f"):
                ctx.projectiles.fire("prefabs/arrow.prefab",
                                     entity.transform.position,
                                     direction=(0, 0, -1), owner=entity)

        def on_hit(entity, ctx, hit):          # on the shooter
            if hit.other is not None and "hp" in hit.other.state:
                hit.other.state["hp"] -= 10

    A projectile prefab's first entity has a **Projectile** (Oberon's
    Inspector, or ``at.Projectile``): its speed, gravity, drag, lifetime,
    range, homing, radius, and what it does on contact (vanish, stop,
    stick or bounce). Each physics step the engine moves every shot and
    sweeps it along its move, so even a very fast one never passes through
    a thin wall. Shots never strike their ``owner`` or what belongs to it.

    Each contact goes to ``on_hit`` on the owner (and on the shot, if its
    prefab has a script) as a :class:`ShotHit`, and to the channel
    ``<owner name>:hit:<projectile name>``; ``hits`` lists the frame's.
    Finished shots are hidden and reused by the next firing, so firing
    thousands doesn't keep making entities.

    Requests apply after the frame's scripts have run: a shot fired now
    flies from the next frame.
    """

    def __init__(self, host):
        self._host = host

    def _entity_id(self, entity, what):
        if entity is None:
            return None
        eid = getattr(entity, "id", entity)
        if isinstance(eid, bool) or not isinstance(eid, int):
            raise TypeError(f"{what} is an entity (or its id), not {entity!r}")
        return self._host._driver_id(eid)

    def fire(self, prefab, position, velocity=None, direction=None, owner=None,
             target=None, rotation=None) -> None:
        """Fires a shot of ``prefab`` (a ``.prefab`` file whose first entity
        has a Projectile, relative to the scene's folder) from
        ``position``. ``velocity`` (m/s) sets how it leaves, else
        ``direction`` at the Projectile's speed, else the prefab's facing.
        ``owner`` (who fired it) is never struck and hears its hits in
        ``on_hit``; ``target`` is what a homing shot turns towards;
        ``rotation`` (Euler radians) turns it when it doesn't face its
        flight. A missing prefab file raises ``FileNotFoundError``."""
        key = self._host.backend.prepare_projectile(prefab)
        pos = _vec3_or_none(position, "position")
        if pos is None:
            raise ValueError("fire needs a position")
        vel = _vec3_or_none(velocity, "velocity")
        aim = _vec3_or_none(direction, "direction")
        if aim is not None and math.hypot(*aim) <= 1e-9:
            raise ValueError("direction can't be zero")
        rot = _vec3_or_none(rotation, "rotation")
        self._host.backend.projectile_request([
            "fire", key, pos, vel, aim,
            self._entity_id(owner, "owner"), self._entity_id(target, "target"), rot,
        ])

    def clear(self, prefab=None) -> None:
        """Ends every shot in the world, or only ``prefab``'s."""
        key = None if prefab is None else self._host.backend.prepare_projectile(prefab)
        self._host.backend.projectile_request(["clear", key])

    def steer(self, shot, velocity=None, target=None, vanish=False, stop_homing=False) -> None:
        """Changes a shot in flight (``shot``: its entity, e.g. a hit's
        ``projectile``): a new ``velocity``, a new homing ``target``,
        ``stop_homing=True``, or ``vanish=True`` to end it now."""
        self._host.backend.projectile_request([
            "steer", self._entity_id(shot, "shot"), _vec3_or_none(velocity, "velocity"),
            self._entity_id(target, "target"), bool(vanish), bool(stop_homing),
        ])

    def count(self, prefab=None) -> int:
        """How many shots are out as the frame began (of ``prefab``, or
        all)."""
        counts = self._host._shot_counts()
        if prefab is None:
            return sum(counts.values())
        try:
            key = self._host.backend.prepare_projectile(prefab)
        except (FileNotFoundError, TypeError):
            return 0
        return int(counts.get(key, 0))

    @property
    def hits(self) -> list:
        """What shots struck since the last frame (:class:`ShotHit` values),
        oldest first."""
        return list(self._host._shot_hits)

    def __repr__(self):
        return f"Projectiles({self.count()} out)"


class Weather:
    """``ctx.weather``: the scene's weather, and fades to another::

        def on_enter(self, other):
            ctx.weather.set("storm", fade=10)   # darkens over ten seconds

        def update(self, dt):
            if ctx.weather.current["rain"] > 0.5:
                self.entity.state["sheltering"] = True

    The presets are ``"clear"``, ``"rain"``, ``"storm"``, ``"snow"``,
    ``"sandstorm"``, ``"fog"`` and ``"windy"``. Keywords set fields over
    the preset (``ctx.weather.set("rain", fade=5, wetness=0.3)``); with no
    preset they change the weather it's heading to
    (``ctx.weather.set(wind=1.0)``). The fields, 0..1 each, are ``rain``,
    ``snow``, ``dust``, ``wetness`` (wet, shiny ground and puddles),
    ``snow_cover``, ``wind``, ``gusts``, ``clouds``, ``haze``,
    ``haze_color`` (an ``(r, g, b)``), ``fog_noise`` (drifting fog banks),
    ``dim`` (a darker sky and sun) and ``lightning`` (how often it strikes).

    The scene's Environment carries the weather (Oberon's Inspector sets
    where a scene starts); the weather moves grass, water, spring bones and
    particles with its gusting wind, and plays rain, wind and thunder.

    Changes apply after the frame's scripts have run, so ``target`` shows
    them in the next frame.
    """

    def __init__(self, host):
        self._host = host

    def _st(self):
        return self._host._weather_state()

    def set(self, preset=None, fade: float = 0.0, **fields) -> None:
        """Fades the weather to ``preset`` (a name or an ``at.Weather``,
        with any ``fields`` set over it) over ``fade`` seconds; 0 changes
        it at once."""
        if preset is not None and not isinstance(preset, str) and hasattr(preset, "to_dict"):
            # An at.Weather: exactly that weather (clear, then every field).
            fields = {**preset.to_dict(), **fields}
            preset = "clear"
        if preset is not None:
            if not isinstance(preset, str):
                raise TypeError(f"weather presets are names, not {preset!r}")
            if preset.strip().lower() not in WEATHER_PRESETS:
                raise ValueError(
                    f"no weather preset {preset!r}; the presets are {', '.join(WEATHER_PRESETS)}"
                )
            preset = preset.strip().lower()
        fade = float(fade)
        if not fade >= 0.0 or fade == float("inf"):
            raise ValueError("fade is seconds, 0 or more")
        out = {}
        for name, value in fields.items():
            if name not in WEATHER_FIELDS:
                raise ValueError(
                    f"no weather field {name!r}; the fields are {', '.join(WEATHER_FIELDS)}"
                )
            if name == "haze_color":
                rgb = [float(c) for c in value]
                if len(rgb) != 3:
                    raise ValueError("haze_color is (r, g, b)")
                out[name] = rgb
            else:
                out[name] = float(value)
        self._host.backend.weather_request([preset, fade, out])

    def clear(self, fade: float = 0.0) -> None:
        """Fades to clear skies over ``fade`` seconds."""
        self.set("clear", fade)

    @property
    def current(self) -> dict:
        """The weather right now, a dict of its fields, plus ``flash`` (how
        brightly lightning lights the scene) and ``gust`` (the wind's gust
        right now, around 1)."""
        st = self._st()
        if st is None:
            out = _clear_weather()
            out.update(flash=0.0, gust=1.0)
            return out
        return dict(st.get("cur") or {})

    @property
    def target(self) -> dict:
        """The weather it's fading to (or is, once there), a dict."""
        st = self._st()
        return _clear_weather() if st is None else dict(st.get("tgt") or {})

    @property
    def preset(self) -> str | None:
        """The preset it's heading to, or None when it's not exactly one."""
        st = self._st()
        return "clear" if st is None else st.get("preset")

    @property
    def fade_left(self) -> float:
        """Seconds of fade left (0 once there)."""
        st = self._st()
        return 0.0 if st is None else float(st.get("fade", 0.0))

    @property
    def fading(self) -> bool:
        """Whether it's fading from one weather to another."""
        return self.fade_left > 0.0

    @property
    def strikes(self) -> int:
        """Lightning strikes so far."""
        st = self._st()
        return 0 if st is None else int(st.get("strikes", 0))

    @staticmethod
    def presets() -> list:
        """The preset names."""
        return list(WEATHER_PRESETS)

    @staticmethod
    def fields() -> list:
        """The field names."""
        return list(WEATHER_FIELDS)

    def __repr__(self):
        st = self._st()
        name = self.preset or "custom"
        if st is not None and float(st.get("fade", 0.0)) > 0.0:
            return f"Weather(fading to {name} for {float(st['fade']):.1f}s)"
        return f"Weather({name})"


class World:
    """``ctx.world``: the big world streaming in cells, when the scene has
    a World Streamer::

        def update(self, dt):
            if not ctx.world.ready:
                ctx.hud.text("Loading…", 20, 20)        # cells still coming in
            if ctx.input.just_pressed("f5"):
                ctx.world.save()                         # into ctx.save["world"]

        def start(self):
            ctx.world.load()                             # what the save kept

    Cells near the camera (or the streamer's focus entity) load in the
    background and unload behind it. What the player changes in a cell (an
    entity moved, destroyed, hidden or shown, or with other attributes) is
    remembered when the cell unloads, and comes back when it loads again.
    :meth:`save` puts that memory in the save slot, for every world the
    game has visited, and :meth:`load` puts it back; :meth:`forget` starts
    every world over.

    Cells are ``(x, z)`` pairs; cell ``(x, z)`` covers ``x * cell_size`` to
    ``(x + 1) * cell_size`` along X (and the same along Z). Entities a cell
    spawned exist only while it's loaded: look them up each time rather
    than keeping them.
    """

    def __init__(self, host):
        self._host = host

    def _st(self):
        return self._host._world or {}

    @property
    def active(self) -> bool:
        """Whether a world is streaming."""
        return bool(self._st().get("file"))

    @property
    def file(self) -> str:
        """The world file streaming (``""``: none)."""
        return str(self._st().get("file") or "")

    @property
    def cell_size(self) -> float:
        """The side of a cell, in metres (0 with no world)."""
        return float(self._st().get("cell") or 0.0)

    def _cells(self, key):
        return [tuple(c) for c in self._st().get(key) or ()]

    @property
    def loaded(self) -> list:
        """The cells in the world now, as ``(x, z)``."""
        return self._cells("loaded")

    @property
    def just_loaded(self) -> list:
        """Cells that came in since the last frame."""
        return self._cells("new")

    @property
    def just_unloaded(self) -> list:
        """Cells that went since the last frame."""
        return self._cells("gone")

    @property
    def ready(self) -> bool:
        """Whether every cell near the focus is in (False with no world)."""
        return bool(self._st().get("ready"))

    @property
    def pending(self) -> int:
        """Cells being read or placed."""
        return int(self._st().get("pending") or 0)

    @property
    def stand_ins(self) -> int:
        """Far cells showing their baked stand-ins."""
        return int(self._st().get("stand") or 0)

    @property
    def focus(self) -> Vec3:
        """Where cells load around."""
        f = self._st().get("focus") or (0.0, 0.0, 0.0)
        return (float(f[0]), float(f[1]), float(f[2]))

    def cell_at(self, point) -> tuple:
        """The cell ``point`` is in (``(0, 0)`` with no world)."""
        size = self.cell_size
        if size <= 0.0:
            return (0, 0)
        p = _vec3_or_none(point, "point")
        return (math.floor(p[0] / size), math.floor(p[2] / size))

    def is_loaded(self, cell) -> bool:
        """Whether ``cell`` (an ``(x, z)``) is in the world now."""
        return tuple(cell) in self.loaded

    def focus_on(self, target=None) -> None:
        """Loads cells around ``target`` from the next frame on: an entity
        (or its id), wherever it goes; a point; or None for the streamer's
        own focus again (its focus entity, else the camera). A cutscene
        far away can load its cells before the camera cuts there."""
        if target is None:
            op = ["focus", None]
        else:
            eid = getattr(target, "id", target)
            if isinstance(eid, int) and not isinstance(eid, bool):
                op = ["focus", self._host._driver_id(eid)]
            else:
                op = ["focus", list(_vec3_or_none(target, "target"))]
        self._host.backend.world_request(op)

    def save(self, key: str = "world") -> None:
        """Keeps what the player changed in every world in
        ``ctx.save[key]``. It lands there at the start of the next frame
        (once this frame's changes are in)."""
        key = str(key)
        if key not in self._host._world_saves:
            self._host._world_saves.append(key)
        self._host.backend.world_request(["save"])

    def load(self, key: str = "world") -> bool:
        """Puts back what :meth:`save` kept in ``ctx.save[key]``: loaded
        cells load again with it, the others when they come in. False
        when the save has none."""
        data = self._host.ctx.save.get(str(key))
        if not isinstance(data, dict):
            return False
        self._host.backend.world_request(["load", {str(k): str(v) for k, v in data.items()}])
        return True

    def forget(self) -> None:
        """Forgets every change the player made in every world (a new
        game): loaded cells load again as their files have them."""
        self._host.backend.world_request(["forget"])

    def __repr__(self):
        if not self.active:
            return "World(none)"
        return f"World({self.file!r}, {len(self.loaded)} cells in)"


def _clear_weather():
    out = {name: 0.0 for name in WEATHER_FIELDS}
    out["haze_color"] = [0.6, 0.63, 0.67]
    return out


# Gameplay blocks: waves, fight phases and game states (ctx.gameplay)


def _phase_hooks(spec):
    """The ``enter``/``update``/``exit`` callables of a phase spec: a
    function (its ``update``), a dict, or an object with those
    attributes (any may be missing)."""
    if spec is None:
        return {}
    if callable(spec):
        return {"update": spec}
    if isinstance(spec, dict):
        return spec
    return {k: getattr(spec, k, None) for k in ("enter", "update", "exit")}


class Waves:
    """Runs a list of waves: spawn one, wait until it's cleared, then the
    next — the shape most horde and arena games hand-roll::

        s["waves"] = ctx.gameplay.waves(
            WAVES,
            spawn=lambda index, spec, ctx: spawn_wave(entity, ctx, index),
            remaining=lambda ctx: s.get("alive", 0),
            gap=2.0, intro=1.0,
            on_done=lambda ctx: mission_complete(entity, ctx),
        )

    Call ``update(ctx)`` once a frame from the game's ``update`` hook.
    The ``intro`` counts down before the first wave and the ``gap``
    after each cleared wave; while ``remaining(ctx) > 0`` the current
    wave is still up and nothing counts down. ``spawn(index, spec,
    ctx)`` starts wave ``index`` (``spec`` is ``waves[index]``, passed
    through for convenience); ``on_wave(index, spec, ctx)`` follows each
    spawn, and ``on_done(ctx)`` runs once when the last wave is
    cleared. ``restart()`` starts the run over. ``number`` is the
    1-based wave on screen (0 before the first).
    """

    def __init__(self, waves, spawn, remaining, *, gap: float = 2.0,
                 intro: float = 1.0, on_wave=None, on_done=None):
        if not waves:
            raise ValueError("Waves needs at least one wave")
        self.waves = list(waves)
        self.spawn = spawn
        self.remaining = remaining
        self.gap = float(gap)
        self.intro = float(intro)
        self.on_wave = on_wave
        self.on_done = on_done
        self.index = -1
        self.timer = float(intro)
        self.finished = False

    @property
    def current(self):
        """The running wave's spec, or ``None`` before the first."""
        return None if self.index < 0 else self.waves[self.index]

    @property
    def number(self) -> int:
        """The 1-based wave on screen: 0 before the first, and it stays
        on the last wave once finished."""
        return self.index + 1

    def update(self, ctx) -> None:
        """Advances the run — one call per frame."""
        if self.finished:
            return
        if self.index >= 0 and self.remaining(ctx) > 0:
            return
        self.timer -= ctx.time.delta
        if self.timer > 0:
            return
        if self.index < 0:
            index = 0
        elif self.index + 1 < len(self.waves):
            index = self.index + 1
        else:
            self.finished = True
            if self.on_done is not None:
                self.on_done(ctx)
            return
        self.index = index
        self.timer = self.gap
        spec = self.waves[index]
        self.spawn(index, spec, ctx)
        if self.on_wave is not None:
            self.on_wave(index, spec, ctx)

    def restart(self) -> None:
        """Back to before the first wave (the ``intro`` counts again)."""
        self.index = -1
        self.timer = self.intro
        self.finished = False


class Phases:
    """Ordered phases of one fight, switched by a gauge — a boss that
    changes pattern as its health drops::

        s["phases"] = ctx.gameplay.phases(
            [("slam", 0.66, slam), ("enrage", 0.0, enrage)],
            gauge=lambda ctx: (boss.attributes["health"]
                               / max(1, boss.attributes["max_health"])),
            on_change=lambda name, ctx: ctx.log(f"boss enters {name}"),
        )

    Each phase is ``(name, floor, update)`` with floors descending: it
    runs while ``gauge(ctx) >= floor``. When the gauge drops below the
    current floor the next phase begins — ``exit`` of the old, ``enter``
    of the new, then ``on_change(name, ctx)`` — and phases never go
    back, even if the gauge rises. ``update`` is a function of ``ctx``
    or a dict/object with ``enter``, ``update`` and ``exit`` (any may
    be missing). On the first ``update(ctx)`` the gauge picks the
    starting phase (a gauge already below every floor starts on the
    last), then its ``enter`` runs; a drop can cross several phases in
    one frame, each one's hooks in order.
    """

    def __init__(self, phases, gauge, *, on_change=None):
        if not phases:
            raise ValueError("Phases needs at least one phase")
        floors = [float(floor) for _, floor, _ in phases]
        if any(a < b for a, b in zip(floors, floors[1:])):
            raise ValueError("phase floors must descend")
        self._phases = [(str(name), float(floor), _phase_hooks(spec))
                        for name, floor, spec in phases]
        self.gauge = gauge
        self.on_change = on_change
        self.index = 0
        self._entered = False

    @property
    def name(self) -> str:
        """The current phase's name."""
        return self._phases[self.index][0]

    @property
    def total(self) -> int:
        """How many phases the fight has."""
        return len(self._phases)

    def update(self, ctx) -> None:
        """Advances the fight — one call per frame."""
        gauge = float(self.gauge(ctx))
        if not self._entered:
            while (self.index + 1 < len(self._phases)
                   and gauge < self._phases[self.index][1]):
                self.index += 1
            self._entered = True
            self._run("enter", ctx)
        while (self.index + 1 < len(self._phases)
               and gauge < self._phases[self.index][1]):
            self._run("exit", ctx)
            self.index += 1
            self._run("enter", ctx)
            if self.on_change is not None:
                self.on_change(self.name, ctx)
        update = self._phases[self.index][2].get("update")
        if update is not None:
            update(ctx)

    def _run(self, kind: str, ctx) -> None:
        fn = self._phases[self.index][2].get(kind)
        if fn is not None:
            fn(ctx)


class _StackFrame:
    __slots__ = ("name", "enter", "update", "exit")

    def __init__(self, name, enter, update, exit):
        self.name = name
        self.enter = enter
        self.update = update
        self.exit = exit


class GameStack:
    """A stack of game states — the top one runs: a pause menu over the
    game, settings over the pause menu::

        s["stack"] = ctx.gameplay.stack()
        s["stack"].push("play", update=play_update)
        # Esc:
        s["stack"].push("pause", enter=pause_enter, update=pause_update,
                        exit=pause_exit)

    ``push(name, enter=, update=, exit=)`` adds a state on top (the
    state below keeps its place but stops running), ``pop()`` removes
    it and returns its name (``None`` on an empty stack), and
    ``replace(name, ...)`` swaps the top. ``update(ctx)`` runs the
    pending ``enter``/``exit`` hooks first, in the order the stack
    changed, then the top state's ``update(ctx)`` — its return value
    passes through. Stack changes made *during* ``update`` take effect
    on the next call to it; made before it in the same hook, they take
    effect in it. ``top``, ``depth``, ``names`` and ``has(name)`` read
    the stack without changing it.
    """

    def __init__(self):
        self._frames: list[_StackFrame] = []
        self._pending: list[tuple[str, _StackFrame]] = []

    @property
    def top(self):
        """The top state's name, or ``None`` on an empty stack."""
        return None if not self._frames else self._frames[-1].name

    @property
    def depth(self) -> int:
        """How many states are stacked."""
        return len(self._frames)

    @property
    def names(self) -> tuple:
        """Every stacked name, bottom first."""
        return tuple(frame.name for frame in self._frames)

    def has(self, name) -> bool:
        """Whether ``name`` is stacked anywhere (the top counts)."""
        return any(frame.name == name for frame in self._frames)

    def push(self, name, *, enter=None, update=None, exit=None) -> None:
        """Adds ``name`` on top; its ``enter(ctx)`` runs at the next
        :meth:`update`."""
        frame = _StackFrame(name, enter, update, exit)
        self._frames.append(frame)
        self._pending.append(("enter", frame))

    def pop(self):
        """Removes the top state and returns its name (``None`` when
        the stack is empty); its ``exit(ctx)`` runs at the next
        :meth:`update`."""
        if not self._frames:
            return None
        frame = self._frames.pop()
        self._pending.append(("exit", frame))
        return frame.name

    def replace(self, name, *, enter=None, update=None, exit=None) -> None:
        """Pops the top state and pushes ``name`` in its place: both
        hooks run at the next :meth:`update`, the exit first."""
        self.pop()
        self.push(name, enter=enter, update=update, exit=exit)

    def update(self, ctx):
        """Runs the pending enter/exit hooks in the order the stack
        changed, then the top state's ``update(ctx)`` — its return
        value passes through. Nothing on an empty stack."""
        pending, self._pending = self._pending, []
        for kind, frame in pending:
            fn = frame.enter if kind == "enter" else frame.exit
            if fn is not None:
                fn(ctx)
        if self._frames:
            update = self._frames[-1].update
            if update is not None:
                return update(ctx)
        return None


class Gameplay:
    """``ctx.gameplay``: the building blocks for a game's flow — waves
    (:class:`Waves`), fight phases (:class:`Phases`) and a game-state
    stack (:class:`GameStack`).

    The same classes are ``automata.gameplay`` in Python games.
    """

    Waves = Waves
    Phases = Phases
    GameStack = GameStack

    def __init__(self, ctx):
        self._ctx = ctx

    def waves(self, waves, spawn, remaining, *, gap: float = 2.0,
              intro: float = 1.0, on_wave=None, on_done=None) -> Waves:
        """A new :class:`Waves` run (keep it in ``entity.state``)."""
        return Waves(waves, spawn, remaining, gap=gap, intro=intro,
                     on_wave=on_wave, on_done=on_done)

    def phases(self, phases, gauge, *, on_change=None) -> Phases:
        """A new :class:`Phases` fight (keep it in ``entity.state``)."""
        return Phases(phases, gauge, on_change=on_change)

    def stack(self) -> GameStack:
        """A new :class:`GameStack` (keep it in ``entity.state``)."""
        return GameStack()


class Context:
    """The ``ctx`` every script function receives."""

    def __init__(self, host, input_source):
        self._host = host
        self._keys = KeyStore(host)
        self.input = Input(input_source)
        self.time = Time()
        self.time._host = host
        self.physics = Physics(host)
        #: The 2D world's bodies (see :class:`Physics2D`).
        self.physics2d = Physics2D(self.physics)
        self.water = Water(host)
        #: Path finding over the navigation mesh (see :class:`Nav`).
        self.nav = Nav(host)
        #: Sight, hearing, state machines and behaviour trees (see :class:`AI`).
        self.ai = AI(self)
        #: Waves, fight phases and game states (see :class:`Gameplay`).
        self.gameplay = Gameplay(self)
        self.particles = Particles(host)
        self.scene = SceneView(host)
        #: Multiplayer: hosting, joining, players and messages (see :class:`Net`).
        self.net = Net(host)
        self.audio = Audio(host)
        #: Plays cutscenes and tells you about the one playing (see :class:`Cutscene`).
        self.cutscene = Cutscene(host)
        #: The scene's weather, and fades to another (see :class:`Weather`).
        self.weather = Weather(host)
        #: The big world streaming in cells (see :class:`World`).
        self.world = World(host)
        #: Bullets, arrows, thrown things (see :class:`Projectiles`).
        self.projectiles = Projectiles(host)
        self.hud = Hud()
        #: Buttons, toggles, sliders, progress bars, panels (see :class:`Ui`).
        self.ui = Ui(host, self.hud, self.input)
        store = getattr(host, "_store_override", None) or _Store(host.save_dir, host.backend.log)
        #: Record and play back runs (see :class:`Replay`).
        self.replay = Replay(host)
        #: Chance for scripts: a ``random.Random`` seeded per run, so replays
        #: play back the same rolls.
        self.random = random.Random()
        #: The current save slot (see :class:`SaveData`).
        self.save = SaveData(store, getattr(host, "scene", None),
                             getattr(host.backend, "save_picture", None))
        #: The player's settings (see :class:`Settings`).
        self.settings = Settings(store, host.backend.graphics,
                                 getattr(host.backend, "render_scale", None))
        #: Text in the player's language from ``lang/*.csv`` (see :class:`Strings`).
        self.tr = Strings(host, self.settings)
        #: What is spoken, shown as text (see :class:`Subtitles`).
        self.subtitles = Subtitles(self.hud, self.settings, self.tr, self.cutscene)
        #: Achievements, stats and the overlay (see :class:`automata.steam.Steam`).
        self.steam = _steam_client(host.backend.log)
        self.settings._strings = self.tr
        self.hud._strings = self.tr
        self.hud._settings = self.settings
        self.hud._input = self.input
        self.input._settings = self.settings
        self.ui._settings = self.settings
        self.ui._strings = self.tr

    @property
    def camera(self) -> Camera | None:
        """The scene camera Play renders through (None if the scene has none)."""
        for e in self._host.entities.values():
            if e._read("cam") is not None:
                return Camera(e)
        return None

    def log(self, *parts: object) -> None:
        """Writes to the Console (``print()`` works too)."""
        self._host.backend.log("info", " ".join(str(p) for p in parts))

    def warn(self, *parts: object) -> None:
        self._host.backend.log("warn", " ".join(str(p) for p in parts))

    def subscribe(self, pattern: str, fn: Callable[[Message], Any]) -> Subscription:
        """Calls ``fn(message)`` for every message published on a channel
        matching ``pattern``: an exact name, or ``*`` and ``?`` wildcards.
        Animation events arrive as ``"<entity>:animation:<event>"``::

            ctx.subscribe("Player:animation:footstep", step_sound)
            ctx.subscribe("*:animation:hit", deal_damage)

        Subscribing the same function to the same pattern again changes
        nothing, so it's safe in ``update``. A subscription made by an
        entity's script ends when the entity goes. Returns a
        :class:`Subscription` (``cancel()`` it to stop)."""
        return self._host.subscribe(pattern, fn)

    def unsubscribe(self, pattern: str, fn: Callable[[Message], Any] | None = None) -> int:
        """Ends this script's subscriptions to ``pattern`` (only those to
        ``fn`` if given), or the :class:`Subscription` passed. Returns how
        many ended."""
        return self._host.unsubscribe(pattern, fn)

    def publish(self, channel: str, data: Any = None) -> int:
        """Sends ``data`` to every subscriber of ``channel`` now (they run
        before this returns). Returns how many received it."""
        return self._host.publish(Message(str(channel), data))

    # Keys, Redis style (see KeyStore).

    def get(self, key: str) -> Any:
        """The value at ``key``: ``"Player:animation:clip"``,
        ``"Player:attr:health"``, ``"Player:transform:position"``.
        ``"Player:animation"`` gives the component, ``"Player"`` the entity.
        Raises ``KeyError`` (suggesting the nearest key) for a wrong key or a
        name two entities share."""
        return self._keys.get(key)

    def set(self, key: str, value: Any) -> None:
        """Sets the field at ``key`` (``"Player:animation:speed"``). Setting
        ``animation:clip`` plays that clip. Applies like any other write."""
        self._keys.set(key, value)

    def scan(self, pattern: str) -> dict[str, Any]:
        """Everything matching ``pattern`` (``*`` and ``?`` wildcards), in
        scene order: ``ctx.scan("Enemy_*:animation")`` gives each enemy's
        animation, ``ctx.scan("Enemy_*:attr:health")`` their health.
        Entities without that component or field are skipped."""
        return self._keys.scan(pattern)

    def keys(self, pattern: str = "*") -> list[str]:
        """The keys matching ``pattern``: ``ctx.keys("Player:attr:*")``."""
        return self._keys.keys(pattern)

    def ref(self, key: str) -> Entity | ComponentRef | FieldRef:
        """A handle to keep (from ``start``) that looks ``key`` up again on
        each use: a component (``ctx.ref("Player:animation").play("Run")``)
        or a field (``ctx.ref("Player:attr:health").value``)."""
        return self._keys.ref(key)

    # Tweens and timers.

    def tween(
        self,
        entity: Entity | str,
        field: str,
        to: Any,
        duration: float,
        ease: str | Callable[[float], float] = "out_cubic",
        *,
        start: Any = None,
        delay: float = 0.0,
        loop: bool | int = False,
        yoyo: bool = False,
        on_update: Callable[[Any], Any] | None = None,
        on_done: Callable[[], Any] | None = None,
    ) -> Tween:
        """Moves one of ``entity``'s values to ``to`` over ``duration``
        seconds along an easing curve::

            ctx.tween(door, "position", (0, 3, 0), 1.5, ease="in_out_sine")
            ctx.tween("Coin_3", "scale", (0, 0, 0), 0.3, ease="in_back",
                      on_done=coin.despawn)
            ctx.tween(entity, "attr:score", 100, 2.0, ease="linear")

        ``entity`` is an entity or its name. ``field`` is ``"position"``,
        ``"rotation"`` (Euler radians) or ``"scale"``, an attribute's name,
        or a key's ``component:field`` (``"animation:speed"``,
        ``"attr:glow"``). Numbers and tuples of numbers tween; whole numbers
        stay whole.

        ``ease`` is a curve name (see :data:`EASINGS`) or a function of
        ``t``. ``start`` overrides where it starts from (otherwise the value
        when it begins, after ``delay`` seconds). ``loop=True`` repeats it
        forever and ``loop=3`` plays it three times; ``yoyo=True`` makes
        every other play run backwards, so ``yoyo=True, loop=True`` swings
        back and forth. ``on_update(value)`` runs each frame it moves and
        ``on_done()`` when it ends.

        A new tween on the same entity and field replaces the old one.
        Tweens move values once a frame, before ``update`` runs, and stop
        when the entity goes (or the one whose script started them).
        Returns a :class:`Tween` to ``cancel()``, ``finish()`` or read.
        """
        return self._host.tween(entity, field, to, duration, ease, start, delay, loop, yoyo,
                                on_update, on_done)

    def tween_value(
        self,
        start: Any,
        end: Any,
        duration: float,
        on_update: Callable[[Any], Any] | None = None,
        ease: str | Callable[[float], float] = "out_cubic",
        *,
        delay: float = 0.0,
        loop: bool | int = False,
        yoyo: bool = False,
        on_done: Callable[[], Any] | None = None,
    ) -> Tween:
        """A tween that moves a value of your own from ``start`` to ``end``:
        read it as ``.value``, or have ``on_update(value)`` called with it
        each frame. Good for fading HUD text::

            entity.state["fade"] = ctx.tween_value(1.0, 0.0, 0.8, ease="in_quad")
            ...
            alpha = entity.state["fade"].value
            ctx.hud.text("Checkpoint!", *ctx.hud.center, color=(1, 1, 1, alpha))

        The other arguments are as for :meth:`tween`.
        """
        return self._host.tween_value(start, end, duration, on_update, ease, delay, loop, yoyo,
                                      on_done)

    def wait(self, seconds: float = 0.0,
             until: Callable[[], bool] | None = None) -> _Suspend:
        """``await ctx.wait(seconds)``: hold this hook's task for
        ``seconds`` of the entity's own time — or, with ``until``,
        resume the moment it returns true (checked every frame),
        whichever comes first. ``0`` resumes next frame. Only inside a
        hook written ``async def``::

            async def start(entity, ctx):
                while True:
                    await ctx.wait(3.0, until=lambda: ctx.input.just_pressed("e"))
                    entity.state["open"] = not entity.state["open"]
        """
        seconds = float(seconds)
        if not math.isfinite(seconds) or seconds < 0.0:
            raise ValueError(
                f"ctx.wait needs a finite number of seconds from 0, not {seconds!r}")
        if until is not None and not callable(until):
            raise TypeError(f"ctx.wait's until needs a function to call, not {until!r}")
        return _Suspend(seconds, until)

    def after(self, seconds: float, fn: Callable[..., Any], *args: Any) -> Timer:
        """Calls ``fn(*args)`` once, ``seconds`` from now::

            ctx.after(2.0, door.despawn)
            ctx.after(0.5, ctx.audio.play, "sounds/ding.ogg")

        Returns a :class:`Timer` (``cancel()`` it to call it off). Timers
        count ``ctx.time.delta`` and fire before ``update`` runs, and
        stop when the entity whose script made them goes.
        """
        return self._host.timer(seconds, fn, args, repeat=False, times=None)

    def every(
        self, seconds: float, fn: Callable[..., Any], *args: Any, times: int | None = None
    ) -> Timer:
        """Calls ``fn(*args)`` every ``seconds``, first ``seconds`` from now,
        forever or ``times`` times::

            ctx.every(1.0, spawn_enemy)
            ctx.every(0.1, blink, entity, times=6)

        Returns a :class:`Timer`: ``cancel()`` stops it. Call ``every`` from
        ``start`` (or once on an event), not from ``update``, or you'll
        start a new timer each frame.
        """
        return self._host.timer(seconds, fn, args, repeat=True, times=times)

    def ease(self, name: str | Callable[[float], float], t: float) -> float:
        """``t`` (0 to 1) through an easing curve: ``ctx.ease("out_back",
        0.5)``. See :data:`EASINGS` for the names."""
        return ease(name, t)

    if not TYPE_CHECKING:  # type checkers flag misspelt names instead
        def __getattr__(self, name):
            return self._host.backend.extra("ctx", name)


# --------------------------------------------------------------------------
# Multiplayer: ctx.net
# --------------------------------------------------------------------------

#: The port games host on unless they say otherwise.
NET_DEFAULT_PORT = 7777
#: The most bytes one message's data may take (as JSON).
NET_MAX_MESSAGE = 32 * 1024
#: Channel names the network itself uses (``net:<name>``); messages can't
#: take them.
NET_EVENTS = ("connected", "player_joined", "player_left", "disconnected", "invite")

#: Environment variables that start a game's networking before its scripts
#: do (Oberon's Play with more than one player, dedicated hosts, tests):
#: host on a port (``"0"``: a free one; ``"memory:<port>"``: in process;
#: ``"relay"``: through the game's relay), join an address or a join code,
#: how many may play, and a simulated connection
#: (:func:`parse_net_simulate`'s text).
NET_HOST_ENV = "AUTOMATA_NET_HOST"
NET_JOIN_ENV = "AUTOMATA_NET_JOIN"
NET_MAX_PLAYERS_ENV = "AUTOMATA_NET_MAX_PLAYERS"
NET_SIMULATE_ENV = "AUTOMATA_NET_SIMULATE"
#: With :data:`NET_HOST_ENV`: host as a dedicated server (``"1"``), which
#: isn't a player, named :data:`NET_SERVER_NAME_ENV` in LAN searches.
NET_DEDICATED_ENV = "AUTOMATA_NET_DEDICATED"
NET_SERVER_NAME_ENV = "AUTOMATA_NET_SERVER_NAME"
#: The relay join codes go through, in place of ``build.ron``'s ``relay``
#: (to try a game against a relay of your own).
NET_RELAY_ENV = "AUTOMATA_NET_RELAY"
#: The port a relay listens on unless its address says otherwise.
NET_RELAY_PORT = 7778
#: How many game ports, from :data:`NET_DEFAULT_PORT` up, a LAN search
#: asks (games hosted on them can be found).
NET_LAN_PORTS = 10
#: A LAN search started by reading :attr:`Net.lan_games` stops after this
#: many frames without a read (a Steam lobby search too).
NET_LAN_IDLE_FRAMES = 180
#: Steam lobbies: who can find and join the one a game hosted over Steam
#: opens (``host(steam=...)``). ``"friends"`` (``steam=True``): the host's
#: Steam friends; ``"public"``: anyone, in lobby searches; ``"private"``:
#: only those invited; ``"invisible"``: joinable, never listed.
NET_STEAM_LOBBIES = ("friends", "public", "private", "invisible")
#: How often a Steam lobby search asks Steam again, in seconds.
NET_STEAM_SEARCH_EVERY = 3.0


def _env_flag(value):
    return str(value or "").strip().lower() in ("1", "true", "yes", "on")


def parse_net_simulate(text):
    """Reads a simulated connection, ``"latency=100ms, jitter=10ms,
    loss=2%, duplicate=0"`` (any of them, in any order), into
    :meth:`Net.simulate`'s keyword arguments. Times are seconds unless they
    end in ``ms``; shares are 0 to 1 unless they end in ``%``."""
    out = {}
    for part in str(text).replace(";", ",").split(","):
        part = part.strip()
        if not part:
            continue
        key, sep, value = part.partition("=")
        key, value = key.strip().lower(), value.strip().lower()
        if not sep or key not in ("latency", "jitter", "loss", "duplicate"):
            raise ValueError(f"unknown network setting {part!r}: use latency, jitter, loss "
                             "and duplicate, like \"latency=100ms, loss=2%\"")
        scale = 1.0
        if value.endswith("ms"):
            value, scale = value[:-2], 0.001
        elif value.endswith("%"):
            value, scale = value[:-1], 0.01
        elif value.endswith("s"):
            value = value[:-1]
        try:
            out[key] = float(value) * scale
        except ValueError:
            raise ValueError(f"{key} needs a number, not {value!r}") from None
    return out


class LanGame(tuple):
    """A game found on the local network (``ctx.net.lan_games``):
    ``address`` (pass it, or the LanGame, to :meth:`Net.join`), ``name``
    (the host's player name, or a dedicated server's name), ``players``,
    ``max_players``, ``dedicated`` (the server isn't a player),
    ``compatible`` (the same version as yours; joining another is refused)
    and ``ping`` (seconds it took to answer). ``full`` says there's no
    room."""

    __slots__ = ()
    _fields = ("address", "name", "players", "max_players", "dedicated", "compatible", "ping")

    def __new__(cls, address, name, players, max_players, dedicated=False, compatible=True,
                ping=0.0):
        return tuple.__new__(cls, (str(address), str(name), int(players), int(max_players),
                                   bool(dedicated), bool(compatible), float(ping)))

    address = property(lambda self: self[0])
    name = property(lambda self: self[1])
    players = property(lambda self: self[2])
    max_players = property(lambda self: self[3])
    dedicated = property(lambda self: self[4])
    compatible = property(lambda self: self[5])
    ping = property(lambda self: self[6])

    @property
    def full(self) -> bool:
        """No room for another player."""
        return self.players >= self.max_players

    def __repr__(self):
        kind = ", dedicated" if self.dedicated else ""
        version = "" if self.compatible else ", another version"
        return (f"LanGame({self.name!r} at {self.address}, {self.players}/{self.max_players} "
                f"players{kind}{version})")


class SteamLobby(tuple):
    """A Steam lobby of this game (``ctx.net.steam_lobbies``): ``id``,
    ``name`` (the host's Steam name), ``players`` (in it now),
    ``max_players``, ``version`` and ``compatible`` (the same version as
    yours; joining another is refused). Pass it to :meth:`Net.join`.
    ``address`` is ``"lobby:<id>"``, which :meth:`Net.join` takes too.
    ``full`` says there's no room."""

    __slots__ = ()
    _fields = ("id", "name", "players", "max_players", "version", "compatible")

    def __new__(cls, id, name="", players=0, max_players=0, version="", compatible=True):  # noqa: A002
        return tuple.__new__(cls, (int(id), str(name), int(players), int(max_players), str(version),
                                   bool(compatible)))

    id = property(lambda self: self[0])
    name = property(lambda self: self[1])
    players = property(lambda self: self[2])
    max_players = property(lambda self: self[3])
    version = property(lambda self: self[4])
    compatible = property(lambda self: self[5])

    @property
    def address(self) -> str:
        """``"lobby:<id>"``: what :meth:`Net.join` takes for it."""
        return f"lobby:{self.id}"

    @property
    def full(self) -> bool:
        """No room for another player."""
        return self.max_players > 0 and self.players >= self.max_players

    def __repr__(self):
        version = "" if self.compatible else ", another version"
        return f"SteamLobby({self.name!r}, {self.players}/{self.max_players} players{version})"


def _steam_address(text):
    """``("lobby", id)`` for ``"lobby:<id>"``, ``("user", id)`` for
    ``"steam:<id>"``, else None."""
    kind, _, rest = str(text).strip().partition(":")
    kind = kind.lower()
    if kind in ("lobby", "steam") and rest.strip().isdigit():
        return ("lobby" if kind == "lobby" else "user", int(rest.strip()))
    return None


class NetPlayer:
    """A player in a network game (``ctx.net.players``): ``id`` (the host
    is 1), ``name``, ``rtt`` (round-trip seconds to them, measured by the
    host; 0 elsewhere), ``me`` (it's you) and ``host`` (it's the host)."""

    __slots__ = ("id", "name", "rtt", "me", "host")

    def __init__(self, pid, name, rtt=0.0, me=False):
        self.id = int(pid)
        self.name = str(name)
        self.rtt = float(rtt)
        self.me = bool(me)
        self.host = self.id == 1

    def __eq__(self, other):
        if isinstance(other, NetPlayer):
            return self.id == other.id
        return NotImplemented

    def __hash__(self):
        return hash(self.id)

    def __repr__(self):
        return f"NetPlayer({self.id}, {self.name!r})"


class EntityNet:
    """``entity.net``: an entity's place in a network game.

    ``mine`` is True when this machine simulates it: the server for
    ``"server"`` Network Objects, the owner for ``"owner"`` and
    ``"predicted"`` ones (and everyone, offline, for everything). Move it,
    animate it and change its synced attributes only when it's yours:
    other machines' copies are overwritten by what arrives. (A predicted
    object's owner drives it by setting its ``character_velocity`` each
    frame; the server does the moving and has the last word.) ``id`` is
    the same on every machine, ``owner`` the id of the player who owns it
    (the host is 1), ``authority`` ``"server"``, ``"owner"`` or
    ``"predicted"``, and ``velocity`` its copied velocity (with the
    Network Object's ``velocity`` on). ``relevant`` is False while the
    server isn't sending it here because it's out of the Network Object's
    ``range`` (it waits where it was last seen). All but ``mine`` and
    ``relevant`` are None offline; ``networked`` says whether it's being
    copied.
    """

    __slots__ = ("id", "owner", "authority", "mine", "velocity", "relevant")

    def __init__(self, raw=None):
        if raw is None:
            self.id = self.owner = self.authority = self.velocity = None
            self.mine = True
            self.relevant = True
            return
        nid, owner, authority, mine, velocity = raw[:5]
        self.id = int(nid) if nid else None
        self.owner = int(owner)
        self.authority = str(authority)
        self.mine = bool(mine)
        self.velocity = tuple(float(x) for x in velocity) if velocity is not None else None
        self.relevant = bool(raw[5]) if len(raw) > 5 else True

    @property
    def networked(self) -> bool:
        return self.authority is not None

    def __repr__(self):
        if not self.networked:
            return "EntityNet(offline)"
        return (f"EntityNet(id={self.id}, owner={self.owner}, "
                f"authority={self.authority!r}, mine={self.mine})")


def _net_identity(base):
    """``(game, version)``: players must match the host's. From ``build.ron``
    in ``base`` or its parent (a project), else ``game.json`` there (an
    exported game, whose ``automata-cli`` copied them from ``build.ron``), else
    the folder's name and ``""``."""
    import re

    for folder in (base, os.path.dirname(base)):
        path = os.path.join(folder, "build.ron")
        try:
            with open(path, encoding="utf-8") as f:
                text = f.read()
        except OSError:
            pass
        else:
            name = re.search(r'\bname\s*:\s*"((?:[^"\\]|\\.)*)"', text)
            version = re.search(r'\bversion\s*:\s*"((?:[^"\\]|\\.)*)"', text)
            return (name.group(1) if name else os.path.basename(folder),
                    version.group(1) if version else "")
        try:
            with open(os.path.join(folder, "game.json"), encoding="utf-8") as f:
                manifest = json.load(f)
        except (OSError, ValueError):
            continue
        if isinstance(manifest, dict) and manifest.get("name"):
            return str(manifest["name"]), str(manifest.get("version") or "")
    return os.path.basename(os.path.abspath(base)), ""


def _net_relay(base):
    """The relay join codes go through: :data:`NET_RELAY_ENV`, else
    ``build.ron``'s ``relay`` in ``base`` or its parent, else an exported
    game's ``game.json``'s; ``""`` for none."""
    import re

    env = os.environ.get(NET_RELAY_ENV, "").strip()
    if env:
        return env
    for folder in (base, os.path.dirname(base)):
        try:
            with open(os.path.join(folder, "build.ron"), encoding="utf-8") as f:
                text = f.read()
        except OSError:
            pass
        else:
            found = re.search(r'(?<![\w.])relay\s*:\s*"((?:[^"\\]|\\.)*)"', text)
            return found.group(1).strip() if found else ""
        try:
            with open(os.path.join(folder, "game.json"), encoding="utf-8") as f:
                manifest = json.load(f)
        except (OSError, ValueError):
            continue
        if isinstance(manifest, dict) and manifest.get("name"):
            return str(manifest.get("relay") or "").strip()
    return ""


def _is_join_code(text):
    """Whether ``text`` is shaped like a join code (``"ABCD-12"``)."""
    import re

    return re.fullmatch(r"[A-Za-z]{4}[- ]?[0-9]{2}", text.strip()) is not None


def _net_target(to):
    if to is None:
        return "all"
    if isinstance(to, NetPlayer):
        return to.id
    if isinstance(to, bool):
        raise TypeError("a message's 'to' can't be True or False")
    if isinstance(to, int):
        if to < 1:
            raise ValueError(f"player ids start at 1, not {to}")
        return int(to)
    if to in ("server", "host", "all", "others"):
        return "server" if to == "host" else to
    raise ValueError(f"unknown 'to' {to!r}: use \"all\", \"others\", \"server\" or a player "
                     "(its id or ctx.net.players entry)")


class Net:
    """``ctx.net``: playing with other people over a LAN or the internet.

    One player **hosts** (their game is the *server*) and the others
    **join** it by address. Everyone runs the same scenes and scripts::

        def update(entity, ctx):
            if ctx.net.offline and ctx.input.just_pressed("h"):
                ctx.net.host(port=7777, max_players=4)
            if ctx.net.offline and ctx.input.just_pressed("j"):
                ctx.net.join("192.168.1.20:7777")

    What happens arrives on channels (see :meth:`Context.subscribe`):

    - ``net:connected``: you're in (hosting started, or the host let you
      in); ``data["player"]`` is your id.
    - ``net:player_joined``: ``data["player"]``, ``data["name"]``. Everyone
      gets one per player, themselves and those already there included,
      so the host can spawn each player's avatar here.
    - ``net:player_left``: ``player``, ``name`` and ``reason`` (``"left"``,
      ``"timed out"``, ``"kicked"``, ``"connection error"``).
    - ``net:disconnected``: you're offline again; ``data["reason"]`` is
      ``"left"``, ``"server closed"``, ``"kicked"``, ``"timed out"``, ``"no
      answer"``, ``"full"``, ``"wrong game"``, ``"wrong version"``,
      ``"connection error"`` or a sentence starting ``"couldn't"``.
    - ``net:<name>``: a message sent with :meth:`send`; ``m.data`` is what
      it carries and ``m.sender`` who sent it (a player id).

    Offline you're player 1 and the server of your own game, so
    ``ctx.net.server`` is True and messages to ``"all"`` or ``"server"``
    still arrive: single player runs the same code.

    Games only find each other when they're the same game: ``build.ron``'s
    ``name`` and ``version`` must match the host's (otherwise
    ``net:disconnected`` says ``"wrong game"`` or ``"wrong version"``).

    Over the internet, joining by address needs the host to open a port
    on their router. A **relay** avoids that: the game's makers run one
    (``automata-cli relay``) and put its address in ``build.ron``'s
    ``relay``; then ``ctx.net.host(relay=True)`` gets a join code
    (:attr:`code`, like ``"ABCD-12"``) and the others
    ``ctx.net.join("ABCD-12")``.

    A game on **Steam** can host over Steam instead
    (``ctx.net.host(steam=True)``): Steam carries the packets (encrypted,
    through its relays when it must), opens a lobby that friends find in
    :attr:`steam_lobbies` or join from their friends list, and
    :meth:`invite` opens the overlay to invite them. An invite the player
    accepts arrives as ``net:invite`` (``lobby``, ``friend``, ``name``)
    and joins that game when you're offline.
    """

    def __init__(self, host):
        self._host = host
        self._ops = []
        self._state = {"mode": "offline", "me": 1, "players": [], "rtt": 0.0, "port": None,
                       "bw": [0.0, 0.0], "code": None, "lobby": None, "steam_lobbies": []}
        self._identity = None
        self._relay = None
        self._local = []  # loop-back messages when the driver has no networking
        self._local_ends = []  # games that couldn't start here: net:disconnected reasons
        self._steam_client = None
        #: The Steam lobby search: None, "auto" (reading steam_lobbies) or "asked".
        self._steam_search = None
        self._steam_idle = 0
        self._frames = 0
        #: How the environment started the game ("host"/"join"), "" if it
        #: didn't, None before the first frame looked.
        self._auto = None
        #: The LAN search: None (off), "auto" (started by reading
        #: lan_games; stops when they go unread) or "asked" (search_lan).
        self._lan = None
        self._lan_idle = 0

    # --- state ------------------------------------------------------------

    @property
    def mode(self) -> str:
        """``"offline"``, ``"hosting"``, ``"connecting"`` or ``"client"``."""
        return self._state["mode"]

    @property
    def offline(self) -> bool:
        """Not in a network game (nor joining one)."""
        return self.mode == "offline"

    @property
    def hosting(self) -> bool:
        """You're the host: others can join your game."""
        return self.mode == "hosting"

    @property
    def connecting(self) -> bool:
        """Joining: waiting for the host to answer."""
        return self.mode == "connecting"

    @property
    def connected(self) -> bool:
        """In a network game: hosting, or joined."""
        return self.mode in ("hosting", "client")

    @property
    def server(self) -> bool:
        """Whether this machine runs the game's shared state: hosting, or
        offline. Put code that only one machine should run (spawning
        enemies, keeping score) behind it."""
        return self.mode in ("hosting", "offline")

    @property
    def client(self) -> bool:
        """Whether you're in (or joining) someone else's game."""
        return self.mode in ("connecting", "client")

    @property
    def me(self) -> int:
        """Your player id: 1 offline and when hosting, 0 while joining."""
        return int(self._state["me"])

    @property
    def players(self) -> tuple[NetPlayer, ...]:
        """Everyone in the game, by id (empty offline)."""
        me = self.me
        return tuple(NetPlayer(p[0], p[1], p[2] if len(p) > 2 else 0.0, p[0] == me)
                     for p in self._state["players"])

    def player(self, pid: int) -> NetPlayer | None:
        """The player with id ``pid``, or None if they're not here."""
        for p in self.players:
            if p.id == pid:
                return p
        return None

    @property
    def rtt(self) -> float:
        """The round-trip time to the host in seconds (a client; 0
        otherwise)."""
        return float(self._state.get("rtt") or 0.0)

    @property
    def port(self) -> int | None:
        """The port you host on (or send from), or None offline."""
        return self._state.get("port")

    @property
    def code(self) -> str | None:
        """The **join code** of the game you host through a relay
        (``host(relay=True)``): what the others type to join it, like
        ``"ABCD-12"``. None until the relay answers (a frame or two), and
        when not hosting through one. Show it on screen::

            if ctx.net.code:
                ctx.hud.text(f"Join code: {ctx.net.code}", (40, 40))
        """
        return self._state.get("code") or None

    @property
    def relay(self) -> str:
        """The relay join codes go through: ``build.ron``'s ``relay`` (an
        exported game's ``game.json`` has it too), or the
        ``AUTOMATA_NET_RELAY`` environment variable; ``""`` for none."""
        if self._relay is None:
            self._relay = _net_relay(self._host.backend.base_dir())
        return self._relay

    @property
    def bandwidth(self) -> tuple[float, float]:
        """``(sent, received)`` bytes per second."""
        bw = self._state.get("bw") or (0.0, 0.0)
        return float(bw[0]), float(bw[1])

    @property
    def dedicated(self) -> bool:
        """Whether this machine hosts as a **dedicated server**: the server
        of the game but not a player in it (see :meth:`host`). It's not
        among :attr:`players` and gets no ``net:player_joined`` for itself,
        so a game that spawns an avatar per joining player gives it none."""
        return bool(self._state.get("dedicated"))

    @property
    def lan_games(self) -> tuple["LanGame", ...]:
        """Games of this game hosted on the local network, as
        :class:`LanGame` entries (``name``, ``address``, ``players``,
        ``max_players``, ``dedicated``, ``compatible``, ``ping``), those
        you can join first::

            for i, game in enumerate(ctx.net.lan_games[:9]):
                ctx.hud.text(f"{i + 1}: {game.name} ({game.players}/{game.max_players})",
                             (40, 80 + 30 * i))
                if ctx.input.just_pressed(str(i + 1)):
                    ctx.net.join(game)

        Reading it while offline starts looking (the list fills within a
        second and keeps up to date); it stops a few seconds after you
        stop reading it, and when you host or join. Games hosted on ports
        7777 to 7786 can be found (``host()``'s default is 7777); others
        are joined by address. Empty when the game can't network."""
        if self._host.backend.networking() and self.offline and self._lan is None:
            self.search_lan()
            self._lan = "auto"
        self._lan_idle = 0
        return tuple(LanGame(*g) for g in self._state.get("lan") or ())

    # --- Steam -------------------------------------------------------------

    def _steam(self):
        """The game's Steam (``ctx.steam``), or None."""
        if self._steam_client is None:
            self._steam_client = _steam_client(self._host.backend.log) or False
        return self._steam_client or None

    def _steam_problem(self) -> str:
        """Why games can't go over Steam here (``""`` when they can)."""
        steam = self._steam()
        if steam is None:
            return "Steam isn't part of this game"
        problem = getattr(steam, "networking_status", None)
        return problem() if problem is not None else "this Steam binding has no networking"

    @property
    def steam(self) -> bool:
        """Whether games can be hosted and joined over Steam here: an
        exported game with a Steam app id, started with Steam running (not
        Oberon's Play, the browser or Android)."""
        return self._host.backend.networking() and not self._steam_problem()

    @property
    def lobby(self) -> int | None:
        """The Steam lobby of the game you host or joined over Steam (its
        id), once Steam made or entered it; else None."""
        return self._state.get("lobby") or None

    @property
    def steam_lobbies(self) -> tuple["SteamLobby", ...]:
        """This game's Steam lobbies that you may join, as
        :class:`SteamLobby` entries, those of your version first::

            for i, lobby in enumerate(ctx.net.steam_lobbies[:9]):
                ctx.hud.text(f"{i + 1}: {lobby.name} ({lobby.players}/{lobby.max_players})",
                             (40, 80 + 30 * i))
                if ctx.input.just_pressed(str(i + 1)):
                    ctx.net.join(lobby)

        Reading it while offline starts asking Steam (every few seconds;
        the first answer takes a moment) and it stops a few seconds after
        you stop reading it, and when you host or join. Steam lists
        ``"public"`` lobbies, and ``"friends"`` ones of your friends. Empty
        without Steam."""
        if self.steam and self.offline and self._steam_search is None:
            self.search_steam_lobbies()
            self._steam_search = "auto"
        self._steam_idle = 0
        return tuple(SteamLobby(*g) for g in self._state.get("steam_lobbies") or ())

    def search_steam_lobbies(self) -> None:
        """Starts asking Steam for this game's lobbies, until
        :meth:`stop_steam_lobby_search`, hosting or joining (reading
        :attr:`steam_lobbies` does this for you). Does nothing without
        Steam."""
        if not self.steam:
            return
        game, version = self.game
        self._ops.append(["steam_lobbies", {"on": True, "game": game, "version": version}])
        self._steam_search = "asked"
        self._steam_idle = 0

    def stop_steam_lobby_search(self) -> None:
        """Stops asking Steam for lobbies."""
        if self._steam_search is None:
            return
        self._ops.append(["steam_lobbies", {"on": False}])
        self._steam_search = None
        self._state = {**self._state, "steam_lobbies": []}

    def invite(self) -> bool:
        """Opens the Steam overlay's invite dialog for the game you host or
        joined over Steam: the player picks friends, who get an invite to
        join it. False (and nothing opens) without a Steam lobby."""
        if not self.lobby or not self.steam:
            return False
        self._ops.append(["invite"])
        return True

    def search_lan(self, memory: bool = False) -> None:
        """Starts looking for games on the local network, until
        :meth:`stop_lan_search`, hosting or joining (reading
        :attr:`lan_games` does this for you). ``memory=True`` looks in this
        process only (games hosted with ``memory=True``), for tests."""
        self._need_driver("search_lan")
        game, version = self.game
        self._ops.append(["lan", {"on": True, "game": game, "version": version,
                                  "memory": bool(memory)}])
        self._lan = "asked"
        self._lan_idle = 0

    def stop_lan_search(self) -> None:
        """Stops looking for games on the local network."""
        if self._lan is None:
            return
        self._ops.append(["lan", {"on": False}])
        self._lan = None
        self._state = {**self._state, "lan": []}

    @property
    def game(self) -> tuple[str, str]:
        """``(name, version)``: what players must match to join (from
        ``build.ron``, or an exported game's ``game.json``, which has the
        same)."""
        if self._identity is None:
            self._identity = _net_identity(self._host.backend.base_dir())
        return self._identity

    # --- doing ------------------------------------------------------------

    def _need_driver(self, what):
        if not self._host.backend.networking():
            raise RuntimeError(f"ctx.net.{what} needs a game that can network "
                               "(Play in Oberon, run_scene or an exported game)")

    @staticmethod
    def _name(name):
        if name is None:
            name = os.environ.get("AUTOMATA_PLAYER_NAME", "")
        return str(name)

    @property
    def started_for_you(self) -> bool:
        """Whether the game was hosted or joined before your scripts ran:
        by Oberon's **Players** setting (Play with 2 to 4 players), or the
        ``AUTOMATA_NET_HOST`` / ``AUTOMATA_NET_JOIN`` environment variables.
        While that game lasts, :meth:`host` and :meth:`join` do nothing."""
        return bool(self._auto)

    def _already_started(self, what):
        if self._auto and not self.offline:
            if not getattr(self, "_told", False):
                self._told = True
                self._host.backend.log("info", f"ctx.net.{what}() skipped: this game was "
                                       f"already {'hosted' if self._auto == 'host' else 'joined'} "
                                       "for you (Oberon's Players setting)")
            return True
        return False

    def _autostart(self, environ=None):
        """Hosts or joins as the environment says, once, before the first
        frame's scripts (see :data:`NET_HOST_ENV`)."""
        if self._auto is not None:
            return
        self._auto = ""
        env = os.environ if environ is None else environ
        host = str(env.get(NET_HOST_ENV, "")).strip()
        join = str(env.get(NET_JOIN_ENV, "")).strip()
        simulate = str(env.get(NET_SIMULATE_ENV, "")).strip()
        if not host and not join and not simulate:
            return
        log = self._host.backend.log
        if not self._host.backend.networking():
            if host or join:
                log("warn", f"{NET_HOST_ENV if host else NET_JOIN_ENV} is set, but this game "
                    "can't network")
            return
        try:
            if simulate:
                # Before hosting: it applies to games started later too.
                self.simulate(**parse_net_simulate(simulate))
            if not host and not join:
                return
            if host and host.lower() == "steam":
                players = int(str(env.get(NET_MAX_PLAYERS_ENV, "") or 4))
                self.host(max_players=players, steam=True)
                self._auto = "host"
            elif host:
                relay = host.lower() == "relay"
                memory = host.lower().startswith("memory:")
                port = 0 if relay else int(host.split(":", 1)[1] if memory else host)
                players = int(str(env.get(NET_MAX_PLAYERS_ENV, "") or 4))
                dedicated = _env_flag(env.get(NET_DEDICATED_ENV))
                name = str(env.get(NET_SERVER_NAME_ENV, "") or "").strip() or None
                self.host(port, max_players=players, memory=memory, dedicated=dedicated,
                          name=name, relay=relay)
                self._auto = "host"
            else:
                self.join(join)
                self._auto = "join"
        except (TypeError, ValueError) as exc:
            log("warn", f"couldn't start the network game from the environment: {exc}")

    def host(self, port: int = NET_DEFAULT_PORT, max_players: int = 4, name: str | None = None,
             *, memory: bool = False, dedicated: bool = False,
             relay: "bool | str" = False, steam: "bool | str" = False) -> None:
        """Starts hosting: others can join on ``port`` (UDP, and WebSockets
        on the same TCP port for players in a web browser; ``0`` picks a
        free one, see :attr:`port`), up to ``max_players`` with you. You
        get ``net:connected`` and your own ``net:player_joined`` next frame;
        if the port is taken, ``net:disconnected`` says why. ``name`` is
        your player name (default: the ``AUTOMATA_PLAYER_NAME`` environment
        variable, else ``"Player 1"``). ``memory=True`` hosts inside this
        process only (``memory:<port>``), for tests. Leaves any game you're
        in first (unless the game was :attr:`started_for_you`).

        ``dedicated=True`` hosts as a **dedicated server** (what a server
        build does, see ``automata-cli build --target server``): this
        machine runs the game for the others but doesn't play, so it isn't
        among :attr:`players`, gets no ``net:player_joined`` for itself and
        ``max_players`` counts only those who join; ``name`` is what LAN
        searches show (default: the game's name and ``"server"``).

        ``relay=True`` hosts through the game's **relay** (``build.ron``'s
        ``relay``, a server its makers run with ``automata-cli relay``)
        instead of on a port: nobody opens a port on their router, and the
        relay gives the game a short **join code** (:attr:`code`, like
        ``"ABCD-12"``) that the others pass to :meth:`join`. Give the relay's
        address instead of True to use another one. If the relay doesn't
        answer, ``net:disconnected`` says so; if it goes away mid-game, the
        game ends the same way.

        ``steam=True`` hosts over **Steam** instead (a game on Steam, started
        with Steam running): Steam carries the packets, peer to peer or
        through its relays, encrypted, with no port opened, and the game
        gets a Steam lobby (:attr:`lobby`) that friends see in
        :attr:`steam_lobbies` and their friends list, and that
        :meth:`invite` invites them to. ``steam`` may name who can find
        the lobby: ``"friends"`` (True), ``"public"``, ``"private"`` or
        ``"invisible"`` (see :data:`NET_STEAM_LOBBIES`). ``name`` defaults to
        the player's Steam name. Without Steam (Oberon's Play, the
        browser), ``net:disconnected`` says why."""
        self._need_driver("host")
        if self._already_started("host"):
            return
        port, max_players = int(port), int(max_players)
        if not 0 <= port <= 65535:
            raise ValueError(f"port must be 0 to 65535, not {port}")
        if not 1 <= max_players <= 64:
            raise ValueError(f"max_players must be 1 to 64, not {max_players}")
        if steam is True:
            steam = "friends"
        if steam:
            steam = str(steam).strip().lower()
            if steam not in NET_STEAM_LOBBIES:
                raise ValueError(f"steam= is True or one of {', '.join(NET_STEAM_LOBBIES)}, "
                                 f"not {steam!r}")
            if relay:
                raise ValueError("a game hosts over Steam or through a relay, not both")
            if dedicated:
                raise ValueError("a dedicated server can't host over Steam (it plays as "
                                 "nobody's Steam account); host it on a port")
            problem = self._steam_problem()
            if problem:
                self._local_ends.append(f"couldn't host on Steam: {problem}")
                return
            game, version = self.game
            plain = name is None and not os.environ.get("AUTOMATA_PLAYER_NAME")
            self._ops.append(["host", {"port": 0, "max_players": max_players,
                                       "name": "" if plain else self._name(name),
                                       "game": game, "version": version, "memory": False,
                                       "dedicated": False, "steam": steam}])
            self._state = {**self._state, "mode": "hosting", "me": 1, "players": [],
                           "port": None, "dedicated": False, "lan": [], "code": None,
                           "lobby": None, "steam_lobbies": []}
            self._lan = None
            self._steam_search = None
            return
        if relay is True:
            relay = self.relay
            if not relay:
                raise ValueError("host(relay=True) needs a relay: put its address in "
                                 "build.ron's relay (\"relay.example.com\"), or pass it: "
                                 "host(relay=\"relay.example.com\")")
        elif relay is False or relay is None:
            relay = None
        else:
            relay = str(relay).strip()
            if not relay:
                raise ValueError("host(relay=...) needs the relay's address")
        game, version = self.game
        if dedicated and name is None:
            name = f"{game} server"
        op = {"port": port, "max_players": max_players, "name": self._name(name), "game": game,
              "version": version, "memory": bool(memory), "dedicated": bool(dedicated)}
        if relay:
            op["relay"] = relay
        self._ops.append(["host", op])
        self._state = {**self._state, "mode": "hosting", "me": 1, "players": [],
                       "port": None if relay else port, "dedicated": bool(dedicated), "lan": [],
                       "code": None, "lobby": None, "steam_lobbies": []}
        self._lan = None
        self._steam_search = None

    def join(self, address: "str | LanGame | SteamLobby", name: str | None = None) -> None:
        """Joins the game at ``address``: ``"192.168.1.20:7777"``, a host
        name (``"game.example.com"``, port 7777 unless given),
        ``"memory:<port>"``, a WebSocket URL (``"ws://game.example.com:7777"``),
        or a :attr:`lan_games` entry. You're
        :attr:`connecting` until the host answers: then ``net:connected`` and a ``net:player_joined`` for
        everyone there, or ``net:disconnected`` with the reason. Leaves any
        game you're in first (unless the game was :attr:`started_for_you`).

        A **join code** (``"ABCD-12"``, from a host's :attr:`code`) joins
        that game through the game's relay (:attr:`relay`); give the relay
        with it to use another one: ``"ABCD-12@relay.example.com"``. Codes
        read however they're typed (``"abcd12"``). A code nobody hosts
        ends in ``net:disconnected`` saying so.

        In a web browser the game joins over a WebSocket the page opens:
        ``"game.example.com:7777"`` becomes ``ws://`` (``wss://`` on an
        HTTPS page, such as itch.io's, which needs TLS in front of the
        server: see the multiplayer guide), or give the URL yourself
        (``"wss://game.example.com"``).

        Over **Steam**: a :attr:`steam_lobbies` entry (or ``"lobby:<id>"``)
        enters that lobby and joins the game hosted in it, and
        ``"steam:<id>"`` joins the game a Steam user hosts, by their 64-bit
        Steam ID. ``name`` defaults to the player's Steam name. Without
        Steam, ``net:disconnected`` says why."""
        self._need_driver("join")
        if self._already_started("join"):
            return
        if isinstance(address, (LanGame, SteamLobby)):
            address = address.address
        address = str(address).strip()
        if not address:
            raise ValueError("join needs an address, like \"192.168.1.20:7777\"")
        game, version = self.game
        on_steam = _steam_address(address)
        if on_steam is not None:
            problem = self._steam_problem()
            if problem:
                self._local_ends.append(f"couldn't join {address} on Steam: {problem}")
                return
            kind, number = on_steam
            plain = name is None and not os.environ.get("AUTOMATA_PLAYER_NAME")
            op = {"address": address, "name": "" if plain else self._name(name), "game": game,
                  "version": version, ("lobby" if kind == "lobby" else "steam_user"): number}
            self._ops.append(["join", op])
            self._state = {**self._state, "mode": "connecting", "me": 0, "players": [], "lan": [],
                           "dedicated": False, "code": None, "lobby": None, "steam_lobbies": []}
            self._lan = None
            self._steam_search = None
            return
        op = {"address": address, "name": self._name(name), "game": game, "version": version}
        if "@" not in address and _is_join_code(address):
            if not self.relay:
                raise ValueError(f"joining with a code ({address!r}) needs the game's relay: put "
                                 "its address in build.ron's relay, or give it with the code: "
                                 f"\"{address}@relay.example.com\"")
            op["relay"] = self.relay
        self._ops.append(["join", op])
        self._state = {**self._state, "mode": "connecting", "me": 0, "players": [], "lan": [],
                       "dedicated": False, "code": None, "lobby": None, "steam_lobbies": []}
        self._lan = None
        self._steam_search = None

    def leave(self) -> None:
        """Leaves the game (the host's leaving ends it for everyone);
        ``net:disconnected`` (``"left"``) follows."""
        if self.offline:
            return
        self._ops.append(["leave"])
        self._state = {**self._state, "mode": "offline", "me": 1, "players": [], "port": None,
                       "dedicated": False, "code": None, "lobby": None}

    def kick(self, player: int | NetPlayer) -> None:
        """The host removes a player (they get ``net:disconnected``,
        ``"kicked"``; everyone else ``net:player_left``)."""
        if not self.hosting:
            raise RuntimeError("only the host can kick players")
        pid = player.id if isinstance(player, NetPlayer) else int(player)
        self._ops.append(["kick", pid])

    def send(self, name: str, data: Any = None, to: Any = "all", reliable: bool = True) -> None:
        """Sends a message to scripts on other machines, which receive it on
        the channel ``net:<name>`` (``ctx.subscribe("net:chat", fn)``), with
        ``m.data`` and ``m.sender``::

            ctx.net.send("chat", {"text": "hi!"})                 # everyone, you too
            ctx.net.send("shoot", {"at": (1, 2, 3)}, to="server")  # just the host
            ctx.net.send("ping", to=m.sender)                      # one player

        ``to`` is ``"all"`` (the default, you included), ``"others"``,
        ``"server"`` (the host) or a player (an id or a
        :attr:`players` entry). ``data`` is numbers, text, True/False/None,
        and lists and dicts of them (tuples arrive as lists), at most 32 KB
        as JSON. ``reliable=False`` sends it at once without resending lost
        copies: for things sent every frame, where a newer one soon
        follows. Reliable messages from one sender arrive in the order sent.
        Messages arrive next frame (on the host too)."""
        name = str(name)
        if not name or len(name.encode()) > 64 or any(c in name for c in "*?"):
            raise ValueError(f"message names are 1 to 64 bytes without * or ?, not {name!r}")
        if name in NET_EVENTS:
            raise ValueError(f"{name!r} is the network's own channel; pick another name")
        target = _net_target(to)
        try:
            plain = _plain(data, f"message {name!r}")
        except (TypeError, ValueError) as exc:
            raise type(exc)(f"message {name!r} can only carry numbers, text, True/False/None, "
                            f"and lists and dicts of them ({exc})") from None
        text = json.dumps(plain, separators=(",", ":"))
        if len(text.encode()) > NET_MAX_MESSAGE:
            raise ValueError(f"message {name!r} is {len(text.encode())} bytes as JSON; "
                             f"the most is {NET_MAX_MESSAGE}")
        if not self._host.backend.networking():
            if target in ("all", "server") or target == self.me:
                self._local.append([1, name, text])
            return
        self._ops.append(["send", name, text, target, bool(reliable)])

    def simulate(self, latency: float = 0.0, jitter: float = 0.0, loss: float = 0.0,
                 duplicate: float = 0.0) -> None:
        """Makes your connection worse on purpose, to try the game the way
        players far away or on bad Wi-Fi see it: what you send arrives
        ``latency`` seconds late (plus or minus ``jitter``), a share
        ``loss`` (0 to 1) is lost and a share ``duplicate`` arrives twice.
        ``ctx.net.simulate()`` turns it off. Call it on each machine."""
        values = [float(latency), float(jitter), float(loss), float(duplicate)]
        if any(not math.isfinite(v) or v < 0 for v in values):
            raise ValueError("simulate takes non-negative numbers")
        if values[2] > 1 or values[3] > 1:
            raise ValueError("loss and duplicate are shares, from 0 to 1")
        self._need_driver("simulate")
        self._ops.append(["simulate", dict(zip(("latency", "jitter", "loss", "duplicate"),
                                               values))])

    def __repr__(self):
        return f"<ctx.net {self.mode}, me={self.me}, {len(self._state['players'])} players>"

    # --- the host's side --------------------------------------------------

    def _take_ops(self):
        ops, self._ops = self._ops, []
        return ops

    def _steam_invites(self):
        """``net:invite`` for each invite the player accepted in Steam;
        offline, it joins the first."""
        if not _steam_running():
            return []
        steam = self._steam()
        if steam is None or not getattr(steam, "available", False):
            return []
        out = []
        for lobby, friend in steam.take_invites():
            name = (steam.friend_name(friend) if friend else None) or ""
            out.append(Message("net:invite", {"lobby": int(lobby), "friend": int(friend),
                                              "name": name}))
            if self.offline and self.steam:
                self.join(SteamLobby(lobby, name))
        return out

    def _frame(self, update):
        """Applies the driver's news: ``(state, events)`` or None. Returns
        the messages to publish."""
        out = []
        if self._local:
            for sender, name, text in self._local:
                out.append(Message(f"net:{name}", json.loads(text), sender=sender))
            self._local = []
        for reason in self._local_ends:
            out.append(Message("net:disconnected", {"reason": reason}))
        self._local_ends = []
        if self._frames:  # the first frame's scripts haven't subscribed yet
            out.extend(self._steam_invites())
        self._frames += 1
        if not update:
            return out
        state, events = update
        if state:
            self._state = dict(state)
        if self._lan == "auto":
            self._lan_idle += 1
            if self._lan_idle > NET_LAN_IDLE_FRAMES or not self.offline:
                self.stop_lan_search()
        if self._steam_search == "auto":
            self._steam_idle += 1
            if self._steam_idle > NET_LAN_IDLE_FRAMES or not self.offline:
                self.stop_steam_lobby_search()
        for ev in events or ():
            kind = ev[0]
            if kind == "connected":
                out.append(Message("net:connected", {"player": int(ev[1])}))
            elif kind == "player_joined":
                out.append(Message("net:player_joined", {"player": int(ev[1]), "name": ev[2]}))
            elif kind == "player_left":
                out.append(Message("net:player_left",
                                   {"player": int(ev[1]), "name": ev[2], "reason": ev[3]}))
            elif kind == "disconnected":
                out.append(Message("net:disconnected", {"reason": ev[1]}))
            elif kind == "message":
                try:
                    data = json.loads(ev[3]) if ev[3] else None
                except ValueError:
                    continue  # not from this engine
                out.append(Message(f"net:{ev[2]}", data, sender=int(ev[1])))
        return out


class _SteamGame:
    """The Steam side of a :class:`NetDriver` (ROADMAP F1h): carries the
    session's packets to Steam and back (``NetSession.steam_take`` /
    ``steam_deliver`` / ``steam_failed``), lets in the players of the
    game it's in, and makes, enters, searches and leaves lobbies through
    ``steam`` (an :class:`automata.steam.Steam`)."""

    def __init__(self, steam, session, log=None):
        self.steam = steam
        self.session = session
        self.log = log or (lambda level, message: None)
        self.lobby = None    # the lobby of the game going over Steam
        self.joining = None  # a lobby being entered
        self.making = False  # a lobby being made for the game hosted
        self.game = 0        # which game a lobby call's answer is for
        self.events = []
        self.search = None   # (game, version) while looking for lobbies
        self.wait = 0.0
        self.asking = False
        self.found = []

    def _problem(self):
        if self.steam is None:
            return "Steam isn't part of this game"
        return self.steam.networking_status()

    def _end(self, reason):
        self.session.leave(True)
        self.events.append(["disconnected", reason])

    def _drop_lobby(self):
        if self.lobby:
            self.steam.leave_lobby(self.lobby)
        self.lobby = None

    def other(self):
        """Another game starts (or none): forget this one's lobby."""
        self.game += 1
        self.joining = None
        self.making = False
        if self.steam is not None:
            self._drop_lobby()

    def host(self, a):
        problem = self._problem()
        if problem:
            self._end(f"couldn't host on Steam: {problem}")
            return
        self.other()
        st, s, game = self.steam, self.session, self.game
        me = st.steam_id
        name = a.get("name") or st.user_name or ""
        s.host_steam(me, int(a["max_players"]), name, a["game"], a["version"])
        if not st.lobbies_available:
            self.log("warn", f"ctx.net: this Steam has no lobbies; friends can still join "
                             f"\"steam:{me}\"")
            return

        def made(lobby, why):
            if game != self.game or s.mode != "hosting":
                if lobby:
                    st.leave_lobby(lobby)
                return
            self.making = False
            if lobby is None:
                self._end(f"couldn't host on Steam: {why}")
                return
            self.lobby = lobby
            for key, value in (("automata_game", a["game"]), ("automata_version", a["version"]),
                               ("automata_host", str(me)), ("automata_name", name)):
                st.set_lobby_data(lobby, key, value)

        self.making = True
        st.create_lobby(a.get("steam") or "friends", int(a["max_players"]), made)

    def join(self, a):
        problem = self._problem()
        if problem:
            self._end(f"couldn't join {a.get('address', '')} on Steam: {problem}")
            return
        self.other()
        self.session.leave(True)
        st, s, game = self.steam, self.session, self.game
        me = st.steam_id
        name = a.get("name") or st.user_name or ""
        if "steam_user" in a:
            s.join_steam(me, int(a["steam_user"]), name, a["game"], a["version"])
            return
        lobby = int(a["lobby"])
        self.joining = lobby

        def entered(ok, why):
            if game != self.game:
                if ok:
                    st.leave_lobby(lobby)
                return
            self.joining = None
            if not ok:
                self.events.append(["disconnected", f"couldn't join the Steam lobby: {why}"])
                return
            self.lobby = lobby
            host = int(st.lobby_data(lobby, "automata_host") or 0) or st.lobby_owner(lobby)
            if not host or host == me:
                self._drop_lobby()
                self.events.append(["disconnected", "couldn't join the Steam lobby: nobody "
                                                    "hosts a game in it"])
                return
            s.join_steam(me, host, name, a["game"], a["version"])

        st.join_lobby(lobby, entered)

    def search_lobbies(self, a):
        if a.get("on"):
            self.search = (str(a.get("game", "")), str(a.get("version", "")))
            self.wait = 0.0
        else:
            self.search = None
            self.found = []

    def invite(self):
        if self.lobby and self.steam is not None:
            self.steam.invite(self.lobby)

    def _entry(self, lobby, version):
        st = self.steam
        theirs = st.lobby_data(lobby, "automata_version")
        members, limit = st.lobby_size(lobby)
        return [lobby, st.lobby_data(lobby, "automata_name"), members, limit, theirs,
                theirs == version]

    def pump_in(self, delta):
        """Before the session's update: what Steam received."""
        st, s = self.steam, self.session
        if st is None or not st.available:
            return
        hosting = s.mode == "hosting" and s.steam_me is not None
        for user in st.take_session_requests():
            if hosting or (s.mode in ("connecting", "client") and user == s.steam_host):
                st.accept_session(user)
        packets = st.receive_packets()
        failures = st.take_session_failures()
        if s.steam_me is not None:
            for sender, data in packets:
                s.steam_deliver(sender, data)
            for user, why in failures:
                s.steam_failed(user, why)
        if self.lobby and s.mode == "offline" and not self.making and self.joining is None:
            self._drop_lobby()
        if self.search is not None and not self.asking and st.lobbies_available:
            self.wait -= float(delta)
            if self.wait <= 0:
                self.asking = True
                game, version = self.search

                def found(lobbies):
                    self.asking = False
                    self.wait = NET_STEAM_SEARCH_EVERY
                    if self.search is None:
                        return
                    entries = [self._entry(l, version) for l in lobbies if l != self.lobby]
                    entries.sort(key=lambda e: (not e[5], e[1]))
                    self.found = entries

                st.find_lobbies({"automata_game": game}, found)

    def pump_out(self):
        """After the session's flush: what it sends goes to Steam."""
        st, s = self.steam, self.session
        if st is None or not st.available or s.steam_me is None:
            return
        for to, data in s.steam_take():
            st.send_packet(to, bytes(data))

    def take_events(self):
        out, self.events = self.events, []
        return out

    def state(self, state):
        state["lobby"] = self.lobby
        state["steam_lobbies"] = [list(e) for e in self.found]
        if self.joining is not None:
            state.update(mode="connecting", me=0, players=[])
        return state


class NetDriver:
    """Carries ``ctx.net``'s requests to a session object and its news back,
    for drivers that run the session in process (``run_scene``, exported
    games). ``session`` has :class:`automata.NetSession`'s methods. Games
    over Steam also go through the process's :mod:`automata.steam`."""

    def __init__(self, session):
        self.session = session
        self.steam = None  # a _SteamGame, once a game asked for Steam

    def _steam(self, log):
        if self.steam is None:
            self.steam = _SteamGame(_steam_client(log or (lambda level, message: None)),
                                    self.session, log)
        return self.steam

    def take(self, delta):
        """``(state, events)`` for :meth:`Backend.take_net`, after advancing
        ``delta`` seconds."""
        s = self.session
        if self.steam is not None:
            self.steam.pump_in(delta)
        events = []
        for ev in s.update(max(0.0, float(delta))):
            if ev[0] == "message":
                ev = ("message", ev[1], ev[2], bytes(ev[3]).decode("utf-8", "replace"))
            events.append(list(ev))
        if self.steam is not None:
            events.extend(self.steam.take_events())
        return self.state(), events

    def state(self):
        s = self.session
        hosting = s.mode == "hosting"
        players = [[pid, name, s.rtt(pid) if hosting else 0.0] for pid, name in s.players]
        state = {"mode": s.mode, "me": s.me, "players": players,
                 "rtt": 0.0 if hosting else s.rtt(), "port": s.port, "bw": list(s.bandwidth),
                 "dedicated": s.dedicated, "lan": [list(g) for g in s.lan_games],
                 "code": getattr(s, "code", None), "lobby": None, "steam_lobbies": []}
        if self.steam is not None:
            state = self.steam.state(state)
            if getattr(s, "steam_me", None) is not None:
                state["port"] = None
        return state

    def apply(self, ops, log=None):
        """Runs a frame's requests, then sends what they queued."""
        s = self.session
        for op in ops or ():
            try:
                kind = op[0]
                if kind == "host" and op[1].get("steam"):
                    self._steam(log).host(op[1])
                elif kind == "join" and ("lobby" in op[1] or "steam_user" in op[1]):
                    self._steam(log).join(op[1])
                elif kind == "steam_lobbies":
                    self._steam(log).search_lobbies(op[1])
                elif kind == "invite":
                    self._steam(log).invite()
                elif kind == "host":
                    if self.steam is not None:
                        self.steam.other()
                    a = op[1]
                    if a.get("relay"):
                        s.host(a["port"], a["max_players"], a["name"], a["game"], a["version"],
                               a.get("memory", False), a.get("dedicated", False), a["relay"])
                    else:
                        s.host(a["port"], a["max_players"], a["name"], a["game"], a["version"],
                               a.get("memory", False), a.get("dedicated", False))
                elif kind == "join":
                    if self.steam is not None:
                        self.steam.other()
                    a = op[1]
                    if a.get("relay"):
                        s.join(a["address"], a["name"], a["game"], a["version"], a["relay"])
                    else:
                        s.join(a["address"], a["name"], a["game"], a["version"])
                elif kind == "leave":
                    s.leave()
                    if self.steam is not None:
                        self.steam.other()
                elif kind == "kick":
                    s.kick(int(op[1]))
                elif kind == "send":
                    s.send(op[1], op[2].encode("utf-8"), op[3], op[4])
                elif kind == "simulate":
                    a = op[1]
                    s.simulate(a["latency"], a["jitter"], a["loss"], a["duplicate"])
                elif kind == "lan":
                    a = op[1]
                    s.search_lan(bool(a.get("on")), a.get("game", ""), a.get("version", ""),
                                 bool(a.get("memory", False)))
            except OSError as exc:
                if log is not None:
                    log("warn", f"ctx.net: couldn't look for LAN games: {exc}")
            except (ValueError, TypeError, KeyError) as exc:
                if log is not None:
                    log("warn", f"ctx.net: {exc}")
        s.flush()
        if self.steam is not None:
            self.steam.pump_out()

    def close(self):
        """Says goodbye (call when the game stops)."""
        self.session.leave()
        self.session.flush()
        if self.steam is not None:
            self.steam.pump_out()
            self.steam.other()


# --------------------------------------------------------------------------
# The host: scripts, frames, errors
# --------------------------------------------------------------------------


class FrameOutput:
    """What a frame's scripts changed, for the driver to apply.

    ``writes``: one dict per changed entity (``id`` plus any of ``p``,
    ``r``, ``s``, ``v``, ``cam`` (tuples), ``attrs`` (the whole new dict),
    ``audio`` ("play"/"stop"), ``despawn``). ``sounds``: ``[path, volume, pitch, position or None]``.
    ``hud``: draw items. ``lock``: True/False to capture/free the cursor,
    or None. ``settings``: player settings to apply now, ``{"volume": 0.5,
    "graphics": "low"}`` (either may be missing), or None.

    ``spawns``: prefabs to add, before applying ``writes``: dicts with
    ``id`` (a negative stand-in), ``prefab`` (what
    :meth:`Backend.prepare_spawn` returned) and optionally ``p``, ``r``,
    ``s``, ``name`` and ``attrs`` (set over the prefab's own). The driver
    answers in the next frame's :meth:`Backend.take_spawned`.

    ``net``: ``ctx.net``'s requests, in order: ``["host", {"port",
    "max_players", "name", "game", "version", "memory"}]``, ``["join",
    {"address", "name", "game", "version"}]``, ``["leave"]``, ``["kick",
    id]``, ``["send", name, data as JSON text, to, reliable]`` (``to`` is
    ``"all"``, ``"others"``, ``"server"`` or a player id) and
    ``["simulate", {"latency", "jitter", "loss", "duplicate"}]`` and
    ``["lan", {"on", "game", "version", "memory"}]`` (a LAN search on
    or off); ``host`` may carry ``"dedicated"``, and ``host`` and ``join``
    ``"relay"`` (a relay's address: host through it; join codes through
    it). The driver answers in
    :meth:`Backend.take_net` (its state may carry ``"dedicated"``,
    ``"lan"``, the games found as :class:`LanGame` fields, and ``"code"``,
    the join code a relay gave). Over Steam, ``host`` carries ``"steam"``
    (the lobby's kind) and ``join`` ``"lobby"`` or ``"steam_user"`` (ids),
    with ``["steam_lobbies", {"on", "game", "version"}]`` and
    ``["invite"]``; the state then has ``"lobby"`` and
    ``"steam_lobbies"`` (:class:`SteamLobby` fields). :class:`NetDriver`
    does all of it for a session in process.
    """

    __slots__ = ("writes", "sounds", "hud", "lock", "settings", "spawns", "net")

    def __init__(self, writes, sounds, hud, lock, settings=None, spawns=None, net=None):
        self.writes = writes
        self.sounds = sounds
        self.hud = hud
        self.lock = lock
        self.settings = settings
        self.spawns = spawns if spawns is not None else []
        self.net = net if net is not None else []


class Backend:
    """What a driver provides. Override what applies; the defaults suit a
    driver without physics, audio or engine extras."""

    def base_dir(self):
        """The scene's folder: project paths (``ui/hud.ui.ron``) are
        relative to it. The default is the working folder, which is the
        scene's in Oberon."""
        return os.getcwd()

    def language(self):
        """The player's system language (``"en-US"``), or None: what
        ``ctx.settings.language`` starts as when the tables have it."""
        return _system_language()

    def raycast(self, origin, direction, max_distance, ignore_id, layers=None, at=None):
        """``(entity id, point, normal, distance)`` or None. ``direction``
        is normalized; ``layers`` (names, or None for all) limits what it
        sees."""
        return None

    def cast_shape(self, kind, half, rotation, origin, direction, max_distance, ignore_id,
                   layers=None):
        """A shape cast: ``(entity id, point, normal, distance)`` or None.
        ``kind`` is ``"sphere"`` / ``"circle"`` (``half`` = ``[radius]``),
        ``"box"`` (half sizes ``[x, y, z]``, ``rotation`` XYZ Euler radians)
        or ``"box2d"`` (``[x, y]``, ``rotation``'s Z); ``direction`` is
        normalized."""
        return None

    def overlap(self, kind, half, rotation, center, ignore_id, layers=None):
        """The entity ids whose colliders overlap the shape (as for
        :meth:`cast_shape`) at ``center``, nearest first."""
        return []

    def point(self, point, ignore_id, layers=None):
        """The entity ids whose colliders contain ``point`` (3D, then 2D)."""
        return []

    def physics_debug(self):
        """Whether colliders are shown (``ctx.physics.debug``)."""
        return bool(getattr(self, "_physics_debug", False))

    def set_physics_debug(self, on):
        self._physics_debug = bool(on)

    def grounded(self, entity):
        return False

    def physics_step(self):
        """The physics step number (``ctx.physics.step``)."""
        return 0

    def physics_hash(self):
        """The physics fingerprint as 16 hex digits (``ctx.physics.hash()``)."""
        return "0" * 16

    def physics_snapshot(self):
        """Asks for a snapshot where the frame's physics changes land;
        returns the driver's token for it."""
        raise RuntimeError("physics snapshots need the engine (run_scene) or Oberon's Play")

    def physics_snapshot_step(self, token):
        """The step a snapshot holds, or None until it's taken."""
        return None

    def physics_restore(self, token):
        """Asks for a restore where the frame's physics changes land."""
        raise RuntimeError("physics snapshots need the engine (run_scene) or Oberon's Play")

    def physics_forget(self, token):
        """A snapshot's last reference went: the driver may free it."""

    def water_height(self, x, z):
        """The water's surface height at ``(x, z)``, or None."""
        return None

    def nav_ready(self):
        """Whether there's a navigation mesh (see :class:`NavGraph`)."""
        return getattr(self, "nav_graph", None) is not None

    def nav_path(self, start, end, partial):
        """``ctx.nav.path``: ``[(x, y, z, link), ...]`` or None."""
        graph = getattr(self, "nav_graph", None)
        return None if graph is None else graph.path(start, end, partial)

    def nav_nearest(self, point, max_distance):
        """``ctx.nav.nearest``: a point or None."""
        graph = getattr(self, "nav_graph", None)
        return None if graph is None else graph.nearest(point, max_distance)

    def splash(self, position, strength):
        """A splash in the water at ``position`` (x, y, z); ``strength``
        is 0..10. Drivers without water ignore it."""

    def burst(self, preset, fields, position, direction, count):
        """A one-off particle effect: ``preset`` (a name or None for
        defaults) with ``fields`` changed, at ``position``, flying along
        ``direction`` (or None: the effect's own up), ``count`` particles
        (or None). Drivers without particles ignore it."""

    def burst_emitter(self, entity_id, count):
        """``count`` extra particles from an entity's own emitter."""

    def prepare_spawn(self, prefab):
        """Checks what ``ctx.scene.spawn`` was given, raising if it can't
        be spawned, and returns what the frame's spawn request carries
        (``FrameOutput.spawns[i]["prefab"]``). The default takes a prefab
        file's path relative to :meth:`base_dir` and returns it with ``/``
        separators."""
        path = _prefab_path(prefab)
        full = path if os.path.isabs(path) else os.path.join(self.base_dir(), *path.split("/"))
        if not os.path.isfile(full):
            raise FileNotFoundError(f"no prefab file {path!r} (looked for {full})")
        return path

    def take_spawned(self):
        """What became of the previous frame's spawn requests:
        ``[(stand-in id, the new entity's id or None, error or None)]``.
        A request left out counts as failed."""
        return []

    def networking(self):
        """Whether this driver runs ``ctx.net``'s requests
        (:attr:`FrameOutput.net`). Without it, hosting and joining raise
        and messages only reach yourself."""
        return False

    def take_net(self):
        """What the network did since the last frame: ``(state, events)``,
        or None. ``state`` is a dict: ``mode``, ``me``, ``players`` (``[[id,
        name, rtt], ...]``), ``rtt``, ``port`` and ``bw`` (``[sent,
        received]`` bytes per second). ``events`` are lists:
        ``["connected", me]``, ``["player_joined", id, name]``,
        ``["player_left", id, name, reason]``, ``["disconnected", reason]``
        and ``["message", sender, name, data as JSON text]``."""
        return None

    def source_playing(self, entity):
        return False

    def cutscene_state(self):
        """The cutscene playing as a dict, or None: ``path``, ``time``,
        ``length``, ``skippable``, ``hold`` (it holds input), ``fade`` (an
        RGBA covering the screen, or None), ``sub`` (the subtitle showing:
        a string-table key or text, or None); plus ``news``, recent
        ``[seq, path, channel]`` (see :class:`Cutscene`), which may be there
        with no cutscene playing (then the dict has only ``news``)."""
        return None

    def cutscene_request(self, op):
        """``ctx.cutscene``'s requests: ``["play", path, skippable,
        hold_input]``, ``["skip"]`` or ``["stop"]``."""
        raise RuntimeError("cutscenes need the engine (run_scene) or Oberon's Play")

    def weather_state(self):
        """The scene's weather as a dict, or None for clear skies staying
        so: ``cur`` (the fields now, plus ``flash`` and ``gust``), ``tgt``
        (the fields it's heading to), ``preset`` (its name, or None when
        it's not exactly one), ``fade`` (seconds left) and ``strikes``."""
        return None

    def weather_request(self, op):
        """``ctx.weather.set``'s requests: ``[preset or None, fade,
        {field: value}]``."""
        raise RuntimeError("weather changes need the engine (run_scene) or Oberon's Play")

    def world_state(self):
        """The world streaming as a dict, or None with none: ``file``,
        ``cell`` (cell size), ``loaded``, ``new`` and ``gone`` (cells as
        ``[x, z]``), ``ready``, ``pending``, ``stand`` (stand-ins showing)
        and ``focus``; plus ``mem`` (world file → memory text) the frame
        after a ``["save"]`` request, which may come with no world (then
        the dict has only ``mem``)."""
        return None

    def world_request(self, op):
        """``ctx.world``'s requests: ``["focus", None | entity id |
        [x, y, z]]``, ``["save"]``, ``["load", {file: text}]`` or
        ``["forget"]``."""
        raise RuntimeError("world streaming needs the engine (run_scene) or Oberon's Play")

    def prepare_projectile(self, prefab):
        """Checks a ``ctx.projectiles`` prefab, raising if there's no such
        file, and returns how requests and :meth:`projectile_state`'s
        counts name it. The default is :meth:`prepare_spawn`'s."""
        return self.prepare_spawn(prefab)

    def projectile_state(self):
        """Projectiles as the frame starts, or None with none: a dict with
        ``hits``, recent ``[n, shot id, owner id, other id, point, normal,
        direction, velocity, name, seq, outcome]`` (``n`` counts up, so
        each is handed out once) and ``counts``, ``{prefab: shots out}``."""
        return None

    def projectile_request(self, op):
        """``ctx.projectiles``' requests: ``["fire", prefab, position,
        velocity, direction, owner, target, rotation]`` (None for what
        wasn't given), ``["clear", prefab or None]`` or ``["steer", shot,
        velocity, target, vanish, stop_homing]``."""
        raise RuntimeError("projectiles need the engine (run_scene) or Oberon's Play")

    def time_state(self):
        """The world's clock as the frame starts, ``(scale, frozen_for,
        game_delta)`` (the frame's game seconds, which the driver's
        animation and physics run on), or None when the driver keeps no
        clock: then the script host keeps one itself."""
        return None

    def time_request(self, op):
        """``ctx.time``'s changes, sent after the frame's scripts:
        ``["scale", x]``, ``["freeze", seconds]`` or ``["unfreeze"]``,
        taking effect from the next frame."""

    def body_world(self):
        """``(gravity, 3D body count, 2D body count)`` as the frame starts,
        or None without a physics world."""
        return None

    def body_request(self, op):
        """A ``ctx.physics`` change for the next physics step, sent after
        the frame's scripts: ``["impulse", id, x, y, z]``, ``["force",
        ...]``, ``["velocity", ...]``, ``["impulse2d", id, x, y]`` or
        ``["gravity", x, y, z]`` (ids as the driver knows them). Drivers
        without physics ignore it."""

    def camera_3d(self, entity):
        return None

    def graphics(self):
        """The graphics preset the game runs at (``"high"``...), or None."""
        return None

    def render_scale(self):
        """How much of the window the scene draws at (0.5 to 1), or None
        when the driver keeps no answer."""
        return None

    def save_picture(self, path, size):
        """Writes a picture of the frame being saved to ``path`` (a PNG of
        ``size``), and returns True; False when this driver can't draw one
        (headless runs, tests). :func:`write_png` does the encoding, so a
        driver only has to bring the pixels."""
        return False

    def log(self, level, message):
        print(message)

    def error(self, report):
        """A script error (a dict: ``msg``, ``file``, ``line``, ``traceback``)."""
        print(report["traceback"], file=sys.stderr)

    def extra(self, owner, name):
        """Engine-only members (``ctx.events``, ``ctx.physics.apply_impulse``…)."""
        where = "ctx" if owner == "ctx" else f"ctx.{owner}"
        near = _near(name, _public(_EXTRA_OWNERS.get(owner, object)))
        if near is not None:
            raise AttributeError(f"{where} has no {name!r}; did you mean {near!r}?")
        raise AttributeError(
            f"{where}.{name} isn't available here (engine extras need run_scene)"
        )


# --- clearer script errors ---------------------------------------------------

#: The functions a behaviour script can have, with the arguments each gets.
HOOKS = {
    "start": "entity, ctx",
    "update": "entity, ctx",
    "stop": "entity, ctx",
    "on_hit": "entity, ctx, hit",
    "on_animation_event": "entity, ctx, name",
    "on_joint_broken": "entity, ctx",
}

_TUPLE_HINT = ("positions, rotations and other vectors are tuples of numbers, which "
               "can't be changed in place: read them as x, y, z = "
               "entity.transform.position and set a whole new one, as in "
               "entity.transform.position = (x + 1.0, y, z)")
_TUPLE_MATHS_HINT = ("vectors are plain tuples, so + joins them and * repeats them: "
                     "do the maths one number at a time, as in "
                     "(a[0] + b[0], a[1] + b[1], a[2] + b[2])")
_NONE_HINT = ("the value before the dot is None. ctx.scene.find(name) is None when no "
              "entity has that name, ctx.camera when the scene has no camera, an entity "
              "just spawned has no components until its first frame, and a function "
              "gives None when it has no return")
_STORES = {
    "state": ("entity.state", "this script's own values"),
    "attributes": ("entity.attributes", "values every script (and the Inspector) can see"),
    "save": ("ctx.save", "what's kept between runs"),
}
_STDLIB_IMPORTS = ("math", "random", "time", "json", "os", "sys", "itertools", "functools",
                   "collections", "dataclasses", "enum", "statistics", "colorsys")
_NO_ATTRIBUTE = re.compile(r"^'(\w+)' object has no attribute '(\w+)'")
_HOOK_CALL = re.compile(r"^(\w+)\(\) (?:takes|missing)")


def _api_type(name):
    """This module's public class called ``name`` (``"Transform"``), if any."""
    found = globals().get(name)
    return found if isinstance(found, type) and not name.startswith("_") else None


def _public(obj):
    return [n for n in dir(obj) if not n.startswith("_")]


def _near(word, options):
    near = difflib.get_close_matches(word, sorted(set(options)), n=1, cutoff=0.6)
    return near[0] if near else None


def misspelled_hooks(module) -> list[tuple[str, str]]:
    """``(name, hook)`` for each function in ``module`` that looks like a
    misspelt hook (``udpate``, ``Start``), which nothing would call."""
    found = []
    defined = vars(module)
    for name, value in defined.items():
        if (name in HOOKS or name.startswith("_") or not isinstance(value, types.FunctionType)
                or value.__module__ != module.__name__):
            continue
        low = name.lower()
        if low in HOOKS:
            hook = low
        else:
            hook = next((h for h in difflib.get_close_matches(low, HOOKS, n=1, cutoff=0.8)
                         if abs(len(h) - len(low)) <= 1 and h not in low), None)
        if hook is not None and hook not in defined:
            found.append((name, hook))
    return found


def explain(exc: BaseException, line: str | None = None,
            names: Iterable[str] = ()) -> str | None:
    """A plain-words hint for a script error, or None when there's nothing
    to add. ``line`` is the source line that failed and ``names`` the
    names it could see (for a ``NameError``)."""
    line = line or ""
    text = str(exc.args[0]) if exc.args else ""
    if isinstance(exc, ModuleNotFoundError):
        name = (exc.name or "").split(".")[0]
        if name:
            return (f"{name} isn't installed in this project's Python: "
                    f"run `oberon pip install {name}` (pip names can differ from import names)")
        return None
    if isinstance(exc, NameError):
        name = getattr(exc, "name", None)
        if not name:
            m = re.match(r"name '(\w+)' is not defined", text)
            name = m.group(1) if m else None
        if name is None:
            return None
        if name in ("entity", "ctx"):
            return (f"{name} only exists inside the functions Oberon calls, such as "
                    f"update(entity, ctx): pass it on to your own functions as an argument")
        if name in _STDLIB_IMPORTS:
            return f"add `import {name}` at the top of the file"
        near = _near(name, list(names) + dir(__builtins__ if isinstance(__builtins__, dict)
                                              else vars(__builtins__)))
        return f"did you mean {near!r}?" if near else None
    if isinstance(exc, AttributeError):
        name, obj = getattr(exc, "name", None), getattr(exc, "obj", None)
        m = _NO_ATTRIBUTE.match(text)
        if m and name is None:  # setting an attribute: no name or obj in 3.11
            name, obj = m.group(2), _api_type(m.group(1))
        if m and m.group(1) == "NoneType":
            return _NONE_HINT
        if m and m.group(1) == "tuple" and name in ("x", "y", "z", "w"):
            return _TUPLE_HINT
        if name is None or obj is None:
            return None
        if isinstance(obj, Entity) or obj is Entity:
            if name in ("position", "rotation", "rotation_euler", "scale"):
                return f"it's on the transform: entity.transform.{name}"
            if name == "velocity":
                return ("a walking character's is entity.motor.velocity; a physics "
                        "body's is entity.rigidbody.velocity")
            near = _near(name, _public(obj))
            if near is None:
                near = _near(name, ("position", "rotation", "rotation_euler", "scale"))
                if near is not None:
                    return f"did you mean entity.transform.{near}?"
        near = _near(name, _public(obj))
        return f"did you mean {near!r}?" if near else None
    if isinstance(exc, TypeError):
        if "'tuple' object does not support item assignment" in text:
            return _TUPLE_HINT
        if "'NoneType' object is not subscriptable" in text:
            return _NONE_HINT
        if "multiply sequence by non-int" in text or "concatenate tuple" in text or (
                "operand type" in text and "'tuple'" in text):
            return _TUPLE_MATHS_HINT
        m = _HOOK_CALL.match(text)
        if m and m.group(1) in HOOKS:
            hook = m.group(1)
            return f"Oberon calls {hook}({HOOKS[hook]}), so write def {hook}({HOOKS[hook]}):"
        return None
    if isinstance(exc, KeyError):
        m = re.match(r'unknown key "([^"]+)"', text)
        if m:
            near = _near(m.group(1), (*KEY_NAMES, *KEY_ALIASES, *MOUSE_BINDINGS))
            if near:
                return f"did you mean {near!r}?"
            return "key names are lower case: \"a\", \"space\", \"arrow_left\", \"shift_left\""
        for store, (where, what) in _STORES.items():
            if f".{store}[" in line:
                key = repr(exc.args[0]) if exc.args else "..."
                near = getattr(exc, "near", None)
                if near is not None:
                    return (f"did you mean {near!r}? ({where} has no {key}; "
                            f"read a value that may be missing with {where}.get({key}, default))")
                setter = "start()" if store != "save" else "the code that saves it"
                return (f"{where} has no {key} yet ({what}): set it first, in {setter}, "
                        f"or read it with {where}.get({key}, default)")
        return None
    if isinstance(exc, ValueError):
        m = re.match(r"expected (\d+) numbers, got (\d+)", text)
        if m:
            want, got = int(m.group(1)), int(m.group(2))
            if got == 2 * want and "+" in line:
                return _TUPLE_MATHS_HINT
            example = {2: "(x, y)", 3: "(x, y, z)", 4: "(r, g, b, a)"}.get(want)
            return f"give it exactly {want} numbers" + (f", as in {example}" if example else "")
        return None
    if isinstance(exc, TabError):
        return "indent with spaces only (4 per level); this line mixes tabs and spaces"
    return None


def _error_text(exc: BaseException) -> str:
    """``Type: message``, without the quotes ``KeyError`` puts around a sentence."""
    if (isinstance(exc, KeyError) and len(exc.args) == 1 and isinstance(exc.args[0], str)
            and " " in exc.args[0]):
        return f"{type(exc).__name__}: {exc.args[0]}"
    return "".join(traceback.format_exception_only(type(exc), exc)).rstrip()


#: The installed engine package's folder (frames there are the runner's),
#: or None when this file runs on its own (Oberon's copy).
_PACKAGE = (os.path.dirname(os.path.abspath(__file__)) + os.sep
            if os.path.basename(os.path.dirname(os.path.abspath(__file__))) == "automata"
            else None)


def _relative(path: str, roots: Iterable[str]) -> str:
    """``path`` from the first of ``roots`` it's inside, else as it is."""
    for root in roots:
        rel = os.path.relpath(os.path.abspath(path), root)
        if not rel.startswith(".."):
            return rel
    return path


#: The script classes whose missing members go to ``backend.extra``.
_EXTRA_OWNERS = {"ctx": Context, "scene": SceneView}


class Script:
    """A loaded behaviour module, reloaded when its file changes."""

    def __init__(self, path, prefix):
        self.path = path
        self.prefix = prefix
        self.module = None
        self.mtime = None
        self.broken = False

    def load(self):
        self.mtime = _mtime(self.path)
        self.module = load_module(self.path, self.prefix)
        self.broken = False


def load_module(path, prefix="automata_script_"):
    """Imports a Python file as a fresh module."""
    name = prefix + str(abs(hash(os.path.abspath(path))))
    spec = importlib.util.spec_from_file_location(name, path)
    if spec is None or spec.loader is None:
        raise ImportError(f"cannot load script {path}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


def _mtime(path):
    try:
        return os.stat(path).st_mtime
    except OSError:
        return None


class _Break(BaseException):
    """A breakpoint hit, raised from the tracer — a ``BaseException``
    so a script's ``except Exception`` can't swallow it."""

    def __init__(self, info):
        super().__init__(f"{info['file']}:{info['line']}")
        self.info = info


class _Suspend:
    """What ``await ctx.wait(...)`` hands the task runner: sleep
    ``seconds``, resuming early when ``until()`` says so."""

    __slots__ = ("seconds", "until")

    def __init__(self, seconds, until):
        self.seconds = seconds
        self.until = until

    def __await__(self):
        yield self  # the runner reads .seconds/.until off the value


class _Task:
    """A hook that returned a coroutine: pumped frame by frame until it
    finishes, its script breaks, or its entity goes."""

    __slots__ = ("coro", "script", "entity", "hook", "args",
                 "snooze", "until", "active")

    def __init__(self, coro, script, entity, hook, args):
        self.coro = coro
        self.script = script
        self.entity = entity
        self.hook = hook
        self.args = args
        self.snooze = 0.0
        self.until = None
        self.active = True


class _AnimWait:
    """What ``await entity.animation.play(...)`` returns: it resumes
    when that clip stops being the playing one."""

    __slots__ = ("_e", "_clip")

    def __init__(self, entity, clip):
        self._e = entity
        self._clip = clip

    def __await__(self):
        while True:
            st = self._e._anim_state()
            if st is None:
                return
            if st.get("graph"):
                if not st.get("playing"):
                    return
            elif not (st.get("clip") == self._clip and st.get("playing")):
                return
            yield None


class ScriptHost:
    """Runs behaviour scripts frame by frame.

    ``on_error="report"`` sends a script's exception to
    ``backend.error`` once and pauses that script until its file changes
    (Oberon). ``on_error="raise"`` lets it propagate (``run_scene``).
    ``hot_reload`` reloads changed script files about twice a second.
    A paused script also gets an in-game overlay — its traceback with the
    failing source line, and F5 to reload right away — that clears when
    the file reloads clean (see :meth:`_draw_broken`). ``F3`` opens the
    runtime inspector: the game pauses, F10 steps one frame, and the
    panel lists the scene's entities with their state
    (see :meth:`_inspect_keys`). The backquote key opens the in-game
    console, a Python REPL over the running game that takes the input
    from the game while it's open (see :meth:`_console_keys`). A hook
    written ``async def`` runs as a task the host pumps — ``await
    ctx.wait(...)``, a tween handle or ``animation.play(...)`` suspends
    it (see :meth:`Context.wait`).
    """

    def __init__(self, backend, input_source=None, on_error="raise", hot_reload=False,
                 module_prefix="automata_script_", internal_files=(), save_dir=None,
                 touch_controls=None, store=None, scene=None):
        self.backend = backend
        #: Where ``ctx.save`` and ``ctx.settings`` live (None: in memory).
        self.save_dir = None if save_dir is None else os.path.abspath(save_dir)
        #: The scene file this run is playing (None when the driver has no
        #: name for it): written into save slots so a slot list can say where.
        self.scene = scene
        self._save_error = None
        self.on_error = on_error
        self.hot_reload = hot_reload
        self.module_prefix = module_prefix
        self.internal = {os.path.abspath(__file__)} | {os.path.abspath(f) for f in internal_files}
        self.entities = {}
        self._by_name = {}
        self._name_count = {}
        self.scripts = {}
        self.started = set()
        # Scripts paused by an error, by file path: their latest report,
        # drawn as the in-game overlay until the file reloads clean.
        self._broken = {}
        # The runtime inspector (F3): paused with a panel over the game,
        # F10 steps one frame; None while it's closed.
        self._inspect = None
        # The in-game console (backquote): a REPL over the running game;
        # None while it's closed.
        self._console = None
        # The script profiler (F4): per-script hook time; None while off.
        self._prof = None
        # Breakpoints: (file, line) marks, the current hit (None while
        # running), resume's skip-once, one-shot hooks queued while a
        # breakpoint holds the world, and the tracer's re-entry guard.
        self._breaks = set()
        self._break_files = set()
        self._break_info = None
        self._skip_break = None
        self._retry = []
        self._breaking = False
        # Coroutine tasks (a hook that returned a coroutine): pumped
        # like timers; _updates keys each live async update.
        self._tasks = []
        self._updates = {}
        #: The runner's :class:`Replays` (``ctx.replay``), once it attaches.
        self.replays = None
        self._store_override = store
        self.ctx = Context(self, input_source if input_source is not None else KeySource())
        # The console's REPL namespace: what a session defines stays.
        self._console_ns = {"ctx": self.ctx, "print": self._console_print,
                            "prof": self._prof_rows, "bp": self._bp,
                            "__name__": "__console__"}
        if touch_controls:
            # A game's build.ron settings (game.json): "sticks", "buttons",
            # "look", "show".
            self.ctx.input.touch_controls.set(**touch_controls)
        self._last_check = 0.0
        self._subs = []
        self._timers = []  # Timers and Tweens, oldest first
        self._running = None  # (script, entity) whose code runs now
        # Spawning: entities spawned this frame (stand-in id -> [entity,
        # request]), those waiting for the driver's answer, writes kept
        # until they exist, and the ids spawned entities keep (stand-in ->
        # driver id and back).
        self._spawn_seq = 0
        self._spawning = {}
        self._awaiting = {}
        self._held_writes = []
        self._real_of = {}
        self._public_of = {}
        self._cutscene = None  # the cutscene playing, from the backend
        self._cutscene_seen = 0  # the last cutscene news delivered
        self._weather = _UNREAD  # the weather this frame, read when first asked
        self._world = None  # the world streaming, from the backend each frame
        self._world_saves = []  # ctx.save keys waiting for the world's memory
        self._shots = _UNREAD  # projectiles this frame, read when first asked
        self._shot_seen = 0  # the last projectile hit handed out
        self._shot_hits = []  # the frame's projectile hits (ShotHits)
        self._clock = _Clock()  # the world's clock, when the driver keeps none
        self._own_clock = False  # whether _clock is the one in use

    # --- frames -----------------------------------------------------------

    def _begin_time(self, delta):
        """Sets ``ctx.time`` for the frame from the driver's clock (or our
        own)."""
        t = self.ctx.time
        t.real_delta = float(delta)
        state = self.backend.time_state()
        self._own_clock = state is None
        if state is None:
            game = self._clock.tick(delta)
            t._scale, t._frozen_for = self._clock.scale, self._clock.freeze
        else:
            scale, frozen_for, game = state
            t._scale, t._frozen_for = float(scale), float(frozen_for)
        t._world_delta = t.delta = float(game)
        t._ops = []

    def _end_time(self):
        """Sends this frame's ``ctx.time`` changes to the driver."""
        t = self.ctx.time
        ops, t._ops = t._ops, []
        for op in ops:
            if self._own_clock:
                self._clock.apply(op)
            self.backend.time_request(op)
        if ops and not self._own_clock:
            # Read back what was asked until the driver's next frame says.
            for op in ops:
                if op[0] == "scale":
                    t._scale = op[1]
                elif op[0] == "freeze":
                    t._frozen_for = max(t._frozen_for, op[1])
                else:
                    t._frozen_for = 0.0

    def _delta_for(self, entity):
        """``entity``'s seconds this frame: its own ``time_scale`` of real
        time, else the world's game seconds."""
        t = self.ctx.time
        if entity is None:
            return t._world_delta
        own = entity._read("ts")
        return t._world_delta if own is None else t.real_delta * float(own)

    def frame(self, records, delta=0.0, elapsed=0.0, frame=0, screen=None):
        """Runs one frame over ``records`` and returns a :class:`FrameOutput`."""
        t = self.ctx.time
        t.elapsed, t.frame = float(elapsed), int(frame)
        self._begin_time(delta)
        self.ctx.save._tick(t.delta)
        self.ctx.physics._new_frame()
        if screen:
            self.ctx.hud._pixels = (int(screen[0]), int(screen[1]))
        news = self._begin_cutscene()
        self._begin_world()
        self._weather = _UNREAD
        self._shots = _UNREAD
        self._shot_hits = []
        self.ctx.ui._begin()
        self._ui_scale_keys()
        self.ctx.input._begin_touch()
        self.ctx.input._begin_device()
        self.ctx.input._begin_buffer(t.real_delta)
        self._sync(records)
        if self.replays is not None:
            self.replays.publish_news()
        if self.hot_reload and (elapsed - self._last_check > 0.4 or elapsed < self._last_check):
            self._last_check = elapsed
            self.reload_changed()
        if self._broken and self.ctx.input.just_pressed("f5"):
            self.reload_changed()  # the overlay's reload, before this frame's scripts
        self._console_keys()
        self._inspect_keys()
        self._prof_keys()
        if self._break_info is None and self._retry:
            retry, self._retry = self._retry, []
            for script, fn_name, entity, args in retry:
                if self.entities.get(entity.id) is entity:
                    self.call(script, fn_name, entity, *args)
        self._deliver_net()
        self.ctx.net._autostart()
        self._deliver_animation_events()
        self._deliver_cutscene_news(news)
        self._deliver_joint_breaks()
        self._deliver_hits()
        self._deliver_shot_hits()
        if self._timers:
            self._tick_timers(t.delta)
        if self._tasks:
            self._tick_tasks(t.delta)
        started = self.started
        world_delta = t._world_delta
        for e in list(self.entities.values()):
            if self._break_info is not None:
                break  # paused at a breakpoint: this frame stops here
            if not e.script:
                continue
            s = self.script(e.script)
            if s is None:
                continue
            # Its own seconds while its script runs (a time_scale).
            own = e._read("ts")
            t.delta = world_delta if own is None else t.real_delta * float(own)
            if e.id not in started:
                started.add(e.id)
                self.call(s, "start", e)
                if s.broken:
                    continue
                t.delta = self._delta_for(e)  # start may have set its pace
            self.call(s, "update", e)
        t.delta = t._world_delta
        if self._prof is not None:
            p = self._prof
            p["frames"] += 1
            p["last"] = sum(p["frame"].values())
            for path, secs in p["frame"].items():
                p["total"][path] = p["total"].get(path, 0.0) + secs
            p["frame"] = {}
        self._end_time()
        return self._collect()

    # --- spawning ---------------------------------------------------------

    def spawn(self, prefab, position, rotation, scale, name, attributes, owner=None):
        """See :meth:`SceneView.spawn`."""
        if owner is not None:
            if isinstance(owner, NetPlayer):
                owner = owner.id
            elif isinstance(owner, bool) or not isinstance(owner, int) or owner < 1:
                raise ValueError(f"owner is a player (or their id, from 1), not {owner!r}")
        if name is not None:
            name = str(name)
            if ":" in name:
                raise ValueError(f"entity names can't contain ':' ({name!r})")
        handle = self.backend.prepare_spawn(prefab)
        self._spawn_seq += 1
        sid = -self._spawn_seq
        request = {"id": sid, "prefab": handle}
        if isinstance(prefab, (str, os.PathLike)):
            stem = os.path.splitext(os.path.basename(_prefab_path(prefab)))[0]
        else:
            stem = getattr(prefab, "name", None) or ""
        record = {"id": sid, "name": name if name is not None else stem}
        for key, value in (("p", position), ("r", rotation), ("s", scale)):
            if value is not None:
                request[key] = record[key] = _vec(value, 3)
        if name is not None:
            request["name"] = name
        if owner is not None:
            request["owner"] = int(owner)
        attrs = {str(k): _attribute_value(k, v) for k, v in dict(attributes or {}).items()}
        if attrs:
            request["attrs"] = dict(attrs)
        record["attrs"] = attrs
        e = Entity(self, sid)
        e._begin(record)
        self.entities[sid] = e
        self._name_count[e.name] = self._name_count.get(e.name, 0) + 1
        if e.name and e.name not in self._by_name:
            self._by_name[e.name] = e
        self._spawning[sid] = [e, request]
        return e

    def _confirm_spawns(self):
        """Pairs last frame's spawns with the entities the driver made."""
        answers = {}
        for sid, real, error in self.backend.take_spawned() or ():
            answers[sid] = (real, error)
        for sid, e in self._awaiting.items():
            real, error = answers.get(sid, (None, None))
            if real is not None:
                self._real_of[sid] = real
                self._public_of[real] = sid
                continue
            why = error or "the game didn't make it"
            self.backend.log("warn", f"couldn't spawn {e.name or 'an entity'}: {why}")
        self._awaiting = {}

    def _driver_id(self, entity_id):
        """An entity's id as the driver knows it."""
        return self._real_of.get(entity_id, entity_id)

    def _script_id(self, driver_id):
        """A driver's entity id as scripts know it."""
        return self._public_of.get(driver_id, driver_id)

    def _spawn_output(self, writes):
        """This frame's spawn requests: writes to entities spawned this
        frame fold into them (place, attributes) or wait until they exist
        (the rest); earlier held writes go out now."""
        spawns = []
        held, self._held_writes = self._held_writes, []
        out = [w for w in held if w["id"] in self._real_of]
        for w in out:
            w["id"] = self._real_of[w["id"]]
        keep = []
        for w in writes:
            pending = self._spawning.get(w["id"])
            if pending is None:
                keep.append(w)
                continue
            e, request = pending
            if w.get("despawn"):
                pending[1] = None  # gone before it existed
                continue
            for key in ("p", "r", "s"):
                if key in w:
                    request[key] = e._record[key] = _vec(w.pop(key), 3)
            if "attrs" in w:
                attrs = w.pop("attrs")
                request["attrs"] = dict(attrs)
                e._record["attrs"] = dict(attrs)
            if len(w) > 1:
                self._held_writes.append(w)
        for sid, (e, request) in self._spawning.items():
            if request is None:
                continue  # _collect drops the handle with the despawned
            spawns.append(request)
            self._awaiting[sid] = e
        self._spawning = {}
        for w in keep:
            w["id"] = self._driver_id(w["id"])
        return out + keep, spawns

    def _sync(self, records):
        self._confirm_spawns()
        old = self.entities
        self.entities = {}
        self._by_name = {}
        counts = self._name_count = {}
        entities, by_name, public_of = self.entities, self._by_name, self._public_of
        for record in records:
            eid = record.get("id")
            if public_of:
                eid = public_of.get(eid, eid)
            e = old.get(eid)
            if e is None:
                e = Entity(self, eid)
            e._begin(record)
            entities[eid] = e
            name = e.name
            counts[name] = counts.get(name, 0) + 1
            if name and name not in by_name:
                by_name[name] = e
        if self._real_of:
            for sid in [sid for sid in self._real_of if sid not in self.entities]:
                self._public_of.pop(self._real_of.pop(sid), None)
        if self._subs or self._timers or self._tasks:
            self._drop_orphans()

    def _drop_orphans(self):
        """Ends subscriptions, timers, tweens and tasks whose entity is gone."""
        keep = []
        for s in self._subs:
            if s.owner is None or s.owner.id in self.entities:
                keep.append(s)
            else:
                s.active = False
        self._subs = keep
        for t in self._timers:
            if t.owner is not None and self.entities.get(t.owner.id) is not t.owner:
                t.active = False
        self._timers = [t for t in self._timers if t.active]
        keep_tasks = []
        for task in self._tasks:
            if self.entities.get(task.entity.id) is task.entity:
                keep_tasks.append(task)
            else:
                task.active = False
                self._retire(task)
        self._tasks = keep_tasks

    # --- tweens and timers ------------------------------------------------

    def _tick_timers(self, dt):
        """Advances every timer and tween by ``dt`` (or, for one made by an
        entity with its own ``time_scale``, that entity's seconds): the
        ones made during this frame start next frame."""
        dt = max(0.0, float(dt))
        for item in list(self._timers):
            if not item.active or item.paused:
                continue
            script = item.script
            if script is not None and (script.broken or script.module is None):
                continue  # paused with its script until the file's fixed
            owner = item.owner
            item._tick(dt if owner is None else max(0.0, self._delta_for(owner)))
        self._timers = [t for t in self._timers if t.active]

    def timer(self, seconds, fn, args, repeat, times):
        """See :meth:`Context.after` and :meth:`Context.every`."""
        if not callable(fn):
            raise TypeError(f"{'every' if repeat else 'after'} needs a function to call, "
                            f"not {fn!r}")
        seconds = float(seconds)
        if not math.isfinite(seconds) or seconds < 0.0 or (repeat and seconds <= 0.0):
            raise ValueError(f"{'every' if repeat else 'after'} needs a number of seconds "
                             f"{'above' if repeat else 'from'} 0, not {seconds!r}")
        if times is not None:
            times = int(times)
            if times < 1:
                raise ValueError(f"times must be 1 or more, not {times!r}")
        item = Timer(self, seconds, fn, tuple(args), repeat, times)
        self._timers.append(item)
        return item

    def _tween_target(self, entity, field):
        """(entity, component, field, key) for ``ctx.tween``'s target."""
        store = self.ctx._keys
        if isinstance(entity, str):
            entity = store._entity(entity, entity)
        elif not isinstance(entity, Entity):
            raise TypeError(f"tween moves an entity (or its name), not {entity!r}; use "
                            "ctx.tween_value for a value of your own")
        if self.entities.get(entity.id) is not entity:
            raise KeyError(f"can't tween {entity.name!r}: it's gone")
        if not isinstance(field, str) or not field:
            raise TypeError(f"field is a name like 'position' or 'attr:health', not {field!r}")
        if ":" in field:
            parts = field.split(":")
            if len(parts) != 2 or not all(parts):
                raise KeyError(f"{field!r} isn't a field: use 'position', 'rotation', 'scale', "
                               "an attribute's name, or 'component:field' like 'attr:health'")
            component, name = parts
        elif field in _TRANSFORM_SHORTCUTS:
            component, name = "transform", field
        elif field in entity.attributes:
            component, name = "attr", field
        else:
            options = list(_TRANSFORM_SHORTCUTS) + list(entity.attributes)
            raise KeyError(f"can't tween {entity.name!r}'s {field!r}: it's not 'position', "
                           f"'rotation', 'scale' or one of its attributes{_did_you_mean(field, options)}")
        key = f"{entity.name}:{component}:{name}"
        fields = store._component_info(key, component)[2]
        name = store._field_name(key, component, name, fields)
        key = f"{entity.name}:{component}:{name}"
        info = fields.get(name) if fields is not None and name is not None else None
        if fields is not None and info is not None and info[1] is None:
            writable = [f for f, (_, s) in fields.items() if s is not None]
            raise AttributeError(f"{key!r} is read-only (you can tween {', '.join(writable)})")
        return entity, component, name, key

    @staticmethod
    def _tween_args(duration, ease, delay, loop):
        duration, delay = float(duration), float(delay)
        if not math.isfinite(duration) or duration < 0.0:
            raise ValueError(f"a tween's duration is seconds from 0 up, not {duration!r}")
        if not math.isfinite(delay) or delay < 0.0:
            raise ValueError(f"delay is seconds from 0 up, not {delay!r}")
        if loop is True:
            plays = None
        elif loop is False or loop is None:
            plays = 1
        else:
            plays = int(loop)
            if plays < 1:
                raise ValueError(f"loop is True (forever), False, or how many times to play "
                                 f"(1 or more), not {loop!r}")
        if plays is None and duration <= 0.0:
            raise ValueError("a tween that loops forever needs a duration above 0")
        return duration, easing(ease), delay, plays

    def tween(self, entity, field, to, duration, ease, start, delay, loop, yoyo, on_update,
              on_done):
        """See :meth:`Context.tween`."""
        entity, component, name, key = self._tween_target(entity, field)
        duration, curve, delay, plays = self._tween_args(duration, ease, delay, loop)
        end = _numbers(to, "to")
        what = f"{key!r}, which is"
        now = _numbers(self.ctx._keys._read_field(key, entity, component, name), what)
        if start is not None:
            start = _numbers(start, "start")
            _check_shapes(start, end, key)
        _check_shapes(now, end, key)
        for old in self._timers:
            if (isinstance(old, Tween) and old.active and old._entity is entity
                    and old._component == component and old._field == name):
                old.active = False
        item = Tween(self, entity, component, name, start, end, duration, curve, delay, plays,
                     bool(yoyo), on_update, on_done, key)
        if start is None:
            item.value = now
        self._timers.append(item)
        return item

    def tween_value(self, start, end, duration, on_update, ease, delay, loop, yoyo, on_done):
        """See :meth:`Context.tween_value`."""
        duration, curve, delay, plays = self._tween_args(duration, ease, delay, loop)
        start, end = _numbers(start, "start"), _numbers(end, "end")
        _check_shapes(start, end, "the value")
        if on_update is not None and not callable(on_update):
            raise TypeError(f"on_update is a function to call with the value, not {on_update!r}")
        item = Tween(self, None, None, None, start, end, duration, curve, delay, plays,
                     bool(yoyo), on_update, on_done, None)
        self._timers.append(item)
        return item

    # --- channels ---------------------------------------------------------

    def subscribe(self, pattern, fn):
        """See :meth:`Context.subscribe`."""
        if not callable(fn):
            raise TypeError(f"subscribe needs a function to call, not {fn!r}")
        pattern = str(pattern)
        script, owner = self._running or (None, None)
        key = _fn_key(fn)
        for s in self._subs:
            if s.pattern == pattern and s.owner is owner and s.key == key:
                s.fn = fn  # the latest version (after a hot reload)
                return s
        sub = Subscription(self, pattern, fn, script, owner)
        self._subs.append(sub)
        return sub

    def unsubscribe(self, pattern, fn=None):
        """See :meth:`Context.unsubscribe`."""
        if isinstance(pattern, Subscription):
            was = pattern.active
            pattern.cancel()
            return int(was)
        _, owner = self._running or (None, None)
        key = None if fn is None else _fn_key(fn)
        gone = [s for s in self._subs
                if s.pattern == pattern and s.owner is owner and (key is None or s.key == key)]
        for s in gone:
            s.cancel()
        return len(gone)

    def publish(self, message):
        """Delivers ``message`` to every matching subscriber; how many got it."""
        message.ctx = self.ctx
        delivered = 0
        for sub in list(self._subs):
            if not sub.active or not sub.matches(message.channel):
                continue
            script = sub.script
            fn = sub.fn
            if script is not None:
                if script.broken or script.module is None:
                    continue
                fn = _live_fn(script, fn)  # follows its script's hot reloads
            delivered += 1
            outer = self._running
            if script is not None:
                self._running = (script, sub.owner)
            try:
                fn(message)
            except BaseException as exc:  # noqa: BLE001 - user code
                if script is None:
                    raise
                script.broken = True
                who = sub.owner.name if sub.owner is not None else "?"
                self._failed(exc, script.path, f"subscriber of {sub.pattern!r} ({who})")
            finally:
                self._running = outer
        return delivered

    def _deliver_net(self):
        """Publishes what the network did since last frame (``net:*``)."""
        net = self.ctx.net
        update = self.backend.take_net() if self.backend.networking() else None
        for message in net._frame(update):
            self.publish(message)

    def _deliver_animation_events(self):
        """Hands each entity's new animation events to its script's
        ``on_animation_event(entity, ctx, name)`` and to the channel
        ``<name>:animation:<event>``."""
        for e in list(self.entities.values()):
            rec = e._record.get("anim")
            events = rec.get("ev") if rec else None
            if not events:
                continue
            if int(events[-1][0]) < e._ev_seen:
                e._ev_seen = 0  # a new animator counts from 1 again
            fresh = [ev for ev in events if int(ev[0]) > e._ev_seen]
            if not fresh:
                continue
            e._ev_seen = int(fresh[-1][0])
            for _seq, clip, name in fresh:
                if e.script and e.id in self.started:
                    s = self.script(e.script)
                    if s is not None:
                        self.call(s, "on_animation_event", e, name)
                if e.id not in self.entities:
                    break  # despawned by a handler
                channel = f"{e.name or e.id}:animation:{name}"
                self.publish(Message(channel, None, e, name, clip))

    def _begin_cutscene(self):
        """Reads the cutscene playing from the backend; while it holds
        input, scripts read from a :class:`_HeldInput`. Returns its news."""
        try:
            st = self.backend.cutscene_state()
        except Exception as exc:  # a driver bug shouldn't stop the scripts
            self.backend.log("warn", f"cutscene state: {exc}")
            st = None
        news = list(st.get("news") or ()) if st else []
        self._cutscene = st if st and st.get("path") is not None else None
        inp = self.ctx.input
        while isinstance(inp._src, _HeldInput):
            inp._src = inp._src._live
        if self._cutscene is not None and self._cutscene.get("hold"):
            inp._src = _HeldInput(inp._src)
        return news

    def _begin_world(self):
        """Reads the world streaming from the backend, and puts the memory
        a save asked for into the save slot."""
        try:
            st = self.backend.world_state()
        except Exception as exc:  # a driver bug shouldn't stop the scripts
            self.backend.log("warn", f"world state: {exc}")
            st = None
        self._world = st if st else None
        mem = st.get("mem") if st else None
        if mem is not None and self._world_saves:
            for key in self._world_saves:
                self.ctx.save[key] = {str(k): str(v) for k, v in dict(mem).items()}
            self._world_saves = []

    def _shot_state(self):
        """The backend's projectiles for this frame (asked once a frame)."""
        if self._shots is _UNREAD:
            try:
                self._shots = self.backend.projectile_state()
            except Exception as exc:  # a driver bug shouldn't stop the scripts
                self.backend.log("warn", f"projectile state: {exc}")
                self._shots = None
        return self._shots

    def _shot_counts(self):
        st = self._shot_state()
        return dict(st.get("counts") or {}) if st else {}

    def _deliver_shot_hits(self):
        """Hands each new projectile hit to ``on_hit(entity, ctx, hit)``:
        the shooter's script and the shot's own (if it has one); then to
        the channel ``<owner name>:hit:<projectile name>`` (``<shot
        name>:...`` with no owner)."""
        st = self._shot_state()
        hits = st.get("hits") if st else None
        if not hits:
            return
        if int(hits[-1][0]) < self._shot_seen:
            self._shot_seen = 0  # the driver started over
        fresh = [h for h in hits if int(h[0]) > self._shot_seen]
        if not fresh:
            return
        self._shot_seen = int(fresh[-1][0])
        find = self.entities.get
        for n, shot, own, other, point, normal, direction, velocity, name, seq, outcome in fresh:
            shot_e = find(self._script_id(int(shot))) if shot is not None else None
            owner = find(self._script_id(int(own))) if own is not None else None
            hit = ShotHit(
                name or (shot_e.name if shot_e is not None else ""),
                shot_e,
                owner,
                find(self._script_id(int(other))) if other is not None else None,
                point, normal, direction, velocity, outcome, seq,
            )
            self._shot_hits.append(hit)
            for who in (owner, shot_e):
                if who is None or not who.script or who.id not in self.started:
                    continue
                if who.id not in self.entities:
                    continue  # despawned by a handler
                s = self.script(who.script)
                if s is not None:
                    self.call(s, "on_hit", who, hit)
            source = owner if owner is not None else shot_e
            if source is not None:
                self.publish(Message(f"{source.name or source.id}:hit:{hit.volume}", hit,
                                     shot_e or source, "hit"))

    def _weather_state(self):
        """The backend's weather for this frame (asked once a frame)."""
        if self._weather is _UNREAD:
            try:
                self._weather = self.backend.weather_state()
            except Exception as exc:  # a driver bug shouldn't stop the scripts
                self.backend.log("warn", f"weather state: {exc}")
                self._weather = None
        return self._weather

    def _deliver_cutscene_news(self, news):
        """Publishes new cutscene news on ``cutscene:<what>``."""
        for seq, path, channel in news:
            seq = int(seq)
            if seq <= self._cutscene_seen:
                continue
            self._cutscene_seen = seq
            self.publish(Message(f"cutscene:{channel}", path, None, channel))

    def _ui_scale_keys(self):
        """Ctrl+= / Ctrl+- / Ctrl+0 (``ctx.ui.scale_keys``): the player's
        UI scale, saved like any setting."""
        if not self.ctx.ui.scale_keys or getattr(self, "_editor_keys", False):
            return
        src = self.ctx.input._src
        down = getattr(src, "key_down", None)
        pressed = getattr(src, "key_pressed", None)
        if down is None or pressed is None:
            return
        if not any(down(k) for k in ("ctrl_left", "ctrl_right", "super_left", "super_right")):
            return
        st = self.ctx.settings
        if pressed("equal") or pressed("numpad_add"):
            st.ui_scale = round(math.floor(st.ui_scale * 10.0 + 1e-6) / 10.0 + 0.1, 2)
        elif pressed("minus") or pressed("numpad_subtract"):
            st.ui_scale = round(math.ceil(st.ui_scale * 10.0 - 1e-6) / 10.0 - 0.1, 2)
        elif pressed("0") or pressed("numpad_0"):
            st.ui_scale = 1.0
        else:
            return
        self._scale_toast = (f"UI {round(st.ui_scale * 100)}%", self.ctx.time.elapsed + 1.2)

    def _draw_scale_toast(self):
        """A moment of "UI 120%" in the top-right corner after a scale key."""
        toast = getattr(self, "_scale_toast", None)
        if toast is None:
            return
        text, until = toast
        left = until - self.ctx.time.elapsed
        if left <= 0.0 or left > 5.0:
            self._scale_toast = None
            return
        w, _ = self.ctx.hud._pixels
        a = min(1.0, left / 0.3)
        self.ctx.hud._text(text, w - 24.0, 36.0, 26.0, (1.0, 1.0, 1.0, a), "right",
                           shadow=(0.0, 0.0, 0.0, 0.6 * a))

    def _draw_cutscene(self):
        """The playing cutscene's letterbox bars, fade and subtitle, over
        everything (the bars under the subtitle)."""
        st = self._cutscene
        if st is None:
            return
        hud = self.ctx.hud
        w, h = hud.size
        bar = letterbox_bar(float(st.get("bars") or 0.0), float(w), float(h))
        if bar > 0.0:
            hud.rect(w / 2.0, bar / 2.0, float(w), bar, (0.0, 0.0, 0.0, 1.0))
            hud.rect(w / 2.0, h - bar / 2.0, float(w), bar, (0.0, 0.0, 0.0, 1.0))
        fade = st.get("fade")
        if fade and float(fade[3]) > 0.0:
            hud.rect(w / 2.0, h / 2.0, float(w), float(h), tuple(fade))
        sub = st.get("sub")
        if sub:
            tr = self.ctx.tr
            try:
                text = tr(sub) if tr.has(sub) else sub
            except Exception:
                text = sub
            size = max(18.0, h / 22.0)
            hud.text(text, w / 2.0, h - size * 2.2, size, align="center", outline=True)

    def _deliver_joint_breaks(self):
        """Tells each entity whose joint just snapped: its script's
        ``on_joint_broken(entity, ctx)`` and the channel
        ``<name>:joint:broken`` (data: the force, in newtons)."""
        for e in list(self.entities.values()):
            rec = e._record.get("joint")
            broken = bool(rec and rec.get("broken"))
            if broken == e._joint_was_broken:
                continue
            e._joint_was_broken = broken
            if not broken:
                continue  # rebuilt: it can snap again
            if e.script and e.id in self.started:
                s = self.script(e.script)
                if s is not None:
                    self.call(s, "on_joint_broken", e)
            if e.id not in self.entities:
                continue
            channel = f"{e.name or e.id}:joint:broken"
            self.publish(Message(channel, float(rec.get("force", 0.0)), e, "broken"))

    def _deliver_hits(self):
        """Hands each hit volume's new hits to ``on_hit(entity, ctx, hit)``:
        the volume entity's script, and the script of the entity it belongs
        to (what it's attached to or parented under) when that's another;
        then to the channel ``<name>:hit:<volume>`` (data: the
        :class:`VolumeHit`)."""
        for e in list(self.entities.values()):
            rec = e._record.get("hv")
            hits = rec.get("hits") if rec else None
            if not hits:
                continue
            if int(hits[-1][0]) < e._hit_seen:
                e._hit_seen = 0  # a new volume counts from 1 again
            fresh = [h for h in hits if int(h[0]) > e._hit_seen]
            if not fresh:
                continue
            e._hit_seen = int(fresh[-1][0])
            own = rec.get("own")
            # Driver ids, as scripts know them (a spawned entity's differ).
            owner = self.entities.get(self._script_id(int(own))) if own is not None else None
            for seq, other, point, direction, volume in fresh:
                if e.id not in self.entities:
                    break  # despawned by a handler
                hit = VolumeHit(
                    volume or e.name,
                    e,
                    self.entities.get(self._script_id(int(other))) if other is not None
                    else None,
                    point,
                    direction,
                    seq,
                )
                for who in (e, owner):
                    if who is None or not who.script or who.id not in self.started:
                        continue
                    s = self.script(who.script)
                    if s is not None:
                        self.call(s, "on_hit", who, hit)
                channel = f"{e.name or e.id}:hit:{hit.volume}"
                self.publish(Message(channel, hit, e, "hit"))

    def _console_keys(self):
        """The console's keys: the backquote key (left of 1) opens and
        closes it, Enter runs the line, Backspace deletes, Up/Down walk
        the history. While it's open the game's scripts see no input at
        all — the console reads the real source itself."""
        inp = self.ctx.input
        if self._console is None:
            if inp._src.key_pressed("backquote"):
                self._console = {"line": "", "out": [], "hist": [],
                                 "at": None, "real": inp._src}
                inp._src = KeySource()  # the game sees nothing while it's open
            return
        c = self._console
        real = c["real"]
        if real.key_pressed("backquote"):
            inp._src = real
            self._console = None
            return
        shift = real.key_down("shift_left") or real.key_down("shift_right")
        typed = None
        if shift:
            for name, ch in _CONSOLE_SHIFT.items():
                if real.key_pressed(name):
                    typed = ch
                    break
        if typed is None:
            for name, ch in _CONSOLE_CHARS.items():
                if real.key_pressed(name):
                    typed = ch
                    break
        if typed is None:
            for name in "abcdefghijklmnopqrstuvwxyz0123456789":
                if real.key_pressed(name):
                    typed = name.upper() if shift else name
                    break
        if typed is not None:
            c["line"] += typed
            c["at"] = None
        if real.key_pressed("backspace"):
            c["line"] = c["line"][:-1]
            c["at"] = None
        if real.key_pressed("arrow_up") and c["hist"]:
            i = c["at"]
            c["at"] = len(c["hist"]) - 1 if i is None else max(0, i - 1)
            c["line"] = c["hist"][c["at"]]
        if real.key_pressed("arrow_down") and c["at"] is not None:
            i = c["at"] + 1
            if i >= len(c["hist"]):
                c["at"], c["line"] = None, ""
            else:
                c["at"] = i
                c["line"] = c["hist"][i]
        if real.key_pressed("enter"):
            line, c["line"], c["at"] = c["line"].strip(), "", None
            if line:
                c["hist"] = (c["hist"] + [line])[-100:]
                self._console_run(line)

    def _console_run(self, line):
        """Runs one console line in the REPL namespace: an expression's
        value goes to the scrollback, a statement just runs, and any
        error is a line there — never a paused script."""
        c = self._console
        c["out"].append(("cmd", line))
        ns = self._console_ns
        try:
            try:
                code = compile(line, "<console>", "eval")
            except SyntaxError:
                code = None
            if code is not None:
                value = eval(code, ns)
                if value is not None:
                    c["out"].append(("res", repr(value)))
            else:
                exec(compile(line, "<console>", "exec"), ns)
        except BaseException as exc:  # noqa: BLE001 - the console shows it
            c["out"].append(("err", f"{type(exc).__name__}: {exc}"))
        if len(c["out"]) > 300:
            del c["out"][: len(c["out"]) - 300]

    def _console_print(self, *args, **kwargs):
        """``print`` in the console's namespace: the line lands in the
        scrollback instead of the terminal."""
        if self._console is None:
            return
        sep = kwargs.get("sep", " ")
        self._console["out"].append(("res", sep.join(str(a) for a in args)))

    def _draw_console(self):
        """The console's panel along the bottom: the scrollback above
        the input line."""
        if self._console is None:
            return
        hud = self.ctx.hud
        w, h = hud.size
        c = self._console
        ph = min(240.0, h * 0.45)
        hud.rect(w / 2, h - ph / 2, w, ph, (0.03, 0.04, 0.05, 0.92))
        hud.rect(w / 2, h - ph, w, 2.0, (0.55, 0.85, 1.0, 0.85))
        hud.text("CONSOLE   ` close, Enter runs, Up/Down history",
                 w - 16.0, h - ph + 8.0, size=12.0,
                 color=(0.55, 0.62, 0.68, 0.9), align="right")
        limit = max(20, int((w - 40.0) / 8.0))
        room = max(2, int((ph - 52.0) / 17.0))
        y = h - ph + 26.0
        colors = {"cmd": (0.55, 0.75, 0.88, 0.95),
                  "res": (0.86, 0.89, 0.92, 0.95),
                  "err": (1.0, 0.5, 0.45, 1.0)}
        for kind, text in c["out"][-room:]:
            hud.text(_clip(text, limit), 16.0, y, size=14.0,
                     color=colors.get(kind, colors["res"]))
            y += 17.0
        hud.text(f"> {c['line']}|", 16.0, h - 30.0, size=16.0,
                 color=(0.96, 0.96, 0.92, 1.0))

    def _prof_keys(self):
        """F4 toggles the script profiler: on, it times every hook each
        script runs (see :meth:`call`); off, it times nothing."""
        if not self.ctx.input.just_pressed("f4"):
            return
        if self._prof is None:
            self._prof = {"frame": {}, "total": {}, "calls": {},
                          "last": 0.0, "frames": 0}
        else:
            self._prof = None

    def _prof_rows(self):
        """The profiler's rows as ``(script, seconds, calls)``, heaviest
        first — `prof()` in the console; empty while it's off."""
        p = self._prof
        if p is None:
            return []
        rows = [(path, total, p["calls"].get(path, 0))
                for path, total in p["total"].items()]
        rows.sort(key=lambda row: -row[1])
        return rows

    def _draw_prof(self):
        """The profiler's panel in the top-right: the frame's script
        time against the delta, then each script's share."""
        p = self._prof
        if p is None:
            return
        hud = self.ctx.hud
        w, _h = hud.size
        delta = max(self.ctx.time.delta, 1e-9)
        rows = self._prof_rows()
        total = sum(secs for _, secs, _ in rows) or 1e-9
        lines = [
            ("PROFILER   F4 close", (0.55, 0.85, 1.0, 0.95), 14.0),
            (f"scripts {p['last'] * 1000.0:.1f}ms / {delta * 1000.0:.1f}ms "
             f"of the frame ({p['frames']} frames)",
             (0.75, 0.8, 0.85, 0.95), 13.0),
        ]
        for path, secs, calls in rows[:8]:
            name = os.path.basename(path) or path
            share = secs / total * 100.0
            avg = secs / calls * 1000.0 if calls else 0.0
            hot = share >= 40.0
            lines.append((
                f"{_clip(name, 22):<22} {share:3.0f}%  {avg:5.2f}ms x{calls}",
                (1.0, 0.72, 0.4, 0.95) if hot else (0.8, 0.84, 0.88, 0.92),
                13.0))
        if not rows:
            lines.append(("no script hooks ran yet",
                          (0.6, 0.65, 0.7, 0.9), 13.0))
        y = 14.0
        for text, color, size in lines:
            hud.text(text, w - 16.0, y, size=size, color=color, align="right")
            y += size + 5.0

    def _tracer(self, frame, event, arg):
        """The breakpoint tracer: line events only inside scripts that
        are running a hook, only for files with marks. Registered with
        ``sys.settrace`` while any breakpoint exists, and not at all
        otherwise — no marks, no overhead."""
        if event == "call":
            if self._running is None or self._breaking:
                return None
            if os.path.abspath(frame.f_code.co_filename) in self._break_files:
                return self._tracer
            return None
        if event == "line" and not self._breaking:
            key = (os.path.abspath(frame.f_code.co_filename), frame.f_lineno)
            if key in self._breaks:
                if key == self._skip_break:
                    self._skip_break = None  # resume got past it once
                else:
                    self._break_hit(frame, key)
        return self._tracer

    def _break_hit(self, frame, key):
        """Stops at a breakpoint: snapshot the line and the locals,
        then raise out of the script (caught in :meth:`call`)."""
        filename, lineno = key
        self._breaking = True
        info = {"file": filename, "line": lineno,
                "src": linecache.getline(filename, lineno).strip(),
                "locals": dict(frame.f_locals)}
        raise _Break(info)

    def _break_resume(self):
        """Continuing from a breakpoint: skip it once, so the re-run
        gets past its own line, and re-queue an aborted one-shot hook."""
        info, self._break_info = self._break_info, None
        if info is None:
            return
        self._skip_break = (info["file"], info["line"])
        retry = info.get("retry")
        if retry is not None:
            self._retry.append(retry)

    def _bp(self, file=None, line=None):
        """The console's breakpoints: ``bp()`` lists them as
        ``file:line``, ``bp("rules.py", 42)`` toggles one, and
        ``bp("clear")`` drops them all. Scripts can also mark lines
        with a ``# bp`` comment."""
        if file == "clear":
            self._breaks.clear()
            self._break_files.clear()
            self._skip_break = None
            self._update_tracing()
            return []
        if file is None:
            return sorted(f"{os.path.basename(f)}:{n}"
                         for f, n in self._breaks)
        if line is None:
            raise ValueError(
                "bp(file, line) — or bp() to list, bp('clear') to drop")
        want = os.path.basename(str(file))
        target = next((os.path.abspath(s.path)
                       for s in self.scripts.values()
                       if os.path.basename(s.path) == want), None)
        if target is None:
            raise ValueError(f"no script named {file!r} is loaded")
        key = (target, int(line))
        if key in self._breaks:
            self._breaks.discard(key)
        else:
            self._breaks.add(key)
        self._break_files = {f for f, _ in self._breaks}
        self._update_tracing()
        return self._bp()

    def _scan_breaks(self, script):
        """(Re)reads the script's ``# bp`` comment marks — called on
        load and on reload, so editing them takes effect."""
        abspath = os.path.abspath(script.path)
        self._breaks = {k for k in self._breaks if k[0] != abspath}
        try:
            with open(script.path, encoding="utf-8") as fh:
                for n, text in enumerate(fh, 1):
                    if "# bp" in text:
                        self._breaks.add((abspath, n))
        except OSError:
            pass
        self._break_files = {f for f, _ in self._breaks}
        self._update_tracing()

    def _update_tracing(self):
        sys.settrace(self._tracer if self._breaks else None)

    def _inspect_keys(self):
        """The runtime inspector's keys: ``F3`` opens it, pausing the
        world until ``F3`` resumes it with the game's own time scale
        restored; ``F10`` steps exactly one frame while it's open;
        ``,``/``.`` move the selection."""
        inp = self.ctx.input
        if self._inspect is None:
            if inp.just_pressed("f3"):
                self._inspect = {"prev": self.ctx.time.scale, "sel": 0,
                                 "step": False}
                self.ctx.time.scale = 0  # from the next frame
            return
        if inp.just_pressed("f3"):
            self._break_resume()
            self.ctx.time.scale = self._inspect["prev"]
            self._inspect = None
            return
        if self._inspect["step"]:
            # The stepped frame is running now: freeze the one after it.
            self.ctx.time.scale = 0
            self._inspect["step"] = False
        if inp.just_pressed("f10"):
            self._break_resume()
            self.ctx.time.scale = 1
            self._inspect["step"] = True
        if inp.just_pressed("comma"):
            self._inspect["sel"] = max(0, self._inspect["sel"] - 1)
        if inp.just_pressed("period"):
            self._inspect["sel"] += 1  # clamped when the panel draws

    def _draw_inspector(self):
        """The runtime inspector's panel: the frame's clock, the scene's
        entities with the selection, and the selected one's script,
        position, attributes and state."""
        if self._inspect is None:
            return
        hud = self.ctx.hud
        w, h = hud.size
        ents = sorted(self.entities.values(),
                      key=lambda e: (e.name or "", e.id))
        sel = min(self._inspect["sel"], max(0, len(ents) - 1))
        self._inspect["sel"] = sel
        pw = min(560.0, w - 16.0)
        hud.rect(pw / 2, h / 2, pw, h, (0.04, 0.05, 0.06, 0.90))
        y = 16.0

        def line(text, size=15.0, color=(0.85, 0.88, 0.91, 0.95)):
            nonlocal y
            hud.text(text, 16.0, y, size=size, color=color)
            y += size + 4.0

        t = self.ctx.time
        line("INSPECTOR — paused", size=20.0, color=(0.55, 0.85, 1.0, 1.0))
        line(f"frame {t.frame} · scale {t.scale:g} · {len(ents)} entities",
             size=14.0, color=(0.6, 0.65, 0.7, 0.95))
        y += 6.0
        if self._break_info is not None:
            b = self._break_info
            line(f"BREAK {os.path.basename(b['file'])}:{b['line']}  "
                 f"{b['src']}", size=15.0, color=(1.0, 0.62, 0.3, 1.0))
            for k, v in list(b["locals"].items())[:6]:
                line(f"    {k} = {_clip(v, 40)}", size=13.0,
                     color=(0.9, 0.78, 0.55, 0.95))
            if len(b["locals"]) > 6:
                line(f"    … {len(b['locals'])} locals", size=13.0,
                     color=(0.75, 0.68, 0.55, 0.9))
            line("F10 steps on · F3 resumes", size=13.0,
                 color=(0.7, 0.75, 0.8, 0.9))
            y += 6.0
        line(f"ENTITIES ({len(ents)})", size=13.0,
             color=(0.5, 0.7, 0.85, 0.9))
        room = max(3, int((h - 260.0) / 19.0))
        start = max(0, min(sel - room // 2, len(ents) - room))
        for i in range(start, min(len(ents), start + room)):
            chosen = i == sel
            line(f"{'▶' if chosen else ' '} {_clip(ents[i].name or 'entity', 44)}",
                 color=(1.0, 0.85, 0.35, 1.0) if chosen
                 else (0.68, 0.72, 0.76, 0.9))
        y += 8.0
        if ents:
            e = ents[sel]
            line(f"SELECTED {_clip(e.name or 'entity', 44)}", size=13.0,
                 color=(0.5, 0.7, 0.85, 0.9))
            try:
                script = getattr(e, "script", None)
                line(f"  script {os.path.basename(script) if script else '—'}",
                     size=14.0, color=(0.75, 0.78, 0.82, 0.95))
                pos = e.transform.position
                line(f"  pos ({pos[0]:.2f}, {pos[1]:.2f}, {pos[2]:.2f})",
                     size=14.0, color=(0.75, 0.78, 0.82, 0.95))
                attrs = dict(e.attributes)
                for key, value in list(attrs.items())[:4]:
                    line(f"  {key} = {_clip(value, 46)}", size=14.0)
                if len(attrs) > 4:
                    line(f"  … {len(attrs) - 4} more attributes", size=13.0,
                         color=(0.6, 0.65, 0.7, 0.9))
                state = dict(e.state)
                for key, value in list(state.items())[:3]:
                    line(f"  state.{key} = {_clip(value, 44)}", size=14.0)
                if len(state) > 3:
                    line(f"  … {len(state) - 3} more state keys", size=13.0,
                         color=(0.6, 0.65, 0.7, 0.9))
            except Exception:  # noqa: BLE001 - the panel must not break the frame
                line("  (details unavailable)", size=14.0,
                     color=(0.7, 0.6, 0.6, 0.95))
        else:
            line("  no entities", size=14.0, color=(0.6, 0.65, 0.7, 0.9))
        hud.text(",  .  select · F10 step one frame · F3 resume",
                 16.0, h - 44.0, size=14.0, color=(0.58, 0.64, 0.7, 0.9))

    def _draw_broken(self):
        """The in-game overlay for scripts paused by an error: the newest
        report with its failing source line, how many scripts are paused,
        and how to get them back — fix the file and save (the reload
        check picks it up), or press F5, which reloads at the start of
        the frame (see :meth:`frame`)."""
        if not self._broken:
            return
        hud = self.ctx.hud
        w, h = hud.size
        info = next(reversed(self._broken.values()))
        name = os.path.basename(info["file"])
        hud.rect(w / 2, h / 2, w, h, (0.05, 0.01, 0.01, 0.82))
        title = "SCRIPT ERROR"
        if len(self._broken) > 1:
            title += f" — {len(self._broken)} scripts paused"
        hud.text(title, 40, 36, size=26, color=(0.98, 0.45, 0.38, 1.0))
        hud.text(info["msg"], 40, 74, size=18, color=(0.95, 0.92, 0.88, 1.0))
        lines = info["traceback"].splitlines()
        room = max(4, int((h - 210) / 19))
        if len(lines) > room:
            # Keep the end: the failing frame, the error and the hint
            # live there; the head is the outer frames.
            lines = [lines[0], "…", *lines[-(room - 2):]]
        y = 112.0
        for line in lines:
            hud.text(line, 40, y, size=16, color=(0.86, 0.84, 0.80, 0.95))
            y += 19.0
        hud.text(f"fix {name} and save — it reloads itself · F5 reloads now",
                 40, h - 56, size=16, color=(0.96, 0.86, 0.45, 0.95))

    def _collect(self):
        self.ctx.ui._prepare_documents()
        writes = [w for w in (e._writes() for e in self.entities.values()) if w]
        writes, spawns = self._spawn_output(writes)
        gone = [e for e in self.entities.values() if e._despawn]
        for e in gone:
            del self.entities[e.id]
            if self._by_name.get(e.name) is e:
                del self._by_name[e.name]
            left = self._name_count.get(e.name, 1) - 1
            if left > 0:
                self._name_count[e.name] = left
            else:
                self._name_count.pop(e.name, None)
        if gone and self._subs:
            self._drop_orphans()
        self._persist()
        self.ctx.ui._draw_documents()
        self.ctx.ui._layer_items(self.ctx.hud._items)
        self.ctx.input.touch_controls._draw(self.ctx.hud)
        self._draw_cutscene()
        self.ctx.subtitles._frame(self.ctx.time.real_delta)
        self._draw_scale_toast()
        inp = self.ctx.input
        while isinstance(inp._src, _HeldInput):
            inp._src = inp._src._live
        self._draw_prof()
        self._draw_inspector()
        self._draw_console()
        self._draw_broken()
        out = FrameOutput(writes, self.ctx.audio._queue, self.ctx.hud._items,
                          self.ctx.input._lock_request, self.ctx.settings._take_apply(),
                          spawns, self.ctx.net._take_ops())
        self.ctx.audio._queue = []
        self.ctx.hud._items = []
        self.ctx.hud._clip = None
        self.ctx.input._lock_request = None
        self.ctx.ui._end()
        return out

    def stop(self):
        """Calls ``stop(entity, ctx)`` on every started entity, ends every
        timer and tween, and writes any unsaved save data and settings."""
        for e in list(self.entities.values()):
            if e.script and e.id in self.started:
                s = self.scripts.get(e.script)
                if s and s.module and not s.broken:
                    self.call(s, "stop", e)
        for t in self._timers:
            t.active = False
        self._timers = []
        self._persist()

    def _persist(self):
        """Writes changed save data and settings; a failure is logged
        (once per different error), not raised."""
        try:
            self.ctx.save._flush()
            self.ctx.settings._flush()
            self._save_error = None
        except OSError as exc:
            message = f"couldn't save to {self.save_dir}: {exc}"
            if message != self._save_error:
                self._save_error = message
                self.backend.log("warn", message)

    # --- scripts ----------------------------------------------------------

    def script(self, path):
        """The loaded script for ``path``, or None while it's broken."""
        s = self.scripts.get(path)
        if s is None:
            s = self.scripts[path] = Script(path, self.module_prefix)
            try:
                s.load()
            except BaseException as exc:  # noqa: BLE001 - user code
                s.broken = True
                s.mtime = _mtime(path)
                self._failed(exc, path, "import")
            else:
                self._check_hooks(s)
                self._scan_breaks(s)
        if s.broken or s.module is None:
            return None
        return s

    def reload_changed(self):
        """Reloads every script whose file changed on disk."""
        for s in self.scripts.values():
            m = _mtime(s.path)
            if m is not None and m != s.mtime:
                try:
                    s.load()
                    if self.replays is not None:
                        self.replays.reloaded = True
                    self.backend.log("info", f"Reloaded {os.path.basename(s.path)}")
                    self._check_hooks(s)
                    self._scan_breaks(s)
                    self._cancel_tasks(s)
                    reloaded = getattr(self.backend, "reloaded", None)
                    if reloaded is not None:
                        reloaded(s.path)
                    self._broken.pop(os.path.abspath(s.path), None)
                except BaseException as exc:  # noqa: BLE001 - user code
                    s.broken = True
                    s.mtime = m
                    self._failed(exc, s.path, "reload")

    def _check_hooks(self, script):
        """Warns about functions that look like misspelt hooks: nothing
        would call them, and nothing else would say so."""
        for name, hook in misspelled_hooks(script.module):
            self.backend.log(
                "warn",
                f"{os.path.basename(script.path)}: {name}() looks like a misspelling of "
                f"{hook}(), so nothing calls it. Oberon calls {hook}({HOOKS[hook]}).")

    def _spawn(self, script, fn_name, entity, args, coro):
        """Registers a hook's coroutine as a task to pump."""
        task = _Task(coro, script, entity, fn_name, args)
        self._tasks.append(task)
        if fn_name == "update":
            self._updates[(id(script), entity.id)] = task

    def _retire(self, task):
        if task.hook == "update":
            self._updates.pop((id(task.script), task.entity.id), None)

    def _cancel_tasks(self, script):
        """A reloaded script's tasks are dropped and their hooks re-run
        from their first line with the new code (an async ``update``
        starts again by itself on the next frame)."""
        keep = []
        for task in self._tasks:
            if task.script is script:
                task.active = False
                self._retire(task)
                if (task.hook != "update"
                        and self.entities.get(task.entity.id) is task.entity):
                    self._retry.append(
                        (script, task.hook, task.entity, task.args))
            else:
                keep.append(task)
        self._tasks = keep

    def _task_error(self, task, exc):
        """A task's failure pauses its script, like a hook's."""
        task.active = False
        self._retire(task)
        script = task.script
        script.broken = True
        self._failed(exc, script.path, f"{task.hook}({task.entity.name})")

    def _tick_tasks(self, dt):
        """Advances every coroutine task: the ones made during this
        frame start next frame, a broken script's tasks wait with it,
        and each sleeps in its entity's own seconds (like the timers)."""
        if self._break_info is not None:
            return  # paused at a breakpoint: tasks wait too
        dt = max(0.0, float(dt))
        for task in list(self._tasks):
            if not task.active:
                continue
            script = task.script
            if script.broken or script.module is None:
                continue  # paused with its script until the file's fixed
            entity = task.entity
            if self.entities.get(entity.id) is not entity:
                task.active = False  # gone with its entity
                self._retire(task)
                continue
            outer = self._running
            self._running = (script, entity)
            try:
                if task.until is not None and task.until():
                    task.snooze = 0.0  # it said so: wake this frame
            except BaseException as exc:  # noqa: BLE001 - user code
                self._running = outer
                self._task_error(task, exc)
                continue
            self._running = outer
            task.snooze -= max(0.0, self._delta_for(entity))
            sends = 0
            while task.active and task.snooze <= 0.0 and sends < 64:
                sends += 1
                self._running = (script, entity)
                try:
                    value = task.coro.send(None)
                except StopIteration:
                    task.active = False
                    self._retire(task)
                except _Break as b:
                    task.active = False
                    self._retire(task)
                    self._break_pause(b.info, script, task.hook, entity,
                                      task.args)
                except BaseException as exc:  # noqa: BLE001 - user code
                    self._task_error(task, exc)
                finally:
                    self._running = outer
                if not task.active or self._break_info is not None:
                    break
                task.until = None
                if isinstance(value, _Suspend):
                    task.snooze = value.seconds
                    task.until = value.until
                    if task.snooze <= 0.0:
                        break  # wait(0): again next frame
                elif value is None:
                    break  # a poll (await tween / animation): next frame
                else:
                    self._task_error(task, TypeError(
                        f"{task.hook}() yielded {value!r}; a task suspends "
                        "only with await ctx.wait(...), await tween or "
                        "await entity.animation.play(...)"))
                    break
            if self._break_info is not None:
                break
        dead = [t for t in self._tasks if not t.active]
        if dead:
            for t in dead:
                self._retire(t)
            self._tasks = [t for t in self._tasks if t.active]

    def _break_pause(self, info, script, fn_name, entity, args):
        """Pauses the world at a breakpoint hit, with the inspector's
        banner and the hook to re-run when the game resumes."""
        self._breaking = False
        # Raising from the tracer makes CPython drop tracing; put it
        # back so the next frame can hit again.
        self._update_tracing()
        info["script"] = str(script.path)
        info["hook"] = fn_name
        info["entity"] = getattr(entity, "name", "") or ""
        info["retry"] = (None if fn_name == "update"
                         else (script, fn_name, entity, args))
        self._break_info = info
        if self._inspect is None:
            self._inspect = {"prev": self.ctx.time.scale, "sel": 0,
                             "step": False}
            self.ctx.time.scale = 0  # from the next frame

    def call(self, script, fn_name, entity, *args):
        if self._break_info is not None:
            # Paused at a breakpoint: updates wait (they run every frame
            # anyway); a one-shot hook runs when the game resumes.
            if fn_name != "update":
                self._retry.append((script, fn_name, entity, args))
            return
        if fn_name == "update" and (id(script), entity.id) in self._updates:
            return  # its async update is already running as a task
        fn = getattr(script.module, fn_name, None)
        if fn is None:
            return
        prof = self._prof
        t0 = time.perf_counter() if prof is not None else 0.0
        outer = self._running
        self._running = (script, entity)
        try:
            result = fn(entity, self.ctx, *args)
            if inspect.iscoroutine(result):
                self._spawn(script, fn_name, entity, args, result)
        except _Break as b:  # a breakpoint: pause the world, not the script
            self._break_pause(b.info, script, fn_name, entity, args)
        except BaseException as exc:  # noqa: BLE001 - user code
            # One report, then the script pauses until its file changes.
            script.broken = True
            self._failed(exc, script.path, f"{fn_name}({entity.name})")
        finally:
            self._running = outer
            if prof is not None:
                key = str(script.path)
                prof["frame"][key] = (prof["frame"].get(key, 0.0)
                                     + time.perf_counter() - t0)
                prof["calls"][key] = prof["calls"].get(key, 0) + 1

    def _failed(self, exc, path, during):
        if isinstance(exc, (KeyboardInterrupt, SystemExit)):
            raise exc
        info = self.describe(exc, path, during)
        if self.on_error == "raise":
            # run_scene: the error goes on up, with what `oberon run` and
            # run_report show (script_error) and the hint in its notes.
            try:
                exc.automata_error = info  # type: ignore[attr-defined]
            except AttributeError:
                pass
            if info.get("hint") and hasattr(exc, "add_note"):
                exc.add_note(f"hint: {info['hint']}")
            raise exc
        self.backend.error(info)
        key = os.path.abspath(info["file"])
        self._broken.pop(key, None)  # a file's newest report goes last
        self._broken[key] = info

    def _internal(self, filename):
        """A frame of the runner's, not the script's: this module, the
        engine's package, Python's import machinery."""
        if filename.startswith("<frozen "):
            return True
        path = os.path.abspath(filename)
        return path in self.internal or (_PACKAGE is not None and path.startswith(_PACKAGE))

    def describe(self, exc, path, during):
        """A script error as ``{msg, file, line, traceback, hint}``, with the
        runner's own frames left out of the traceback, paths relative to
        the project and, when there's one, a hint in plain words."""
        tb = traceback.extract_tb(exc.__traceback__)
        line = None
        for frame in tb:
            if os.path.abspath(frame.filename) == os.path.abspath(path):
                line = frame.lineno
        if isinstance(exc, SyntaxError) and exc.lineno:
            line = exc.lineno
        folder = os.path.dirname(os.path.abspath(path))
        # Paths from the project, else from where it runs, else the script's folder.
        roots = (project_root(folder), os.path.abspath(os.getcwd()), folder)
        user = [f for f in tb if not self._internal(f.filename)]
        for f in user:
            f.filename = _relative(f.filename, roots)
        names = ()
        t = exc.__traceback__
        while t is not None:  # the failing user frame's names, for NameError
            if not self._internal(t.tb_frame.f_code.co_filename):
                names = (*t.tb_frame.f_globals, *t.tb_frame.f_locals)
            t = t.tb_next
        try:
            hint = explain(exc, user[-1].line if user else None, names)
        except Exception:  # noqa: BLE001 - a hint must never hide the error
            hint = None
        text = "Traceback (most recent call last):\n" if user else ""
        text += "".join(traceback.format_list(user))
        if isinstance(exc, SyntaxError) and exc.filename:
            exc.filename = _relative(exc.filename, roots)
        text += _error_text(exc)
        if hint and hint in text:  # the message says it already
            hint = None
        if hint:
            text += f"\nhint: {hint}"
        message = _error_text(exc).splitlines()[-1]
        return {
            "msg": f"{os.path.basename(path)}: {message} (in {during})",
            "file": path,
            "line": line or 0,
            "traceback": text.rstrip(),
            "hint": hint,
            "during": during,
        }
