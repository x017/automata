"""ctx.net offline: messages to everyone or the server loop back next frame."""


def heard(entity, m):
    a = entity.attributes
    a["heard"] = a.get("heard", 0) + 1
    a["last"] = m.data["n"]
    a["sender"] = m.sender
    a["heard_on"] = entity.state["n"]  # the last update before: so next frame


def start(entity, ctx):
    ctx.subscribe("net:ping", lambda m: heard(entity, m))


def update(entity, ctx):
    st, a, net = entity.state, entity.attributes, ctx.net
    n = st["n"] = st.get("n", 0) + 1
    if n == 1:
        a["mode"] = net.mode
        a["offline"] = net.offline and not net.connected
        a["me"] = net.me
        a["players"] = len(net.players)
        net.send("ping", {"n": 1})
        net.send("ping", {"n": 2}, to="others")  # nobody else: dropped
        try:
            net.send("player_joined")  # the network's own channel
            a["bad_name_raises"] = False
        except ValueError:
            a["bad_name_raises"] = True
        try:
            net.send("ping", {"f": print})
            a["bad_data_raises"] = False
        except TypeError:
            a["bad_data_raises"] = True
    elif n == 3:
        net.send("ping", {"n": 3}, to="server")
