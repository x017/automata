# Kart Track

Two go-karts race round an oval
([Vehicles](../../../docs/wiki/guides/physics.md#vehicles)).

```console
cargo run -p oberon --release examples/oberon/kart_track/level.ron
```

Press **Play** and drive the red **Kart**: W/S (or the right and left
triggers) for the throttle, A/D (or the left stick) to steer, Space to
brake, R to put it back on the grid. Go round clockwise, as the blue
**Rival** does. The HUD counts three laps and keeps your best time.

Select the **Kart**. It's a dynamic Rigidbody with a box collider (the
chassis) and a **Vehicle** with four wheels: the front pair **Steers**, the
rear pair **Drives**. Each wheel hangs from its **Position** on its
**Suspension** spring and casts a ray down to find the road.

```python
at.Vehicle.four_wheels(track=1.3, length=1.6, drop=0.25, radius=0.3,
                       acceleration=11.0, top_speed=17.0, steer_angle=28.0)
```

The wheels you see are nodes of `models/kart.glb`, named like the
Vehicle's wheels (`wheel_fl`, `wheel_fr`, `wheel_rl`, `wheel_rr`). They
spin as the kart rolls (watch the white bars), turn with the steering and
ride the springs. The model isn't animated, so its import settings tick
**Movable Nodes** to keep the wheels apart (select the Kart and look under
its Mesh Renderer's **Import** block).

**Default Controls** is on for the Kart, so the keys and a gamepad drive
it. The Rival has it off. `scripts/rival.py` drives it through
`entity.vehicle`, steering for the next point of a racing line and braking
into the bends:

```python
car = entity.vehicle
if abs(off) > 0.35 and car.speed > CORNER_SPEED:
    car.drive(throttle=0.0, steer=steer, brake=0.6)
else:
    car.drive(throttle=1.0, steer=steer)
```

If it gets stuck against a wall it backs out. `scripts/laps.py` only reads
the Kart's vehicle (`entity.vehicle.speed` for the HUD). A script setting
an input would take the Kart over from the keys.
`scripts/chase_camera.py` follows the Kart from behind.

Things to try:

- Lower the Kart's rear wheels' **Grip** to 0.8 and slide round the
  bends.
- Raise **Top Speed** to 25, or **Steer Angle** to 40 for a nimbler kart.
- Untick **Default Controls** on the Kart and give it `scripts/rival.py`:
  now two robots race.
- Soften the **Stiffness** of all four wheels to 15 and watch the kart
  lean in the corners.

`build_level.py` writes the scene. `make_kart.py` writes the model and its
import settings.

```console
python examples/oberon/kart_track/make_kart.py
python examples/oberon/kart_track/build_level.py
pytest examples/oberon/kart_track/tests
```
