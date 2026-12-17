# Physics snapshots and the step counter (H3a): a falling ball is saved,
# falls on, and is rewound; the rewound world steps on bit for bit (the
# same fingerprint at the same step number) in Oberon's Play and in
# run_scene alike.


def update(entity, ctx):
    s = entity.state
    n = s["n"] = s.get("n", 0) + 1
    p = ctx.physics
    a = entity.attributes
    ball = ctx.scene.find("Ball")
    y = ball.transform.position[1]

    # Every step's fingerprint the first time through; after the restore,
    # the same steps must come out the same.
    seen = s.setdefault("seen", {})
    if "restored" not in s:
        seen[p.step] = p.hash()
    elif p.step in seen:
        s["compared"] = s.get("compared", 0) + 1
        if seen[p.step] != p.hash():
            s["differs"] = True

    if n == 1:
        h = p.hash()
        a["hash_hex"] = len(h) == 16 and all(c in "0123456789abcdef" for c in h)
        s["first"] = p.step
    elif n == 4:
        # Taken where this frame's physics changes land: its step number
        # is known once the frame is over.
        s["snap"] = p.snapshot()
        a["pending"] = s["snap"].step is None
        s["snap_y"] = y
    elif n == 6:
        a["taken"] = s["snap"].step is not None and s["snap"].step >= s["first"]
    elif n == 40:
        a["fell"] = y < s["snap_y"] - 1.0
        s["before"] = p.step
        p.restore(s["snap"])
        s["restored"] = True
    elif n == 42:
        a["rewound"] = p.step < s["before"] and p.step >= s["snap"].step
        a["back_up"] = y > s["snap_y"] - 0.5
    elif n == 45:
        a["replayed"] = s.get("compared", 0) >= 2 and not s.get("differs", False)
        try:
            p.restore("not a snapshot")
            a["bad_restore"] = "accepted"
        except TypeError:
            a["bad_restore"] = "TypeError"
