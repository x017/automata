#!/usr/bin/env python3
"""Writes Curtain Call: a little theatre whose opening is a cutscene.

    python examples/oberon/curtain_call/build_level.py   # then open it in Oberon
    cargo run -p oberon --release examples/oberon/curtain_call/level.ron

The **Director** entity's Cutscene Player plays ``cutscenes/opening.cutscene.ron``
when the game starts. Over eight seconds the cutscene:

* fades in from black on a wide shot of the stage, dims the house lights
  (a Visibility track hides them) and raises the curtain and the
  spotlight (an inline keyframe clip);
* shows the Actor, hidden until then, with a thump as the curtain
  reaches the top;
* blends the camera to a close-up through the **Close Up** marker while
  the Actor waves (an Animation track playing ``anims/wave.clip.ron``),
  with subtitles;
* fires an ``applause`` event, which the Stage Manager's script hears on
  ``cutscene:applause`` and answers by bringing the house lights back up;
* brings cinema bars in once the fade is done, and takes them out again
  before the end (a Letterbox track);
* cuts back to the wide shot, where a second, short cutscene plays inside
  this one (``cutscenes/applause.cutscene.ron``, on a Cutscene track): an
  "(Applause)" line and a ``bow`` event the Stage Manager counts;
* dips to black before handing back to the game's camera.

Enter, Space, or a gamepad's Start or A skips it to its end state. When it
ends, the Stage Manager offers an encore: press **R** to play it again.

The mannequin is Quaternius' CC0 Universal Animation Library model, and the
wave is Pose Studio's bone-key clip. See ``CREDITS.md``.
"""

import os

import automata as at

HERE = os.path.dirname(os.path.abspath(__file__))
MODEL = "models/mannequin.glb"
OPENING = "cutscenes/opening.cutscene.ron"
APPLAUSE = "cutscenes/applause.cutscene.ron"

STAGE = (0.33, 0.24, 0.17, 1.0)
HALL = (0.16, 0.15, 0.16, 1.0)
WALL = (0.24, 0.2, 0.22, 1.0)
VELVET = (0.48, 0.05, 0.07, 1.0)

# The curtain hangs in front of the stage, then flies up out of sight.
CURTAIN_DOWN = (0.0, 1.75, 1.2)
CURTAIN_UP = (0.0, 5.2, 1.2)
ACTOR_AT = (0.0, 0.5, 0.0)

WIDE_EYE = (0.0, 2.4, 9.0)
WIDE_TARGET = (0.0, 1.5, 0.0)

HOUSE_LIGHTS = ("House Light L", "House Light R")


def applause():
    """The short cutscene the opening plays inside itself at 6.3 s."""
    return (
        at.Cutscene(1.2)
        .subtitle(0.0, "(Applause)", 1.2)
        .event(0.3, "bow")
    )


def opening():
    """The opening cutscene (8 s)."""
    # Curtain and spotlight move on one inline keyframe clip; its tracks
    # name the entities they animate.
    rise = at.Clip(length=3.0, looping=False)
    rise.key("transform.position", 0.0, CURTAIN_DOWN, target="Curtain")
    rise.key("transform.position", 2.0, CURTAIN_UP, ease="in_out_cubic", target="Curtain")
    rise.key("point_light.intensity", 0.0, 0.0, target="Spotlight")
    rise.key("point_light.intensity", 2.5, 9.0, ease="out_quad", target="Spotlight")
    cut = (
        at.Cutscene(8.0)
        .shot(0.0, eye=WIDE_EYE, target=WIDE_TARGET, fov=45.0)
        .shot(3.4, through="Close Up", blend=1.6, ease="in_out_sine")
        .shot(6.3, eye=WIDE_EYE, target=WIDE_TARGET, fov=45.0)
        .fade(0.0, (0.0, 0.0, 0.0, 1.0))
        .fade(1.2, (0.0, 0.0, 0.0, 0.0))
        .fade(7.3, (0.0, 0.0, 0.0, 0.0))
        .fade(7.7, (0.0, 0.0, 0.0, 1.0), ease="in_quad")
        .fade(8.0, (0.0, 0.0, 0.0, 0.0))
        .keyframes(rise, start=0.8)
        .show(1.6, "Actor")
        .sound(2.8, "sounds/thump.ogg", volume=0.8)
        .play(3.6, "Actor", clip="wave", fade=0.3, looping=True)
        .play(6.0, "Actor", clip="Idle_Loop", fade=0.5, looping=True)
        .subtitle(1.4, "The curtain rises.", 1.8)
        .subtitle(4.0, "Good evening, and welcome!", 2.2)
        .event(5.6, "applause")
        .letterbox(1.2, 0.0)
        .letterbox(2.2, 1.0, ease="in_out_sine")
        .letterbox(6.8, 1.0)
        .letterbox(7.6, 0.0, ease="in_out_sine")
        .cutscene(6.3, APPLAUSE)
    )
    for name in HOUSE_LIGHTS:
        cut.hide(0.8, name)
    return cut


