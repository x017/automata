# SAVANT

A plan for making AUTOMATA **cleaner and more usable**: for the people who
play and build with it, for the people who contribute, and for the agents
that help maintain it.

*Savant* is both this roadmap and the working label for the changes made
under it. Commits that belong to a track say so (`Savant/S3: split the
renderer's ...`).

What to *add* to the engine (as opposed to cleaning up what exists) is the
companion plan, [MAGNUS](magnus.md).

## Principles

1. **Legible over clever.** A stranger (or a fresh AI session) should find
   where something lives without reading the whole tree.
2. **One blessed path per task.** One way to set up, one way to test, one
   way to add a scripting API. Alternatives are documented as alternatives.
3. **Conventions live outside heads.** Written once in a doc, enforced by
   a test or a lint where possible.
4. **Measure before optimizing.** A change to speed keeps its before/after.
5. **Small, reversible steps.** Each item ships on its own and keeps the
   suites green.

## Status

⬜ not started · 🔨 in progress · ✅ done

---

## S1. Legibility: say what this is and where things are

- ✅ A README pitch (what it is, who it's for, why it) and a feature
  maturity table.
- ✅ `CONTRIBUTING.md`: setup, test, the shape of a change, review.
- ✅ A **contributor map**: Python API vs PyO3 bridge vs engine crate vs
  editor; "where do I change the hit volume API?" answered in one page
  (`docs/contributor-map.md`, with the nine-step hit-volume walk-through
  as the worked example).
- ⬜ "Add a scripting API" how-to (the Rust + `.pyi` + `script_api.py`
  path, so the two sides don't drift).
- ✅ `AGENTS.md`: how an AI agent should work here (layering, the
  Python↔Rust boundary, test commands, do-not-touch areas). The audience is
  vibe coders; `llms.txt` teaches agents to *read* the docs, this teaches
  them to *work* in the repo.
- ⬜ Refresh `docs/architecture.md` against the code.

**Done when:** a new contributor can go from clone to a green test run and
a merged-shaped change using the docs alone.

## S2. Setup and tooling

- ✅ `scripts/install-dev.sh`: `oberon`, `automata-cli` and `automata` on
  PATH, an Oberon desktop entry, and a managed `.venv`.
- ✅ `automata` dev command: `venv info|shell|update|...`, `python`, `pip`,
  `build`, `test`, `check`, `doctor`.
- ⬜ A version-skew guard: the running Python module and the checkout
  disagreeing is reported, not silent.
- ✅ One documented, minimal test command for each suite (Rust, Python,
  example games) — the table in `CONTRIBUTING.md`.

**Done when:** `git clone && scripts/install-dev.sh && automata test` is
the whole story.

## S3. Maintainability: keep the tree navigable

- ⬜ Split the god-files, one at a time, no behaviour change:
  `automata-renderer/src/renderer.rs` (7k), `oberon/src/play.rs`,
  `oberon/src/doc.rs`, `automata-cli/src/lib.rs`.
- ⬜ One error convention: where typed errors (`thiserror`) belong and
  where a `String`/`PyErr` boundary is right, then align crate by crate.
- ⬜ A drift guard for the Rust↔Python surface (conformance tests that
  fail when a bound API isn't in `_core.pyi` / `script_api.py`).
- ⬜ A module-size budget (soft, reported) so new monoliths are noticed.

**Done when:** no file needs a map to navigate, and a PyO3 change can't
silently leave Python behind.

## S4. Performance: know the numbers, fix the obvious

- ✅ A benchmark harness (headless frame timings per example, startup,
  memory) with a checked-in baseline: `scripts/bench.py` and
  `benchmarks/baseline.json`, per subsystem and in its own process.
- ⬜ Fix known naive paths, one at a time:
  - ✅ `Scene::despawn_recursive` grouped the hierarchy once instead of
    rescanning the world per member: 149 ms → under 15 ms for 2,000
    children, guarded by a ratio test against the old walk.
  - ✅ The transform pass allocates nothing per entity any more, looks the
    parent up in the query, and skips scenes that have no hierarchy.
  - ⬜ The script host: `SceneView::snapshot` still walks every entity per
    frame with about twenty component lookups and a heap allocation each.
    Measured since: a crate that does nothing costs 2.3 µs a frame
    (`frame.static.1000` is 2.4 ms against 4.4 ms for `frame.level.1000` on
    one machine), so the snapshot is one of several full-world passes rather
    than the one to fix alone. See M14.
- ✅ Regression checks in CI against the baseline: 10% slower fails, once a calibration loop divides the machine's speed out.
- ⬜ Keep `docs/wiki/guides/performance.md` in step with the numbers.

**Done when:** a performance change shows before/after, and CI notices a
10% regression.

## S5. Public launch: earn trust

- ⬜ Issue and PR templates, labels, and a curated good-first-issue list.
- ⬜ A stability policy: what's frozen at 0.x, how deprecations work.
- ⬜ FAQ: license, platforms actually tested, support expectations, and
  the project's origin in its own words.
- ⬜ Platform matrix (what runs where, what CI proves).
- ⬜ Showcase of the example games; a roadmap page that matches reality.
- ⬜ The trust files: `CODE_OF_CONDUCT.md`, `SECURITY.md` (private
  disclosure), and `GOVERNANCE.md` / `MAINTAINERS.md`.

**Done when:** a stranger can answer "what is it, can I trust it, will it
run, who fixes it" from the repo alone.

## S6. Integration: main stays the trunk

A long-lived branch is the most expensive maintainability habit there is:
it hides the real state from newcomers (they see `main`), makes every
merge bigger, and turns "done" into "done somewhere". This branch alone is
366 commits ahead of `origin/main`; that is a backlog, not a workspace.

- ⬜ Merge finished work to `main` in small batches (weekly at most):
  green CI is the only gate.
- ⬜ Unfinished work behind feature flags or in short-lived branches, not
  in a month-long one.
- ⬜ Branch protection on `main`: required checks, no direct pushes.
- ⬜ A release cadence: tag from `main`, changelog written per release.
- ⬜ Rebase or merge `main` into working branches daily.

**Done when:** `main` is what people run, and no branch is older than a
week.

## S7. Learn: the 0-to-100 tutorial

A guided path that takes someone from "I installed it" to "I shipped a
game", with a runnable example per chapter. The tone: build something
small, then make it beautiful.

The curriculum, in order:

1. **Install and look around**: Oberon, a new project, the viewport.
2. **The scene**: entities, transforms, primitives, materials, lights.
3. **Prefabs and attributes**: one machine, many instances.
4. **Your first script**: `start` / `update`, input, state, a moving cube.
5. **Physics**: colliders, a character controller, a jump.
6. **Combat**: hit volumes, a blade, projectiles from a prefab.
7. **Animation**: clips, events, a state machine, root motion.
8. **A custom particle system**: the worked example below.
9. **UI**: a HUD in Oberon Studio, world panels, focus and screens.
10. **Sound and music**.
11. **Waves, score and a boss**: the structure of a small action game
    (`examples/oberon/machine_requiem` is the reference).
12. **Saves and settings**.
13. **Debugging and performance**: the profiler habits, headless runs.
14. **Ship it**: export to desktop, web and Android.

The custom particle example (chapter 8) walks through: the preset vs a
`.particles` file, every field (lifetime, size, colour over life, speed,
gravity, spread, rate, burst), emitting from a script with
`ctx.particles.burst`, attaching an emitter to an entity, and tuning a
signature effect (a sword trail, a summoning ring) until it looks right.

- ⬜ Each chapter: a wiki page, a runnable `examples/` project, and a test
  that runs it headless.
- ⬜ One "finished game" tutorial that ties the chapters together.

**Done when:** someone who has never used AUTOMATA can follow the path and
end with a game they built and exported.

## S8. Hygiene and robustness

- ⬜ **Repo weight.** `.git` is over 8 GB (a 4 GiB pack from committed
  binaries: `game.apk`, regenerated docs, models) - a public-clone blocker.
  Going forward: `.gitattributes` / LFS for binaries and a check that CI
  artifacts aren't committed. Before launch: documented shallow clone, and
  a one-time history cleanup (git-filter-repo) with the maintainer's sign-off.
- ⬜ **Parser robustness.** Fuzz or property tests for the user-supplied
  formats (RON scenes, UI JSON, prefabs, glTF), and an error story that
  names the file, line and field.
- ⬜ **Supply chain.** `cargo-deny` (licenses, bans, advisories) and
  `cargo-audit` in CI, plus a dependency-review policy.
- ⬜ **Save compatibility.** A versioning and migration policy for save
  files and settings.
- ⬜ **Accessibility and i18n.** A note on what's supported (the renderer
  does bidi; fonts and UI scaling exist) and what isn't yet.
- ⬜ **Platform parity.** macOS editor download (currently source only).

**Done when:** a stranger can clone quickly, feed the engine a broken file
safely, and know what's supported where.

---

## First cut

S1 and S2 are mostly done. The order I'd take: **S1's contributor map +
`CONTRIBUTING.md`**, then **S6 (get `main` current)**, then the first
tutorial chapters of **S7**, then S3 splits and S4 measurements, with S8's
repo-weight and parser work before any public launch, and S5 as the launch
checklist.

A note on perfectionism, since it's the reason `main` is four weeks behind:
every track above has a *done-when* line on purpose. The job is not to make
each thing perfect before it ships; it's to define what done means, ship it,
and let the next iteration raise the bar. Polish in the open beats polish
in a branch nobody can see.
