#!/usr/bin/env python3
"""Writes the Picture House: an intro video, then a room with a TV.

    python examples/oberon/picture_house/build_level.py   # then open it in Oberon
    cargo run -p oberon --release examples/oberon/picture_house/level.ron

Two Video Players. **Intro** plays ``videos/intro.webm`` full screen when the
game starts (any key or click skips it). **Screen** is the TV's glass: its
Video Player shows ``videos/tv.webm`` on its mesh, looping. The
Projectionist's script (``scripts/projectionist.py``) pauses the TV, jumps
back, and runs the intro again as a cutscene.

The videos are AV1 in WebM (the intro with a Vorbis sound track), made with
ffmpeg; ``README.md`` has the commands. This script writes the scene.
"""

import os

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))

FLOOR = (0.16, 0.12, 0.11, 1.0)
WALL = (0.32, 0.22, 0.2, 1.0)
CABINET = (0.08, 0.07, 0.07, 1.0)

# The TV's glass: 4:3 like the video, a little in front of the cabinet.
SCREEN_SIZE = (2.4, 1.8)
TV_CENTRE = (0.0, 1.7, -2.0)


def build():
    scene = at.Scene()
    scene.add(at.Entity("Environment").add(at.Environment.preset("dusk")))
    scene.add(
        at.Entity("Moonlight").add(
            at.DirectionalLight(direction=(0.3, -1.0, -0.5), color=(0.55, 0.6, 0.85),
                                ambient=0.18)
        )
    )
    scene.add(
        at.Entity("Floor")
        .add(at.Transform(position=(0.0, -0.05, 0.0), scale=(14.0, 0.1, 14.0)))
        .add(at.MeshRenderer.cube(size=1.0, color=FLOOR, roughness=0.9))
    )
    scene.add(
        at.Entity("Back Wall")
        .add(at.Transform(position=(0.0, 2.5, -2.8), scale=(14.0, 5.0, 0.2)))
        .add(at.MeshRenderer.cube(size=1.0, color=WALL, roughness=0.95))
    )
    x, y, z = TV_CENTRE
    w, h = SCREEN_SIZE
    scene.add(
        at.Entity("TV Cabinet")
        .add(at.Transform(position=(x, y, z - 0.25), scale=(w + 0.5, h + 0.5, 0.5)))
        .add(at.MeshRenderer.cube(size=1.0, color=CABINET, roughness=0.5))
    )
    scene.add(
        at.Entity("TV Stand")
        .add(at.Transform(position=(x, 0.3, z - 0.25), scale=(1.6, 0.6, 0.8)))
        .add(at.MeshRenderer.cube(size=1.0, color=CABINET, roughness=0.6))
    )
    scene.add(
        at.Entity("Screen")
        .add(at.Transform(position=(x, y, z + 0.01), scale=(w, h, 0.02)))
        # White, so the video shows in its own colours; rough, so the lamp
        # doesn't glare on it.
        .add(at.MeshRenderer.cube(size=1.0, color=(1.0, 1.0, 1.0, 1.0), roughness=1.0))
        .add(at.VideoPlayer("videos/tv.webm", target="mesh", play_on_start=True,
                            looping=True))
    )
    scene.add(
        at.Entity("TV Glow")
        .add(at.Transform(position=(x, y, z + 2.2)))
        .add(at.PointLight(color=(0.7, 0.95, 0.85), intensity=6.0, range=6.0))
    )
    scene.add(
        at.Entity("Intro").add(
            at.VideoPlayer("videos/intro.webm", play_on_start=True, fit="contain")
        )
    )
    projectionist = at.Entity("Projectionist")
    projectionist.script = "scripts/projectionist.py"
    scene.add(projectionist)
    scene.add(
        at.Entity("Main Camera")
        .add(at.Transform(position=(0.0, 1.9, 4.2)))
        .add(at.Camera3D(position=(0.0, 1.9, 4.2), target=(0.0, 1.6, -2.0)))
    )
    return scene


if __name__ == "__main__":
    path = os.path.join(HERE, "level.ron")
    build().save(path)
    print(f"wrote {path}")
