"""brick: takes its colour from the "colour" attribute the game spawned it
with. (A spawned entity's components, like its sprite, exist from its
first frame, when start runs, not straight after the spawn call.)"""


def start(entity, ctx):
    entity.sprite.color = entity.attributes["colour"]