def box(name, position, scale, color, **surface):
    return (
        at.Entity(name)
        .add(at.Transform(position=position, scale=scale))
        .add(at.MeshRenderer.cube(size=1.0, color=color, **surface))
    )


def build():
    scene = at.Scene()
    scene.add(at.Entity("Environment").add(at.Environment.preset("night")))
    scene.add(at.Entity("Moonlight").add(at.DirectionalLight(
        direction=(-0.3, -1.0, -0.4), color=(0.5, 0.55, 0.75), ambient=0.12)))
    scene.add(box("Hall Floor", (0.0, -0.05, 4.0), (12.0, 0.1, 12.0), HALL, roughness=0.9))
    scene.add(box("Stage", (0.0, 0.25, -0.5), (8.0, 0.5, 4.0), STAGE, roughness=0.6))
    scene.add(box("Back Wall", (0.0, 3.0, -2.6), (12.0, 6.0, 0.2), WALL, roughness=0.95))
    scene.add(box("Proscenium", (0.0, 5.6, 1.3), (8.4, 1.2, 0.3), VELVET, roughness=0.8))
    scene.add(box("Curtain", CURTAIN_DOWN, (7.6, 3.0, 0.12), VELVET, roughness=0.85))
    scene.add(
        at.Entity("Actor")
        .add(at.Transform(position=ACTOR_AT))
        .add(at.MeshRenderer.model(MODEL))
        .add(at.Animation("Idle_Loop", play_on_start=True,
                          clip_files=["anims/wave.clip.ron"]))
        # Off stage until the cutscene shows her.
        .add(at.Hidden())
    )
    scene.add(
        at.Entity("Spotlight")
        .add(at.Transform(position=(0.0, 3.6, 2.2)))
        .add(at.PointLight(color=(1.0, 0.92, 0.78), intensity=0.0, range=8.0))
    )
    for name, x in zip(HOUSE_LIGHTS, (-4.5, 4.5)):
        scene.add(
            at.Entity(name)
            .add(at.Transform(position=(x, 3.5, 5.0)))
            .add(at.PointLight(color=(1.0, 0.85, 0.65), intensity=7.0, range=10.0))
        )
    # The close-up looks along the marker's -Z: at the Actor's face.
    scene.add(at.Entity("Close Up").add(at.Transform(position=(0.25, 2.0, 2.3))))
    scene.add(
        at.Entity("Director")
        .add(at.Transform())
        .add(at.CutscenePlayer(OPENING, play_on_start=True))
    )
    manager = at.Entity("Stage Manager").add(at.Transform())
    manager.script = "scripts/stage_manager.py"
    scene.add(manager)
    scene.add(
        at.Entity("Main Camera")
        .add(at.Transform(position=(0.0, 2.2, 10.0)))
        .add(at.Camera3D(position=(0.0, 2.2, 10.0), target=(0.0, 1.4, 0.0), fov=50.0))
    )
    return scene


def main():
    opening().save(os.path.join(HERE, OPENING))
    applause().save(os.path.join(HERE, APPLAUSE))
    path = os.path.join(HERE, "level.ron")
    build().save(path)
    print(f"wrote {path}")


if __name__ == "__main__":
    main()
