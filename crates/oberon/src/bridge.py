"""Oberon's Play-mode script runner.

Oberon starts this file with the project's Python interpreter and talks to it
over stdin/stdout, one JSON object per line. Every frame Oberon sends the
scene state (transforms, character velocities, attributes, input); this
runner calls each behaviour script's `start(entity, ctx)` once and
`update(entity, ctx)` every frame, and replies with what the scripts changed.

The script-facing API (`entity`, `ctx`, loading, hot reload, errors) is
`_automata_script_api.py` next to this file: the same module `run_scene`
uses (`automata/script_api.py`), so scripts behave the same in the editor
and in the game. This file is only the driver: the JSON protocol, the
Console, and ray casts against the collider shapes Oberon sends. Shape
casts, overlaps and point tests ask Oberon mid-frame (an ``op: query``
line, answered at once on stdin from the frame's colliders).

It is pure standard-library Python on purpose: the editor works with any
`python3`, whether or not the `automata` package is installed.
"""

import json
import math
import os
import sys
import time

import _automata_script_api as api

PROTOCOL = 1

_out = sys.stdout


def send(msg):
    _out.write(json.dumps(msg, separators=(",", ":")) + "\n")
    _out.flush()


# Lines that came in while a query waited for its answer (a "stop"), for
# the main loop.
_pending = []


def read_line():
    """The next message line from Oberon ("" at the end)."""
    if _pending:
        return _pending.pop(0)
    return sys.stdin.readline()


def ask(query):
    """Asks Oberon a physics question in the middle of a frame and waits
    for the answer: its bridge thread answers at once from the frame's
    colliders (Rapier's own shapes, so Play agrees with the game)."""
    send({"op": "query", **query})
    while True:
        line = sys.stdin.readline()
        if not line:
            return None
        try:
            msg = json.loads(line)
        except ValueError:
            continue
        if msg.get("op") == "answer":
            return msg.get("a")
        _pending.append(line)


class _ConsoleStream:
    """Redirects print() to Oberon's Console."""

    def __init__(self, level):
        self.level = level
        self.buf = ""

    def write(self, text):
        self.buf += text
        while "\n" in self.buf:
            line, self.buf = self.buf.split("\n", 1)
            send({"op": "log", "level": self.level, "msg": line})
        return len(text)

    def flush(self):
        if self.buf:
            send({"op": "log", "level": self.level, "msg": self.buf})
            self.buf = ""


# --------------------------------------------------------------------------
# Ray casts against the collider shapes Oberon sends each frame
# --------------------------------------------------------------------------


def _qrot(q, v):
    """Rotates v by the unit quaternion q = (x, y, z, w)."""
    x, y, z, w = q
    vx, vy, vz = v
    # t = 2 * cross(q.xyz, v); v' = v + w*t + cross(q.xyz, t)
    tx = 2.0 * (y * vz - z * vy)
    ty = 2.0 * (z * vx - x * vz)
    tz = 2.0 * (x * vy - y * vx)
    return (
        vx + w * tx + (y * tz - z * ty),
        vy + w * ty + (z * tx - x * tz),
        vz + w * tz + (x * ty - y * tx),
    )


def _qinv(q):
    return (-q[0], -q[1], -q[2], q[3])


def _ray_box(o, d, h):
    """Slab test in box space; returns (t, normal) or None."""
    tmin, tmax = -math.inf, math.inf
    n_enter = None
    for i in range(3):
        if abs(d[i]) < 1e-12:
            if o[i] < -h[i] or o[i] > h[i]:
                return None
            continue
        t1 = (-h[i] - o[i]) / d[i]
        t2 = (h[i] - o[i]) / d[i]
        sign = -1.0
        if t1 > t2:
            t1, t2 = t2, t1
            sign = 1.0
        if t1 > tmin:
            tmin = t1
            n_enter = tuple(sign if j == i else 0.0 for j in range(3))
        tmax = min(tmax, t2)
        if tmin > tmax:
            return None
    if tmax < 0:
        return None
    if tmin < 0:  # inside: report a hit at the origin
        return 0.0, tuple(-x for x in d)
    return tmin, n_enter or (0.0, 1.0, 0.0)


