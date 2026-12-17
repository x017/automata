# Sorting Yard

Collision layers sort falling balls
([Collision layers](../../../docs/wiki/guides/physics.md#collision-layers)).

```console
cargo run -p oberon --release examples/oberon/sorting_yard/level.ron
```

Press **Play**. The Dropper (`scripts/dropper.py`) drops a red, a blue, a
red, a blue and a ghost ball, over and over, onto a grey **Sieve** above
the floor.

Select the **Physics** entity. Its Physics Settings name four collision
layers and say which pairs pass through each other:

| Layer | Collides with |
|---|---|
| Default | everything |
| Red | Default, Red, World (not Sieve, not Blue) |
| Blue | Default, Blue, Sieve, World |
| Sieve | Default, Blue, Sieve, World |
| World | everything |

```python
at.PhysicsSettings(layers=["Red", "Blue", "Sieve", "World"],
                   ignore=[("Red", "Sieve"), ("Red", "Blue")])
```

The sieve and its walls are on **Sieve**, the floor on **World**. Red balls
(`prefabs/red_ball.prefab`, Layer **Red**) fall through the sieve. Blue balls
(Layer **Blue**) stay on it. Ghost balls stay on Default, but their
collider's **Collides With** lists only World, so they drop through the
sieve and every other ball onto the floor.

The **Scanner** (`scripts/scanner.py`) looks straight down twice a frame:

```python
plain = ctx.physics.raycast(origin, (0, -1, 0), 20)                  # the sieve
red = ctx.physics.raycast(origin, (0, -1, 0), 20, layers=["Red"])    # a red ball below
```

The HUD counts what rests on the sieve and on the floor.

Things to try:

- In Physics Settings, open the menu beside **Red** and tick **Sieve**.
  Press Play again: the red balls stay up too.
- Open `prefabs/ghost_ball.prefab`, and in its Collider's **Collides
  With** menu pick **What its layer collides with**. Ghosts are on
  Default, which touches everything, so they land on the sieve and on the
  other balls.
- Select the Sieve and set its Layer to **World**. Now only the ghosts
  get through.

`build_level.py` writes the scene and the three prefabs.

```console
python examples/oberon/sorting_yard/build_level.py
pytest examples/oberon/sorting_yard/tests
```
