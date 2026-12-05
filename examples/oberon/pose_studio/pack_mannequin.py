#!/usr/bin/env python3
"""Packs Quaternius' Universal Animation Library mannequin into one ``.glb``
that keeps only the animations you name.

    python examples/oberon/pose_studio/pack_mannequin.py \\
        AnimationLibrary_Godot_Standard.gltf mannequin.glb Idle_Loop Walk_Loop

The source is the glTF (plus its ``.bin``) of the free Standard edition, as
mirrored in github.com/J-Ponzo/gltf-universal-animation-library under
``glTF/``. The mesh, materials and 53-bone skeleton are kept whole; every
animation not listed is dropped with the data only it used. Pose Studio and
Curtain Call ship ``Idle_Loop`` alone; Lantern Gate adds ``Walk_Loop`` and
``Jog_Fwd_Loop``.
"""

import json
import struct
import sys


def pack(src, out, keep):
    """Writes ``out`` from the glTF ``src`` with the animations in ``keep``.
    Returns the file's size in bytes."""
    with open(src, encoding="utf-8") as f:
        j = json.load(f)
    with open(src[: -len(".gltf")] + ".bin", "rb") as f:
        blob = f.read()
    missing = set(keep) - {a["name"] for a in j["animations"]}
    if missing:
        raise SystemExit(f"no such animation: {', '.join(sorted(missing))}")
    j["animations"] = [a for a in j["animations"] if a["name"] in keep]

    used = set()
    for m in j["meshes"]:
        for p in m["primitives"]:
            used.update(p["attributes"].values())
            if "indices" in p:
                used.add(p["indices"])
            for t in p.get("targets", []):
                used.update(t.values())
    for s in j["skins"]:
        if "inverseBindMatrices" in s:
            used.add(s["inverseBindMatrices"])
    for a in j["animations"]:
        for s in a["samplers"]:
            used.update([s["input"], s["output"]])

    # Every kept accessor gets its own buffer view, packed 4-byte aligned.
    acc_map, accessors, views, data = {}, [], [], bytearray()
    for i in sorted(used):
        a = dict(j["accessors"][i])
        v = j["bufferViews"][a["bufferView"]]
        start = v.get("byteOffset", 0)
        chunk = blob[start : start + v["byteLength"]]
        while len(data) % 4:
            data.append(0)
        view = {"buffer": 0, "byteOffset": len(data), "byteLength": len(chunk)}
        for k in ("byteStride", "target"):
            if k in v:
                view[k] = v[k]
        data += chunk
        a["bufferView"] = len(views)
        views.append(view)
        acc_map[i] = len(accessors)
        accessors.append(a)
    for m in j["meshes"]:
        for p in m["primitives"]:
            p["attributes"] = {k: acc_map[v] for k, v in p["attributes"].items()}
            if "indices" in p:
                p["indices"] = acc_map[p["indices"]]
            if "targets" in p:
                p["targets"] = [{k: acc_map[v] for k, v in t.items()} for t in p["targets"]]
    for s in j["skins"]:
        if "inverseBindMatrices" in s:
            s["inverseBindMatrices"] = acc_map[s["inverseBindMatrices"]]
    for a in j["animations"]:
        for s in a["samplers"]:
            s["input"], s["output"] = acc_map[s["input"]], acc_map[s["output"]]
    j["accessors"], j["bufferViews"] = accessors, views
    while len(data) % 4:
        data.append(0)
    j["buffers"] = [{"byteLength": len(data)}]
    j["asset"] = {"version": "2.0", "generator": "automata pack_mannequin.py",
                  "copyright": "Quaternius (CC0 1.0)"}
    if not j["animations"]:
        del j["animations"]

    js = json.dumps(j, separators=(",", ":")).encode()
    while len(js) % 4:
        js += b" "
    total = 12 + 8 + len(js) + 8 + len(data)
    with open(out, "wb") as f:
        f.write(struct.pack("<III", 0x46546C67, 2, total))  # "glTF", version 2
        f.write(struct.pack("<II", len(js), 0x4E4F534A))  # JSON chunk
        f.write(js)
        f.write(struct.pack("<II", len(data), 0x004E4942))  # BIN chunk
        f.write(data)
    return total


def main():
    if len(sys.argv) < 3:
        raise SystemExit(__doc__)
    src, out, keep = sys.argv[1], sys.argv[2], set(sys.argv[3:])
    print(out, pack(src, out, keep))


if __name__ == "__main__":
    main()
