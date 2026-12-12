#!/usr/bin/env python3
"""Generates ``models/kart.glb``: a low-poly go-kart whose four wheels are
nodes of their own (no dependencies).

    python3 examples/oberon/kart_track/make_kart.py

The wheels are the nodes ``wheel_fl``, ``wheel_fr``, ``wheel_rl`` and
``wheel_rr`` (front left, front right, rear left, rear right), each with
its origin at the wheel's centre, so a Vehicle's wheels turn them. The
file isn't animated, so ``models/kart.glb.import.ron`` turns on **Movable
Nodes** to keep them apart. A white bar across each wheel shows it spin.
The body is light grey: the Mesh Renderer's colour tints it. It faces -Z,
its origin is the chassis' centre, and it's 1.3 m wide and 2 m long. Made
for AUTOMATA and released under CC0.
"""

from __future__ import annotations

import json
import math
import os
import struct

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "models", "kart.glb")
SETTINGS = OUT + ".import.ron"

#: Wheel radius, the half-distance between the left and right wheels, the
#: half-distance between the axles, and how far the wheels' centres sit
#: below the chassis' centre (build_level.py's Vehicle matches these).
RADIUS = 0.3
HALF_TRACK = 0.65
HALF_LENGTH = 0.8
DROP = 0.25
WHEEL_WIDTH = 0.24

#: name: (base colour, roughness, metallic)
MATERIALS = {
    "Body": ((0.92, 0.92, 0.92, 1.0), 0.45, 0.1),
    "Trim": ((0.12, 0.12, 0.13, 1.0), 0.6, 0.3),
    "Seat": ((0.2, 0.2, 0.22, 1.0), 0.8, 0.0),
    "Tyre": ((0.05, 0.05, 0.05, 1.0), 0.9, 0.0),
    "Hub": ((0.95, 0.95, 0.9, 1.0), 0.35, 0.6),
}
MATERIAL_INDEX = {name: i for i, name in enumerate(MATERIALS)}


class Part:
    """Triangles of one material: positions, normals and indices."""

    def __init__(self) -> None:
        self.positions: list[tuple[float, float, float]] = []
        self.normals: list[tuple[float, float, float]] = []
        self.indices: list[int] = []

    def quad(self, corners, normal) -> None:
        """Four corners, counter-clockwise seen from outside."""
        base = len(self.positions)
        self.positions += corners
        self.normals += [normal] * 4
        self.indices += [base, base + 1, base + 2, base, base + 2, base + 3]

    def box(self, centre, size) -> None:
        cx, cy, cz = centre
        hx, hy, hz = (s / 2 for s in size)
        x0, x1, y0, y1, z0, z1 = cx - hx, cx + hx, cy - hy, cy + hy, cz - hz, cz + hz
        self.quad([(x1, y0, z1), (x1, y0, z0), (x1, y1, z0), (x1, y1, z1)], (1, 0, 0))
        self.quad([(x0, y0, z0), (x0, y0, z1), (x0, y1, z1), (x0, y1, z0)], (-1, 0, 0))
        self.quad([(x0, y1, z1), (x1, y1, z1), (x1, y1, z0), (x0, y1, z0)], (0, 1, 0))
        self.quad([(x0, y0, z0), (x1, y0, z0), (x1, y0, z1), (x0, y0, z1)], (0, -1, 0))
        self.quad([(x0, y0, z1), (x1, y0, z1), (x1, y1, z1), (x0, y1, z1)], (0, 0, 1))
        self.quad([(x1, y0, z0), (x0, y0, z0), (x0, y1, z0), (x1, y1, z0)], (0, 0, -1))

    def cylinder_x(self, radius, half_width, segments=16) -> None:
        """A cylinder along X through the origin: a tyre."""
        ring = [
            (math.cos(2 * math.pi * i / segments), math.sin(2 * math.pi * i / segments))
            for i in range(segments)
        ]
        for i in range(segments):
            (c0, s0), (c1, s1) = ring[i], ring[(i + 1) % segments]
            mid = 2 * math.pi * (i + 0.5) / segments
            self.quad(
                [
                    (half_width, radius * s0, radius * c0),
                    (half_width, radius * s1, radius * c1),
                    (-half_width, radius * s1, radius * c1),
                    (-half_width, radius * s0, radius * c0),
                ],
                (0, math.sin(mid), math.cos(mid)),
            )
        for side in (1, -1):
            centre = len(self.positions)
            self.positions.append((side * half_width, 0.0, 0.0))
            self.normals.append((side, 0, 0))
            for c, s in ring:
                self.positions.append((side * half_width, radius * s, radius * c))
                self.normals.append((side, 0, 0))
            for i in range(segments):
                a, b = centre + 1 + i, centre + 1 + (i + 1) % segments
                self.indices += [centre, b, a] if side > 0 else [centre, a, b]


