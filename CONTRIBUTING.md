# Contributing

AUTOMATA is a 2D & 3D game engine with a Rust core and Python gameplay
scripting. This page is the blessed path from a clone to a merged change:
setup, tests, the shape of a change, review. Where code lives is the
[contributor map](docs/contributor-map.md); what to build next is in
[`ROADMAP.md`](ROADMAP.md) and the three standing plans in
[`docs/projects/`](docs/projects/README.md): [`savant.md`](docs/projects/savant.md),
[`magnus.md`](docs/projects/magnus.md) and [`orion.md`](docs/projects/orion.md).

## Setup

You need a Rust toolchain (stable; MSRV 1.86) with `rustfmt` and `clippy`,
Python 3.11+ and, on Linux, `patchelf` for wheel repair.

```console
scripts/install-dev.sh     # `oberon`, `automata-cli` and `automata` on
                           # PATH, a desktop entry, a managed .venv
automata doctor            # what this checkout is set up with
```

`automata` is this checkout's command line: `automata build`,
`automata test`, `automata check`, `automata venv …`, `automata python …`.
Nothing installed yet? `python scripts/build.py` builds the engine and the
Python wheel; `python scripts/build.py --all` also runs every gate and
suite below. In a network-restricted sandbox, use
`scripts/setup-offline-env.sh` (see
[docs/development.md](docs/development.md), "Offline / sandboxed
environments").

## Tests

One command per suite — the same suites CI runs (CI adds feature flags
and GPU splits; see `.github/workflows/ci.yml`):

| Suite | Command |
|---|---|
| Rust + Python | `automata test` — `cargo test --workspace`, then pytest |
| Gates | `automata check` — fmt, clippy `-D warnings`, rustdoc `-D warnings` |
| Python only | `pytest crates/automata-python/tests/python` |
| Example games | `pytest examples/oberon/<game>/tests`, `pytest examples/python/tests` |
| Docs site | `python3 scripts/build_site.py --check` |
| Tutorials, speed, determinism, UI format | `python scripts/check_*.py` (see below) |

Notes:

- The bindings' Rust test binaries link `libpython`; on a machine without
  one (some sandboxes) run `cargo test --workspace --exclude
  automata-python` — CI runs those tests for you.
- The `check_*` scripts: `check_tutorial.py`, `check_speed.py` and
  `check_ui_format.py` take `--oberon target/release/oberon`;
  `check_determinism.py` compares against
  `tests/determinism/expected.txt`; `check_completions.py` checks a
  project's language server. CI's exact invocations live in
  `.github/workflows/ci.yml`, which also builds the wheel, runs the
  example games and exports a real build.
- After editing any page under `docs/wiki/` or `docs/*.md`, run
  `python3 scripts/build_site.py` and commit the regenerated
  `docs/site/`; CI fails when it's stale.

## The shape of a change

1. **Read before writing.** Inspect the existing code and the spec
   ([`build.md`](build.md), section 10): one subsystem at a time, no
   large uncontrolled rewrites, the build green after each step.
2. **Follow the conventions** — details in
   [docs/development.md](docs/development.md): no `unsafe`, every public
   item documented, crate-local `thiserror` errors, `tracing` instead of
   printing, shared dependencies declared in the workspace
   `[workspace.dependencies]` (new ones need a reason in the commit
   message), `cargo fmt`.
3. **Ship tests with the change** — unit tests next to the code,
   integration tests in `tests/`, Python behaviour in
   `crates/automata-python/tests/python`.
4. **Move the Python and Rust sides together.** A new bound API lands in
   the PyO3 module, `_core.pyi`, `__init__.py` and — when behaviour
   scripts see it — `script_api.py`. The
   [contributor map](docs/contributor-map.md) walks the hit volume API
   end to end as the example.
5. **Rebuild the docs site** when you touch the Markdown (above).
6. **Commit in the imperative** and name the subsystem or track
   (`Fix hit-volume restart`, `Savant/S3: split the renderer's frame
   loop`).

## Review

Open a pull request against `main`; **green CI is the only gate**. Keep
the steps small and reversible — `main` must always build, and a change
should ship on its own. A reviewer (or a fresh AI session) should be able
to find every part of it from the docs alone; update them in the same PR.

## Versioning

AUTOMATA counts releases its own way — the full rules are in
[`CHANGELOG.md`](CHANGELOG.md) under "How versions count":

- A release adds one to `z` (the patch number): a roadmap-sized feature
  or a batch of fixes, each release with its own section in the
  changelog.
- **Every 10 patches, `y` goes up by one and `z` starts again at 0** —
  so 0.1.9 is followed by 0.2.0, never 0.1.10.
- **Every 10 minors, `x` goes up by one and `y` starts again at 0** —
  so 0.9.9 is followed by 1.0.0. `x` is 0 until then.

The number lives once, in `[workspace.package]` in
[`Cargo.toml`](Cargo.toml); the workspace crates and the Python wheel
(`automata-engine`) take it from there. Two places outside the
workspace carry a copy by hand and are bumped with it:
[`web/engine/Cargo.toml`](web/engine/Cargo.toml) and
[`tools/oberon`](tools/oberon/pyproject.toml) (`pyproject.toml` and
`oberon/__init__.py`). Puck (`tools/puck`) versions and releases on its
own (`puck-vX.Y.Z` tags).

Bump the version when a release goes out, not with individual pull
requests.

## Where things live

The [contributor map](docs/contributor-map.md) is one page: the layers
(Python API → PyO3 bridge → engine crates → editor), what moves together
across the Python↔Rust boundary, and a worked example — "where do I
change the hit volume API?" — answered file by file.
