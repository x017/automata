"""Keeps a log of the storm on the Weather Director: the most rain and wind
it has seen, the lightning strikes so far, and the preset the weather is
heading to (``None`` between presets). Scripts read the weather with
``ctx.weather``; this one only watches."""


def start(entity, ctx):
    entity.attributes["most_rain"] = 0.0
    entity.attributes["most_wind"] = 0.0
    entity.attributes["strikes"] = 0


def update(entity, ctx):
    now = ctx.weather.current
    a = entity.attributes
    a["most_rain"] = max(a["most_rain"], now["rain"])
    a["most_wind"] = max(a["most_wind"], now["wind"])
    a["strikes"] = ctx.weather.strikes
    a["heading_to"] = ctx.weather.preset or "custom"