def _ray_sphere(o, d, c, r):
    m = (o[0] - c[0], o[1] - c[1], o[2] - c[2])
    b = m[0] * d[0] + m[1] * d[1] + m[2] * d[2]
    cc = m[0] * m[0] + m[1] * m[1] + m[2] * m[2] - r * r
    if cc > 0 and b > 0:
        return None
    disc = b * b - cc
    if disc < 0:
        return None
    t = max(0.0, -b - math.sqrt(disc))
    p = (o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t)
    n = ((p[0] - c[0]) / r, (p[1] - c[1]) / r, (p[2] - c[2]) / r) if r > 0 else (0.0, 1.0, 0.0)
    return t, n


def _ray_capsule(o, d, hh, r):
    """Capsule along local Y: the closest of its cylinder and end spheres."""
    best = None
    a = d[0] * d[0] + d[2] * d[2]
    if a > 1e-12:
        b = o[0] * d[0] + o[2] * d[2]
        c = o[0] * o[0] + o[2] * o[2] - r * r
        disc = b * b - a * c
        if disc >= 0:
            t = (-b - math.sqrt(disc)) / a
            y = o[1] + d[1] * t
            if t >= 0 and -hh <= y <= hh:
                p = (o[0] + d[0] * t, o[2] + d[2] * t)
                best = (t, (p[0] / r, 0.0, p[1] / r))
    for cy in (-hh, hh):
        hit = _ray_sphere(o, d, (0.0, cy, 0.0), r)
        if hit and (best is None or hit[0] < best[0]):
            best = hit
    return best


class Mesh:
    """Collision triangles in a collider's local space, plus their bounds.

    A terrain comes as a ``grid`` of ``(columns, rows)`` vertices laid out
    row by row (rows along Z), without triangles: rays walk its cells."""

    def __init__(self, flat_vertices, flat_indices, grid=None):
        self.grid = tuple(grid) if grid else None
        v = flat_vertices
        self.vertices = [(v[i], v[i + 1], v[i + 2]) for i in range(0, len(v) - 2, 3)]
        n = len(self.vertices)
        self.triangles = [
            tuple(flat_indices[i : i + 3])
            for i in range(0, len(flat_indices) - 2, 3)
            if all(0 <= j < n for j in flat_indices[i : i + 3])
        ]
        if self.vertices:
            lo = [min(p[k] for p in self.vertices) for k in range(3)]
            hi = [max(p[k] for p in self.vertices) for k in range(3)]
        else:
            lo = hi = [0.0, 0.0, 0.0]
        self.center = tuple((a + b) * 0.5 for a, b in zip(lo, hi))
        self.half = tuple((b - a) * 0.5 + 1e-4 for a, b in zip(lo, hi))


def _ray_tri(o, d, a, b, cc, limit):
    """Ray against one triangle (both faces), nearer than ``limit``:
    ``(t, normal facing the ray)`` or None. Moller-Trumbore."""
    e1 = (b[0] - a[0], b[1] - a[1], b[2] - a[2])
    e2 = (cc[0] - a[0], cc[1] - a[1], cc[2] - a[2])
    p = (d[1] * e2[2] - d[2] * e2[1], d[2] * e2[0] - d[0] * e2[2], d[0] * e2[1] - d[1] * e2[0])
    det = e1[0] * p[0] + e1[1] * p[1] + e1[2] * p[2]
    if abs(det) < 1e-12:
        return None
    inv = 1.0 / det
    s = (o[0] - a[0], o[1] - a[1], o[2] - a[2])
    u = (s[0] * p[0] + s[1] * p[1] + s[2] * p[2]) * inv
    if u < 0.0 or u > 1.0:
        return None
    q = (s[1] * e1[2] - s[2] * e1[1], s[2] * e1[0] - s[0] * e1[2], s[0] * e1[1] - s[1] * e1[0])
    v = (d[0] * q[0] + d[1] * q[1] + d[2] * q[2]) * inv
    if v < 0.0 or u + v > 1.0:
        return None
    t = (e2[0] * q[0] + e2[1] * q[1] + e2[2] * q[2]) * inv
    if t < 0.0 or (limit is not None and t >= limit):
        return None
    n = (e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0])
    length = math.sqrt(n[0] * n[0] + n[1] * n[1] + n[2] * n[2]) or 1.0
    n = (n[0] / length, n[1] / length, n[2] / length)
    if n[0] * d[0] + n[1] * d[1] + n[2] * d[2] > 0:
        n = (-n[0], -n[1], -n[2])
    return t, n


