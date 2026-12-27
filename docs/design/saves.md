# Save Slots — Design Document

**Status:** M7, first item — slice A (envelope, `.bak`, migration table) and slice B
(game-facing `version`/`on_migrate`, envelopes counted apart) are merged;
slice C (a picture beside each slot, the Save/Load page) is in progress

MAGNUS M7, first bullet: *"Save-slot versioning and migration."* Slots
themselves shipped long ago (ROADMAP C3, ✅): `ctx.save` is a JSON dict
with named slots, atomic writes, settings beside it. What is missing is
the part that makes a save outlive the build that wrote it, and that is
the whole of this document.

The repo already has three answerable precedents, and a save should
follow them rather than invent a fourth:

- **Scene files** carry `SCENE_FILE_VERSION` (`automata-core/src/scene_file.rs`),
  refuse anything newer, and migrate older files on load — version 1's
  collider offsets are divided by the entity's scale, so a 0.1.1 project
  still collides the way it did.
- **UI documents** carry `UI_FORMAT_VERSION` (`script_api.py`) and refuse a
  newer file with the file, the version it found and the newest it reads.
- **Replays** carry `REPLAY_FORMAT` and refuse a mismatch the same way.

Saves — the one file a player keeps for years, across engine updates and
game patches — carry `"format": 1` and nothing reads it.

---

## Ground truth (what already exists)

- **The dict.** `SaveData` (`script_api.py`) is `ctx.save`: JSON values
  only (`_plain` rejects the rest by name), written at the end of any
  frame that touched it, nested edits included, through `SaveStore.write`
  — `tmp` file then `os.replace`, so a crash leaves the old save or the
  new one, never half of each.
- **The envelope.** `{"format": 1, "saved_at": <f64>, "data": {…}}`,
  `_SAVE_FORMAT = 1`. On read, `_load` takes `raw["data"]` and never looks
  at `format`.
- **The slots.** `saves/<slot>.json` under the save dir: `.oberon/save`
  in Oberon and under `run_scene`, the game's user-data folder in an
  export, `$AUTOMATA_SAVE_DIR` over all of them, and nothing in headless
  runs. `use`, `slots`, `exists`, `delete`, `clear`; `SaveSlot` reports
  `name`, `saved_at`, `keys`.
- **The settings.** A sibling `settings.json` with the same `format`
  field, engine-owned: `volume`, `graphics`, `bind`/`rebind`. Applied on
  the first frame.
- **Level state already rides inside a slot.** `ctx.world.save(key="world")`
  puts a streaming world's `WorldMemory` into `ctx.save[key]`, so a save
  that restores a slot restores which doors were opened, which trees were
  felled. It arrives as plain RON text inside a JSON string.
- **Failures are survivable today.** A file that won't parse is moved to
  `<slot>.json.broken` with a warning and the game starts fresh; nothing
  is destroyed, but nothing is recovered either.

## What goes wrong without a version

1. **A patch renames a key.** `coins` becomes `credits`, and
   `ctx.save.get("coins", 0)` hands every returning player zero. The game
   can sniff old keys by hand, and every game writes that differently —
   or doesn't, and loses the progress.
2. **A save travels backwards.** A player on a newer build has a slot the
   older build loads without complaint, because nothing compares
   versions. Half the fields are absent and the game invents defaults.
3. **No Save/Load screen is possible.** `SaveSlot('1', 1789…, 4)` is
   everything the UI knows: no playtime, no scene, no picture. The
   first thing a commercial game needs is the thing the slot can't say.

## Decisions

### 1. Version the envelope, and read the old ones as version 1

```json
{"format": 1, "version": 3, "saved_at": 1766…, "playtime": 4213.5,
 "scene": "levels/dungeon.scene.ron", "data": {"credits": 120}}
```

A file with no `version` is version 1 — that is exactly what is on
players' disks today, so the migration path starts before the feature
does.

### 2. Refuse what this build cannot know

Loading a slot whose version is newer than the game declares fails with
the house error, worded like the UI format's: *"slot 1 is a version 4
save; this build reads up to version 3 (update the game)"*. Loading
forward silently is how a save gets half-written into a newer shape.

### 3. The game owns its payload's migrations

The game declares how far its own format has come and how to bring the
old ones forward:

```python
ctx.save.version = 3

@ctx.save.on_migrate(1)
def from_v1(data):
    data["credits"] = data.pop("coins", 0)
    return data

@ctx.save.on_migrate(2)
def from_v2(data):
    data["credits"] = int(data["credits"] * 100)   # pennies now
    return data
```

On load the engine runs every step from the file's version up to
`ctx.save.version` in ascending order, each handed the dict and returning
it, rewrites the slot once when the last one succeeds, and logs
`"slot 1 moved from version 1 to 3"`. If a step raises, the file stays
untouched, the error is logged with the step's version, and the slot
starts empty — a save we cannot read is never overwritten by guesses.

### 4. The engine owns the envelope's migrations

Changes to the wrapper rather than the payload (a thumbnail moving to a
sidecar, `saved_at` moving out of `data`) are the engine's business, so
they live in a fixed table in `script_api.py`, run before the game's
steps, and are tested against checked-in fixture files — one per version,
each a real file from an old build, not a dict built in the test.

### 5. Slots say what a Save/Load screen needs

