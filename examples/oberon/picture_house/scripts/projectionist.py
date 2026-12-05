"""Runs the Picture House's videos.

The intro plays by itself (its Video Player has Play On Start); any key or
click skips it. Once it's over, the TV is yours:

- P pauses and resumes the TV,
- B jumps the TV back to the start,
- I runs the intro again, as a cutscene.

The ``intro`` attribute says how the intro ended: ``"watched"`` or
``"skipped"``.
"""


def update(entity, ctx):
    intro = ctx.scene.find("Intro")
    tv = ctx.scene.find("Screen")
    if intro is None or tv is None:
        return
    film = intro.video
    if film.playing:
        # The intro covers the screen and takes the keys (to skip it).
        return
    if film.finished:
        entity.attributes["intro"] = "skipped" if film.skipped else "watched"

    screen = tv.video
    if ctx.input.just_pressed("p"):
        if screen.paused:
            screen.resume()
        else:
            screen.pause()
    if ctx.input.just_pressed("b"):
        screen.seek(0.0)
    if ctx.input.just_pressed("i"):
        film.play()

    state = "paused" if screen.paused else "playing"
    hud = ctx.hud
    hud.text(f"TV {state} · {screen.time:.1f} / {screen.duration:.1f} s", 24, 24, size=20)
    hud.text("P pause / resume   B back to the start   I the intro again",
             24, 52, size=16, color=(0.8, 0.78, 0.74, 1.0))