def _ray_grid(o, d, mesh):
    """A terrain grid: walk the cells under the ray (2D DDA over X/Z) and
    test each one's two triangles, nearest cell first."""
    cols, rows = mesh.grid
    verts = mesh.vertices
    if cols < 2 or rows < 2 or len(verts) < cols * rows:
        return None
    x0, z0 = verts[0][0], verts[0][2]
    dx = (verts[cols - 1][0] - x0) / (cols - 1)
    dz = (verts[(rows - 1) * cols][2] - z0) / (rows - 1)
    if dx <= 0 or dz <= 0:
        return None
    # Where the ray is inside the grid's bounds.
    c, h = mesh.center, mesh.half
    t0, t1 = 0.0, math.inf
    for k in range(3):
        if abs(d[k]) < 1e-12:
            if abs(o[k] - c[k]) > h[k]:
                return None
            continue
        a = (c[k] - h[k] - o[k]) / d[k]
        b = (c[k] + h[k] - o[k]) / d[k]
        if a > b:
            a, b = b, a
        t0, t1 = max(t0, a), min(t1, b)
        if t0 > t1:
            return None
    px, pz = o[0] + d[0] * t0, o[2] + d[2] * t0
    ix = min(max(int((px - x0) / dx), 0), cols - 2)
    iz = min(max(int((pz - z0) / dz), 0), rows - 2)
    step_x = 1 if d[0] > 0 else -1
    step_z = 1 if d[2] > 0 else -1
    if abs(d[0]) > 1e-12:
        edge = x0 + (ix + (1 if step_x > 0 else 0)) * dx
        next_x, delta_x = (edge - o[0]) / d[0], dx / abs(d[0])
    else:
        next_x = delta_x = math.inf
    if abs(d[2]) > 1e-12:
        edge = z0 + (iz + (1 if step_z > 0 else 0)) * dz
        next_z, delta_z = (edge - o[2]) / d[2], dz / abs(d[2])
    else:
        next_z = delta_z = math.inf
    while 0 <= ix < cols - 1 and 0 <= iz < rows - 1:
        p00 = verts[iz * cols + ix]
        p10 = verts[iz * cols + ix + 1]
        p01 = verts[(iz + 1) * cols + ix]
        p11 = verts[(iz + 1) * cols + ix + 1]
        best = _ray_tri(o, d, p00, p01, p11, None)
        other = _ray_tri(o, d, p00, p11, p10, best[0] if best else None)
        if other:
            best = other
        if best:
            return best
        if min(next_x, next_z) > t1:
            return None
        if next_x < next_z:
            ix += step_x
            next_x += delta_x
        else:
            iz += step_z
            next_z += delta_z
    return None


def _ray_mesh(o, d, mesh):
    """Closest triangle hit (both faces) in mesh space: (t, normal) or None."""
    if mesh is None:
        return None
    if mesh.grid:
        return _ray_grid(o, d, mesh)
    c = mesh.center
    if _ray_box((o[0] - c[0], o[1] - c[1], o[2] - c[2]), d, mesh.half) is None:
        return None
    best = None
    verts = mesh.vertices
    for i, j, k in mesh.triangles:
        hit = _ray_tri(o, d, verts[i], verts[j], verts[k], best[0] if best else None)
        if hit:
            best = hit
    return best


def _hit_shape(s, o, d, meshes):
    """Ray ``o + t·d`` (unit ``d``) against one shape: ``(t, normal)`` or None."""
    kind = s[1]
    c = (s[2], s[3], s[4])
    if kind == "ball":
        return _ray_sphere(o, d, c, s[5])
    q = (s[5], s[6], s[7], s[8])
    qi = _qinv(q)
    lo = _qrot(qi, (o[0] - c[0], o[1] - c[1], o[2] - c[2]))
    ld = _qrot(qi, d)
    if kind == "box":
        hit = _ray_box(lo, ld, (s[9], s[10], s[11]))
    elif kind == "mesh":
        hit = _ray_mesh(lo, ld, (meshes or {}).get(s[9]))
    else:
        hit = _ray_capsule(lo, ld, s[9], s[10])
    if hit:
        hit = (hit[0], _qrot(q, hit[1]))
    return hit


