# Shape casts, overlaps and point tests: the same questions answered by
# Oberon's Play (its bridge asks the editor's collider snapshot) and by
# run_scene (Rapier through the engine), 3D and 2D, with layers and
# sensors.
import math


def names(found):
    return ",".join(e.name for e in found)


def hit_name(hit):
    return hit.entity.name if hit and hit.entity else "none"


def r2(v):
    return tuple(round(c, 2) for c in v)


def update(entity, ctx):
    n = entity.state["n"] = entity.state.get("n", 0) + 1
    if n != 2:  # colliders exist once physics has stepped
        return
    p = ctx.physics
    a = entity.attributes
    me = (0, 1, 0)

    # A ball swept into the wall's face (z = -4.5): it stops 0.25 short.
    hit = p.cast_sphere(me, 0.25, (0, 0, -2), 50, ignore=entity)
    a["sphere"] = hit_name(hit)
    a["sphere_dist"] = round(hit.distance, 2) if hit else -1.0
    a["sphere_normal"] = r2(hit.normal) if hit else (0, 0, 0)
    a["sphere_point"] = r2(hit.point) if hit else (0, 0, 0)
    a["sphere_short"] = p.cast_sphere(me, 0.25, (0, 0, -1), 3) is None
    # The Zone is a sensor: casts go through it.
    a["sensor_skipped"] = p.cast_sphere(me, 0.25, (-1, 0, 0), 50) is None

    # A box swept into the coin (x = 3, radius 0.25), on and off its layer.
    hit = p.cast_box(me, (1, 1, 1), (1, 0, 0), 50)
    a["box"] = hit_name(hit)
    a["box_dist"] = round(hit.distance, 2) if hit else -1.0
    a["box_normal"] = r2(hit.normal) if hit else (0, 0, 0)
    a["box_layer"] = hit_name(p.cast_box(me, (1, 1, 1), (1, 0, 0), 50, layers=["Default"]))
    a["box_pickups"] = hit_name(p.cast_box(me, (1, 1, 1), (1, 0, 0), 50, layers="Pickups"))
    # Turned a quarter about Z, a long thin box leads with its thin side.
    hit = p.cast_box(me, (2, 0.2, 0.2), (1, 0, 0), 50, rotation=(0, 0, math.pi / 2))
    a["turned_dist"] = round(hit.distance, 2) if hit else -1.0
    a["zero_dir"] = p.cast_sphere(me, 0.25, (0, 0, 0)) is None

    # Overlaps: nearest first, sensors left out.
    a["near_wall"] = names(p.overlap_sphere((0, 1, -4), 1.0))
    a["big_box"] = names(p.overlap_box((0, 1, -2.5), (8, 1, 6)))
    a["big_box_pickups"] = names(p.overlap_box((0, 1, -2.5), (8, 1, 6), layers=["Pickups"]))
    a["empty"] = names(p.overlap_sphere((0, 10, 0), 1.0))
    a["ignored"] = names(p.overlap_sphere((3, 1, 0), 0.5, ignore=ctx.scene.find("Coin")))

    # Points.
    a["in_wall"] = names(p.point((0, 1, -5)))
    a["in_air"] = names(p.point((0, 5, 0)))
    a["coin_on_layer"] = names(p.point((3, 1, 0), layers=["Pickups"]))
    a["coin_off_layer"] = names(p.point((3, 1, 0), layers=["Default"]))

    # The 2D world: a circle swept into the block's left face (x = 19.5).
    hit = p.cast_circle((16, 0), 0.5, (1, 0), 50)
    a["circle"] = hit_name(hit)
    a["circle_dist"] = round(hit.distance, 2) if hit else -1.0
    a["circle_normal"] = r2(hit.normal) if hit else (0, 0, 0)
    # A 2D box dropped onto the block's top (y = 0.5).
    hit = p.cast_box((20, 5), (1, 1), (0, -1), 50)
    a["box2d_dist"] = round(hit.distance, 2) if hit else -1.0
    # Turned 90 degrees, a wide flat box falls on its narrow end.
    hit = p.cast_box((20, 5), (2, 1), (0, -1), 50, rotation=math.pi / 2)
    a["box2d_turned"] = round(hit.distance, 2) if hit else -1.0
    a["circle_overlap"] = names(p.overlap_circle((24, 0), 0.1))
    a["wide_2d"] = names(p.overlap_box((22, 0), (6, 1)))
    a["in_block"] = names(p.point((20, 0)))

    # Show Colliders from a script.
    p.debug = True
    a["debug"] = p.debug
