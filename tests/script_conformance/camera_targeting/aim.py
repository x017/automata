"""aim: picks what's nearest the middle and in sight, steps right, checks
line of sight through a wall, then keeps two targets in frame."""

FOES = ("Left", "Middle", "Right", "Hidden")


def update(entity, ctx):
    cam = ctx.camera
    a = entity.attributes
    frame = ctx.time.frame
    if frame == 2:
        a["first"] = cam.pick(FOES) or ""
        a["no_sight_check"] = cam.pick(FOES, in_sight=False) or ""  # behind the wall, nearer the middle
    if frame == 3:
        a["stepped"] = cam.pick(FOES, current=a["first"], step="right") or ""
        a["past_last"] = cam.pick(FOES, current="Right", step="right") is None
        a["left_of_middle"] = cam.pick(FOES, current="Middle", step="left") or ""
    if frame == 4:
        a["hidden_seen"] = cam.can_see("Hidden")
        a["right_seen"] = cam.can_see("Right")
        x, y = cam.to_screen("Middle")
        a["middle_right_of_centre"] = x > ctx.hud.size[0] / 2
        a["behind"] = cam.to_screen((0, 1, 30)) is None
    if frame == 5:
        cam.frame(["Left", ("Right", 1.0, 1.0)], direction=(0, -0.5, -1), smooth=0)
    if frame == 6:
        a["fits"] = all(0 < cam.to_screen(n)[0] < ctx.hud.size[0] for n in ("Left", "Right"))
        a["target_x"] = round(cam.target[0], 3)
