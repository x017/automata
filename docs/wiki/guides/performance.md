# Guide: Performance

How many scripted entities fit in a frame? This page answers that with
measured numbers, explains what the numbers include, and shows how to
measure on your own machine.

## Practical limits

At 60 FPS a frame lasts 16.7 ms, and that time is shared by your
scripts, physics and drawing. On the reference machine below:

- **Plain scripted entities** cost about **15 to 18 µs each** per frame
  in a game (`run_scene` or an exported build), counting the engine's own
  work for them. About **1,000** fit in a 60 FPS frame before anything is
  drawn. Keep to **around 700** to leave room for rendering.
- **Scripted physics characters** (a character controller each) cost
  about **40 µs each**: about 19 µs of script and 21 µs of physics. Keep
  to **around 300**.
- **Oberon Play** takes about 1.5 times as long per frame as the game
  (up to about twice with thousands of moving entities), because every
  frame crosses to a separate Python process and back. Play sends that process only what changed, so entities that stand
  still (walls, crates, props) cost it almost nothing: a mostly still
  level is closest to the game, and a scene where everything moves every
  frame is furthest. A scene that runs at 30 FPS in Play can run at 60 FPS
  once exported. Judge final performance with `run_scene` or an export,
  not in the editor.

Script time grows in proportion to the number of scripted entities, so you
can scale these figures to your own scene. A faster CPU than the reference
machine (a small cloud VM) will fit more.

## The numbers

Measured for 0.1.3 on an Intel Xeon @ 2.60 GHz (2 threads, Linux 6.1),
with Python 3.11. Each run is headless, 300 frames after 30 warm-up frames
(a run stops measuring after 30 seconds, so the slowest 5,000-entity
rows have fewer frames). Each frame advances
exactly 1/60 s. Runs on a small shared machine vary by about 10% from day
to day, so compare rows from the same run.

| Scene | Entities | Runner | Avg frame | p95 frame | Script | Engine | FPS |
|---|---:|---|---:|---:|---:|---:|---:|
| scripts | 100 | Oberon Play | 2.55 ms | 3.06 ms | 1.38 ms | 1.17 ms | 392 |
| scripts | 100 | `run_scene` | 1.82 ms | 2.66 ms | 1.55 ms | 0.28 ms | 549 |
| scripts | 100 | export | 1.68 ms | 2.27 ms | 1.43 ms | 0.25 ms | 594 |
| scripts | 1,000 | Oberon Play | 26.35 ms | 38.13 ms | 14.03 ms | 12.32 ms | 38 |
| scripts | 1,000 | `run_scene` | 17.61 ms | 21.42 ms | 15.48 ms | 2.13 ms | 57 |
| scripts | 1,000 | export | 17.74 ms | 22.03 ms | 15.58 ms | 2.15 ms | 56 |
| scripts | 5,000 | Oberon Play | 208.50 ms | 245.40 ms | 78.99 ms | 129.51 ms | 5 |
| scripts | 5,000 | `run_scene` | 104.03 ms | 122.02 ms | 93.05 ms | 10.98 ms | 10 |
| scripts | 5,000 | export | 106.68 ms | 130.41 ms | 95.16 ms | 11.52 ms | 9 |
| physics | 100 | Oberon Play | 7.45 ms | 12.00 ms | 2.21 ms | 5.25 ms | 134 |
| physics | 100 | `run_scene` | 4.04 ms | 5.71 ms | 1.73 ms | 2.30 ms | 248 |
| physics | 100 | export | 3.89 ms | 5.08 ms | 1.65 ms | 2.24 ms | 257 |
| physics | 1,000 | Oberon Play | 70.27 ms | 90.49 ms | 22.74 ms | 47.54 ms | 14 |
| physics | 1,000 | `run_scene` | 41.02 ms | 51.77 ms | 19.33 ms | 21.69 ms | 24 |
| physics | 1,000 | export | 43.48 ms | 54.67 ms | 20.90 ms | 22.58 ms | 23 |
| physics | 5,000 | Oberon Play | 498.02 ms | 588.65 ms | 153.60 ms | 344.42 ms | 2 |
| physics | 5,000 | `run_scene` | 223.40 ms | 269.92 ms | 108.06 ms | 115.34 ms | 4 |
| physics | 5,000 | export | 201.56 ms | 224.03 ms | 97.12 ms | 104.44 ms | 5 |
| level | 100 | Oberon Play | 1.50 ms | 1.70 ms | 0.42 ms | 1.07 ms | 668 |
| level | 100 | `run_scene` | 0.97 ms | 1.08 ms | 0.53 ms | 0.44 ms | 1032 |
| level | 100 | export | 1.06 ms | 1.46 ms | 0.59 ms | 0.48 ms | 941 |
| level | 1,000 | Oberon Play | 13.94 ms | 18.92 ms | 3.83 ms | 10.11 ms | 72 |
| level | 1,000 | `run_scene` | 9.44 ms | 12.40 ms | 5.18 ms | 4.26 ms | 106 |
| level | 1,000 | export | 9.28 ms | 11.93 ms | 5.06 ms | 4.22 ms | 108 |
| level | 5,000 | Oberon Play | 83.67 ms | 103.93 ms | 23.60 ms | 60.08 ms | 12 |
| level | 5,000 | `run_scene` | 51.87 ms | 63.65 ms | 30.00 ms | 21.87 ms | 19 |
| level | 5,000 | export | 53.73 ms | 66.74 ms | 31.51 ms | 22.21 ms | 19 |

