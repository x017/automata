# Oberon Extensions — Design Document

**Status:** proposal for review · **No code yet**

MAGNUS M5: *"Python-first should include the editor."* Today there is no
plugin API at all — if you want Oberon to do something it doesn't, you
fork it and write Rust. **Done when: a user can add a tool to Oberon
without touching Rust.**

This is the design for how. It answers the two questions that decide the
milestone: what does an extension *look like* to its author, and what
runs where.

---

## Ground truth (what already exists)

- **Oberon never embeds a Python interpreter.** Play mode starts the
  project's `python3` on `bridge.py` and talks JSON-lines over
  stdin/stdout (`crates/oberon/src/bridge.rs`). The editor works with
  *any* `python3`, whether or not the `automata` package is installed.
  Any extension design inherits this: extension code runs
  **out-of-process**, always.
- **The editor link is a complete, permissioned scene protocol** — a
  local WebSocket JSON-RPC 2.0 server (`editor_link.rs`), off until the
  user turns it on (Settings ▸ AI Link), `127.0.0.1` only, token-gated,
  every change a normal undo step. Its 27 methods already cover what a
  tool needs: `scene.tree/save/open`, `entity.create/edit/duplicate/
  delete`, `component.add/remove`, `tiles.paint/move`, `terrain.sculpt`,
  `prefab.make/instantiate`, `edit.undo/redo`, `play.*`, `console.read`,
  `view.picture`, `view.camera`.
- **`oberon python [ARGS…]` runs the project's interpreter** — an
  existing, shipped way to invoke Python in a project without new CLI
  code.
- **There is no UI surface.** Panels, menu items, and toolbars are drawn
  by Rust; nothing lets Python declare them. That is the only part of M5
  that fundamentally requires editor code.
- **No plugin concept exists anywhere** (no ABI, no loader, no
  marketplace, no hidden half-built API to extend).

## The author-facing API: one surface, two hosts

An extension is **plain Python in the project** — diffable text, like
everything else in this engine:

```
my-game/
  extensions/
    level_tools.py      # imported by the extension runner, nothing else
    export_stats.py
```

The API is declarations plus a context:

```python
# extensions/level_tools.py
from automata import ext

@ext.tool("Scatter rocks", help="Drop rocks over the selection.")
def scatter(ctx: ext.Context, density: float = 0.1) -> None:
    for pos in ctx.selection.positions():
        ctx.scene.create(kind="Cube", position=pos, data={...})

@ext.menu("Level", "Import CSV…")
def import_csv(ctx: ext.Context, path: str) -> None:
    ...                                   # entity.create per row

@ext.importer("*.csv", name="CSV level")
def import_level(path: str, ctx: ext.Context) -> None:
    ...

@ext.panel("Selection stats")
def stats(ctx: ext.Context) -> dict:
    return {"entities": len(ctx.selection)}
```

Rules the API commits to:

1. **`automata.ext` imports no native code.** Like `script_api`, it is
   pure stdlib — the runner starts fast, works in any `python3`, and the
   whole surface is testable without building the engine.
2. **Mutations go through the editor link** (`entity.edit`,
   `entity.create`, …), so every change an extension makes is an **undo
   step** and the safety story is the AI Link's story: opt-in, local,
   token, visible.
3. **One declaration model, two hosts.** The same file declares tools,
   menus, panels, and importers whether or not the editor UI host (below)
   exists yet — no throwaway API when the Rust slice lands.
4. **No per-frame extensions.** Per-frame Python is Play scripts'
   job (`bridge.py`); editor extensions are event-driven (invoked,
   imported, refreshed). This keeps the IPC budget honest.

`ext.Context` is a thin wrapper over the link: `ctx.scene`,
`ctx.entity(id)`, `ctx.selection`, `ctx.save()`, `ctx.log(...)`, plus
raw `ctx.call("method", params)` escape hatch.

## Transport and hosts

### Host A (v0): the runner over the existing editor link — zero Rust

```
extension file ──declares──▶ automata.ext runner ──JSON-RPC/WS──▶ editor link
   (project)                  (project python)      (localhost, token)
```

Invocation with today's CLI:

```console
oberon python -m automata.ext list             # what is declared here
oberon python -m automata.ext run scatter --density 0.2
```

- Tools and importers run as **one process per invocation**: read
  `link.json` (the editor publishes port/token), connect, do the work,
  exit. Fast, stateless, trivially testable.
- **Menus and panels are declared but inert in v0** — `list` shows them
  tagged `needs editor UI`. They are part of the API from day one so
  slice B doesn't rewrite anyone's extension.

### Host B (Rust slice): the editor renders the declarations

The editor gains an extension host: for each **enabled** extension it
starts one long-lived runner (same JSON-lines shape as `bridge.py`),
receives declarations, and renders them natively:

- `@ext.menu("Level", "Import CSV…")` → a real menu entry,
- `@ext.panel(...)` → a dockable panel that **pulls** data on a timer
  while visible (editor stays at framerate; Python runs only when a
  panel is on screen or a callback fires),
- `@ext.tool(...)` → a toolbar button / command-palette entry.

New editor-link methods carry the UI traffic (`ui.menus`, `ui.panels`,
`ui.invoke` …), so there is **one protocol, one token, one undo model** —
not a second socket with its own auth story. The runner stays
out-of-process: the "never embed Python" principle does not bend for
plugins.

