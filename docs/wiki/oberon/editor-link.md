# The editor link

The editor link lets a program on your computer work in the open Oberon
while you watch. It can read the scene, select, change and create
entities, paint tiles, press Play and Stop, read the console and get a
picture of the Scene view. An AI assistant connects through an MCP server.
Your own scripts and test tools can connect too.

Every change it makes is a normal undo step, so **Ctrl+Z** takes it back
like any other edit.

## Turning it on

Open **Settings → AI Link** (Ctrl+, then **AI Link**) and turn on **Editor
link**. It's off until you do.

| Setting | What it does |
|---|---|
| **Editor link** | Starts and stops the link. |
| **Status** | Whether it's listening, on which port, and how many tools are connected. |
| **Port** | Where it listens on `127.0.0.1` (7850 unless you change it). Pick another port when something else uses 7850. |
| **Token** | The password tools must give. Oberon makes one the first time the link starts. **Copy** puts it on the clipboard. **New token** replaces it, and tools using the old one are disconnected. |
| **Connection file** | Where tools find the port and token (see below). |

While the link is on, the status bar shows an **AI link** badge on the
right. A grey dot means no tool is connected. A green dot with a number
shows how many are. A red dot means the link couldn't start; hover over it
to see why. Click the badge to open the settings.

The Console notes when a tool connects or disconnects, and when a
connection is refused and why.

## Safety

- It listens on `127.0.0.1` only. Other computers can't reach it.
- Every connection needs the token. A missing or wrong one is refused, and
  Oberon compares tokens in constant time, so timing doesn't give it away.
- Web pages are refused. A browser always sends an `Origin` header, and
  the link turns down any request that has one, so a website you visit
  can't drive your editor.
- The scene can't be changed while the game plays. Edits are refused with
  "call play.stop first".
- `scene.save` writes only `.ron` files inside the open project.

## Connecting

While the link runs, Oberon writes `link.json` next to its preferences:
`~/.config/oberon/link.json`, or `$XDG_CONFIG_HOME/oberon/link.json` when
that is set. On Unix only your user can read it, because it holds the
token. Oberon deletes it when the link stops.

```json
{"name": "oberon", "version": "0.1.0", "protocol": 1,
 "subprotocol": "oberon-link.1", "host": "127.0.0.1", "port": 7850,
 "url": "ws://127.0.0.1:7850/", "token": "3f9c…", "pid": 41234,
 "scene": "/home/me/game/scenes/main.ron"}
```

Open a WebSocket to `url`. Send the token as `Authorization: Bearer
<token>`, or add `?token=<token>` to the URL. You can also ask for the
`oberon-link.1` subprotocol: if a later Oberon speaks a different version,
the handshake fails with a message that says which one it speaks.

A refused handshake gets an HTTP status with a plain-text reason, such as
401 "wrong token for Oberon" or 403 "web pages can't connect to Oberon".