The **export** rows used a development template, which runs the game with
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
- **level** scenes: what most games look like. Nine in ten entities are
  crates that stand still (a collider, no script); one in ten is a
  scripted walker like those in the physics scenes. The entity count is
  all of them, so `level` 1,000 has 100 scripted walkers.
- **static** scenes: one scripted cube among crates that stand still. No
  gameplay work happens on any of the others, so the row is the floor the
  engine costs per entity per frame: the scene view the scripts read, the
  transform pass and the physics sync. A frame that is not this cheap for
  entities nobody touches is paying for something the scene doesn't use.

In the first two everything moves every frame, which is the worst case
for Play: the most it has to send to the script process.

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

## What a frame pays for

Two per-frame paths were doing more work than the frame needed.

**The transform pass.** Every frame, `propagate_transforms` gives each
entity with a `Transform` its world-space matrix. Parentless scenes — most
scenes — used to build two hash maps for a hierarchy that wasn't there,
look up each entity's `Parent` one entity at a time, and allocate a fresh
hash set per entity to watch for cycles. They now take one query pass and
write back only the matrices that changed. Scenes of the sizes here are
too small for that to show above the run-to-run spread, which is the point:
the pass is no longer where a frame with a thousand entities spends its
time.

**Despawning a subtree.** `Scene::despawn_recursive` rescanned every
parented entity in the world once per member of the subtree, so removing a
tree cost its size times the size of the scene. Despawning 2,000 children
took 149 ms in a test build; grouping the hierarchy once and walking down
from the root does it in under 15 ms, and
`despawn_recursive_does_not_rescan_the_world` fails if the walk ever gets
within ten times of the rescanning version again.

**An entity that does nothing costs about 2.3 µs a frame.** The `static`
scenes are one scripted cube among crates, so their rows are the engine
floor with no gameplay on top: 2.4 ms for a thousand entities, against
4.4 ms for `level` 1,000 on the same machine. More than half of a
thousand-entity level frame is spent on the crates that stand still.

No single pass in there is a bug. The scene view the scripts read
(`SceneView::snapshot`: about twenty component lookups, one heap allocation
and a string clone per entity), the transform pass, the physics sync and the
rest of the frame's full-world passes each walk every entity, and the walk
is what adds up. That is what M14's job system and allocator work has to
take apart; making the snapshot cheaper on its own would move a fraction of
it.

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

## The speed check in CI

Every CI run also runs `scripts/check_speed.py`. It plays the three
scenes at 100 and 1,000 entities under `run_scene` and Oberon Play, and
fails on any of these:

- a median frame at 1,000 entities over its budget, which is about three
  times what the reference machine takes;
- Play taking more than **2.5 times** as long as `run_scene` on the same
  scene. Both run on the same machine, so this holds on fast and slow
  runners alike, and it is what catches the trip to the script process
  getting slower;
- 1,000 entities costing more than **15 times** what 100 do. Linear
  would be 10 times, and fixed costs make it less. Anything that grows
  with the square of the entity count fails this.

A failed check is measured once more before it counts, because CI
machines have busy neighbours. The table goes to the job's summary page.
Run it yourself with `python scripts/check_speed.py` (add
`--oberon target/release/oberon` for Play).

Play's script process is sent each entity's changed fields only, and only
the colliders that moved. `level` 1,000 shows the difference in the
speed check's median frames: 22.4 ms in Play before (2.73 times
`run_scene`), 13.3 ms after (1.47 times). The 0.1.3 notes in the changelog have the rest.