def _bound(s, meshes):
    """A sphere radius around a shape's centre that contains all of it."""
    kind = s[1]
    if kind == "ball":
        return s[5]
    if kind == "box":
        return math.sqrt(s[9] * s[9] + s[10] * s[10] + s[11] * s[11])
    if kind == "capsule":
        return s[9] + s[10]
    mesh = (meshes or {}).get(s[9])
    if mesh is None:
        return 0.0
    return math.sqrt(sum(v * v for v in mesh.center)) + math.sqrt(sum(v * v for v in mesh.half))


class ShapeIndex:
    """The frame's colliders, bucketed in a uniform grid so a ray only tests
    the shapes it passes near (scenes with thousands of colliders cast
    thousands of rays a frame). Small scenes skip the grid."""

    GRID_FROM = 32

    def __init__(self, shapes, meshes=None):
        self.shapes = shapes
        self.meshes = meshes
        self.bounds = [_bound(s, meshes) for s in shapes]
        self.cells = None
        self.big = []
        if len(shapes) < self.GRID_FROM:
            return
        radii = sorted(self.bounds)
        self.cell = max(0.5, 2.0 * radii[len(radii) // 2])
        inv = 1.0 / self.cell
        cells = {}
        for i, s in enumerate(shapes):
            r = self.bounds[i]
            if r > 4.0 * self.cell:
                self.big.append(i)
                continue
            lo = [math.floor((s[2 + k] - r) * inv) for k in range(3)]
            hi = [math.floor((s[2 + k] + r) * inv) for k in range(3)]
            for x in range(lo[0], hi[0] + 1):
                for y in range(lo[1], hi[1] + 1):
                    for z in range(lo[2], hi[2] + 1):
                        cells.setdefault((x, y, z), []).append(i)
        self.cells = cells

    def _test(self, i, o, d, max_distance, ignore_id, best, skip=None):
        s = self.shapes[i]
        if ignore_id is not None and s[0] == ignore_id:
            return best
        if skip is not None and s[0] in skip:
            return best
        # Cheap reject: the ray misses the shape's bounding sphere.
        r = self.bounds[i]
        cx, cy, cz = s[2] - o[0], s[3] - o[1], s[4] - o[2]
        along = cx * d[0] + cy * d[1] + cz * d[2]
        limit = max_distance if best is None else best[3]
        if along + r < 0.0 or along - r > limit:
            return best
        if cx * cx + cy * cy + cz * cz - along * along > r * r + 1e-6:
            return best
        hit = _hit_shape(s, o, d, self.meshes)
        if hit is None or hit[0] > limit:
            return best
        t, n = hit
        return (s[0], (o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t), n, t)

    def raycast(self, o, d, max_distance, ignore_id=None, skip=None):
        """The closest hit along a unit-direction ray: ``(id, point, normal, t)``.
        Shapes whose id is in ``skip`` (a set) aren't hit."""
        best = None
        if self.cells is None:
            for i in range(len(self.shapes)):
                best = self._test(i, o, d, max_distance, ignore_id, best, skip)
            return best
        for i in self.big:
            best = self._test(i, o, d, max_distance, ignore_id, best, skip)
        # Walk the grid cells along the ray (Amanatides & Woo), nearest first;
        # stop once a hit is closer than the next cell.
        size = self.cell
        cell = [math.floor(o[k] / size) for k in range(3)]
        step = [0, 0, 0]
        t_max = [math.inf] * 3
        t_delta = [math.inf] * 3
        for k in range(3):
            if d[k] > 1e-12:
                step[k] = 1
                t_max[k] = ((cell[k] + 1) * size - o[k]) / d[k]
                t_delta[k] = size / d[k]
            elif d[k] < -1e-12:
                step[k] = -1
                t_max[k] = (cell[k] * size - o[k]) / d[k]
                t_delta[k] = -size / d[k]
        seen = set()
        t = 0.0
        while t <= max_distance:
            for i in self.cells.get((cell[0], cell[1], cell[2]), ()):
                if i not in seen:
                    seen.add(i)
                    best = self._test(i, o, d, max_distance, ignore_id, best, skip)
            k = 0 if t_max[0] <= t_max[1] and t_max[0] <= t_max[2] else (1 if t_max[1] <= t_max[2] else 2)
            t = t_max[k]
            if best is not None and best[3] <= t:
                break
            cell[k] += step[k]
            t_max[k] += t_delta[k]
        return best


def raycast_shapes(
    shapes, origin, direction, max_distance, ignore_id=None, meshes=None, index=None, skip=None
):
    """The closest hit among collider shapes: ``(id, point, normal, t)``.

    Shapes are ``[id, "box", cx, cy, cz, qx, qy, qz, qw, hx, hy, hz]``,
    ``[id, "ball", cx, cy, cz, r]``,
    ``[id, "capsule", cx, cy, cz, qx, qy, qz, qw, half_height, r]`` or
    ``[id, "mesh", cx, cy, cz, qx, qy, qz, qw, key]``, where ``key`` names
    a :class:`Mesh` in ``meshes``. Pass a :class:`ShapeIndex` of the same
    shapes to reuse it across rays.
    """
    o = tuple(float(v) for v in origin)[:3]
    d = tuple(float(v) for v in direction)[:3]
    length = math.sqrt(d[0] * d[0] + d[1] * d[1] + d[2] * d[2])
    if length < 1e-9:
        return None
    d = (d[0] / length, d[1] / length, d[2] / length)
    if index is None:
        index = ShapeIndex(shapes, meshes)
    return index.raycast(o, d, float(max_distance), ignore_id, skip)


# --------------------------------------------------------------------------
# Driver
# --------------------------------------------------------------------------


def water_surface_height(p, x, z):
    """The height of a packed water surface (``WaterSurface::pack``) at
    world ``(x, z)``, or None off its rectangle. Mirrors the Rust sampler."""
    if x < p[10] or z < p[11] or x > p[12] or z > p[13]:
        return None
    level = p[8]
    if abs(p[0] * x + p[1] * level + p[2] * z + p[3]) > 0.5:
        return None
    if abs(p[4] * x + p[5] * level + p[6] * z + p[7]) > 0.5:
        return None
    if p[9] == level:
        return level

    def waves(x, z):
        ox = oz = h = 0.0
        for i in range(14, len(p), 6):
            kx, kz, phase, k, amp, qamp = p[i : i + 6]
            if amp == 0.0:
                continue
            theta = kx * x + kz * z - phase
            c = math.cos(theta) * qamp / k
            ox += kx * c
            oz += kz * c
            h += amp * math.sin(theta)
        return ox, oz, h

    ox, oz, _ = waves(x, z)
    return level + waves(x - ox, z - oz)[2]


class BridgeBackend(api.Backend):
    """Answers the shared API's questions from the current frame message."""

    def __init__(self):
        self.shapes = []
        self.meshes = {}
        self.playing = set()
        self.index = None
        self.water = []
        self.splashes = []  # sent back with the frame's reply
        self.bursts = []
        self.emits = []
        self.gfx = None  # Play's graphics preset ("high"), from each frame
        self.spawned = []  # what became of the last reply's spawns
        self.net = None  # the network session's news ({"state", "events"}), from Oberon
        self.layer_names = []  # the scene's collision layers, Default first (or none)
        self.layer_of = {}  # entity id -> layer bit, for colliders not on Default
        self.skips = {}  # layer mask -> the shape ids a ray on those layers skips
        self.debug_change = None  # ctx.physics.debug set this frame, for Oberon
        # Physics determinism (H3a): the step number and fingerprint as the
        # frame starts, and snapshot requests sent back in the reply. Play
        # keeps the saved worlds; scripts hold token numbers.
        self.phys_step = 0
        self.phys_hash = "0" * 16
        self.snap_next = 1
        self.snap_steps = {}  # token -> the step it holds (None until taken)
        self.snap_take = []
        self.snap_restore = None
        self.snap_forget = []

    def networking(self):
        return True  # Oberon runs the session; requests go back in the reply

    def take_net(self):
        news, self.net = self.net, None
        if not news:
            return None
        return news.get("state"), news.get("events", [])

    def take_spawned(self):
        done, self.spawned = self.spawned, []
        return [(r[0], r[1], r[2] if len(r) > 2 else None) for r in done]

    def set_shapes(self, shapes):
        self.shapes = shapes
        self.index = None  # rebuilt by the frame's first ray cast
        self.skips = {}

    def set_layers(self, names, col_layers):
        self.layer_names = list(names or [])
        self.layer_of = {i: bit for i, bit in col_layers or []}
        self.skips = {}

    def _layer_skip(self, layers):
        """The shape ids a ray limited to ``layers`` (names) passes."""
        names = self.layer_names or ["Default"]
        mask = 0
        for name in layers:
            name = str(name).strip()
            if name == "" or name.lower() == "default":
                mask |= 1
            elif name in names:
                mask |= 1 << names.index(name)
        skip = self.skips.get(mask)
        if skip is None:
            skip = {s[0] for s in self.shapes if not self.layer_of.get(s[0], 1) & mask}
            self.skips[mask] = skip
        return skip

    def cast_shape(self, kind, half, rotation, origin, direction, max_distance, ignore_id,
                   layers=None):
        a = ask({"q": "cast", "shape": kind, "size": list(half), "rot": list(rotation),
                 "at": list(origin), "dir": list(direction), "max": max_distance,
                 "ignore": ignore_id, "layers": layers})
        if not a:
            return None
        sid, point, normal, distance = a
        return sid, tuple(point), tuple(normal), distance

    def overlap(self, kind, half, rotation, center, ignore_id, layers=None):
        return ask({"q": "overlap", "shape": kind, "size": list(half), "rot": list(rotation),
                    "at": list(center), "ignore": ignore_id, "layers": layers}) or []

    def point(self, point, ignore_id, layers=None):
        return ask({"q": "point", "at": list(point), "ignore": ignore_id,
                    "layers": layers}) or []

    def physics_step(self):
        return self.phys_step

    def physics_hash(self):
        return self.phys_hash

    def physics_snapshot(self):
        token = self.snap_next
        self.snap_next += 1
        self.snap_steps[token] = None
        self.snap_take.append(token)
        return token

    def physics_snapshot_step(self, token):
        return self.snap_steps.get(token)

    def physics_restore(self, token):
        if token not in self.snap_steps:
            raise ValueError("that snapshot is from another Play session")
        self.snap_restore = token

    def physics_forget(self, token):
        if self.snap_steps.pop(token, 0) != 0:
            self.snap_forget.append(token)

    def take_snapshot_ops(self):
        """The reply's ``"snap"`` record (or None): snapshots to take,
        then the one to restore, then tokens Play may drop."""
        if not (self.snap_take or self.snap_forget or self.snap_restore is not None):
            return None
        ops = {}
        if self.snap_take:
            ops["take"] = self.snap_take
        if self.snap_restore is not None:
            ops["restore"] = self.snap_restore
        if self.snap_forget:
            ops["forget"] = self.snap_forget
        self.snap_take, self.snap_restore, self.snap_forget = [], None, []
        return ops

    def set_physics_debug(self, on):
        on = bool(on)
        if on != self.physics_debug():
            self.debug_change = on
        self._physics_debug = on

    def raycast(self, origin, direction, max_distance, ignore_id, layers=None):
        if self.index is None:
            self.index = ShapeIndex(self.shapes, self.meshes)
        skip = None if layers is None else self._layer_skip(layers)
        return raycast_shapes(
            self.shapes, origin, direction, max_distance, ignore_id, self.meshes, self.index,
            skip,
        )

    def source_playing(self, entity):
        return entity.id in self.playing

    def graphics(self):
        return self.gfx

    def water_height(self, x, z):
        for surface in self.water:
            h = water_surface_height(surface, x, z)
            if h is not None:
                return h
        return None

    def splash(self, position, strength):
        self.splashes.append([*position, strength])

    def burst(self, preset, fields, position, direction, count):
        self.bursts.append(
            {"e": preset, "f": fields, "p": list(position),
             "d": None if direction is None else list(direction), "n": count}
        )

    def burst_emitter(self, entity_id, count):
        self.emits.append([entity_id, count])

    def log(self, level, message):
        send({"op": "log", "level": level, "msg": message})

    def error(self, report):
        send({"op": "error", **report})

    def reloaded(self, path):
        send({"op": "reloaded", "file": path})


class Runner:
    """Turns frame messages into script calls, and the results into replies."""

    def __init__(self):
        self.backend = BridgeBackend()
        self.keys = api.KeySource()
        self.host = api.ScriptHost(
            self.backend,
            self.keys,
            on_error="report",
            hot_reload=True,
            module_prefix="oberon_script_",
            internal_files=[__file__],
            # This file lives in the project's .oberon/: saves go next to it,
            # in .oberon/save, where run_scene keeps them too.
            save_dir=os.environ.get("AUTOMATA_SAVE_DIR")
            or os.path.join(os.path.dirname(os.path.abspath(__file__)), "save"),
        )
        # build.ron's touch controls, which Oberon passes in.
        touch = os.environ.get("OBERON_TOUCH_CONTROLS")
        if touch:
            try:
                self.host.ctx.input.touch_controls.set(**json.loads(touch))
            except (ValueError, TypeError) as exc:
                self.backend.log("warn", f"build.ron touch_controls: {exc}")

    @property
    def ctx(self):
        return self.host.ctx

    @property
    def entities(self):
        return self.host.entities

    def frame(self, msg):
        mouse = msg.get("mouse") or {}
        self.keys.update(
            msg.get("keys", []),
            mouse.get("buttons", []),
            mouse.get("delta", (0.0, 0.0)),
            mouse.get("locked", False),
            mouse.get("pos"),
            msg.get("pads", []),
        )
        # Mesh geometry arrives once per session, keyed for "mesh" shapes.
        for key, verts, indices, *grid in msg.get("meshes", []):
            self.backend.meshes[key] = Mesh(verts, indices, grid[0] if grid else None)
        self.backend.set_shapes(msg.get("cols", []))
        self.backend.set_layers(msg.get("layers", []), msg.get("col_layers", []))
        # The navigation mesh arrives when it changes (null: none).
        if "navmesh" in msg:
            nav = msg["navmesh"]
            self.backend.nav_graph = None if nav is None else api.NavGraph(nav)
        self.backend.playing = set(msg.get("playing", []))
        # What became of the last reply's spawns: [stand-in id, id or null, error].
        self.backend.spawned = msg.get("spawned", [])
        self.backend.net = msg.get("net")
        self.backend.water = msg.get("water", [])
        self.backend.gfx = msg.get("gfx")
        # [step, "hash"] as the frame starts, and the steps the last reply's
        # snapshots were taken at.
        phys = msg.get("phys")
        if phys:
            self.backend.phys_step, self.backend.phys_hash = int(phys[0]), str(phys[1])
        for token, step in msg.get("snaps", []):
            if token in self.backend.snap_steps:
                self.backend.snap_steps[token] = step
        started = time.perf_counter()
        out = self.host.frame(
            msg.get("entities", []),
            delta=msg.get("dt", 0.0),
            elapsed=msg.get("time", 0.0),
            frame=msg.get("frame", 0),
            screen=msg.get("screen"),
        )
        sys.stdout.flush()
        reply = {
            "op": "frame",
            "frame": self.host.ctx.time.frame,
            "writes": out.writes,
            # Time spent in scripts (ms), for profiling the frame.
            "ms": round((time.perf_counter() - started) * 1000.0, 3),
        }
        if out.spawns:
            reply["spawns"] = out.spawns
        if out.net:
            reply["net"] = out.net
        if out.sounds:
            reply["sounds"] = out.sounds
        if out.hud:
            reply["hud"] = out.hud
        if out.lock is not None:
            reply["lock"] = out.lock
        if out.settings:
            reply["settings"] = out.settings
        if self.backend.splashes:
            reply["splashes"] = self.backend.splashes
            self.backend.splashes = []
        if self.backend.bursts:
            reply["bursts"] = self.backend.bursts
            self.backend.bursts = []
        if self.backend.emits:
            reply["emits"] = self.backend.emits
            self.backend.emits = []
        if self.backend.debug_change is not None:
            reply["physics_debug"] = self.backend.debug_change
            self.backend.debug_change = None
        snap = self.backend.take_snapshot_ops()
        if snap:
            reply["snap"] = snap
        send(reply)

    def stop(self):
        self.host.stop()
        sys.stdout.flush()


def main():
    sys.stdout = _ConsoleStream("info")
    runner = Runner()
    send({"op": "ready", "protocol": PROTOCOL, "python": sys.version.split()[0]})
    while True:
        raw = read_line()
        if not raw:
            break
        raw = raw.strip()
        if not raw:
            continue
        try:
            msg = json.loads(raw)
        except ValueError:
            send({"op": "log", "level": "warn", "msg": f"bridge: bad message {raw[:80]!r}"})
            continue
        op = msg.get("op")
        if op == "frame":
            runner.frame(msg)
        elif op == "stop":
            runner.stop()
            break
    send({"op": "bye"})


if __name__ == "__main__":
    main()
