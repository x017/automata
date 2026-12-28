# Contributor map

One page: which layer a change belongs to, what has to move with it, and
a worked example — "where do I change the hit volume API?" — answered
file by file. Setup and test commands are in
[CONTRIBUTING.md](../CONTRIBUTING.md); why the layers exist is in
[architecture.md](architecture.md).

## The layers

```text
Python gameplay code            a game's scripts, examples/
        │  entity, ctx, on_hit, …
        ▼
automata package (pure Python) crates/automata-python/python/automata/
        │  script_api.py   what behaviour scripts see (entity, ctx)
        │  scripting.py    run_scene, the engine's driver for it
        │  __init__.py     the `import automata as at` surface
        │  _core.pyi       type stubs for the native module
        ▼
PyO3 bridge                    crates/automata-python/src/*.rs
        │  one module per subsystem; owned snapshots in, writes buffered
        ▼
Engine crates                  crates/automata-*  (core, scene, physics,
                               renderer, input, nav, audio, assets, net,
                               video, cli, player, stamp)
        ▲
Oberon (editor + Play)         crates/oberon  (runs scripts out of process
                               through bridge.py + the same script_api.py)
```

Rules of the road:

- **Each layer may only depend on the ones below it.** Python never sees
  Rust ownership or lifetimes; the bridge hands scripts owned snapshots
  and applies their buffered writes after the callback returns
  ([architecture.md](architecture.md), "Python bridge").
- **Behaviour scripts have one implementation:** `script_api.py`.
  Oberon's Play compiles it into the editor (`include_str!` in
  `crates/oberon/src/bridge.rs`) and writes it next to `bridge.py`;
  `run_scene` imports it from the package. Change it once, both runners
  get it — and `tests/script_conformance/` runs every scenario through
  both and fails when they disagree.

## Where code lives

| You want to change… | Look in |
|---|---|
| Engine behaviour (physics, animation, rendering, net, …) | `crates/automata-<subsystem>/` — one crate each; the README's repository layout lists them |
| A Python-visible class or call (`at.HitVolume`, `ctx.physics.raycast`) | the PyO3 module `crates/automata-python/src/<area>.rs`, registered in `lib.rs` — then the three files in "What moves together" |
| What a behaviour script sees (`entity.hit_volume`, `ctx.particles`) | `python/automata/script_api.py`, plus the frame-record producers in `scene.rs` (run_scene) and `play.rs` (Play) |
| A scene-file field (`hit_volume:` in a `.ron`) | `crates/automata-core/src/scene_file.rs`; validation in `crates/automata-cli/src/lib.rs`; the JSON Schema is traced from the `Deserialize` impl in `crates/automata-cli/src/schema.rs`, never hand-written |
| The Inspector for a component | `crates/oberon/src/fields*.rs` — one file per component family, hanging off `crate::fields` |
| User docs | `docs/wiki/…`; engine docs `docs/*.md`. Rebuild with `python3 scripts/build_site.py` (CI fails when stale) |
| Tests | see the suite table below |

## What moves together

A new API crosses the boundary in one change. Each line is a separate
file that can silently drift from the others:

1. Rust: `crates/automata-python/src/<area>.rs` (+ `mod` and
   `add_class` in `lib.rs`)
2. Stubs: `python/automata/_core.pyi`
3. Re-export: `python/automata/__init__.py` (including `__all__`)
4. Script view, when behaviour scripts can see it:
   `python/automata/script_api.py`
5. Frame record, when it is per-frame state: the producer in
   `crates/automata-python/src/scene.rs` **and** the Play-side view in
   `crates/oberon/src/play.rs` + `crates/oberon/src/bridge.rs`
6. Scene-file field, when it is a component: `scene_file.rs` (+ the
   `automata-cli` validation)
7. Docs: `docs/wiki/api-reference.md` (and a guide page when it needs
   one), then the site rebuild
