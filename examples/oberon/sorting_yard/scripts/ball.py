"""Every ball runs this: one that falls off the world despawns itself."""


def update(entity, ctx):
    if entity.transform.position[1] < -10.0:
        entity.despawn()
