"""hopper: drops pellets on to the gate and counts how many get through.

Its ``prefab`` attribute picks the pellet: plain, or Fast (continuous
collision). Every ``interval`` seconds it drops one. Pellets fall with 30
times gravity, so they reach the gate at about 90 units a second, more than
a cell per physics step. A pellet that ends up below ``gate_y`` got
through: ``passed`` counts those, ``dropped`` all of them. Each pellet is
cleared after ``LIFETIME`` seconds. The HUD shows both counts, top right.
"""

LIFETIME = 2.0


def start(entity, ctx):
    entity.state["pellets"] = []  # [handle, age, counted]
    entity.state["clock"] = 0.0
    entity.attributes["dropped"] = 0
    entity.attributes["passed"] = 0


def update(entity, ctx):
    st, a = entity.state, entity.attributes
    dt = ctx.time.delta

    keep = []
    for p, age, counted in st["pellets"]:
        if ctx.scene.by_id(p.id) is not p:
            continue  # gone
        if not counted and p.transform.position[1] < a["gate_y"] - 0.4:
            counted = True
            a["passed"] = a["passed"] + 1
        if age + dt > LIFETIME:
            p.despawn()
            continue
        keep.append([p, age + dt, counted])
    st["pellets"] = keep

    st["clock"] += dt
    if st["clock"] >= a.get("interval", 0.25):
        st["clock"] = 0.0
        x, y, _ = entity.transform.position
        p = ctx.scene.spawn(
            a["prefab"],
            position=(x, y - 0.6, 0.0),
            name=f"{entity.name} Pellet {a['dropped'] + 1}",
        )
        st["pellets"].append([p, 0.0, False])
        a["dropped"] = a["dropped"] + 1

    row = 0 if entity.name.startswith("Plain") else 1
    ctx.hud.text(
        f"{entity.name}: {a['passed']} of {a['dropped']} got through",
        1256, 30 + 30 * row, size=20, align="right", shadow=True,
    )
