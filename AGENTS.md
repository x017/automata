# AGENTS.md

How an AI agent should work in this repository. [llms.txt](docs/site/llms.txt)
teaches agents to *read* the docs; this file teaches them to *work* here.
Setup, test commands and the review bar are in
[CONTRIBUTING.md](CONTRIBUTING.md); which file a change belongs in is in
the [contributor map](docs/contributor-map.md).

## Ground rules

- **Inspect before you modify.** Read the existing code and the spec
  ([build.md](build.md) §10): one subsystem at a time, no large
  uncontrolled rewrites, the build green after each step.
- **Small, reversible steps.** Each change ships on its own and keeps the
  suites green. Prefer a focused diff over a sweep.
- **Legible over clever.** A stranger (or a fresh session) should find
  where something lives without reading the whole tree.
- **No new abstractions or dependencies without a stated reason** in the
  commit message. Shared dependencies go in the workspace root
  `[workspace.dependencies]`.
- **Commit in the imperative**, naming the subsystem or track
  (`Fix hit-volume restart`, `Savant/S3: split the renderer's frame
  loop`).

## Layering (the one rule that matters)

Each layer may only depend on the layers below it:

```text
Python gameplay code  →  automata package (pure Python)
                      →  PyO3 bridge (crates/automata-python/src)
                      →  engine crates (crates/automata-*)
Oberon (crates/oberon) sits beside the bridge: it drives the same
engine crates and embeds the same `script_api.py` verbatim, but runs
scripts out of process — it never links the Python package.
```

Python never sees Rust ownership or lifetimes: the bridge hands scripts
owned snapshots and applies their buffered writes after the callback
returns. Do not "fix" this by leaking references across the FFI
boundary — see [architecture.md](docs/architecture.md), "Python bridge".

## The Python ↔ Rust boundary

A new bound API moves as **one change across several files**; missing any
of them is how the two sides drift (there is no automated guard yet —
SAVANT S3). The checklist and a worked example (the hit volume API, nine
places end to end) are in the
[contributor map](docs/contributor-map.md#what-moves-together). In short:

1. PyO3 module `crates/automata-python/src/<area>.rs` (+ `lib.rs`)
2. Stubs `python/automata/_core.pyi`
3. Re-export `python/automata/__init__.py` (incl. `__all__`)
4. Script view `python/automata/script_api.py`, when scripts can see it
5. Frame record on **both** sides: `scene.rs` (run_scene) and
   `play.rs` + `bridge.rs` (Play)
6. Scene-file field + `automata-cli` validation, when it is a component
7. Docs (`docs/wiki/api-reference.md` + guide), then the site rebuild
8. Tests: pytest under `crates/automata-python/tests/python/`, and a
   `tests/script_conformance/<name>/` folder when a script observes it

Two files are shared verbatim between the engine and the editor — change
them once, both runners get it:

- `script_api.py` is compiled into Oberon (`include_str!` in
  `crates/oberon/src/bridge.rs`) and written next to `bridge.py` in
  Play. **It must stay standard-library-only**; the bridge runs on a
  plain `python3` with no installed packages.
- `bridge.py` is the same story: a pure-stdlib runner.

## Test commands

The blessed paths (full table in [CONTRIBUTING.md](CONTRIBUTING.md)):

```console
automata test        # cargo test --workspace, then pytest
automata check       # fmt / clippy -D warnings / rustdoc -D warnings
python3 scripts/build_site.py --check   # after any docs/*.md edit
```

Sandbox caveats:

- No linkable `libpython` (many sandboxes): build/clippy the bindings
  with `PYO3_BUILD_EXTENSION_MODULE=1`, and run
  `cargo test --workspace --exclude automata-python` — those Rust tests
  run on CI. Python-side behaviour is covered by pytest against the
  maturin-built wheel.
- No network: run `scripts/setup-offline-env.sh` first (see
  [development.md](docs/development.md), "Offline / sandboxed
  environments").
- Render tests need a GPU or a software Vulkan driver; without one they
  skip themselves — that is expected locally, not on CI.

## Do not touch (without an explicit ask)

- **`docs/site/`** — generated from the Markdown by
  `scripts/build_site.py`. Never hand-edit; rebuild and commit the
  output instead.
- **`tests/determinism/expected.txt`** — the cross-platform physics
  fingerprint. It changes only when a deliberate, reviewed physics
  change lands; a mismatch means your change altered simulation
  behaviour, not that the file is stale.
- **`game.apk`** — built and committed by the Android workflow, not by
  hand. **`game.zip`** — regenerated only with `scripts/game_zip.sh`
  when `examples/oberon/coin_run` changes; CI fails if it's stale
  (`scripts/game_zip.sh --check`).
- **Fixture copies** under `tools/puck/tests/data/` — deliberately
  minimal test fixtures, not mirrors of the real package; trim or extend
  them for a test, don't "sync" them wholesale.
- **`.gitignore`d paths** — `target/`, `.venv/`, `vendor/`, `.cargo/`,
  `.oberon/`, built `_core*.so`. Never force-add them.
- **MSRV (1.86) and edition (2021)** — bumped deliberately, not
  casually. `unsafe` is forbidden workspace-wide (`deny` in
  `automata-python` for PyO3's macros); do not add exceptions.
- **The version number** — bumped only when cutting a release, per the
  scheme in `CONTRIBUTING.md` (every 10 patches → a minor, every 10
  minors → a major: 0.1.9 → 0.2.0, never 0.1.10). It lives in
  `[workspace.package]` in `Cargo.toml`, with hand copies in
  `web/engine/Cargo.toml` and `tools/oberon`; ordinary changes never
  bump it.

## CI is the reviewer

Green CI is the only merge gate; the workflows in `.github/workflows/`
run fmt/clippy/test/doc, the docs-site check, the Python suite, the
example games, determinism, speed, the tutorial walkthroughs and the
exports. If a gate fails because of your change, fix the change — do not
weaken the gate. `main` must always build.
