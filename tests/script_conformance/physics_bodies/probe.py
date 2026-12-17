# Bodies and the world from ctx.physics: impulses, forces, velocities,
# gravity, body counts, queued rays and the engine's general shape calls,
# answered the same by Oberon's Play (its bridge sends the changes back to
# Play's physics) and by run_scene.


def update(entity, ctx):
    s = entity.state
    n = s.get("n", 0)
    s["n"] = n + 1
    p = ctx.physics
    crate = ctx.scene.find("Crate")
    ball = ctx.scene.find("Ball")
    out = entity.attributes
    if n == 1:
        out["gravity_y"] = p.gravity()[1]
        out["bodies"] = p.body_count()
        out["bodies_2d"] = ctx.physics2d.body_count()
        out["ground"] = "" if p.ground(crate) is None else "?"
        out["zone"] = p.zone_force(crate)[1]
        p.apply_impulse(crate, (2.0, 0.0, 0.0))
        above = crate.transform.position
        s["ray"] = p.cast_ray((above[0], above[1] + 5.0, above[2]), (0, -1, 0), 20.0)
    elif n == 2:
        hit = p.ray_result(s["ray"])
        out["ray"] = "" if hit is None else hit.entity.name
        overlaps = p.overlap("sphere", [1.0], crate.transform.position)
        out["overlap"] = ",".join(e.name for e in overlaps)
        cast = p.cast_shape("box", [0.25, 0.25, 0.25], (0, 15, 0), (0, -1, 0), 20.0)
        out["cast"] = "" if cast is None else cast.entity.name
    elif n == 8:
        out["vx"] = p.velocity(crate)[0]
        p.set_velocity(crate, (0.0, 0.0, 0.0))
        p.set_gravity((0.0, -2.0, 0.0))
        s["ball_vy"] = p.velocity(ball)[1]
    elif n == 14:
        out["vx_after"] = p.velocity(crate)[0]
        out["gravity_after"] = p.gravity()[1]
        # The ball now falls at 2 m/s² instead of 9.81: over these six
        # frames its speed grew by about 0.2 m/s, not 1. (In Play a
        # script's changes land a frame later, so it's about 0.33 there.)
        dv = s["ball_vy"] - p.velocity(ball)[1]
        out["ball_slower"] = 0.18 <= dv < 0.36
        p.apply_force(crate, (0.0, 0.0, 60.0))  # 60 N on 1 kg for one step
    elif n == 20:
        out["vz"] = p.velocity(crate)[2]
        out["done"] = True
