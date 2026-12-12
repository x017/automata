"""watcher: hears hits on the message channels."""


def start(entity, ctx):
    entity.attributes["heard"] = ""
    ctx.subscribe("*:hit:*", lambda m: entity.attributes.__setitem__(
        "heard", entity.attributes["heard"] + m.channel + ";"))