The engine adds `playtime` (accumulated frame deltas, so it is
reproducible in tests), `scene` (the scene file's name), and a thumbnail
beside the slot (`<slot>.png`, written when a renderer exists — Oberon's
Play mode and exports; headless runs write none and the screen shows a
placeholder). `SaveSlot` grows `playtime`, `scene` and `thumbnail`
fields; the existing three stay, so no caller breaks.

### 6. One backup, and only one

Before a slot is replaced, its current file is copied to
`<slot>.json.bak`. Loading falls back to the backup when the main file
won't parse, and says so. This turns today's "moved aside, start fresh"
into "the last good save still works".

### 7. Settings get the same envelope, with engine-only migrations

`settings.json` carries a `version` too. Its migrations are fixed in
`script_api.py` because the engine owns every key, so a renamed preset or
binding spelling heals without the game's help.

### 8. One `SaveData` for both loops, so versioning happens once

`at.Game`'s frames are handed a different context: the pyo3 `FrameContext`
(`crates/automata-python/src/context.rs`), which carries `resources` but no
`save` — that is why the object-oriented loop cannot save today. Slice B
gives it one that *is* `script_api.SaveData` (built over the same save
store), not a second implementation: a slot written by an `at.Game` game
and one written by a script-per-entity game are then byte-identical, both
envelopes get the same `version` and refusal rules, and the migration chain
has exactly one home. `ctx.settings` follows for the same reason.

*As built (envelope vs payload):* decisions 3 and 4 only both hold if the
two series are counted apart, so a slot writes `"engine": _SAVE_VERSION`
beside `"version"`. The engine's fixed table migrates the envelope from
that number up to `_SAVE_VERSION` and runs first — so an envelope change
still reaches a slot a game has stamped with a higher number, and no step
is ever applied twice. The payload runs after, from the slot's `version`
to the game's declared one, using only the game's steps.

*As built (`at.Game`):* no Rust change was needed — `FrameContext`'s fields
are `#[pyo3(get)]`, but `Game.run` builds the `tick(ctx)` it passes to Rust
in Python, so the callback gets a thin wrapper (`_SavedFrame`) that
delegates everything and adds `save` and `settings`. The slot is built once,
before `on_start` (where a game sets `self.save.version` and registers its
migrations), ticked with `ctx.time.delta`, and written at the end of the
frame like the script host does.

## Slicing

| Slice | Contents | Rust? | Verifiable here? |
|---|---|---|---|
| **A** | Envelope `version`, refuse-newer, the engine's migration table, `.bak` write + fallback, `playtime`/`scene` in the envelope and `SaveSlot`, the same version and refusal for `settings.json`, tests for all of it | no (Python) | CI only |
| **B** | Game-facing migrations: `ctx.save.version`, `on_migrate`, run-once-then-rewrite, the log line, fixture saves per version (`tests/python/fixtures/saves/coin_run-v{1,2}.json`), Coin Run migrated for real (`best` → `best_run`, in `rules.py`, its test and the tutorial's blocks) — plus `ctx.save`/`ctx.settings` on the object-oriented `at.Game` loop, so versioning reaches every game and not only script-per-entity ones | no | CI only |
| **C1** | The save layer's half of the pictures: `THUMBNAIL_SIZE`, a `Backend.thumbnail(size)` hook, `<slot>.png` written on every real flush (and a stale one removed when the driver can't draw), `SaveSlot.thumbnail`, delete taking the picture with the slot, `docs/wiki` and the site | no (Python) | CI only |
| **C2** | The drawing half: `Backend.save_picture(path, size)` — which a driver implements because the driver owns the renderer — in *both* hosts, since they draw differently: the engine's windowed loop (`crates/automata-core`'s runtime renders `DrawList` at thumbnail size after the frame it saved; handles belong to the live renderer, so it cannot be a second renderer) and Oberon's Play, which renders its own viewport rather than the engine's loop. Headless says no picture. Then the Save/Load page — slot list with picture, playtime, scene, delete, overwrite confirm, names — and the `OBERON_SCENE` the bridge already reads | yes (`crates/oberon`, `crates/automata-core`) | CI only |

Slice A alone fixes losses 1 and 2 for engine-shaped changes and makes
the slots listable; B gives games the same power; C is the screen that
uses them.

**Note for implementers:** `tools/puck/tests/data/automata/script_api.py`
is a hand-written stub (52 lines of signatures) for Puck's tests, not a
copy, so it needs nothing from a save change; `keys.rs` `include_str!`s the
real module for its keyboard table, and the page under `docs/site` is
rebuilt with `scripts/build_site.py`.

## Non-goals

- **No automatic world or entity snapshot.** What a save holds stays the
  game's business; `ctx.save` is data and `ctx.world.save` is the one
  engine-provided shortcut. Inventing a second, engine-shaped save would
  fight the first.
- **No cloud-sync work.** Steam Auto-Cloud already points at `saves/`.
- **No compression, encryption or binary format.** JSON stays: it is
  diffable, hand-inspectable and the format players' files already use.
- **No downward migration.** An older build refuses a newer save, by
  design, and says so.

## Open questions (settled)

1. **Player-facing slot names.** *Settled: any name the game chooses.*
   `ctx.save.use("hard mode")` already works; the Save/Load page shows the
   name a game gave a slot, and `"default"`, `"1"`, `"2"`, `"auto"` are
   just names a game can use, not a separate scheme.
2. **Thumbnail cadence.** *Settled: every flush.* A slot's picture is
   written whenever the slot is actually written (nothing changed, no
   readback), so a game gets pictures without writing for them.

*Settled:* `at.Game` parity (the OO loop has no `ctx.save` at all today)
ships in slice B rather than as a separate item — "saves are versioned"
should not quietly mean "for script-per-entity games only".