Plus the MAGNUS bullet that needs the CLI: **`oberon extensions`**
(`list`, `enable`, `disable`, `status`) and a Settings page listing what
is enabled.

## Slicing (delivery order)

| Slice | Contents | Rust? | Verifiable here? |
|---|---|---|---|
| **A** | `automata.ext` (declarations, link client, runner CLI), docs page `oberon/extensions.md`, one example extension, tests with a fake link server | no | yes — pytest, basedpyright, full local loop |
| **B** | Editor UI host (menus/panels/toolbars), `ui.*` link methods, `oberon extensions` command, enable/consent UI, **extensions manager page** (list/enable/disable/run), example gains a panel, docs update | yes (`crates/oberon`) | CI only |
| **C** | Long-lived runner lifecycle: file-watch reload (the `bridge.py` `reloaded` pattern), **"Edit tool" → Oberon's code editor**, enable-per-project config, extension-excluded exports | mostly | split |

Slice A alone already satisfies "add a *tool* without touching Rust" for
tools and importers; B completes the MAGNUS bullets (panels, menu items,
the `oberon extensions` command). C is polish.

## UI for loading and editing tools

Three surfaces, each slotted into the slices above — this is the
"loading and editing" UI requested for review:

1. **Loading — an extensions manager.** A page listing every extension
   found in `extensions/`: name, what it declares, an enable/disable
   toggle, load errors inline, and a Run button per tool. The slice-B CLI
   (`oberon extensions list/enable/disable/status`) reads and writes the
   *same* state, so the page and the terminal never disagree. Slice A
   ships the terminal version (`automata.ext list` / `run --ask`) so the
   manager has something to manage from day one.
2. **Editing the code — jump to source.** Right-click a tool → *Edit*
   opens its `extensions/*.py` in Oberon's built-in code editor, and
   file-watch reload (the `bridge.py` `reloaded` pattern) applies the
   save to the running host without restarting anything. *Slice C.*
3. **Editing the settings — generated forms.** A tool's parameters come
   from its Python signature (`density: float = 0.1`), so the host can
   draw the form itself: click the tool → a dialog with a slider labeled
   "density" → Run. Slice A ships the cheap version (`run --ask` prompts
   for each parameter, pure Python); slice B renders the same schema as
   in-editor widgets. No extra API either way — **the signature is the
   schema**.

## Performance and DX — the trade-off, stated plainly

- **Extension compute is identical in both hosts** (out-of-process
  Python either way — the interpreter is never embedded). The difference
  is UI and invocation.
- **v0:** JSON-RPC per call over localhost — millisecond-scale, fine for
  event-driven tools and batch importers (their workload is one call
  burst per invocation). It would be the wrong shape for per-frame work,
  which is why the API doesn't offer it.
- **Host B:** UI renders at the editor's framerate in Rust with zero
  Python involvement; Python is asked only on invocation or panel
  refresh. Strictly better where it matters — but only it has UI at all.
- **Author DX:** B is the better end state (click a button, see a panel);
  A's invocation is CLI-level. **Build DX:** A wins decisively —
  edit/run/test loop entirely in Python, testable without the engine;
  B's host code is Rust with CI-only feedback in this environment.
- Because the API is shared, **A is a strict subset of B**: nothing built
  in A is discarded when B lands. Ship A first, review B's design
  against real extensions.

## Non-goals

- No Rust plugin ABI, no dylib loading, no `unsafe` extension surface.
- No extension marketplace or remote install (files in the repo, like
  everything else).
- No Python in the editor's process — ever.
- No per-frame editor callbacks (Play scripts own frames).

## Open questions (for review)

1. **Discovery folder:** proposal — `extensions/` at the project root
   (diffable, ships in the repo; excluded from game exports like
   `.oberon/`). Alternative: `.oberon/extensions/` (hidden, but not
   diffable-by-default).
2. **Enablement:** proposal — a list in the project config next to
   `[tool.oberon]` settings for slice B; slice A needs nothing (you run
   what you invoke). First UI-mutating session prompts like AI Link does.
3. **Panel model:** proposal — pull (`ui.panels` returns data when the
   editor asks), not push; what should the refresh default be (~2 Hz)?
4. **Runner lifetime:** v0 is process-per-invocation; slice B should be
   long-lived with file-watch reload (mirrors `bridge.py`). Confirm.
5. **Module name:** `automata.ext` (short) vs `automata.oberon_ext`
   (unambiguous). Proposal: `automata.ext` — the host is named by the
   `ctx`, not the import.
6. **Manager placement:** the extensions manager page — a Settings page
   (next to the consent switch), or a bottom-dock tab next to Files and
   Assets? Proposal: **bottom dock** — it is browsable content, not a
   preference.
7. **Example extension:** candidates — a CSV/TSV level importer, a
   "scatter instances over selection" tool, or a selection-stats panel.
   Which one best proves the API in slice A (importer?) and B (panel)?

## Done-when mapping (MAGNUS M5)

- *Extension API: custom panels, menu items, tools, importers* →
  declarations ship in A; panels/menus become live in B.
- *A `oberon extensions` command and a docs page* → docs page in A;
  command in B (CLI is Rust).
- *One example extension in the repo* → A (tool + importer), extended in
  B (panel).
- **Done when a user can add a tool to Oberon without touching Rust** →
  at the end of A; B makes it feel like a first-class citizen.
