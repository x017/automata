#!/usr/bin/env python3
"""Packs The Old Road's scenery from Poly Haven's CC0 models.

    pip install numpy pillow fast-simplification   # only this script needs them
    python examples/oberon/old_road/pack_assets.py              # fetch and pack
    python examples/oberon/old_road/pack_assets.py --from DIR   # from a local mirror

The models are photo-scanned: a boulder straight from Poly Haven has 65,000
triangles and 1K textures, more than a small example should carry. This
script takes each one (from the zuujis-cc0 GitHub mirrors of Poly Haven, or
a folder laid out the same way), keeps the parts it needs, cuts the
triangles down to a budget, shrinks the textures, and writes a small
``.gltf`` + ``.bin`` per model into ``models/``, with the textures shared in
``models/textures/``. Every download is checked against the mirror's
SHA-256 list.

The result is committed, so nobody needs to run this to play the example;
it's here so the assets can be remade or swapped. Set ``GITHUB_TOKEN`` if
GitHub's limit of 60 anonymous API requests an hour gets in the way.
"""

import argparse
import hashlib
import io
import json
import os
import struct
import sys
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
MODELS = os.path.join(HERE, "models")
GROUND = os.path.join(HERE, "ground")
CACHE = os.path.join(os.path.expanduser("~"), ".cache", "automata-old-road")
OWNER = "zuujis-cc0"

ARCH = "polyhaven-models-architecture"
NATURE = "polyhaven-models-nature"
NATURE3 = "polyhaven-models-nature-3"
NATURE5 = "polyhaven-models-nature-5"
DECOR = "polyhaven-models-decor-and-art"
FORT = "modular_fort_01"

# Output name: (mirror repo, Poly Haven asset, the nodes to keep (None: all,
# merged in the asset's space; one node: in that node's own space),
# triangle budget (None: as it is), texture size in pixels).
ASSETS = {
    # The ruins: pieces of the modular fort, and what's left of a shrine.
    "fort_tower": (ARCH, FORT, [f"{FORT}_tower_round"], None, 512),
    "fort_wall": (ARCH, FORT, [f"{FORT}_wall_thick_straight_01"], None, 512),
    "fort_wall_end": (ARCH, FORT, [f"{FORT}_wall_thick_end_01"], None, 512),
    "fort_corner": (ARCH, FORT, [f"{FORT}_wall_thick_corner_01"], None, 512),
    "fort_gate": (ARCH, FORT, [f"{FORT}_wall_thin_gate_01"], None, 512),
    "fort_stairs": (ARCH, FORT, [f"{FORT}_wall_stairs_straight_01"], None, 512),
    "statue": (DECOR, "gothic_statue", None, 6000, 512),
    "fire_pit": (ARCH, "stone_fire_pit", None, None, 512),
    "boulder": (NATURE3, "namaqualand_boulder_03", None, 4000, 512),
    # The dead wood.
    "dead_tree": (NATURE, "dead_tree_trunk", None, 7000, 512),
    "dead_tree_2": (NATURE, "dead_tree_trunk_02", None, 7000, 512),
    "stump": (NATURE5, "tree_stump_01", None, 3000, 512),
    "branches": (NATURE, "dry_branches_medium_01", None, 3000, 256),
    "mossy_rocks": (NATURE5, "rock_moss_set_01", None, 5000, 512),
    # What the player throws.
    "stone": (NATURE5, "stone_01", None, 400, 256),
}

# Ground textures for the terrain layers: (repo, asset, size).
GROUNDS = {
    "grass": ("polyhaven-textures-ground-and-terrain-3", "leafy_grass", 512),
    "rocky": ("polyhaven-textures-ground-and-terrain-4", "rocky_terrain_02", 512),
    "road": ("polyhaven-textures-stone-2", "grassy_cobblestone", 512),
    "forest_floor": ("polyhaven-textures-ground-and-terrain-2", "dry_decay_leaves", 512),
}

