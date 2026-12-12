# Storm Island

The [Island](../island/) with a storm rolling over it. A **Weather
Director** plays `cutscenes/storm.cutscene.ron` when the game starts. The
cutscene has no camera shots and doesn't take the controls, so you can walk
about while the weather turns:

| Time | Weather cue | Fade |
|------|-------------|------|
| 0 s  | windy       | 6 s  |
| 10 s | rain        | 10 s |
| 22 s | storm       | 8 s  |
| 48 s | rain        | 8 s  |
| 60 s | clear       | 14 s |

Two keyframe clips go with it:

- One brings the **Lamp** on the beach on as the rain sets in and turns it
  off once the sky clears.
- One keys the Environment's `weather.wetness` from 62 s, so the ground
  stays wet after the rain and then dries.

**Cove Mist** is a Fog Volume over the cove. The storm's fog banks drift
through it.

The `scripts/storm_log.py` script reads `ctx.weather` each frame. It notes
the most rain and wind so far, the lightning strikes, and where the weather
is heading.

```bash
python examples/oberon/storm_island/build_level.py   # rewrites level.ron and the cutscene
cargo run -p oberon --release examples/oberon/storm_island/level.ron
pytest examples/oberon/storm_island/tests
```

Things to try in Oberon:

- Select the **Weather Director** and open the Timeline. Drag the playhead
  across the **Weather** track: the scene view shows the sky, rain and
  light at that moment, without pressing Play.
- Click a cue and pick another **Preset ▾** (snow instead of rain), or
  drag its right edge to make the fade longer.
- Select the **Environment**. Its **Weather** rows have presets and
  sliders. A storm set here rains and flashes in the scene view while you
  edit.
- Press Play, walk to the lamp, and count the seconds between a flash and
  its thunder.

Guide: [Rendering & Lights → Weather](../../../docs/wiki/guides/rendering-and-lights.md#weather).