def body() -> dict[str, Part]:
    parts = {name: Part() for name in ("Body", "Trim", "Seat")}
    parts["Trim"].box((0.0, -0.12, 0.0), (1.0, 0.08, 1.9))  # the frame
    parts["Body"].box((0.0, -0.02, -0.55), (0.8, 0.16, 0.9))  # the nose
    parts["Body"].box((0.0, 0.06, -0.85), (0.6, 0.12, 0.3))
    parts["Body"].box((-0.42, -0.02, 0.1), (0.16, 0.18, 0.9))  # side pods
    parts["Body"].box((0.42, -0.02, 0.1), (0.16, 0.18, 0.9))
    parts["Trim"].box((0.0, -0.06, -1.0), (1.1, 0.1, 0.1))  # front bumper
    parts["Trim"].box((0.0, -0.04, 0.95), (1.25, 0.12, 0.12))  # rear bumper
    parts["Seat"].box((0.0, 0.0, 0.3), (0.5, 0.1, 0.45))
    parts["Seat"].box((0.0, 0.22, 0.52), (0.5, 0.42, 0.1))
    parts["Trim"].box((0.0, 0.12, -0.18), (0.05, 0.05, 0.4))  # steering column
    parts["Trim"].box((0.0, 0.2, -0.02), (0.36, 0.05, 0.05))  # steering wheel
    parts["Body"].box((0.0, 0.42, 0.62), (0.9, 0.06, 0.2))  # rear wing
    parts["Trim"].box((-0.3, 0.3, 0.62), (0.04, 0.2, 0.04))
    parts["Trim"].box((0.3, 0.3, 0.62), (0.04, 0.2, 0.04))
    return parts


def wheel() -> dict[str, Part]:
    parts = {"Tyre": Part(), "Hub": Part()}
    parts["Tyre"].cylinder_x(RADIUS, WHEEL_WIDTH / 2)
    for side in (1, -1):
        # A bar across each face: watch it to see the wheel roll.
        parts["Hub"].box((side * (WHEEL_WIDTH / 2 + 0.006), 0.0, 0.0), (0.012, RADIUS * 1.6, 0.09))
        parts["Hub"].box((side * (WHEEL_WIDTH / 2 + 0.008), 0.0, 0.0), (0.016, 0.14, 0.14))
    return parts


class Writer:
    """Packs meshes into one binary buffer and the glTF JSON beside it."""

    def __init__(self) -> None:
        self.bin = bytearray()
        self.views: list[dict] = []
        self.accessors: list[dict] = []

    def _view(self, data: bytes, target: int) -> int:
        while len(self.bin) % 4:
            self.bin.append(0)
        self.views.append(
            {"buffer": 0, "byteOffset": len(self.bin), "byteLength": len(data), "target": target}
        )
        self.bin += data
        return len(self.views) - 1

    def _vec3(self, values) -> int:
        data = b"".join(struct.pack("<3f", *v) for v in values)
        view = self._view(data, 34962)
        self.accessors.append({
            "bufferView": view, "componentType": 5126, "count": len(values), "type": "VEC3",
            "min": [min(v[i] for v in values) for i in range(3)],
            "max": [max(v[i] for v in values) for i in range(3)],
        })
        return len(self.accessors) - 1

    def _indices(self, values) -> int:
        view = self._view(struct.pack(f"<{len(values)}H", *values), 34963)
        self.accessors.append(
            {"bufferView": view, "componentType": 5123, "count": len(values), "type": "SCALAR"}
        )
        return len(self.accessors) - 1

    def mesh(self, name: str, parts: dict[str, Part]) -> dict:
        prims = []
        for material, part in parts.items():
            prims.append({
                "attributes": {
                    "POSITION": self._vec3(part.positions),
                    "NORMAL": self._vec3(part.normals),
                },
                "indices": self._indices(part.indices),
                "material": MATERIAL_INDEX[material],
            })
        return {"name": name, "primitives": prims}


def build() -> bytes:
    w = Writer()
    meshes = [w.mesh("Body", body()), w.mesh("Wheel", wheel())]
    nodes = [{"name": "body", "mesh": 0}]
    for name, x, z in (
        ("wheel_fl", -HALF_TRACK, -HALF_LENGTH),
        ("wheel_fr", HALF_TRACK, -HALF_LENGTH),
        ("wheel_rl", -HALF_TRACK, HALF_LENGTH),
        ("wheel_rr", HALF_TRACK, HALF_LENGTH),
    ):
        nodes.append({"name": name, "mesh": 1, "translation": [x, -DROP, z]})
    gltf = {
        "asset": {"version": "2.0", "generator": "AUTOMATA make_kart.py"},
        "scene": 0,
        "scenes": [{"nodes": [0], "name": "Kart"}],
        "nodes": [{"name": "Kart", "children": list(range(1, len(nodes) + 1))}]
        + nodes,
        "meshes": meshes,
        "materials": [
            {
                "name": name,
                "pbrMetallicRoughness": {
                    "baseColorFactor": list(color),
                    "roughnessFactor": rough,
                    "metallicFactor": metal,
                },
            }
            for name, (color, rough, metal) in MATERIALS.items()
        ],
        "buffers": [{"byteLength": len(w.bin)}],
        "bufferViews": w.views,
        "accessors": w.accessors,
    }
    text = json.dumps(gltf, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    while len(w.bin) % 4:
        w.bin.append(0)
    out = struct.pack("<III", 0x46546C67, 2, 12 + 8 + len(text) + 8 + len(w.bin))
    out += struct.pack("<II", len(text), 0x4E4F534A) + text
    out += struct.pack("<II", len(w.bin), 0x004E4942) + bytes(w.bin)
    return out


def write(path: str = OUT) -> str:
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(build())
    # Not animated: keep the wheels movable so the Vehicle can turn them.
    with open(path + ".import.ron", "w", encoding="utf-8") as f:
        f.write("(\n    movable_nodes: true,\n)\n")
    return path


if __name__ == "__main__":
    print(f"wrote {write()}")