# The mannequin: Quaternius' Universal Animation Library (CC0), from the
# J-Ponzo GitHub mirror, with the clips the game uses. Its orange and purple
# become plain greys (a scene tints them: a slate suit for the player,
# canvas for the training dummies), and matte.
UAL_REPO = "J-Ponzo/gltf-universal-animation-library"
UAL_FILES = {
    "glTF/AnimationLibrary_Godot_Standard.gltf":
        "0ff075c7ad6855c5c2c37a171592ee8f0d6ab2f58259e2be77a9b63dd8027765",
    "glTF/AnimationLibrary_Godot_Standard.bin":
        "6e65377d81558333c4093dbb144a48fd19019343d82b1a3a7992a98ec0e0543c",
}
CLIPS = [
    "Idle_Loop", "Walk_Loop", "Jog_Fwd_Loop", "Sprint_Loop",
    "Jump_Start", "Jump_Loop", "Jump_Land", "Roll",
    "Punch_Jab", "Punch_Cross", "Spell_Simple_Shoot",
    "Hit_Chest", "Hit_Head", "Death01",
]
MANNEQUIN_COLORS = {"M_Main": [0.8, 0.8, 0.8, 1.0], "M_Joints": [0.22, 0.22, 0.24, 1.0]}

# glTF constants.
FLOAT, U16, U32 = 5126, 5123, 5125
ARRAY, ELEMENTS = 34962, 34963
COMPONENTS = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}
DTYPES = {5120: "i1", 5121: "u1", 5122: "i2", 5123: "u2", 5125: "u4", 5126: "f4"}


# ----- fetching ---------------------------------------------------------------


class Source:
    """Reads files from the GitHub mirrors (through the API, cached), or from
    a local folder of mirror clones (``<folder>/<repo>/<path>``)."""

    def __init__(self, local=None):
        self.local = local
        self.manifests = {}

    def _download(self, repo, path):
        url = f"https://api.github.com/repos/{OWNER}/{repo}/contents/{path}"
        headers = {"Accept": "application/vnd.github.raw", "User-Agent": "automata-old-road"}
        token = os.environ.get("GITHUB_TOKEN")
        if token:
            headers["Authorization"] = f"Bearer {token}"
        with urllib.request.urlopen(urllib.request.Request(url, headers=headers)) as r:
            return r.read()

    def _raw(self, repo, path):
        if self.local:
            with open(os.path.join(self.local, repo, path), "rb") as f:
                return f.read()
        cached = os.path.join(CACHE, repo, path)
        if os.path.isfile(cached):
            with open(cached, "rb") as f:
                return f.read()
        data = self._download(repo, path)
        os.makedirs(os.path.dirname(cached), exist_ok=True)
        with open(cached, "wb") as f:
            f.write(data)
        return data

    def manifest(self, repo):
        """``{path: (bytes, sha256)}`` from the mirror's ``MANIFEST.tsv``."""
        if repo not in self.manifests:
            rows = self._raw(repo, "MANIFEST.tsv").decode("utf-8").splitlines()
            self.manifests[repo] = {
                cols[0]: (int(cols[1]), cols[2])
                for cols in (row.split("\t") for row in rows[1:])
                if len(cols) >= 3
            }
        return self.manifests[repo]

    def read(self, repo, path):
        """A file's bytes, checked against the manifest."""
        data = self._raw(repo, path)
        expected = self.manifest(repo).get(path)
        if expected is None:
            raise SystemExit(f"{repo}/{path} isn't in the mirror's MANIFEST.tsv")
        if hashlib.sha256(data).hexdigest() != expected[1]:
            raise SystemExit(f"{repo}/{path} doesn't match its SHA-256; delete {CACHE}")
        return data


# ----- reading glTF -------------------------------------------------------------


def accessor(gltf, blob, index):
    import numpy as np

    acc = gltf["accessors"][index]
    view = gltf["bufferViews"][acc["bufferView"]]
    comps = COMPONENTS[acc["type"]]
    dtype = np.dtype(DTYPES[acc["componentType"]])
    start = view.get("byteOffset", 0) + acc.get("byteOffset", 0)
    stride = view.get("byteStride") or dtype.itemsize * comps
    count = acc["count"]
    raw = np.frombuffer(blob, dtype=np.uint8, count=stride * (count - 1) + dtype.itemsize * comps,
                        offset=start)
    rows = np.lib.stride_tricks.as_strided(raw, shape=(count, dtype.itemsize * comps),
                                           strides=(stride, 1))
    out = np.ascontiguousarray(rows).view(dtype).reshape(count, comps)
    if acc.get("normalized") and dtype.kind in "iu":
        out = out.astype(np.float32) / np.iinfo(dtype).max
    return out


