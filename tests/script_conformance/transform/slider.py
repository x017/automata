def update(entity, ctx):
    # Only the position, every frame (the runner's fast path).
    x, y, z = entity.transform.position
    entity.transform.position = (x + 1, y, z)
    entity.attributes["seen_x"] = entity.transform.position[0]
