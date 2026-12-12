# Guide: Performance

How many scripted entities fit in a frame? This page answers that with
measured numbers, explains what the numbers include, and shows how to
measure on your own machine.

## Practical limits

At 60 FPS a frame lasts 16.7 ms, and that time is shared by your
scripts, physics and drawing. On the reference machine below:

- **Plain scripted entities** cost about **15 µs each** per frame in a
  game (`run_scene` or an exported build), counting the engine's own work
  for them. About **1,000** fit in a 60 FPS frame before anything is
  drawn. Keep to **around 700** to leave room for rendering.
- **Scripted physics characters** (a character controller each) cost
  about **37 µs each**: about 16 µs of script and 21 µs of physics. Keep
  to **around 300**.
- **Oberon Play** takes 1.5 to 2.5 times as long per frame as the game,
  because every frame crosses to a separate Python process and back. A scene that runs at 30
  FPS in Play can run at 60 FPS once exported. Judge final performance
  with `run_scene` or an export, not in the editor.

Script time grows in proportion to the number of scripted entities, so you
can scale these figures to your own scene. A faster CPU than the reference
machine (a small cloud VM) will fit more.

## The numbers

Measured November 2026 on an Intel Xeon @ 2.60 GHz (2 threads, Linux 6.1),
with Python 3.11. Each run is headless, 300 frames after 30 warm-up frames.
Each frame advances exactly 1/60 s.

| Scene | Entities | Runner | Avg frame | p95 frame | Script | Engine | FPS |
|---|---:|---|---:|---:|---:|---:|---:|
| scripts | 100 | Oberon Play | 2.96 ms | 3.21 ms | 1.33 ms | 1.63 ms | 338 |
| scripts | 100 | `run_scene` | 1.59 ms | 1.78 ms | 1.34 ms | 0.25 ms | 630 |
| scripts | 100 | export | 1.65 ms | 2.02 ms | 1.39 ms | 0.26 ms | 607 |
| scripts | 1,000 | Oberon Play | 29.05 ms | 33.22 ms | 14.03 ms | 15.02 ms | 34 |
| scripts | 1,000 | `run_scene` | 19.15 ms | 27.07 ms | 16.57 ms | 2.58 ms | 52 |
| scripts | 1,000 | export | 16.64 ms | 19.58 ms | 14.40 ms | 2.24 ms | 60 |
| scripts | 5,000 | Oberon Play | 228.54 ms | 271.71 ms | 83.02 ms | 145.51 ms | 4 |
| scripts | 5,000 | `run_scene` | 91.19 ms | 107.17 ms | 80.01 ms | 11.18 ms | 11 |
| scripts | 5,000 | export | 110.13 ms | 140.99 ms | 97.61 ms | 12.52 ms | 9 |
| physics | 100 | Oberon Play | 7.42 ms | 10.22 ms | 2.64 ms | 4.78 ms | 135 |
| physics | 100 | `run_scene` | 3.79 ms | 4.86 ms | 1.56 ms | 2.23 ms | 264 |
| physics | 100 | export | 3.76 ms | 4.37 ms | 1.55 ms | 2.21 ms | 266 |
| physics | 1,000 | Oberon Play | 71.13 ms | 86.97 ms | 26.07 ms | 45.06 ms | 14 |
| physics | 1,000 | `run_scene` | 37.36 ms | 45.83 ms | 16.33 ms | 21.03 ms | 27 |
| physics | 1,000 | export | 37.59 ms | 45.96 ms | 16.66 ms | 20.93 ms | 27 |
| physics | 5,000 | Oberon Play | 439.21 ms | 514.67 ms | 143.86 ms | 295.35 ms | 2 |
| physics | 5,000 | `run_scene` | 197.67 ms | 240.66 ms | 91.85 ms | 105.82 ms | 5 |
| physics | 5,000 | export | 193.28 ms | 232.36 ms | 88.44 ms | 104.84 ms | 5 |

The **export** row used a development template, which runs the game with
the installed Python rather than a bundled one. That is why it matches
`run_scene` so closely.

## What is measured

The scenes come from `examples/bench/build_scenes.py`. Every entity runs
the same script, `examples/bench/bench.py`. Each frame it reads two
attributes, moves its entity in a small circle and casts a ray down at the
ground, which is what most gameplay scripts do.

- **scripts** scenes: cubes that move by writing their transform.
- **physics** scenes: capsules with a character controller, moved through
  `entity.character_velocity`, so physics work grows with the entity count
  too.

The columns:

- **Avg frame / p95 frame:** the average frame, and the frame that 95% of
  frames beat. The p95 figure shows how bad the occasional slow frame gets.
- **Script:** time spent running every entity's `update`.
- **Engine:** everything else in the frame. That covers the physics step,
  character controllers, syncing the world, and in Oberon Play the trip
  to the script process and back.
- **FPS:** 1000 divided by the average frame time.

