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

import bisect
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


_AXES = ((1.0, 0.0, 0.0), (0.0, 1.0, 0.0), (0.0, 0.0, 1.0))
_NEG_AXES = ((-1.0, 0.0, 0.0), (0.0, -1.0, 0.0), (0.0, 0.0, -1.0))
_NO_TURN = (0.0, 0.0, 0.0, 1.0)


def _ray_box(o, d, h):
    """Slab test in box space; returns (t, normal) or None."""
    tmin, tmax = -math.inf, math.inf
    n_enter = None
    for i in (0, 1, 2):
        di, oi, hi = d[i], o[i], h[i]
        if -1e-12 < di < 1e-12:
            if oi < -hi or oi > hi:
                return None
            continue
        t1 = (-hi - oi) / di
        t2 = (hi - oi) / di
        if t1 > t2:
            t1, t2 = t2, t1
            if t1 > tmin:
                tmin = t1
                n_enter = _AXES[i]
        elif t1 > tmin:
            tmin = t1
            n_enter = _NEG_AXES[i]
        if t2 < tmax:
            tmax = t2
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
    if q == _NO_TURN:  # most colliders aren't turned: no rotating there and back
        lo = (o[0] - c[0], o[1] - c[1], o[2] - c[2])
        if kind == "box":
            return _ray_box(lo, d, (s[9], s[10], s[11]))
        if kind == "mesh":
            return _ray_mesh(lo, d, (meshes or {}).get(s[9]))
        return _ray_capsule(lo, d, s[9], s[10])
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


def _qmul(a, b):
    ax, ay, az, aw = a
    bx, by, bz, bw = b
    return (
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    )


def _qrot(q, v):
    x, y, z, w = q
    tx = 2.0 * (y * v[2] - z * v[1])
    ty = 2.0 * (z * v[0] - x * v[2])
    tz = 2.0 * (x * v[1] - y * v[0])
    return (
        v[0] + w * tx + (y * tz - z * ty),
        v[1] + w * ty + (z * tx - x * tz),
        v[2] + w * tz + (x * ty - y * tx),
    )


