def start(entity, ctx):
    entity.attributes["started"] = True


def update(entity, ctx):
    entity.attributes["ticks"] = entity.attributes.get("ticks", 0) + 1
