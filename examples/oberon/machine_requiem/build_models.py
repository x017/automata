#!/usr/bin/env python3
"""Builds Machine Requiem's own props with Blender and exports them as GLB.

    blender --background --python examples/oberon/machine_requiem/build_models.py

Requires Blender on PATH (the MCP server isn't needed: Blender runs
headless). Outputs ``models/blade.glb`` and ``models/pod.glb``.

The cast itself (Echo, the machines, the Garden Engine) is CC0 art from
Quaternius, kept in ``models/`` as shipped GLB files; see ``CREDITS.md``.
This script only makes the two props that no pack provided.
"""

import math
import os

import bpy

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "models")


# ----- materials -----------------------------------------------------------


def material(name, color, metallic=0.0, roughness=0.6, emission=None, strength=0.0):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    bsdf = next(n for n in m.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    set_input(bsdf, ("Base Color",), (*color, 1.0))
    set_input(bsdf, ("Metallic",), metallic)
    set_input(bsdf, ("Roughness",), roughness)
    if emission is not None:
        set_input(bsdf, ("Emission Color", "Emission"), (*emission, 1.0))
        set_input(bsdf, ("Emission Strength",), strength)
    return m


def set_input(bsdf, names, value):
    for name in names:
        if name in bsdf.inputs:
            bsdf.inputs[name].default_value = value
            return


# ----- primitives ----------------------------------------------------------


def _finish(ob, name, mat, smooth=False):
    ob.name = name
    bpy.ops.object.transform_apply(location=False, rotation=True, scale=True)
    ob.data.materials.append(mat)
    if smooth:
        bpy.ops.object.shade_smooth()
    return ob


def cube(name, size, loc, mat, rot=(0.0, 0.0, 0.0)):
    bpy.ops.mesh.primitive_cube_add(size=1, location=loc, rotation=rot)
    ob = bpy.context.active_object
    ob.scale = size
    return _finish(ob, name, mat)


def sphere(name, radius, loc, mat, scale=(1.0, 1.0, 1.0), segments=16, rings=10):
    bpy.ops.mesh.primitive_uv_sphere_add(segments=segments, ring_count=rings,
                                        radius=radius, location=loc)
    ob = bpy.context.active_object
    ob.scale = scale
    return _finish(ob, name, mat, smooth=True)


def cylinder(name, radius, depth, loc, mat, rot=(0.0, 0.0, 0.0), vertices=12,
             radius2=None):
    if radius2 is None:
        bpy.ops.mesh.primitive_cylinder_add(vertices=vertices, radius=radius,
                                            depth=depth, location=loc,
                                            rotation=rot)
    else:
        bpy.ops.mesh.primitive_cone_add(vertices=vertices, radius1=radius,
                                        radius2=radius2, depth=depth,
                                        location=loc, rotation=rot)
    ob = bpy.context.active_object
    return _finish(ob, name, mat)


def torus(name, major, minor, loc, mat, rot=(0.0, 0.0, 0.0)):
    bpy.ops.mesh.primitive_torus_add(major_radius=major, minor_radius=minor,
                                    location=loc, rotation=rot,
                                    major_segments=24, minor_segments=8)
    ob = bpy.context.active_object
    return _finish(ob, name, mat)


# ----- scene plumbing ------------------------------------------------------


def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def export(name, parts):
    bpy.ops.object.select_all(action="DESELECT")
    for ob in parts:
        ob.select_set(True)
    bpy.context.view_layer.objects.active = parts[0]
    bpy.ops.object.join()
    joined = bpy.context.active_object
    joined.name = name
    bpy.ops.object.select_all(action="DESELECT")
    joined.select_set(True)
    bpy.context.view_layer.objects.active = joined
    os.makedirs(OUT, exist_ok=True)
    path = os.path.join(OUT, name + ".glb")
    bpy.ops.export_scene.gltf(filepath=path, export_format="GLB",
                             use_selection=True)
    print(f"wrote {path}")


# ----- the props -----------------------------------------------------------


def build_blade():
    """Echo's sword: long axis along +Y (the engine's Z after export)."""
    reset()
    steel = material("Blade Steel", (0.75, 0.76, 0.78), 0.9, 0.25)
    edge = material("Blade Edge", (0.7, 0.9, 1.0), 0.2, 0.2,
                    emission=(0.5, 0.8, 1.0), strength=3.0)
    dark = material("Blade Grip", (0.05, 0.05, 0.055), 0.2, 0.7)
    parts = [
        cube("Blade", (0.055, 1.0, 0.014), (0.0, 0.15, 0.0), steel),
        cube("Edge Glow", (0.012, 1.0, 0.018), (0.0, 0.15, 0.002), edge),
        cylinder("Tip", 0.04, 0.16, (0.0, 0.73, 0.0), steel,
                 rot=(-math.pi / 2, 0.0, 0.0), radius2=0.0),
        cube("Guard", (0.18, 0.05, 0.06), (0.0, -0.38, 0.0), dark),
        cylinder("Grip", 0.025, 0.24, (0.0, -0.55, 0.0), dark,
                 rot=(math.pi / 2, 0.0, 0.0)),
        sphere("Pommel", 0.035, (0.0, -0.68, 0.0), steel),
    ]
    export("blade", parts)


def build_pod():
    """The little support pod: a dark shell, a ring and one cyan eye."""
    reset()
    dark = material("Pod Shell", (0.08, 0.08, 0.09), 0.5, 0.4)
    metal = material("Pod Metal", (0.3, 0.3, 0.32), 0.9, 0.3)
    eye = material("Pod Eye", (0.4, 0.9, 1.0), 0.0, 0.2,
                   emission=(0.3, 0.8, 1.0), strength=4.0)
    parts = [
        sphere("Body", 0.12, (0.0, 0.0, 0.0), dark, scale=(1.0, 1.0, 0.9)),
        torus("Ring", 0.16, 0.02, (0.0, 0.0, 0.0), metal,
              rot=(math.pi / 2, 0.0, 0.0)),
        sphere("Eye", 0.05, (0.0, 0.1, 0.02), eye),
        cylinder("Nozzle", 0.05, 0.1, (0.0, 0.0, -0.13), metal, radius2=0.02),
    ]
    for angle in (0.0, 2.0 * math.pi / 3.0, 4.0 * math.pi / 3.0):
        parts.append(
            cube(f"Fin {angle:.1f}", (0.03, 0.1, 0.05),
                 (0.11 * math.cos(angle), 0.11 * math.sin(angle), -0.02),
                 metal, rot=(0.0, 0.0, angle)))
    export("pod", parts)


if __name__ == "__main__":
    build_blade()
    build_pod()
