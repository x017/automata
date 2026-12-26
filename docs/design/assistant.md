# The In-Editor Assistant — Design Document

**Status:** shipped — slices A (PR #12), B (PR #13) and C on main

MAGNUS M6, second bullet: *"An in-editor assistant that can see the
scene and act through the editor link."* Puck already gives external
assistants (Claude Code, Cursor, Codex, …) the tools to build a game —
including `editor_*` tools that drive the open editor. What doesn't
exist is the assistant **inside Oberon**: a panel you can talk to while
the scene is open, that knows what's on screen and can change it.

This design answers one question: where does the *brain* live?

---

## Ground truth (what already exists)

- **Puck** (`tools/puck`, `puck-mcp`) is the first-party MCP server: project,
  scene, script, run, test and export tools, plus `editor_status`,
  `editor_scene_tree`, `editor_select`, `editor_edit_entity`, `editor_play`,
  … over the editor link. It is the assistant's hands.
- **The editor link** (`editor_link.rs`) is the permissioned pipe: opt-in,
  localhost, token, every change undoable.
- **Oberon has no chat surface at all** — the AI story today is
  Settings ▸ AI Link (the switch) plus whatever runs *outside* the editor.
- **Agent CLIs already exist on user machines** (Claude Code, Codex, …)
  with their own auth, keys and subscriptions — and each one can attach
  Puck as an MCP server in one line (documented in `puck-setup.md`).

## The three ways to put a brain in the panel

| | **A. Embed the model** | **B. Host an agent CLI** | **C. Bridge out** |
|---|---|---|---|
| What | Oberon does HTTP to an LLM API, runs the tool-calling loop itself, MCP-connects to `puck-mcp` | Oberon spawns the user's agent command in the project (Puck pre-attached), renders the stream, sends the next message | Oberon only shows status; the assistant keeps running outside |
| Editor work | Large: HTTP/SSE client, agent loop, MCP client, key management UI, retry/cost policy | Moderate: spawn + stream + render + config + scene preamble | Trivial — exists today (the AI Link badge) |
| Keys & billing | New: Oberon stores API keys | Reuses the user's existing CLI login | User's |
| Sees the scene | Yes (we build context) | Yes — preamble + Puck's `editor_*` tools | Yes, but no in-editor UI |
| Acts through the link | Yes, via Puck | Yes, via Puck | Yes, via Puck |
| Fails when… | model APIs change, keys expire, we own the whole agent stack | no agent CLI installed (configurable; clear error) | never — but it isn't an in-editor assistant |

**Recommendation: B.** The editor hosts the brain the user already has.
Oberon's job becomes what the editor is good at — process lifecycle,
a panel, and scene context — while the agent loop, model choice and
auth stay with tools that are very good at them and already work with
Puck. A stays on the shelf as a possible later built-in (the panel's
protocol can grow a second backend).

## How B works

```
┌ Oberon ────────────────────────────────────────────────┐
│  Assistant panel (bottom dock or right rail)           │
│    you: make the cube spin and add a score HUD         │
│    asst: … streaming …                                 │
│         ▲ stdout (stream-json or plain text)           │
│         │                                              │
│  spawn: claude -p … ←── cwd = your project             │
│         └── MCP: puck-mcp (project + open editor)      │
└────────────────────────────────────────────────────────┘
```

1. **Config (Settings ▸ Assistant):** the command to run — default
   `claude`, detected per CLI, plus extra args. Oberon stores *no keys*;
   whatever the CLI is logged in with is what it uses. An enable
   checkbox gates spawning, next to the existing AI Link switch.
2. **Spawn on demand:** pressing Send starts (or continues) the
   configured command with the project as its working directory and
   Puck attached (the same MCP wiring `puck-setup.md` documents,
   injected as flags/config so the panel works without setup).
3. **See the scene:** the first message carries a compact preamble
   Oberon builds from the open document — scene name, entity count,
   selection, a short tree — so the answer starts from what's on
   screen, not a guess. (Exactly what `scene.tree` already returns.)
4. **Act through the link:** the agent calls Puck's `editor_*` tools;
   the link's token and undo model are unchanged. The panel shows a
   one-line note when tools touch the scene ("3 edits — Ctrl+Z").
5. **Render:** text in, text out — message bubbles from parsed
   `--output-format stream-json` events when the CLI speaks it, plain
   streamed text otherwise. No HTML, no shell: the command is a list of
   words from settings, arguments are never re-interpreted by a shell.

## Slicing

| Slice | Contents | Rust? | Verifiable here? |
|---|---|---|---|
| **A** | Settings page (command/args/enable), spawn + stream + render in a dockable panel, send/receive turns, spawn errors as panel messages, docs page | yes (`crates/oberon`) | CI only |
| **B** | Scene preamble builder (from the open document), "edits landed" notes from link activity, per-CLI detection presets (`claude`, `codex`, …) | yes | CI only |
| **C** | Session resume across panel open/close, stop button, output search/copy polish | yes | CI only |

Every slice is editor UI, so **all of it sits behind the standing
no-Rust rule** — implementation needs the same one-off relaxation the
assets fix got (CI-only verification), which is asked for with this
review.

## Non-goals

- No LLM API keys, usage metering or model picker inside Oberon (that
  is option A, deferred).
- No reimplementing MCP inside the editor in v0 — Puck is the MCP
  server; the CLI is the MCP client.
- No silent actions: the agent only touches the scene through the same
  token-gated, undoable link the user turned on.

## Open questions (for review)

1. **Panel placement:** a bottom-dock tab (next to Files/Assets —
   browsable content, same argument as the extensions manager) vs a
   right rail above the Inspector (chat wants height). Proposal:
   **bottom dock, tall** — it's a conversation, not a property.
2. **Default command:** ship `claude` as the default with detection
   presets for `codex`/`cursor-agent`? Or empty-with-a-hint until the
   user types one? Proposal: **detect, fall back to a hint.**
3. **Turn model:** one-shot per message (`-p`-style, simple, robust)
   vs keeping a long-lived interactive process (richer, but every CLI
   has its own stdin dialect). Proposal: **one-shot turns with the
   CLI's resume flag**, revisit in slice C. *Resolved in slice C:
   one-shot turns chained with the resume flags — claude
   `--session-id`/`--resume`, codex `exec resume` — no long-lived
   process.*
4. **How much scene in the preamble:** selection + counts only, or a
   depth-limited tree? Proposal: **counts + selection + depth-2 tree,
   capped at ~40 lines.**
5. **Who can enable it:** same trust bar as AI Link (explicit switch,
   localhost only, no keys stored) — confirm that's enough.

## Done-when mapping (MAGNUS M6)

- *First-party MCP server, documented, permissioned* → ✅ already ships
  (Puck; ticked in `c34b709`).
- *In-editor assistant that can see the scene and act through the
  editor link* → slices A–B of this design.
- *Done when: an agent can build and test a small game end to end with
  the tools this repo ships* → already true through Puck from an
  external client; this design makes it true **from inside the
  editor** as well.
