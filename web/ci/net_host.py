"""The native side of the browser multiplayer tests (web.yml, ROADMAP F1f,
F1g).

Hosts Net Lobby headless at 60 frames a second on PORT (UDP, and
WebSockets on the same TCP port, which the browser joins), as player
"Native" ($LOBBY_NAME), waving once someone joins. PORT `relay` hosts
through the relay in $AUTOMATA_NET_RELAY instead (the lobby says the join
code), and `join:ADDRESS` joins ADDRESS (or a join code) as a player.
Runs until the file STOP appears (or LIMIT seconds pass), then writes the
lobby's report (who joined, the emotes, the chat) to REPORT as JSON. Its
`lobby: ...` lines go to stdout.

    python web/ci/net_host.py LEVEL PORT REPORT STOP [LIMIT]
"""

import os
import sys
import time

import automata as at


def main(argv):
    level, port, report, stop = argv[:4]
    limit = float(argv[4]) if len(argv) > 4 else 300.0
    if port.startswith("join:"):
        os.environ["LOBBY_JOIN"] = port[len("join:"):]
    else:
        os.environ["LOBBY_HOST"] = port
    os.environ.setdefault("LOBBY_NAME", "Native")
    os.environ.update(LOBBY_WAVE="1", LOBBY_REPORT=report)
    started = time.monotonic()

    def watch(ctx):
        if ctx.time.frame == 1:
            what = (f"joining {port[5:]}" if port.startswith("join:") else
                    "hosting through the relay" if port == "relay" else f"hosting on port {port}")
            print(f"net_host: {what}", flush=True)
        if ctx.time.frame % 15 == 0:
            if os.path.exists(stop) or time.monotonic() - started > limit:
                ctx.quit()

    frames = at.run_scene(level, headless=True, target_fps=60, update=watch)
    print(f"net_host: stopped after {frames} frames", flush=True)


if __name__ == "__main__":
    main(sys.argv[1:])
