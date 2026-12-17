# Waterfall Shrine

A shrine by a waterfall at dusk that shows **big particle effects**. Five
Particle Emitters make three effects:

- **Waterfall** uses the `waterfall` preset: thousands of particles at once.
  Its **Simulation** is Auto, and with that many particles Auto runs it on
  the GPU. Where the GPU can't (no float render targets), it runs on the CPU
  instead. Past its **LOD Distance** (30 m) it makes fewer particles, and
  past its **Cull Distance** (150 m) none. **Mist** rises where it lands and
  **Spray** kicks up off the pool.
- **Brazier Fire** burns by the shrine steps, with a Point Light in the fire.
- **Ward** turns above the rune circle, using the `spell` preset. The
  `scripts/cast.py` script casts a flare from it every few seconds with
  `ctx.particles.burst("effects/flare.particles", entity)`.

The flare is an **effect file**, `effects/flare.particles`. Double-click it
in the Files panel to open it in the **Particle editor**: change its curves
and gradient, and watch the looping preview.

```bash
python examples/oberon/waterfall_shrine/build_level.py   # rewrites level.ron and the flare
cargo run -p oberon --release examples/oberon/waterfall_shrine/level.ron
pytest examples/oberon/waterfall_shrine/tests
```

Things to try in Oberon:

- Open `effects/flare.particles`, pick another colour in the gradient, and
  save. Press Play: the ward's next flare uses it.
- Select **Waterfall** and set **Simulation** to CPU, then watch the frame
  time in the Profiler (**Window → Profiler**). Set it back to Auto.
- Press **Debug** in the Particle editor to see an effect's shape, its
  bounds and how many particles it has alive.
- Fly the camera far back: past 30 m the waterfall thins out, past 150 m it
  stops.

Guide: [Rendering & Lights → Particles](../../../docs/wiki/guides/rendering-and-lights.md#particles).
