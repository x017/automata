# Replays (H3b): what scripts see of ctx.replay, in Oberon's Play and in
# run_scene alike: an idle run, its frame count, what playing a missing or
# broken file raises, and the run's seeded ctx.random.


def update(entity, ctx):
    a = entity.attributes
    r = ctx.replay
    n = ctx.time.frame
    if n == 1:
        a["idle"] = not r.recording and not r.playing and r.length is None
        try:
            r.play("no_such.replay")
            a["missing"] = "played"
        except FileNotFoundError:
            a["missing"] = "FileNotFoundError"
        try:
            r.play("broken.replay")
            a["broken"] = "played"
        except ValueError as exc:
            a["broken"] = type(exc).__name__
        a["random_ok"] = 0.0 <= ctx.random.random() < 1.0
        a["still_idle"] = not r.playing
    a["frames_match"] = a.get("frames_match", True) and r.frame == n
    a["frames"] = r.frame
