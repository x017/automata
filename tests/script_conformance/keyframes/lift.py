"""Keyframe clips: both runners play clip files on start, fire their events
and take play requests for them."""


def start(entity, ctx):
    entity.attributes["clips"] = len(entity.animation.clips)
    entity.attributes["heard"] = ""


def on_animation_event(entity, ctx, name):
    entity.attributes["heard"] += name + ";"
    if name == "arrived":
        entity.animation.play("sink")