## The baseline: noticing a 10% regression

The speed check catches a game that has become too slow. It can't catch a
game that has become **a little** slower, which is how performance is
usually lost. For that there is `scripts/bench.py` and `benchmarks/baseline.json`, the
numbers the repository was last measured at:

| Metric | What it is |
|---|---|
| `calibration` | a fixed loop of pure Python, in ms: how fast this machine is |
| `memory.peak_frame` | peak memory (MB) of a 1,000-entity frame loop |
| `frame.scripts.1000`, `frame.physics.1000`, `frame.level.1000`, `frame.static.1000` | median frame (ms) of the bench scenes |
| `frame.example.<name>` | median frame (ms) of Coin Run, the FPS, Lagoon and the Platformer |
| `startup.import` | `import automata`, wall clock, including the interpreter |
| `startup.first_frame` | process start to one simulated frame |
| `startup.modules` | how many modules `import automata` loads |

Each metric is measured in its own process, headless, so it is that
subsystem's own cost and not the last run's leftovers. Every CI run does
this and compares:

```sh
python scripts/bench.py compare     # measure, compare, exit 1 on a regression
```

The numbers are compared after **dividing the machine out**: each side
carries its `calibration`, so a runner twice as slow expects timings twice
as large. Memory isn't divided (it doesn't follow CPU speed).

The gate is **10%**, with more slack where the calibration can't model the
metric — it is a loop of pure Python, and not everything is:

| Class | Gate | Why |
|---|---|---|
| `frame.scripts.*` | 20% | scripts and the syncing around them: the closest to the calibration's own work, but a frame also holds C and Rust — two runners with the same calibration measured the same code 15.9 ms and 18.3 ms |
| `frame.level.*`, `frame.example.*` | 15% | nine in ten entities are still crates, and the examples are whole games: more of the frame is fixed engine cost |
| `frame.static.*` | 50%, until two machines have measured it | the engine floor is Rust and the calibration loop is Python, so the same code lands far from the scaled expectation: the one runner measured was 1.8× slower than the baseline and the floor moves by less than that |
| `frame.physics.*` | 30% | the physics step is Rust, which follows the CPU least like a Python loop |
| `startup.import`, `startup.first_frame` | only fails at **double** | interpreter start is the loader's work: two runner CPUs with the same OS and Python time it 44 ms and 65 ms on the same code |
| `startup.modules` | 10% | a count, so the same on every machine: a heavy new import is caught however fast the runner is |
| `memory.*` | 10% | never divided by the calibration |

Under each of those there is also half a millisecond (5 MB for memory,
three modules for the module count) of slack, so a 2 ms metric isn't
watched to the last microsecond, and a suspected regression is measured
once more before it counts, because CI machines have busy neighbours.

The gates are what they are because of what was measured, not copied from a
blog. Three runner CPUs differed by up to 83% in the calibration loop, by
14% in the scripts scenes, by 19% in physics and by 50% in start-up on the
same code — the calibration loop is the most interpreter-bound work there
is, and a frame is not. That is why the slack follows the class.

**On your own machine the gate is tighter than CI's**, and worth more:
`record` a baseline there, and a run-to-run difference of 5% means what it
says — no runner CPU lottery, no division to do. CI's numbers are for
noticing that a change cost something, not for comparing hardware.

A change that makes one of these slower on purpose (a nicer default, a
safer path) has to say so by recording the new numbers in the same commit:

```sh
python scripts/bench.py record      # measure on this machine and rewrite the baseline
```

`python scripts/bench.py measure` prints the same table without comparing,
which is the quickest way to see where a machine stands. `--parts
frames,examples,startup` measures only some of it. Every CI run uploads its
`bench.json` as the `benchmarks` artifact, so the numbers behind a failure
are a download away.

The calibration loop is pure Python and the metrics aren't (physics is
Rust, scripts aren't), so the division is an approximation — the baseline
is recorded on the kind of machine CI uses and the tolerance is 10%
rather than 2% for that reason. **The speed check and the baseline answer
different questions:** one says "this game still runs", the other says
"nothing got slower than it was".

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
  On High and up, a mesh wholly hidden behind what the frame before drew
  isn't drawn either: its bounding sphere is tested against the frame's
  depth, read back a frame late, and `Renderer::occluded_meshes` says how
  many it skipped. Everything the test can't decide is drawn — a first
  frame, a camera that just moved or turned, a mesh too large on screen to
  judge against the coarse depth, an orthographic camera.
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