def moved_shapes(shapes, motions):
    """``shapes`` with those whose id is in ``motions`` (``{id: (t, q)}``)
    given that rigid motion: rotated about the origin by ``q``, then
    shifted by ``t`` (where a lag-compensated ray sees them)."""
    out = []
    for s in shapes:
        m = motions.get(s[0])
        if m is None:
            out.append(s)
            continue
        t, q = m
        c = _qrot(q, (s[2], s[3], s[4]))
        s = list(s)
        s[2], s[3], s[4] = c[0] + t[0], c[1] + t[1], c[2] + t[2]
        if s[1] != "ball":
            s[5], s[6], s[7], s[8] = _qmul(q, (s[5], s[6], s[7], s[8]))
        out.append(s)
    return out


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
        self.spans = []  # per shape: its cells' corners, or None (big)
        if len(shapes) < self.GRID_FROM:
            return
        radii = sorted(self.bounds)
        self.cell = max(0.5, 2.0 * radii[len(radii) // 2])
        self.cells = {}
        for i in range(len(shapes)):
            span = self._span(i)
            self.spans.append(span)
            if span is None:
                self.big.append(i)
            else:
                self._file(i, span)

    def _span(self, i):
        """The corner cells of shape ``i``'s bounds, or None when it's big
        (tested by every ray rather than filed in thousands of cells)."""
        r = self.bounds[i]
        if r > 4.0 * self.cell:
            return None
        s = self.shapes[i]
        inv = 1.0 / self.cell
        x, y, z = s[2], s[3], s[4]
        f = math.floor
        return (f((x - r) * inv), f((y - r) * inv), f((z - r) * inv),
                f((x + r) * inv), f((y + r) * inv), f((z + r) * inv))

    def _file(self, i, span, remove=False, insert=False):
        """Files shape ``i`` in (or ``remove``s it from) the cells of
        ``span``. Each cell's list stays in index order (``insert`` keeps
        it so for refiled shapes), so rays meet shapes in the order a
        fresh index has them and ties land the same."""
        cells = self.cells
        for x in range(span[0], span[3] + 1):
            for y in range(span[1], span[4] + 1):
                for z in range(span[2], span[5] + 1):
                    if remove:
                        here = cells[(x, y, z)]
                        here.remove(i)
                        if not here:
                            del cells[(x, y, z)]
                    elif insert:
                        bisect.insort(cells.setdefault((x, y, z), []), i)
                    else:
                        cells.setdefault((x, y, z), []).append(i)

    def update(self, shapes, changed):
        """Takes ``shapes`` (the same count) where those at the ``changed``
        indices moved or changed: each is refiled when it crossed into
        other cells. False when the index must be built afresh instead."""
        if len(shapes) != len(self.shapes):
            return False
        self.shapes = shapes
        bounds = self.bounds
        for i in changed:
            bounds[i] = _bound(shapes[i], self.meshes)
        if self.cells is None:
            return len(shapes) < self.GRID_FROM
        spans = self.spans
        for i in changed:
            span = self._span(i)
            old = spans[i]
            if span == old:
                continue
            if span is None or old is None:
                return False  # grew big or stopped being big: start over
            self._file(i, old, remove=True)
            self._file(i, span, insert=True)
            spans[i] = span
        return True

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
    o = tuple(map(float, origin))[:3]
    d = tuple(map(float, direction))[:3]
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
        self.rewinds = {}
        self.rewound = {}
        self.water = []
        self.splashes = []  # sent back with the frame's reply
        self.bursts = []
        self.emits = []
        self.gfx = None  # Play's graphics preset ("high"), from each frame
        self.scale = None  # Play's render scale (1.0), from each frame
        self.spawned = []  # what became of the last reply's spawns
        self.pictures = []  # save slots' pictures, sent back with the reply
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
        self.cutscene = None  # the cutscene playing and its news, from each frame
        self.cut_ops = []  # ctx.cutscene's requests, sent back with the reply
        self.weather = None  # the scene's weather, from each frame
        self.wx_ops = []  # ctx.weather's requests, sent back with the reply
        self.world = None  # the world streaming, from each frame
        self.wd_ops = []  # ctx.world's requests, sent back with the reply
        self.shots = None  # projectiles: {"hits", "counts"}, from each frame
        self.pj_ops = []  # ctx.projectiles' requests, sent back with the reply
        self.clock = None  # Play's clock: [scale, frozen_for, game seconds]
        self.clock_ops = []  # ctx.time's changes, sent back with the reply
        self.bodies = None  # {"gravity", "n", "n2"}: the physics worlds, from each frame
        self.body_ops = []  # ctx.physics' pushes and gravity, sent back with the reply

    def save_picture(self, path, size):
        """A save slot's picture: Oberon draws this play frame small once the
        frame is done (it owns the renderer), so the file lands a moment
        after the save."""
        self.pictures.append(path)
        return True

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

    def set_shapes(self, shapes, rewinds=None, delta=None):
        """The frame's collider rows: all of them (``shapes``), or the
        changed ones, ``delta`` = ``[count, [[index, row], ...]]``; neither
        means none. The ray index moves just the shapes that changed."""
        old = self.shapes
        if delta is not None:
            count, rows = delta
            shapes = old[:count]
            shapes.extend([None] * (count - len(shapes)))
            for i, row in rows:
                shapes[i] = row
            changed = [i for i, _ in rows]
        else:
            shapes = shapes or []
            if len(shapes) == len(old):
                changed = [i for i in range(len(shapes)) if shapes[i] != old[i]]
            else:
                changed = None
        self.shapes = shapes
        if changed is None or len(shapes) != len(old):
            self.index = None  # rebuilt by the frame's first ray cast
            self.skips = {}
        elif changed:
            if self.index is not None and not self.index.update(shapes, changed):
                self.index = None
            if any(shapes[i][0] != old[i][0] for i in changed):
                self.skips = {}
        # Per player: {id: (translation, rotation)} back to what they saw.
        self.rewinds = {
            int(player): {int(r[0]): (r[1:4], r[4:8]) for r in rows}
            for player, rows in rewinds or []
        }
        self.rewound = {}

    def set_layers(self, names, col_layers):
        names = list(names or [])
        layer_of = {i: bit for i, bit in col_layers or []}
        if names != self.layer_names or layer_of != self.layer_of:
            self.layer_names = names
            self.layer_of = layer_of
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

    def raycast(self, origin, direction, max_distance, ignore_id, layers=None, at=None):
        skip = None if layers is None else self._layer_skip(layers)
        motions = self.rewinds.get(at) if at is not None else None
        if motions:
            # Lag compensation: the shapes where player ``at`` saw them.
            index = self.rewound.get(at)
            if index is None:
                index = ShapeIndex(moved_shapes(self.shapes, motions), self.meshes)
                self.rewound[at] = index
            return raycast_shapes(
                index.shapes, origin, direction, max_distance, ignore_id, self.meshes, index,
                skip,
            )
        if self.index is None:
            self.index = ShapeIndex(self.shapes, self.meshes)
        # ctx.physics.raycast hands over float tuples and a unit direction:
        # straight to the index (most scripts cast a ray every frame).
        return self.index.raycast(origin, direction, max_distance, ignore_id, skip)

    def cutscene_state(self):
        return self.cutscene

    def cutscene_request(self, op):
        self.cut_ops.append(list(op))

    def weather_state(self):
        return self.weather

    def projectile_state(self):
        return self.shots

    def projectile_request(self, op):
        self.pj_ops.append(list(op))

    def world_state(self):
        return self.world

    def world_request(self, op):
        self.wd_ops.append(list(op))

    def weather_request(self, op):
        self.wx_ops.append(list(op))

    def time_state(self):
        return None if not self.clock else tuple(self.clock)

    def time_request(self, op):
        self.clock_ops.append(list(op))

    def body_world(self):
        b = self.bodies
        if not b:
            return None
        return tuple(b.get("gravity", (0.0, -9.81, 0.0))), int(b.get("n", 0)), int(b.get("n2", 0))

    def body_request(self, op):
        self.body_ops.append(list(op))

    def source_playing(self, entity):
        return entity.id in self.playing

    def graphics(self):
        return self.gfx

    def render_scale(self):
        return self.scale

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


def _runner_name():
    """What replays made in Play are stamped with: Oberon and its version
    (a replay plays back only where it was made)."""
    return f"oberon {os.environ.get('OBERON_VERSION', '?')}"


class Runner:
    """Turns frame messages into script calls, and the results into replies.

    It also keeps Play's replays (``ctx.replay``, Oberon's Replay bar):
    Play runs in step with the scripts, so every frame's input and time
    step are logged from the first, and Oberon's ``run`` values (the time
    step in nanoseconds and the built-in controller's input) come back in
    each reply to step the simulation with: the player's, or a replay's.
    """

    def __init__(self):
        self.backend = BridgeBackend()
        self.keys = api.KeySource()
        self._records = {}  # entity id -> its record, kept across frames
        self._order = []
        # This file lives in the project's .oberon/: saves go next to it,
        # in .oberon/save, where run_scene keeps them too.
        self.save_dir = os.environ.get("AUTOMATA_SAVE_DIR") or os.path.join(
            os.path.dirname(os.path.abspath(__file__)), "save"
        )
        base = os.getcwd()
        self.replays = api.Replays(self.backend, _runner_name(), base, "scene",
                                   save_dir=self.save_dir, windowed=True)
        self.replays.check_clock = False  # Play steps with the replay's own
        self.host = self._new_host(None)

    def _new_host(self, playback):
        """A fresh script host for a run (started over, for ``playback``)."""
        store = self.replays.new_run(playback)
        host = api.ScriptHost(
            self.backend,
            self.keys,
            on_error="report",
            hot_reload=True,
            module_prefix="oberon_script_",
            internal_files=[__file__],
            save_dir=self.save_dir,
            store=store,
            # The scene's file, so a slot can say where it was written. Oberon
            # (Oberon sets OBERON_SCENE when it starts Play.)
            scene=os.environ.get("OBERON_SCENE"),
        )
        # build.ron's touch controls, which Oberon passes in.
        touch = os.environ.get("OBERON_TOUCH_CONTROLS")
        if touch:
            try:
                host.ctx.input.touch_controls.set(**json.loads(touch))
            except (ValueError, TypeError) as exc:
                self.backend.log("warn", f"build.ron touch_controls: {exc}")
        # Ctrl+= / Ctrl+- / Ctrl+0 zoom Oberon itself; the game UI scale
        # has Ctrl+Alt+= / - / 0 (sent as "uis").
        host._editor_keys = True
        self.replays.attach(host)
        return host

    def set_scene(self, path, doc=""):
        """The scene Play runs (replays name it, relative to the project),
        and a fingerprint of it as edited (``doc``: unsaved changes are
        part of the build a replay plays on)."""
        self.replays.salt = str(doc or "")
        root = self.replays.root
        rel = os.path.relpath(os.path.abspath(path), root)
        self.replays.scene = rel.replace(os.sep, "/")

    def _replay_command(self, cmd):
        """Oberon's Replay bar and menu: play, record, save or stop."""
        what = cmd.get("do")
        try:
            if what == "play":
                self.replays.play(cmd["path"])
            elif what == "record":
                path = self.replays.record(cmd.get("path"))
                self.backend.log("info", f"Recording: the replay is saved to "
                                         f"{self._shown(path)} when Play stops")
            elif what == "unrecord":
                self.replays.record_path = None
            elif what == "save":
                path = self.replays.save(cmd.get("path"))
                self.backend.log("info", f"Saved the replay to {self._shown(path)}")
            elif what == "stop":
                self.replays.stop()
        except (api.ReplayError, OSError, KeyError) as exc:
            self.backend.log("error", f"Replay: {exc}")

    def _shown(self, path):
        try:
            return os.path.relpath(path, self.replays.root)
        except ValueError:
            return path

    def _restart(self):
        """Starts the run over to play the pending replay: the scripts stop
        and load afresh (with the project's own modules), and Oberon is
        told to start Play over."""
        data, self.replays.pending = self.replays.pending, None
        self.host.on_error = "report"
        self.host.stop()
        api.forget_project_modules(self.replays.root)
        b = self.backend
        b.snap_steps, b.snap_take, b.snap_restore, b.snap_forget = {}, [], None, []
        b.spawned, b.splashes, b.bursts, b.emits, b.debug_change = [], [], [], [], None
        self.keys = api.KeySource()
        self.host = self._new_host(data)
        sys.stdout.flush()
        send({"op": "frame", "frame": 0, "writes": [], "restart": True,
              "replay": self.replay_status()})

    def replay_status(self):
        """The reply's ``"replay"`` record, for Oberon's Replay bar."""
        r = self.replays
        out = {"frame": r.frames}
        if r.record_path is not None:
            out["rec"] = self._shown(r.record_path)
        if r.playing is not None:
            out["len"] = r.length
            out["path"] = r.path
        if r.drift is not None:
            out["drift"] = r.drift
        return out

    @property
    def ctx(self):
        return self.host.ctx

    @property
    def entities(self):
        return self.host.entities

    def _entities(self, msg):
        """The frame's entity records. Oberon sends each entity's changed
        fields only (``"ents"``: ``{"ch": [{"id", fields..., "-": [dropped
        keys]}], "ids": [the order, when it changed]}``) and this keeps the
        records; a full ``"entities"`` list replaces them. Records are
        never edited in place: a changed one is a new dict."""
        full = msg.get("entities")
        ents = msg.get("ents")
        if full is not None or ents is None:
            full = full or []
            self._records = {r.get("id"): r for r in full}
            self._order = [r.get("id") for r in full]
            return full
        records = self._records
        for d in ents.get("ch", ()):
            eid = d["id"]
            old = records.get(eid)
            if old is not None:
                rec = old.copy()
                rec.update(d)
            else:
                rec = d
            gone = rec.pop("-", None)
            if gone:
                for key in gone:
                    rec.pop(key, None)
            records[eid] = rec
        ids = ents.get("ids")
        if ids is not None:
            self._order = ids
            keep = set(ids)
            for eid in [eid for eid in records if eid not in keep]:
                del records[eid]
        return [records[eid] for eid in self._order]

    def frame(self, msg):
        # First: what arrives once or as changes (entities, colliders,
        # meshes, the navigation mesh) must be taken in even when this
        # frame is dropped (a replay starting over), or later frames'
        # changes wouldn't apply to what Oberon thinks this side holds.
        records = self._entities(msg)
        # Mesh geometry arrives once per session, keyed for "mesh" shapes.
        for key, verts, indices, *grid in msg.get("meshes", []):
            self.backend.meshes[key] = Mesh(verts, indices, grid[0] if grid else None)
            self.backend.index = None
        self.backend.set_shapes(msg.get("cols"), msg.get("rewind"), msg.get("colsd"))
        self.backend.set_layers(msg.get("layers", []), msg.get("col_layers", []))
        # The navigation mesh arrives when it changes (null: none).
        if "navmesh" in msg:
            nav = msg["navmesh"]
            self.backend.nav_graph = None if nav is None else api.NavGraph(nav)
        cmd = msg.get("replay")
        if cmd:
            self._replay_command(cmd)
        if self.replays.pending is not None:
            self._restart()
            return
        mouse = msg.get("mouse") or {}
        self.keys.update(
            msg.get("keys", []),
            mouse.get("buttons", []),
            mouse.get("delta", (0.0, 0.0)),
            mouse.get("locked", False),
            mouse.get("pos"),
            msg.get("pads", []),
        )
        self.backend.playing = set(msg.get("playing", []))
        # What became of the last reply's spawns: [stand-in id, id or null, error].
        self.backend.spawned = msg.get("spawned", [])
        self.backend.net = msg.get("net")
        self.backend.water = msg.get("water", [])
        self.backend.gfx = msg.get("gfx")
        self.backend.scale = msg.get("scale")
        # Oberon's game UI scale preview (absent: the game's own setting).
        uis = msg.get("uis")
        settings = self.host.ctx.settings
        settings._preview_ui_scale = (
            min(max(float(uis), 0.5), 3.0) if isinstance(uis, (int, float)) else None
        )
        # The cutscene playing ({"path", "time", ...}) and its recent news.
        self.backend.cutscene = msg.get("cut")
        # The scene's weather ({"cur", "tgt", "preset", "fade", "strikes"}).
        self.backend.weather = msg.get("wx")
        # The world streaming ({"file", "cell", "loaded", ..., "mem"}).
        self.backend.world = msg.get("wd")
        # Projectiles: recent numbered hits and the shots out per prefab.
        self.backend.shots = msg.get("pj")
        # Play's game clock before the frame's tick: [scale, frozen_for].
        clock = msg.get("clock")
        # The physics worlds' gravity and body counts.
        self.backend.bodies = msg.get("bodies")
        # [step, "hash"] as the frame starts, and the steps the last reply's
        # snapshots were taken at.
        phys = msg.get("phys")
        if phys:
            self.backend.phys_step, self.backend.phys_hash = int(phys[0]), str(phys[1])
        for token, step in msg.get("snaps", []):
            if token in self.backend.snap_steps:
                self.backend.snap_steps[token] = step
        started = time.perf_counter()
        # Oberon's run values ({"dt": ns, "c": the controller's input});
        # without them (tools running frames themselves) the frame's dt.
        run = msg.get("run")
        live = dict(run) if run else {"dt": int(round(float(msg.get("dt", 0.0)) * 1e9))}
        tick = self.replays.begin_frame(live, msg.get("screen"))
        delta = api._ns_seconds(int(tick.get("dt") or 0)) if run else msg.get("dt", 0.0)
        self.backend.clock = None
        if clock:
            # The tick Play will make with this delta (a replay's when one
            # plays, as Play steps with the reply's), clamped as Play does.
            c = api._Clock()
            c.scale, c.freeze = float(clock[0]), float(clock[1])
            game = c.tick(min(float(delta), 0.25))
            self.backend.clock = (c.scale, c.freeze, game)
        out = self.host.frame(
            records,
            delta=delta,
            elapsed=msg.get("time", 0.0),
            frame=msg.get("frame", 0),
            screen=self.replays.screen(msg.get("screen")),
        )
        sys.stdout.flush()
        if self.replays.pending is not None:
            self.backend.body_ops = []
            self._restart()  # ctx.replay.play: this frame's writes are dropped
            return
        reply = {
            "op": "frame",
            "frame": self.host.ctx.time.frame,
            "writes": out.writes,
            # Time spent in scripts (ms), for profiling the frame.
            "ms": round((time.perf_counter() - started) * 1000.0, 3),
        }
        if run:
            reply["run"] = tick
            reply["replay"] = self.replay_status()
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
        if self.backend.pictures:
            reply["pictures"] = self.backend.pictures
            self.backend.pictures = []
        if out.settings:
            reply["settings"] = out.settings
        if self.backend.cut_ops:
            reply["cut"] = self.backend.cut_ops
            self.backend.cut_ops = []
        if self.backend.wx_ops:
            reply["wx"] = self.backend.wx_ops
            self.backend.wx_ops = []
        if self.backend.wd_ops:
            reply["wd"] = self.backend.wd_ops
            self.backend.wd_ops = []
        if self.backend.pj_ops:
            reply["pj"] = self.backend.pj_ops
            self.backend.pj_ops = []
        if self.backend.clock_ops:
            reply["clock"] = self.backend.clock_ops
            self.backend.clock_ops = []
        if self.backend.body_ops:
            reply["bodies"] = self.backend.body_ops
            self.backend.body_ops = []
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
        try:
            path = self.replays.end_run()
        except OSError as exc:
            self.backend.log("error", f"Replay: could not save it ({exc})")
        else:
            if path:
                self.backend.log("info", f"Saved the replay to {self._shown(path)}")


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
        elif op == "scene":
            runner.set_scene(msg.get("path", "scene"), msg.get("doc", ""))
        elif op == "stop":
            runner.stop()
            break
    send({"op": "bye"})


if __name__ == "__main__":
    main()
