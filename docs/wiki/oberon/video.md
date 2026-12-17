# Video

Play intro videos and cutscenes over the whole screen, or show a video on a
mesh: a TV, a cinema screen, a billboard. A **Video Player** component
plays one video file, with its sound, and scripts can start, pause, skip
and seek it.

| Format | Notes |
|---|---|
| `.webm`, `.mkv` with **AV1** video | Recommended. The sound track plays when it's **Vorbis**. |
| `.ivf` with AV1 video | Picture only. |

VP9, VP8 and Opus are recognised but not played: Oberon and `automata
check` say so and give the ffmpeg setting to use. A video whose sound
the engine can't play still plays, silently, with a warning.

## Make a video the engine plays

Any editor that exports AV1 works. With [ffmpeg](https://ffmpeg.org):

```console
ffmpeg -i intro.mov -c:v libsvtav1 -crf 35 -pix_fmt yuv420p -c:a libvorbis intro.webm
```

- `-crf` sets the quality: lower is better and bigger. 30–40 suits most
  games; flat, cartoon-like pictures get away with 45.
- Make the frame no bigger than it's shown. A 1280×720 intro is plenty for
  a full-screen video (it's scaled up smoothly); a TV in the corner of a
  room needs 256×192 or so.
- `-g 48` (a keyframe every 48 frames) makes seeking quicker; the default
  is fine for videos that play straight through.
- `-an` drops the sound track.

The [Picture House](../../../examples/oberon/picture_house/README.md)
example's README has the commands that made its two videos from
ffmpeg's test sources.

## Add a video

- **Drag a video from the Files panel** (or your system's file manager)
  into the scene view: a new entity plays it full screen when the game
  starts. Files from outside the project are copied into `videos/`.
- **Drag it onto an entity** in the Hierarchy or the Inspector to give that
  entity a Video Player. An entity with a mesh shows the video on the mesh.
- **GameObject → Import Video…** picks a file anywhere on disk.
- Right-click a video in the Files panel for **Add to Scene (full screen)**
  and **Play on <selected entity>**.
- Or **Add Component → Video Player**, then drop a video onto its Clip row.

## The Video Player

| Row | What it does |
|---|---|
| **Clip** | The video file, relative to the scene. Underneath: its size, length, frame rate and sound. It turns red when the file is missing or doesn't play, and says why. Double-click it to find the file in Files. |
| **Show** | **Full Screen**: over the whole game view, under the HUD (UI screens and `ctx.ui` drawing stay on top). **On Mesh**: as the base colour map of the entity's mesh. |
| **Fit** | Full Screen only. **Contain (bars)** shows the whole picture with black bars where the shapes differ; **Cover (crop)** fills the screen and crops the edges; **Stretch** fills it and distorts. |
| **Skippable** | Full Screen only. Any key, mouse button, tap or gamepad button ends it early. |
| **Play On Start** | Start when the scene runs. |
| **Loop** | Start over at the end. Otherwise a full-screen video disappears when it ends, and a mesh keeps showing the last frame. |
| **Volume** | Of the sound track: `1` as recorded. |

On a mesh, the video replaces the material's base colour map and is tinted
by its colour; the rest of the material (roughness, emission, normal map)
stays. Use a white, rough material so the video shows in its own colours
without glare, and a box or quad shaped like the video (4:3, 16:9) so it
isn't stretched. A Mesh video on an entity with no mesh plays its sound
and reports its time, but shows nothing.

## From scripts

`entity.video` is the entity's Video Player (or `None` without one):

```python
def update(entity, ctx):
    tv = ctx.scene.find("TV").video
    if ctx.input.just_pressed("p"):
        tv.resume() if tv.paused else tv.pause()
    if ctx.input.just_pressed("r"):
        tv.seek(0)                      # back to the start
    ctx.hud.text(f"{tv.time:.1f} / {tv.duration:.1f} s", 20, 20)
```

| | |
|---|---|
| `video.play()` | Start from the beginning (also after it finished or was skipped) |
| `video.pause()` / `video.resume()` | Hold it on the current frame, and carry on |
| `video.stop()` | End it, without counting as skipped |
| `video.skip()` | End it as if the player skipped it |
| `video.seek(seconds)` | Jump; it lands on the frame showing at that time |
| `video.playing`, `video.paused` | Its state at the start of the frame |
| `video.finished` | It ended (played through, stopped or skipped). A looping video never finishes |
| `video.skipped` | It ended because it was skipped |
| `video.time`, `video.duration` | Where it is and how long it is, in seconds |
| `video.clip`, `video.target` | The file and `"screen"` or `"mesh"` |

Commands take effect at the end of the frame, like everything else a
script asks for. A cutscene that hands back to the game when it's over:

```python
def update(entity, ctx):
    film = entity.video
    if film.finished and not entity.attributes.get("done"):
        entity.attributes["done"] = True
        ctx.ui.screens.show("hud")
```

While a full-screen video plays the game keeps running underneath, so
scripts can wait for it (as above) or hold still themselves. Oberon's
Pause button pauses every video and its sound. A pause menu (a UI screen
shown with `pause=True`) doesn't stop videos by itself: call
`video.pause()` when it opens and `video.resume()` when it closes.

## From Python

```python
import automata as at

intro = at.Entity("Intro").add(
    at.VideoPlayer("videos/intro.webm", play_on_start=True, skippable=True, fit="contain")
)
tv = (
    at.Entity("TV")
    .add(at.Transform(position=(0, 1.5, -2), scale=(1.6, 1.2, 0.05)))
    .add(at.MeshRenderer.cube(1.0, (1, 1, 1, 1), roughness=1.0))
    .add(at.VideoPlayer("videos/tv.webm", target="mesh", looping=True, play_on_start=True))
)
```

In a Python game loop, `ctx.video` controls any entity's player:

```python
def update(ctx):
    if ctx.video.covering:              # a full-screen video is showing
        return
    state = ctx.video.state(ctx.scene["TV"])   # None until it starts
    if state and state["finished"]:
        ctx.video.play(ctx.scene["TV"])
```

`ctx.video` has `play`, `pause`, `resume`, `stop`, `skip`, `seek(entity,
seconds)`, `playing(entity)` and `state(entity)`: a dict with `playing`,
`paused`, `finished`, `skipped`, `time` and `duration`.

`at.check_video(path)` returns `None` when a file plays, or what's wrong
with it, which is handy in tests:

```python
assert at.check_video("videos/intro.webm") is None
```

In the scene file it's one more component:

```ron
video_player: Some((
    clip: "videos/intro.webm",
    target: Screen,        // or Mesh
    play_on_start: true,
    looping: false,
    volume: 1.0,
    skippable: true,
    fit: Contain,          // Cover, Stretch
)),
```

## Headless runs and tests

Under `run_scene(..., headless=True)` there's nothing to draw, but videos
still run: their clocks, `finished`/`skipped`, `ctx.video.state` and the
sound all work, so a test can play a cutscene through and check what the
game does next.

## Exporting

Videos are copied with the rest of the project and play in desktop,
Android and web builds. `automata check` and **Build → Build Game** stop
with an error when a Video Player's file is missing or isn't AV1, and warn
about a sound track that won't play. Exported games serve `.webm` and
`.mkv` with the right types for the web player.

The decoder runs on its own thread on desktop and Android. In the browser
there are no threads, so it decodes as frames are due: keep web videos
small (720p or less, and a modest frame rate).

## Troubleshooting

| Symptom | Fix |
|---|---|
| Clip row red: "the picture is VP9" | Re-encode as AV1: `-c:v libsvtav1 -pix_fmt yuv420p`. |
| "its sound is Opus … it runs silent" | Re-encode the sound as Vorbis: `-c:a libvorbis`. |
| The video on a mesh is dark or tinted | The material's colour tints it: set it to white, and lower its metallic. |
| The video on a mesh is stretched | Shape the mesh like the video (4:3, 16:9). On a cube, each face shows the whole picture. |
| A full-screen video doesn't show | It's under the HUD: a full-screen UI panel covers it. Or it has finished. Check `video.finished`. |
| Skipping doesn't work | **Skippable** is ticked only on Full Screen videos. Scripts can call `video.skip()` on any video. |
| Choppy playback in the browser | Encode it smaller, or at a lower frame rate. |
