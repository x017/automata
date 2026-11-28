"""Spawning prefabs from a script (`ctx.scene.spawn`)."""


def update(entity, ctx):
    st = entity.state
    n = st["n"] = st.get("n", 0) + 1
    a = entity.attributes
    if n == 1:
        gold = ctx.scene.spawn("prefabs/coin.prefab", position=(1, 2, 3), rotation=(0, 1.5, 0),
                               scale=(2, 2, 2), name="Gold", attributes={"value": 5})
        st["gold"], st["gold_id"] = gold, gold.id
        # The handle works right away and reads back what spawn was given.
        a["handle_name"] = gold.name == "Gold"
        a["handle_pos"] = tuple(gold.transform.position) == (1.0, 2.0, 3.0)
        a["handle_value"] = gold.attributes["value"] == 5
        a["found_now"] = ctx.scene.find("Gold") is gold
        # Writes made this frame are kept.
        gold.transform.position = (1, 2, 4)
        gold.attributes["extra"] = 7
        # Gone before it ever existed.
        ctx.scene.spawn("prefabs/coin.prefab", name="Doomed").despawn()
        try:
            ctx.scene.spawn("prefabs/missing.prefab")
            a["missing_raises"] = False
        except FileNotFoundError:
            a["missing_raises"] = True
        st["plain"] = ctx.scene.spawn("prefabs/coin.prefab", position=(-2, 0, 0))
        st["temp"] = ctx.scene.spawn("prefabs/coin.prefab", name="Temp")
        # Every entity of a prefab, moved together.
        ctx.scene.spawn("prefabs/pair.prefab", position=(10, 0, 0))
    elif n == 2:
        gold = st["gold"]
        a["same_handle"] = ctx.scene.find("Gold") is gold
        a["same_id"] = gold.id == st["gold_id"] and ctx.scene.by_id(gold.id) is gold
        a["prefab_attr"] = gold.attributes.get("kind") == "coin"
        a["plain_name"] = st["plain"].name
        a["pair_right"] = ctx.scene.find("Right") is not None
        # Writes now go straight to the spawned entity.
        gold.transform.position = (1, 2, 5)
    elif n == 3:
        st["temp"].despawn()
