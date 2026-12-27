# Cutscenes

A **cutscene** puts camera shots, animation, keyframes, sounds, videos,
show/hide, events, subtitles, fades, weather, letterbox bars and other
cutscenes on one clock. The cutscene is a
`.cutscene.ron` file. A **Cutscene Player** component plays it when the
game starts, or a script plays it with `ctx.cutscene.play(...)`.

Cutscenes name scene entities, so one file works in any scene that has
entities with those names. While a cutscene plays, it can hold the input,
and the player can skip it.

The [Curtain Call](../../../examples/oberon/curtain_call/README.md)
example has an eight-second opening that uses every track except Video.
[Lantern Gate](../../../examples/oberon/lantern_gate/README.md) has an
intro that hands over to the game: it ends where the game's camera is,
and the player walks off. [Storm Island](../../../examples/oberon/storm_island/README.md)
rolls a storm in and out while you play.

## Play a cutscene

- **Drag a `.cutscene.ron` from the Files panel into the scene view.** A
  new entity plays it when the game starts.
- **Drag it onto an entity** in the Hierarchy or the Inspector. That
  entity gets a Cutscene Player that waits for a script to play it.
- Right-click it in Files for **Edit in Timeline**, **Edit as Text**,
  **Play When The Game Starts**, and **Play From <selected entity>**.
  Double-clicking it opens the [Timeline](#the-timeline).
- Or use **Add Component → Cutscene Player**, then drop a file onto its
  File row.

| Row | What it does |
|---|---|
| **File** | The cutscene, relative to the scene. Underneath are its length and track count, or what's wrong with it. Double-click to open it in the Timeline. |
| **Play On Start** | Plays it as soon as the scene runs. Only the first such player in a scene plays; `automata check` warns about the others. |
| **Skippable** | **Enter**, **Space**, or a gamepad's **Start** or **A** skips it. |
| **Hold Input** | Scripts see no keys, buttons or mouse movement while it plays, and Play's built-in player and vehicle controls rest. |

Playing a cutscene stops the one already playing.

## The Timeline

The **Timeline** tab in the bottom dock edits a cutscene. Open one by
double-clicking it in Files, with **Window → Timeline**, or from the
tab's **Open or New Cutscene…** (a new one goes in `cutscenes/`). With an
entity selected whose Cutscene Player names a file, the tab opens that
file.

Each track is a row under a time ruler. Shots, clips, sounds and inner
cutscenes are bars; keys, cues, events and lines are diamonds. Selecting an item shows
its fields on the right: time, blend and ease, clip, volume, text and so
on, with a ▾ menu of eases, the project's sounds or video cues.

| To | Do |
|---|---|
| Move the playhead | Drag in the ruler, type a time, or **←** / **→** a frame, **Home** / **End**. |
| Preview | **▶** (or **Space**) plays the cutscene in the scene view, without pressing Play. |
| See the shot | **Look Through** (**L**) makes the scene view the cutscene camera at the playhead, with the letterbox bars, fade and subtitle over it. Orbiting the view turns it off. |
| Key the camera | **+ Shot From View** (**K**) adds a shot where the scene view is, at the playhead. A shot's **Set From View** moves it there. |
| Add a track | **+ Track**. Animation, Keyframes, Video and Visibility tracks drive the selected entity, by name. |
| Add an item | Double-click a row, or right-click → **Add to … Here**. |
| Move items | Drag them (a box selects several). They snap to frames, other items and the playhead; hold **Alt** not to. |
| Blend or trim | Drag the handle at the end of a bar: a shot's or clip's blend, a sound's length, a Keyframes clip's length. |
| Open an inner cutscene | Double-click its bar on a Cutscene track, or its **Open** button. |
| Copy and paste | **Ctrl+C**, **Ctrl+X**, **Ctrl+V** (at the playhead), **Del**, **Ctrl+A**. |
| Undo | **Ctrl+Z**, **Ctrl+Shift+Z** or **Ctrl+Y**: each edit or drag is one step. |

Scrubbing poses the scene as the cutscene would at that moment:
keyframed properties, visibility, characters' clips and the weather,
including what inner cutscenes do. Leaving the
Timeline puts it back as saved, so the pose never ends up in the scene
file.

**Record** (the **●** beside the playhead) turns edits into keys: move,
turn or scale a named entity with the gizmo, or change it in the
Inspector, and the change is keyed at the playhead in a Keyframes track
(a new one starts there if the entity has none). Ticking **Hidden** keys a
Visibility track. Without Record, editing an entity the cutscene poses
says so, rather than being lost on the next scrub.

The file stays plain RON: **Edit as Text** opens it in a code tab. It
saves with the scene (**Ctrl+S** in the panel saves just the cutscene), on
Play, and when another cutscene opens. During Play, the playhead follows
the cutscene that's playing.

### Cutscenes inside cutscenes

A **Cutscene** track plays another cutscene file from its **Start**, on
this one's clock. Use it to build a long scene from short pieces, or to
reuse one moment (a door opening, a bow) in several cutscenes. Pick the
file from the ▾ menu in the side panel.

The inner cutscene runs as if its items were the outer one's, moved on by
the start time:

- its shots join the outer camera, and its fade and letterbox keys join
  the outer Fade and Letterbox tracks, so one camera, one fade and one pair
  of bars play;
- its events reach scripts as `cutscene:<name>`, like the outer one's
  (the news names the outer file);
- the outer cutscene lasts at least until the inner one ends;
- skipping lands the inner cutscene's end state too.

Inner cutscenes can hold cutscenes of their own, up to eight levels. A
cutscene that contains itself, directly or through others, plays that
part once; `automata check` reports it as an error.

### Letterbox bars

A **Letterbox** track brings black cinema bars in above and below the
picture. Each key sets how far in they are (**Bars**, 0 to 1), easing to
the next. At 1 the picture between them is 2.39:1, however wide the
screen is. The bars are drawn under the subtitles. A game's own HUD stays
on top; `ctx.cutscene.letterbox` tells it how far the bars are in.

### Hand over to the game

To end a cutscene in the game's own view, key its last shot where the
game camera will be, with the same field of view, and let its blend land
on the cutscene's last moment. With **Hold Input** on, player scripts need
no checks: they read no keys until it ends. Lantern Gate does both.

## Hidden entities

Ticking **Hidden** (in the Transform section) keeps an entity out of the
picture until something shows it. That covers its mesh, lights, particles
and sprites, and those of everything attached under it. Raycasts and other
physics queries skip it, but its colliders still block (a script can
switch them off with `entity.solid = False`).

Cutscenes show and hide entities on Visibility tracks. Scripts do it with
`entity.visible = True` or `False`. A hidden entity is hidden while you
edit, too; select it in the Hierarchy.

## The file

A cutscene is plain RON: a `length` in seconds (`0` means up to its last
item), then `tracks`. Each track lists its items by time. Times are
seconds from the start, and entities are named.

```ron
(
    length: 8.0,
    tracks: [
        Camera(shots: [
            (time: 0.0, eye: (0.0, 2.4, 9.0), target: (0.0, 1.5, 0.0), fov: 45.0),
            (time: 3.4, through: "Close Up", blend: 1.6, ease: "in_out_sine"),
        ]),
        Animation(entity: "Actor", clips: [(time: 3.6, clip: "wave", fade: 0.3, looping: true)]),
        Audio(sounds: [(time: 2.8, sound: "sounds/thump.ogg", volume: 0.8)]),
        Visibility(entity: "Actor", keys: [(time: 1.6, visible: true)]),
        Events(events: [(time: 5.6, name: "applause")]),
        Subtitles(lines: [(time: 4.0, duration: 2.2, text: "intro.welcome")]),
        Fade(keys: [(time: 0.0, color: (0.0, 0.0, 0.0, 1.0)), (time: 1.2, color: (0.0, 0.0, 0.0, 0.0))]),
        Weather(cues: [(time: 2.0, preset: "rain", fade: 4.0)]),
        Letterbox(keys: [(time: 0.0, amount: 0.0), (time: 1.0, amount: 1.0, ease: "in_out_sine")]),
        Cutscene(start: 6.0, file: "cutscenes/bow.cutscene.ron"),
    ],
)
```

| Track | Items | What they do |
|---|---|---|
| `Camera` | `shots`: `time`, `eye`, `target`, `fov`, or `through` an entity; `blend` and `ease` | From each shot's time, the game is seen from `eye` looking at `target`. A shot can look `through` an entity instead: its Camera 3D if it has one, otherwise from the entity along its −Z axis. `blend` seconds travel from the previous shot along the `ease` (0 cuts). The scene camera's near and far planes are kept. Before the first shot, the game's camera shows. |
| `Animation` | `entity`, `clips`: `time`, `clip` or `state` (and `layer`), `fade`, `speed`, `looping` | Plays a model or keyframe clip on the entity, crossfading over `fade`. With an [animation graph](animation-graphs.md), plays a `state` instead. |
| `Keyframes` | `entity`, `start`, `clip` | A whole [keyframe clip](keyframe-clips.md) inline, from `start`. Its tracks animate properties of the named entities (`target`), or of `entity` for tracks without one. Bone keys pose `entity`'s model. |
| `Audio` | `sounds`: `time`, `sound`, `volume`, `pitch`, `fade_in`, `fade_out`, `duration`, `looping`, `keep` | Plays sounds, relative to the scene. They stop when the cutscene ends, unless `keep: true` (music that carries on). |
| `Video` | `entity`, `cues`: `time`, `op` | `Play`, `Pause`, `Resume` or `Stop` the entity's [Video Player](video.md). |
| `Visibility` | `entity`, `keys`: `time`, `visible` | Shows or hides the entity. |
| `Events` | `events`: `time`, `name` | Scripts hear `cutscene:<name>`. `started`, `skipped`, `stopped` and `finished` are taken (`automata check` says so). |
| `Subtitles` | `lines`: `time`, `duration`, `text` | Text at the bottom of the screen. Text that's a key of the game's [string tables](scripting.md#languages) shows in the player's language. |
| `Fade` | `keys`: `time`, `color`, `ease` | A colour over the whole screen, blending between keys. The alpha is the cover: `(0, 0, 0, 1)` is black. |
| `Weather` | `cues`: `time`, `preset`, `fade` | Turns the Environment's [weather](../guides/rendering-and-lights.md#weather-in-cutscenes) to the preset (`clear`, `rain`, `storm`, `snow`, `sandstorm`, `fog`, `windy`) over `fade` seconds. Skipping lands on the last cue's weather. |
| `Letterbox` | `keys`: `time`, `amount`, `ease` | Cinema bars, `amount` of the way in (0 to 1; at 1 the picture is 2.39:1), blending between keys. Before the first key there are none. Only the first Letterbox track counts. |
| `Cutscene` | `start`, `file` | Plays another cutscene file from `start`, on this one's clock (see [Cutscenes inside cutscenes](#cutscenes-inside-cutscenes)). `file` is relative to the scene's folder. |

The eases are the ones keyframe clips use (`linear`, `in_out_sine`,
`out_back`…).

## Skipping

A skip jumps to the **end state**:

- each Animation track's last clip plays on from where it would be at
  the end, so a looping wave keeps waving;
- visibility is as the last keys leave it;
- keyframed properties are at their end values;
- each video is as its last cue leaves it, so one that plays on into the
  game is started;
- `keep` sounds start; the others don't;
- the weather is the last cue's, at once;
- inner cutscenes land their end states too;
- the camera goes back to the game's.

Events the cutscene hadn't reached **don't fire**. So a script that does
something on an event should also do it on `cutscene:finished`, which
always comes (see the Stage Manager in Curtain Call).

## From scripts

```python
ctx.cutscene.play("cutscenes/gate.cutscene.ron", skippable=True, hold_input=True)
ctx.cutscene.skip()        # to the end state (even an unskippable one)
ctx.cutscene.stop()        # where it is, without the end state
ctx.cutscene.playing       # and .path, .time, .length, .skippable, .holds_input
ctx.cutscene.letterbox     # how far the bars are in, 0 to 1

ctx.subscribe("cutscene:finished", lambda msg: open_gate())   # msg.data is the file
ctx.subscribe("cutscene:door_slam", lambda msg: shake())      # an Events item
entity.visible = False
```

Requests apply after the frame's scripts have run, so `playing` turns
`True` on the next frame. Every cutscene sends `cutscene:started`, then
its events, then `cutscene:finished`. A skipped one sends
`cutscene:skipped` before `finished`; a stopped one sends only
`cutscene:stopped`.

In a game written with `at.Game` instead of behaviour scripts, `ctx.cutscene`
works the same way, with the fade (`ctx.cutscene.fade`), the subtitle
(`ctx.cutscene.subtitle`), the bars (`ctx.cutscene.letterbox`) and recent news (`ctx.cutscene.news`, as
`(seq, path, what)`). The engine draws the bars, the fade and the subtitle as written; string-table
keys in a subtitle are translated for behaviour scripts (and in Play), but an
`at.Game` game gets `ctx.cutscene.subtitle` as written — its frame context has
no `tr` yet. Oberon's cutscene preview does resolve a key, in the language the
UI preview is set to, so the editor shows the line as the player would read it. See
the [API reference](../api-reference.md#cutscenes-ctxcutscene).

## Write one in Python

`at.Cutscene` builds a file. Each call returns the cutscene, so calls
chain:

```python
import automata as at

(at.Cutscene(8.0)
    .shot(0.0, eye=(0, 2.4, 9), target=(0, 1.5, 0), fov=45)
    .shot(3.4, through="Close Up", blend=1.6, ease="in_out_sine")
    .play(3.6, "Actor", clip="wave", fade=0.3, looping=True)
    .keyframes(at.Clip(3.0).key("transform.position", 2.0, (0, 5.2, 1.2), target="Curtain"), start=0.8)
    .sound(2.8, "sounds/thump.ogg", volume=0.8)
    .show(1.6, "Actor")
    .event(5.6, "applause")
    .subtitle(4.0, "Good evening, and welcome!", 2.2)
    .fade(0.0, (0, 0, 0, 1)).fade(1.2, (0, 0, 0, 0))
    .letterbox(0.0, 0.0).letterbox(1.0, 1.0, ease="in_out_sine")
    .cutscene(6.0, "cutscenes/bow.cutscene.ron")
    .save("cutscenes/opening.cutscene.ron"))
```

`at.Cutscene.load(path)` reads a file. `.problems()` lists what
`automata check` would say. `.fade_at(t)`, `.letterbox_at(t)` and
`.subtitle_at(t)` sample it, and `.duration`, `.tracks` and `.entities`
describe it. `.expanded(folder=None)` returns the cutscene as it plays,
with its inner cutscenes read and joined in, and a list of what went wrong.

## Checks

`automata check` (and **Build**) report Cutscene Players whose file is
missing, outside the project or unreadable. They also warn about entity
names the scene lacks, video cues for entities without a Video Player,
missing sounds, reserved event names, and a second Play On Start player.
Inner cutscenes are checked the same way, as part of the outer one. One
that's missing, or that contains itself, is an error.