The runs are **headless**, so drawing isn't included. Rendering cost
depends on your GPU, resolution and graphics quality rather than on the
script count. Leave part of the frame for it.

Every runner advances the game by exactly 1/60 s per frame (the
`fixed_delta` option of `at.Game`). Physics therefore takes one step per
frame however long the frame took, and each row shows the cost of one
60 Hz frame. A real game that falls below 60 FPS runs extra physics steps
to catch up, up to five per frame, so it slows down faster than these
rows suggest. A scene's [Physics Settings](physics.md#physics-rate-and-smooth-motion)
rate of 30 halves the physics cost.

## Measure on your machine

```sh
python examples/bench/run.py            # every scene in every runner
python examples/bench/run.py --quick    # 100 and 1,000 entities only
python examples/bench/run.py --runners run_scene --sizes 100,1000,5000
```

Run it with the Python that has `automata` installed. It builds the
release binaries with cargo (`oberon`, `automata-cli` and
`automata-player`), writes the scenes to `examples/bench/scenes/`, runs
each one and prints the table above with your machine and the date.
`--out results.json` also saves every frame time. A run that exceeds
`--seconds` (default 30) of measuring stops early and reports the frames
it managed.

For the export runner it uses an installed export template if there is
one, otherwise a development template made from the freshly built player.

The runners can also be used on their own:

- **Oberon Play:** `oberon --bench scene.ron --frames 300 --out stats.json`
  runs a scene the way Play mode does, without a window.
- **`run_scene` and exported games:** set `AUTOMATA_FRAME_STATS=stats.json`
  and the run writes every frame's time and script time when it ends.
  `AUTOMATA_FRAME_STATS_WARMUP` sets the frames to skip (default 30).
  An exported game takes `--headless --frames N --fixed-delta 0.0166667`.

## Streaming a big world

`examples/bench/stream.py` checks that a streamed world stays smooth
while you cross it fast. It writes a 12 × 12 grid of 128 m cells (each a
terrain and 200 boxes with colliders) and flies a camera along every row
at 60 m/s, headless, with fixed 1/60 s frames. Then it stands still in
the first cell for as many frames. Smooth means the flight's frame times
look like standing still: reading cells happens on a background thread,
and placing them is spread over frames.

```sh
python examples/bench/stream.py            # 12 x 12 cells
python examples/bench/stream.py --quick    # 6 x 6 cells, about two minutes
python examples/bench/stream.py --side 8 --props 400 --speed 120
```

Measured in the sandbox (2026-11, `--quick`, 13 cells in at once):

| Run | Frames | Median ms | 99th % ms | Worst ms |
|---|---:|---:|---:|---:|
| Standing | 4,480 | 15.5 | 30.8 | 45.6 |
| Flying at 60 m/s | 4,481 | 15.6 | 33.0 | 64.9 |

Flying costs about the same as standing. Most of each frame goes to the
Python script layer handing every entity to scripts (the boxes of 13 cells);
streaming itself adds little. Compare runs on the same machine.

## Rendering a big world

`run.py` measures scripts and physics, not drawing. The renderer has its
own benchmark: a forest of 10,000 copies of `examples/models/tree.glb`
with a sun casting shadows, fog, and a camera standing among the trees.

```sh
python examples/bench/forest.py                       # 10,000 trees, High, 1280x720
python examples/bench/forest.py --draw-distance 80    # trees vanish past 80 m
python examples/bench/forest.py --trees 2000 --quality ultra --frames 30
```

It renders with Oberon's `render_still` example and prints the median
frame time, including the time to read the image back. Measured in
software rendering (lavapipe, 2026-11, 5 frames, High):

| Renderer | ms/frame | Speed-up |
|---|---:|---:|
| Before A11 (one draw per mesh part, no culling outside shadows) | 9,493 | 1× |
| Culling + instancing + batching | 1,098 | 8.6× |
| Same, with `draw_distance=80` on the trees | 723 | 13× |

The first two produce identical images. With the draw distance, 110
pixels out of 921,600 differ, because the fog already hides trees that
far away. On a real GPU every number is far lower. Compare runs on the
same machine.

The renderer does three things for big worlds:

- **Culling.** Meshes outside the camera's view aren't drawn. Each
  shadow cascade only draws the meshes that can throw a shadow into it.
- **Instancing and batching.** Every copy of the same mesh with the same
  material, from the same model file or built the same way, is drawn in a
  single call. Materials with equal colors, surfaces and textures count as
  the same. Shadow passes group by mesh alone. Skinned (animated) meshes
  are still drawn one by one.
- **Levels of detail and draw distance.** Far copies switch to the
  model's `_LOD1`, `_LOD2`… versions, and meshes past their draw distance
  aren't drawn at all, shadow included. See
  [Models](../oberon/models.md#levels-of-detail).

What helps your scenes most: reuse the same model files and materials
instead of building near-identical copies, and give scattered props a draw
distance that ends inside the fog.

**Rerun the benchmark before each release** and update this page, so that
a slowdown shows up as a change in the table.
