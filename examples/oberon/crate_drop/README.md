# Crate Drop

A Dropper that spawns physics crates from prefabs while the game runs
([Spawning while the game runs](../../../docs/wiki/oberon/prefabs-and-attributes.md#spawning-while-the-game-runs)).

```console
cargo run -p oberon --release examples/oberon/crate_drop/level.ron
```

Press **Play**. Every 0.4 s the Dropper's script (`scripts/dropper.py`) calls

```python
crate = ctx.scene.spawn("prefabs/crate.prefab", position=..., rotation=..., name=f"Crate {n}")
```

Every fifth crate is `prefabs/gold_crate.prefab` instead. That's a variant
of the crate, gold and worth 5 points. **Space** drops five at once. The
Dropper keeps the handles `spawn` returns, so it can count its crates. Once
there are more than `max_crates`, it despawns the oldest.

Each crate runs `scripts/crate.py`, the spawned ones too. When a crate has
landed, it adds its `value` to the Dropper's `score`.

| Dropper attribute | Does |
|---|---|
| `interval` | seconds between drops (0.4) |
| `gold_every` | every how many drops is gold (5) |
| `max_crates` | how many crates stay before the oldest goes (30) |
| `dropped`, `score` | set by the script |

Things to try:

- Change `max_crates` to 5 in the Inspector and press Play again.
- Open `prefabs/crate.prefab` and change the crate's colour. The gold
  crates keep their own colour, because the variant overrides it.
- Give `spawn` a `scale=(2, 2, 2)` in `dropper.py` and save while the game
  runs. The script reloads and the next crates come out big.

`build_level.py` writes the scene and both prefabs.

```console
python examples/oberon/crate_drop/build_level.py
pytest examples/oberon/crate_drop/tests
```