def node_matrix(node):
    import numpy as np

    if "matrix" in node:
        return np.array(node["matrix"], dtype=np.float64).reshape(4, 4).T
    t = node.get("translation", [0.0, 0.0, 0.0])
    x, y, z, w = node.get("rotation", [0.0, 0.0, 0.0, 1.0])
    s = node.get("scale", [1.0, 1.0, 1.0])
    r = np.array([
        [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
        [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
        [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
    ])
    m = np.eye(4)
    m[:3, :3] = r * np.array(s)
    m[:3, 3] = t
    return m


def mesh_nodes(gltf, keep):
    """``(node, matrix)`` for every node with a mesh. With one named node,
    its own space (identity); otherwise each in the asset's space."""
    import numpy as np

    found = []

    def walk(index, parent):
        node = gltf["nodes"][index]
        matrix = parent @ node_matrix(node)
        if "mesh" in node:
            found.append((node, matrix))
        for child in node.get("children", []):
            walk(child, matrix)

    scene = gltf["scenes"][gltf.get("scene", 0)]
    for root in scene["nodes"]:
        walk(root, np.eye(4))
    if keep is None:
        return found
    named = [(n, m) for n, m in found if n.get("name") in keep]
    missing = set(keep) - {n.get("name") for n, _ in named}
    if missing:
        raise SystemExit(f"no such node: {', '.join(sorted(missing))}")
    if len(keep) == 1:
        return [(named[0][0], np.eye(4))]
    return named


def gather(gltf, blob, keep):
    """``{material: (positions, normals, uvs, triangles)}`` merged over the
    kept nodes."""
    import numpy as np

    parts = {}
    for node, matrix in mesh_nodes(gltf, keep):
        normal_matrix = np.linalg.inv(matrix[:3, :3]).T
        for prim in gltf["meshes"][node["mesh"]]["primitives"]:
            if prim.get("mode", 4) != 4:
                continue
            attrs = prim["attributes"]
            p = accessor(gltf, blob, attrs["POSITION"]).astype(np.float64)
            n = accessor(gltf, blob, attrs["NORMAL"]).astype(np.float64)
            uv = accessor(gltf, blob, attrs["TEXCOORD_0"]).astype(np.float64)
            tri = accessor(gltf, blob, prim["indices"]).reshape(-1, 3).astype(np.int64)
            p = p @ matrix[:3, :3].T + matrix[:3, 3]
            n = n @ normal_matrix.T
            n /= np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-12)
            if np.linalg.det(matrix[:3, :3]) < 0:
                tri = tri[:, ::-1]
            mat = prim.get("material", 0)
            if mat in parts:
                bp, bn, bu, bt = parts[mat]
                parts[mat] = (np.vstack([bp, p]), np.vstack([bn, n]), np.vstack([bu, uv]),
                              np.vstack([bt, tri + len(bp)]))
            else:
                parts[mat] = (p, n, uv, tri)
    return parts


# ----- simplifying -------------------------------------------------------------


def islands(tri, count):
    """The texture island (connected piece of the unwelded mesh) of every
    vertex."""
    import numpy as np

    parent = np.arange(count)

    def find(i):
        root = i
        while parent[root] != root:
            root = parent[root]
        while parent[i] != root:
            parent[i], i = root, parent[i]
        return root

    for a, b, c in tri.tolist():
        ra, rb, rc = find(a), find(b), find(c)
        parent[rb] = ra
        parent[find(rc)] = ra
    return np.array([find(i) for i in range(count)])


def simplify(part, budget):
    """Cuts a part down to about ``budget`` triangles.

    Scans split their vertices along texture seams, and simplifying the
    pieces apart would open cracks there, so the simplifier sees the mesh
    welded (one vertex per position). Each corner of what's left then takes
    its texture coordinates from the surviving vertex's copy in the
    corner's own texture island (its own when there isn't one), and the
    normal of everything that merged into it."""
    import fast_simplification
    import numpy as np

    p, n, uv, tri = part
    if budget is None or len(tri) <= budget:
        return part
    welded_pos, weld = np.unique(np.round(p, 6), axis=0, return_inverse=True)
    weld = weld.reshape(-1)
    wtri = weld[tri]
    reduction = 1.0 - budget / len(tri)
    _, _, collapses = fast_simplification.simplify(welded_pos, wtri, target_reduction=reduction,
                                                   return_collapses=True)
    p2, _, mapping = fast_simplification.replay_simplification(welded_pos, wtri, collapses)
    mapping = np.asarray(mapping, dtype=np.int64)
    corner_new = mapping[wtri]  # each original corner's surviving vertex
    keep = ((corner_new >= 0).all(axis=1) & (corner_new[:, 0] != corner_new[:, 1])
            & (corner_new[:, 1] != corner_new[:, 2]) & (corner_new[:, 0] != corner_new[:, 2]))
    tri, corner_new = tri[keep], corner_new[keep]

    island = islands(part[3], len(p))
    # The survivor of each new vertex: the welded vertex that was never
    # collapsed into another; and the unwelded copies of each by island.
    gone = np.zeros(len(welded_pos), dtype=bool)
    gone[np.asarray(collapses, dtype=np.int64).reshape(-1, 2)[:, 1]] = True
    survivor = {}
    for w, new in enumerate(mapping.tolist()):
        if new >= 0 and not gone[w]:
            survivor.setdefault(new, w)
    copies = {}
    for v, w in enumerate(weld.tolist()):
        copies.setdefault((w, int(island[v])), v)

    normal = np.zeros((len(p2), 3))
    valid = mapping[weld] >= 0
    np.add.at(normal, mapping[weld][valid], n[valid])
    normal /= np.maximum(np.linalg.norm(normal, axis=1, keepdims=True), 1e-12)

    out_index, out_new, out_src = {}, [], []
    faces = np.empty_like(tri)
    for f in range(len(tri)):
        for c in range(3):
            v, new = int(tri[f, c]), int(corner_new[f, c])
            w = survivor.get(new)
            src = copies.get((w, int(island[v])), v) if w is not None else v
            key = (new, src)
            if key not in out_index:
                out_index[key] = len(out_new)
                out_new.append(new)
                out_src.append(src)
            faces[f, c] = out_index[key]
    out_new, out_src = np.array(out_new), np.array(out_src)
    return p2[out_new], normal[out_new], uv[out_src], faces


# ----- textures ----------------------------------------------------------------


def shrink(data, size, out_path, quality=82):
    """Writes the image ``data`` at most ``size`` pixels a side as JPEG."""
    from PIL import Image

    img = Image.open(io.BytesIO(data))
    img = img.convert("RGB")
    if max(img.size) > size:
        img = img.resize((size, size * img.size[1] // img.size[0]), Image.LANCZOS)
    os.makedirs(os.path.dirname(out_path), exist_ok=True)
    img.save(out_path, "JPEG", quality=quality, optimize=True, progressive=False)


# ----- writing glTF -------------------------------------------------------------


def write_model(name, parts, materials, textures):
    """Writes ``models/<name>.gltf`` and ``.bin``: one mesh, a primitive per
    material. ``materials`` are the source's material JSON objects (their
    texture indices remapped to ``textures``, a list of URIs)."""
    import numpy as np

    blob = bytearray()
    views, accessors, prims = [], [], []

    def add(array, target, kind, ctype, minmax=False):
        while len(blob) % 4:
            blob.append(0)
        data = array.tobytes()
        views.append({"buffer": 0, "byteOffset": len(blob), "byteLength": len(data),
                      "target": target})
        blob.extend(data)
        acc = {"bufferView": len(views) - 1, "componentType": ctype,
               "count": int(array.shape[0]), "type": kind}
        if minmax:
            acc["min"] = [float(v) for v in array.min(axis=0)]
            acc["max"] = [float(v) for v in array.max(axis=0)]
        accessors.append(acc)
        return len(accessors) - 1

    for slot, (p, n, uv, tri) in enumerate(parts):
        index_type = np.uint16 if len(p) < 65536 else np.uint32
        prims.append({
            "attributes": {
                "POSITION": add(p.astype(np.float32), ARRAY, "VEC3", FLOAT, minmax=True),
                "NORMAL": add(n.astype(np.float32), ARRAY, "VEC3", FLOAT),
                "TEXCOORD_0": add(uv.astype(np.float32), ARRAY, "VEC2", FLOAT),
            },
            "indices": add(tri.reshape(-1).astype(index_type), ELEMENTS, "SCALAR",
                           U16 if index_type is np.uint16 else U32),
            "material": slot,
        })
    gltf = {
        "asset": {"version": "2.0", "generator": "old_road/pack_assets.py"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": name, "mesh": 0}],
        "meshes": [{"name": name, "primitives": prims}],
        "materials": materials,
        "textures": [{"source": i, "sampler": 0} for i in range(len(textures))],
        "samplers": [{"magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 10497}],
        "images": [{"uri": uri} for uri in textures],
        "buffers": [{"uri": f"{name}.bin", "byteLength": len(blob)}],
        "bufferViews": views,
        "accessors": accessors,
    }
    with open(os.path.join(MODELS, f"{name}.bin"), "wb") as f:
        f.write(blob)
    with open(os.path.join(MODELS, f"{name}.gltf"), "w", encoding="utf-8") as f:
        json.dump(gltf, f, indent=1)
        f.write("\n")
    return sum(len(t) for _, _, _, t in parts), len(blob)


TEXTURE_SLOTS = (
    ("pbrMetallicRoughness", "baseColorTexture"),
    ("pbrMetallicRoughness", "metallicRoughnessTexture"),
    (None, "normalTexture"),
)


def pack_asset(source, name, repo, asset, keep, budget, size, written):
    """Packs one model. ``written`` maps source image paths already shrunk
    to their URI, so models from one kit share their textures."""
    base = f"{asset}/1k"
    gltf = json.loads(source.read(repo, f"{base}/{asset}_1k.gltf"))
    blob = b"".join(source.read(repo, f"{base}/{b['uri']}") for b in gltf["buffers"][:1])
    if len(gltf["buffers"]) != 1:
        raise SystemExit(f"{asset}: split buffers aren't supported")
    parts = gather(gltf, blob, keep)
    total = sum(len(t) for _, _, _, t in parts.values())
    out_parts, materials, textures = [], [], []
    for mat_index, part in sorted(parts.items()):
        share = None if budget is None else max(16, budget * len(part[3]) // total)
        out_parts.append(simplify(part, share))
        src = gltf["materials"][mat_index]
        mat = {"name": src.get("name", name)}
        pbr = {k: v for k, v in src.get("pbrMetallicRoughness", {}).items()
               if k in ("baseColorFactor", "metallicFactor", "roughnessFactor")}
        mat["pbrMetallicRoughness"] = pbr
        for group, slot in TEXTURE_SLOTS:
            info = (src.get(group, {}) if group else src).get(slot)
            if info is None:
                continue
            image = gltf["images"][gltf["textures"][info["index"]]["source"]]["uri"]
            key = f"{repo}/{base}/{image}"
            if key not in written:
                file = os.path.splitext(os.path.basename(image))[0].replace("_1k", "") + ".jpg"
                shrink(source.read(repo, f"{base}/{image}"), size,
                       os.path.join(MODELS, "textures", file))
                written[key] = f"textures/{file}"
            uri = written[key]
            if uri not in textures:
                textures.append(uri)
            ref = {"index": textures.index(uri)}
            if slot == "normalTexture" and "scale" in info:
                ref["scale"] = info["scale"]
            (mat.setdefault(group, {}) if group else mat)[slot] = ref
        materials.append(mat)
    tris, size_bytes = write_model(name, out_parts, materials, textures)
    print(f"{name:14s} {total:7d} -> {tris:6d} triangles, {size_bytes / 1024:6.0f} KiB of geometry")


def pack_ground(source, name, repo, asset, size):
    """Shrinks a ground texture's colour map into ``ground/<name>.jpg``."""
    path = f"{asset}/1k/{asset}_diff_1k.jpg"
    if path not in source.manifest(repo):
        path = next(p for p in source.manifest(repo) if p.startswith(f"{asset}/1k/")
                    and "_diff_" in p)
    shrink(source.read(repo, path), size, os.path.join(GROUND, f"{name}.jpg"), quality=85)
    print(f"{name:14s} ground texture from {asset}")


def fetch_github(repo, path, sha256):
    """A file from a GitHub repository (cached), checked against ``sha256``."""
    cached = os.path.join(CACHE, repo, path)
    if os.path.isfile(cached):
        with open(cached, "rb") as f:
            data = f.read()
    else:
        url = f"https://api.github.com/repos/{repo}/contents/{path}"
        headers = {"Accept": "application/vnd.github.raw", "User-Agent": "automata-old-road"}
        if os.environ.get("GITHUB_TOKEN"):
            headers["Authorization"] = f"Bearer {os.environ['GITHUB_TOKEN']}"
        with urllib.request.urlopen(urllib.request.Request(url, headers=headers)) as r:
            data = r.read()
        os.makedirs(os.path.dirname(cached), exist_ok=True)
        with open(cached, "wb") as f:
            f.write(data)
    if hashlib.sha256(data).hexdigest() != sha256:
        raise SystemExit(f"{repo}/{path} doesn't match its SHA-256; delete {CACHE}")
    return cached


def pack_mannequin(local=None):
    """Packs ``models/mannequin.glb`` with :data:`CLIPS`, recoloured."""
    sys.path.insert(0, os.path.join(HERE, "..", "pose_studio"))
    from pack_mannequin import pack

    paths = {}
    for path, sha in UAL_FILES.items():
        paths[path] = (os.path.join(local, path) if local
                       else fetch_github(UAL_REPO, path, sha))
    src = paths["glTF/AnimationLibrary_Godot_Standard.gltf"]
    out = os.path.join(MODELS, "mannequin.glb")
    pack(src, out, set(CLIPS))
    with open(out, "rb") as f:
        glb = f.read()
    (json_len,) = struct.unpack_from("<I", glb, 12)
    gltf = json.loads(glb[20:20 + json_len])
    for mat in gltf["materials"]:
        pbr = mat.setdefault("pbrMetallicRoughness", {})
        pbr["baseColorFactor"] = MANNEQUIN_COLORS.get(mat.get("name"), [0.8, 0.8, 0.8, 1.0])
        pbr["roughnessFactor"] = 0.8
    js = json.dumps(gltf, separators=(",", ":")).encode()
    while len(js) % 4:
        js += b" "
    rest = glb[20 + json_len:]
    with open(out, "wb") as f:
        f.write(struct.pack("<III", 0x46546C67, 2, 12 + 8 + len(js) + len(rest)))
        f.write(struct.pack("<II", len(js), 0x4E4F534A))
        f.write(js)
        f.write(rest)
    print(f"{'mannequin':14s} {len(CLIPS)} clips, {os.path.getsize(out) / 1024:.0f} KiB")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--from", dest="local", help="a folder of zuujis-cc0 mirror clones")
    parser.add_argument("--ual", help="a clone of the Universal Animation Library mirror")
    parser.add_argument("names", nargs="*", help="only these models (default: all)")
    args = parser.parse_args(argv)
    source = Source(args.local)
    os.makedirs(MODELS, exist_ok=True)
    written = {}
    if not args.names or "mannequin" in args.names:
        pack_mannequin(args.ual)
    for name, (repo, asset, keep, budget, size) in ASSETS.items():
        if not args.names or name in args.names:
            pack_asset(source, name, repo, asset, keep, budget, size, written)
    for name, (repo, asset, size) in GROUNDS.items():
        if not args.names or name in args.names:
            pack_ground(source, name, repo, asset, size)


if __name__ == "__main__":
    sys.exit(main())