[Puck](puck.md#the-open-editor) connects exactly this way, so an AI
assistant can drive the open editor with nothing to set up but the
Settings switch. If an editor is killed, its `link.json` can stay behind;
its `pid` tells a tool whether that editor is still running.

A complete client in Python, using the `websockets` package:

```python
import asyncio, base64, json, pathlib, websockets

async def main():
    info = json.loads((pathlib.Path.home() / ".config/oberon/link.json").read_text())
    async with websockets.connect(
        info["url"],
        additional_headers={"Authorization": f"Bearer {info['token']}"},
        subprotocols=[info["subprotocol"]],
        max_size=None,  # pictures can be large
    ) as ws:
        next_id = 0

        async def call(method, **params):
            nonlocal next_id
            next_id += 1
            await ws.send(json.dumps({"jsonrpc": "2.0", "id": next_id,
                                      "method": method, "params": params}))
            answer = json.loads(await ws.recv())
            if "error" in answer:
                raise RuntimeError(answer["error"]["message"])
            return answer["result"]

        print(await call("hello"))
        crate = await call("entity.create", kind="Cube", name="Crate", position=[0, 1, 0])
        await call("entity.edit", id=crate["id"],
                   set={"transform": {"scale": [2, 2, 2]}})
        await call("component.add", id=crate["id"], component="Rigidbody")
        picture = await call("view.picture", width=640, height=360)
        pathlib.Path("view.png").write_bytes(base64.b64decode(picture["data"]))

asyncio.run(main())
```

## Messages

Messages are [JSON-RPC 2.0](https://www.jsonrpc.org/specification), one
request per text message, with named parameters:

```json
{"jsonrpc": "2.0", "id": 1, "method": "entity.inspect", "params": {"id": 4}}
```

The answer has the same `id`, and either a `result` or an `error`:

```json
{"jsonrpc": "2.0", "id": 1, "result": {"id": 4, "name": "Crate", "…": "…"}}
{"jsonrpc": "2.0", "id": 1, "error": {"code": -32001, "message": "there's no entity 4 (scene.tree lists them)"}}
```

A request without an `id` is a notification. Oberon carries it out but
doesn't answer. Batches (arrays of requests) aren't supported.

Oberon answers between frames, in the order requests arrive. It keeps
answering while its window is minimized or in the background, just more
slowly.

| Error code | Meaning |
|---|---|
| -32700 | The message isn't JSON. |
| -32600 | It's JSON, but not a request. |
| -32601 | No such method. |
| -32602 | Wrong parameters. The message says which, down to the field: `transform.scale: invalid type: string "big", expected an array of length 3`. |
| -32001 | No entity with that id. |
| -32002 | The scene can't be changed while the game plays. |
| -32003 | It was understood but couldn't be done. |

### Entities and ids

Each entity has a number, its `id`, which stays the same while Oberon is
open, through undo and redo. Ids aren't saved in the scene file, so a scene
opened again gets new ones. Ask `scene.tree` for them.

Wherever a method takes an entity (`id`, or `focus` in `view.camera`), you
can give the entity's **name** instead, as a string: `{"id": "Player"}`. A
name that two entities share is refused with a message to use the id.

An entity's `data` is exactly what the scene file holds for it, in JSON:
the optional `name`, the `transform`, and one key per component (for
example `point_light`, `mesh_visual`, `rigid_body`, `collider_3d`). Components it doesn't
have are left out. `automata-cli schema` / `oberon schema` describes every
component and field (see [Tools, JSON & headless runs](tools-and-json.md)).

Enum values are a string for simple ones (`"Dynamic"`), and an object with
one key for ones that carry data (`{"Cube": {"size": 1.0}}`). A Physics
Cube, as `entity.inspect` returns it:

```json
{"id": 2, "name": "Physics Cube",
 "components": ["Mesh Renderer", "Rigidbody", "Collider"],
 "data": {
   "name": "Physics Cube",
   "transform": {"position": [0.0, 4.0, 0.0], "rotation_euler": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]},
   "mesh_visual": {"primitive": {"Cube": {"size": 1.0}}, "color": [0.85, 0.87, 0.92, 1.0]},
   "rigid_body": {"body_type": "Dynamic", "gravity_scale": 1.0, "linear_damping": 0.0, "angular_damping": 0.0, "enabled": true},
   "collider_3d": {"shape": {"Cuboid": {"extents": [1.0, 1.0, 1.0]}}, "density": 1.0, "friction": 0.5, "restitution": 0.0, "sensor": false, "enabled": true}},
 "world_position": [0.0, 4.0, 0.0]}
```

`rotation_euler` is in radians.

## Methods

| Method | Parameters | Result |
|---|---|---|
| `hello` | none | `name`, `version`, `protocol`, `methods` (each method with its parameters), `scene`, `project`, `playing` |
| `scene.kinds` | none | `kinds` (what `entity.create` makes) and `components`: each with its `name` and `adds`, the scene data `component.add` gives it |
| `scene.tree` | none | `scene` (its file or `null`), `dirty`, `playing`, `selected` (ids), `entities`: each with `id`, `name`, `components` (labels), `position`, and `hidden`, `prefab` or `selected` when they apply |
| `scene.select` | `ids: [id or name, …]`, or `id: id or name`, or `id: null` to clear | `selected` |
| `scene.save` | `path?`: a `.ron` path relative to the project, needed if the scene was never saved | `path` |
| `scene.open` | `path`: a `.ron` scene in the project; `discard?`: throw away unsaved changes (otherwise refused while there are any) | `scene`, `entities` (how many) |
| `entity.inspect` | `id` | `id`, `name`, `components`, `data`, `world_position` |
| `entity.edit` | `id`, `set`: the fields to change | the entity, as `entity.inspect` returns it |
| `entity.create` | `kind` (a Create menu entry: `"Cube"`, `"Point Light"`, `"Tilemap"`, …) **or** `data` (a whole entity); optional `name` and `position: [x, y, z]` | `id`, `name` |
| `entity.duplicate` | `id` | `id` of the copy |
| `entity.delete` | `id` | `deleted` |
| `component.add` | `id`, `component` (`"Rigidbody"`, `"Collider"`, `"Audio Source"`, …) | `id`, `components` |
| `component.remove` | `id`, `component` | `id`, `components` |
| `tiles.paint` | `id` (a Tilemap), `value` (the tile, 0 erases), and `cells: [[x, y], …]` or a rectangle `from: [x, y], to: [x, y]` | `changed` |
| `tiles.move` | `id`, `from: [x, y]`, `to: [x, y]`, `by: [dx, dy]` | `changed` |
| `terrain.sculpt` | `id` (a Terrain), `tool` (`raise`, `lower`, `smooth`, `flatten`, `noise`, or a layer to paint: `grass`, `rock`, `sand`, `dirt`), `at: [x, z]` in world space, `radius?` (metres, default 4), `strength?` (0 to 1, default 0.5), `dabs?` (1 to 200, default 1; one dab raises about 2% of the radius), `level?` (the height `flatten` levels to; default the ground's height at `at`) | `changed`, `height` (the ground's height at `at` now), `height_range` |
| `prefab.instantiate` | `path` (a `.prefab` file in the project), `position?`, `name?` | `id` and `name` of the copy's root, `ids` of every entity it brought; the copy is linked to the prefab |
| `prefab.make` | `id`, `path` (a new `.prefab` file in the project) | `path`, `link` (the path as the scene stores it), `entities`; the entity becomes the prefab's first linked copy |
| `edit.undo` / `edit.redo` | none | `undone` / `redone` (false when there was nothing to undo or redo) |
| `play.start` / `play.pause` / `play.stop` | none | `state`: `"editing"`, `"playing"` or `"paused"` (`play.pause` toggles pause) |
| `play.state` | none | `state` |
| `console.read` | `since?` (a line number, default 0), `limit?` (default 200, at most 500) | `lines`: each with `n`, `level` (`info`, `warn`, `error`) and `text`, and `next`: the `since` to ask for next |
| `view.picture` | `width?`, `height?` (16 to 4096; default the Scene view's size) | `width`, `height`, `format` (`"png"`), `renderer` (`"gpu"` or `"wireframe"`), `data` (the PNG in base64) |
| `view.camera` | any of `yaw`, `pitch` (degrees), `distance`, `target: [x, y, z]`, `two_d`, `focus: id` (look at an entity) | the camera after the change |

Names of kinds and components ignore case, spaces, `_` and `-`, so
`"point light"`, `"point_light"` and `"PointLight"` all work. An unknown
name gets an error that lists the valid ones.

### Editing with `set`

`set` is a [JSON merge patch](https://www.rfc-editor.org/rfc/rfc7386) of
the entity's `data`:

- Objects merge key by key, so you only send what changes.
- `null` removes a key. For a component, that removes the component.
- Anything else, arrays included, replaces the old value.

```json
{"id": 4, "set": {"name": "Lamp", "transform": {"position": [0, 3, 0]},
                  "point_light": {"intensity": 6.0}}}
```

Oberon checks the result against the scene format before applying it, so
a bad edit changes nothing and the error names the field. One `entity.edit`
is one undo step. So is `entity.create`, with its `name` and `position`,
and so are `terrain.sculpt` (all its dabs) and `prefab.instantiate`.

### What the link doesn't do

- Link edits change only the entities they name. Unlike clicks in the
  Inspector, they don't spread to the rest of the selection, and they
  don't record animation keys while the Animation panel or the Timeline is
  recording.
- During Play, `scene.tree`, `entity.inspect` and `scene.select` work on
  the running copy of the scene. Edits are refused until `play.stop`.
- `view.picture` renders through the Scene view's camera (or the game's
  camera during Play). Without a GPU it draws the software wireframe the
  Scene view would show.

## Without the editor: `oberon scene`

The same calls work on a scene file, without Oberon open. `oberon scene`
loads the file into the editor's own document, runs the calls, and saves
it. This is how [Puck](puck.md) and scripts change scenes safely, with the
same checks and error messages as the link:

```sh
oberon scene level.ron --calls '[
  {"method": "entity.create", "params": {"kind": "Cube", "name": "Crate", "position": [0, 1, 0]}},
  {"method": "component.add", "params": {"id": "Crate", "component": "Rigidbody"}},
  {"method": "prefab.make",   "params": {"id": "Crate", "path": "prefabs/crate.prefab"}}
]'
```

- The calls come from `--calls`, or from standard input. Give one
  `{"method", "params"}` object or a list of them; `jsonrpc` and `id` are
  optional. Without calls, it prints the scene tree.
- They run in order on one copy of the scene. If they all succeed and
  changed something, the file is saved. The first error stops the rest,
  and nothing is saved.
- `--new empty` or `--new starter` makes the file when it's missing (the
  starter scene has a sun, ground and a cube). `--dry-run` never saves.
  Without a file, only `hello` and `scene.kinds` work.
- Prefab paths are used as given, so relative ones start from the current
  folder.
- It answers with one JSON object: `protocol`, `ok`, `scene`, `saved`,
  `results` (one per call) and, when a call failed, `error` with `call`
  (its index), `method`, `code` and `message`. The exit code is 0 or 1.
- Every method except Play, the console, the view, selection, saving,
  opening another scene and undo works. Those need the open editor, and
  say so.

## Without a window: `oberon serve`

`oberon serve` runs the editor with no window and the link on. It's for
machines with no display (a server, CI) and for tools that want an editor
of their own. Every method works, Play, the console and the view
included. Without a GPU, `view.picture` draws the wireframe.

```sh
oberon serve level.ron --port 0
{"protocol":1,"name":"oberon serve","port":40613,"url":"ws://127.0.0.1:40613","link_file":"/home/me/.config/oberon/link.json","scene":"/home/me/game/level.ron"}
```

- It takes what `oberon open` takes: a scene, a project folder, or
  nothing for the current project's main scene.
- `--port` picks the port. The default is the one in Settings → AI Link,
  7850; `0` picks a free one.
- Once the link listens, it prints one JSON line on stdout: `protocol`,
  `name`, `port`, `url`, `link_file` and `scene`. The console goes to
  stderr.
- It writes `link.json` where the editor does, so tools find it the same
  way. With `--link-file PATH` it writes there instead, which leaves a
  running editor's file alone. That's what [Puck](puck.md)'s
  `start_editor` does.
- It runs until it's stopped. With `--until-stdin-closes`, it stops
  cleanly and deletes its `link.json` when its stdin closes, which happens
  when the program that started it closes the pipe or exits.
- It never changes your settings, and the link it turns on stays off in
  the windowed editor.

## Versions

`hello` reports `protocol` (1), the same number as `oberon --version
--json`, and the subprotocol is `oberon-link.1`. The number changes only
when a method or field is removed or changes its meaning. New methods and
fields can appear at any time, so ignore the ones you don't know.