8. Tests: a pytest file under `crates/automata-python/tests/python/`,
   and a `tests/script_conformance/<name>/` folder when a script can
   observe it (that one runs on both runners)

There is no automated drift guard for steps 1–3 yet (SAVANT S3); the
conformance suite covers 4–5.

## Worked example: the hit volume API

"Where do I change the hit volume API?" — it lives in nine places, one
per layer:

1. **Behaviour** — `crates/automata-physics/src/hit_volume.rs`: the
   `HitVolume` component, `HitShape`, activation state and the
   `HitVolumeEdit` scripts send back. The sweeps are `hits3d.rs` /
   `hits2d.rs`; the debug draw is `hit_volume_draw.rs`.
2. **Scene file** — the `hit_volume:` field on `EntityData`,
   `crates/automata-core/src/scene_file.rs` (round-trip test:
   `hit_volumes_round_trip`). `automata-cli check` validates it
   (`check_hit_volume` in `crates/automata-cli/src/lib.rs`);
   `automata-cli schema hit_volume` picks it up automatically from the
   `Deserialize` trace.
3. **Keyframe clips** — `hit_volume.active` is a keyed property:
   `crates/automata-core/src/keyed.rs`.
4. **Python component** — `crates/automata-python/src/hit_volumes.rs`
   (`HitVolume.sphere/box/capsule`), registered in `lib.rs`;
   re-exported from `python/automata/__init__.py`; typed in
   `python/automata/_core.pyi` (`class HitVolume`).
5. **Script view** — `python/automata/script_api.py`:
   `entity.hit_volume` (`EntityHitVolume`: `active`, `restart()`,
   `hits`), `on_hit(entity, ctx, hit)` and the `<name>:hit:<volume>`
   channel (`_deliver_hits`).
6. **Frame record** — run_scene side: `hit_volume_dict` and the
   `hit_volumes` write queue in `crates/automata-python/src/scene.rs`.
   Play side: `hit_volume_view` in `crates/oberon/src/play.rs`, the
   JSON in `crates/oberon/src/bridge.rs` (`HitVolumeView`), applied by
   the editor; the runner is `bridge.py` plus `_automata_script_api.py`
   — the compiled-in copy of step 5.
7. **Inspector** — `crates/oberon/src/fields_hit.rs`: shape, size,
   offset, on/off animation events, layer, name.
8. **Docs** — [Physics → Hit volumes](wiki/guides/physics.md#hit-volumes)
   and the builders plus the `entity.hit_volume` row in
   [API reference](wiki/api-reference.md); rebuild the site.
9. **Tests** — engine `crates/automata-physics/tests/hit_volumes.rs`;
   Python `crates/automata-python/tests/python/test_hit_volumes.py`;
   scene file `hit_volumes_round_trip`; CLI
   `validation_checks_hit_volumes`; scripts
   `tests/script_conformance/hit_volumes/` (pytest through `run_scene`
   **and** `cargo test -p oberon script_conformance` through Play).

The change is done when the steps that apply to it moved in the same
commit and the suites in [CONTRIBUTING.md](../CONTRIBUTING.md) are
green.

## The test suites

| Suite | Lives in | Run with |
|---|---|---|
| Rust unit + integration | next to the code, `crates/*/tests/` | `cargo test --workspace` |
| Python bindings | `crates/automata-python/tests/python/` | `pytest crates/automata-python/tests/python` (needs the installed wheel) |
| Script conformance (both runners) | `tests/script_conformance/<name>/` | `pytest crates/automata-python/tests/python/test_script_conformance.py` **and** `cargo test -p oberon script_conformance` |
| Example games | `examples/oberon/<game>/tests/`, `examples/python/tests/` | `pytest examples/oberon/<game>/tests` |
| Determinism fingerprint | `tests/determinism/expected.txt` | `python scripts/check_determinism.py` |
| Benchmarks | `benchmarks/baseline.json` | `python scripts/bench.py compare` (needs the wheel; `record` re-records the baseline) |
