# ORION

The plan for making AUTOMATA **teachable**: the first hour for someone who has
never shipped a game, and every step after it. The third of the three plans —
[Savant](savant.md) keeps what exists clean, [Magnus](magnus.md) adds what is
missing, Orion makes the whole of it learnable.

*Orion* is both this roadmap and the working label for the changes made under
it (`Orion/O2: ...`).

## Why this exists

A question from the maintainer while Magnus M7 was in progress: *"can we make
the Python API more beginner friendly? I'm a beginner in gamedev too."*

The honest answer the repo gave back is not "the API is hard". Everything a
beginner needs is already there, and more of it than most engines ship: 40
example projects, a 268-line cookbook with a tested capstone, a 1,005-line
twelve-module masterclass, six tutorials, and a new-project template that
already reads like a person wrote it (`entity.motor.move(x, z)`, camera
constants with a sentence each, and the motor's settings waiting in the
Inspector).

The gap is different, and it is measurable:

| What a beginner meets | Measured |
| --- | --- |
| `ctx` namespaces on frame one | ~24 (`physics`, `physics2d`, `nav`, `ai`, `gameplay`, `net`, `weather`, `world`, `projectiles`, `cutscene`, `replay`, …) |
| The scripting reference | 1,487 lines |
| Ways to use `at.Game`, documented in the entry point | three (subclass hooks, decorator, procedural) |
| The first masterclass module | 3D and components: `at.Entity("cube").add(at.MeshRenderer.cube(...))` |
| The first answer to "how do I draw a rectangle?" | none under three lines |
| Example projects | 40, none marked *start here* |
| Tutorials | six, 290–434 lines each, no reading order |

So: the API is not too hard, it is **too wide**, and the **first hour is 3D
and component-shaped** while most first games are 2D and rectangles. A
beginner does not need a smaller engine; they need one door, in the order a
game is actually built.

## Principles

1. **One front door, and it is 2D.** The first thing you run draws a
   rectangle and moves it. The ECS, the 3D pipeline and the renderer are what
   you grow into, not what you must understand first.
2. **Teach in the order a game is built** — move, collide, score, die,
   restart, save — not in the order the engine is organised (physics, audio,
   nav, net).
3. **The easy layer is a façade, not a fork.** Every easy call names the real
   API it wraps (`self.rect` → `ctx.hud.rect`), so the exit to the full engine
   is one line, and it is signposted.
4. **Words a beginner can guess.** `self.keys.held("a")`, `self.rect(...)`,
   `self.score`, `self.sound(...)`.
5. **Everything is runnable.** A snippet in the docs is a test; a tutorial
   step is a headless run. The masterclass already proves this is cheap.
6. **Errors teach.** An error names the fix, not just the mistake — the
   `ctx has no 'tiem'; did you mean 'time'?` work (Magnus slice B) is the
   pattern; "no motor on this entity" is the next one.
7. **Nothing is removed to achieve any of this.** The same engine ships a
   Pong in 40 lines and a 3D platformer with shadows and a headless test
   suite.

## Status

⬜ not started · 🔨 in progress · ✅ done

---

## O1. A front door

- ⬜ A **start here** page: one page, one path, ten minutes to a moving
  rectangle, and a "what next" that is one link.
- ⬜ Demote the rest on purpose: the masterclass, the six tutorials and the 40
  examples are labelled *after your first game*, on the page and in the
  sidebar.
- ⬜ A **40-line complete game** (Pong, 2D) as the second step — the first
  thing a beginner can show someone.
- ⬜ Site navigation reordered: Start here, then the beginner six, then the
  reference, then the engine.

**Done when:** someone who has never shipped a game makes something move in
ten minutes and knows exactly where to go next, without opening the reference.

## O2. `at.simple` — the 2D, Pygame-shaped layer

Pure Python over the real API (no Rust, no second engine), so it ships fast
and cannot drift from the engine underneath.

- ⬜ `SimpleGame`: `start()`, `update(dt)`, `draw()`, `finish()`, `restart()`;
  800×600 by default; Esc quits; `dt` in seconds.
- ⬜ `self.keys` (`held`, `pressed`, `released`, `axis`, `mouse`), `self.time`,
  `self.random`.
- ⬜ Drawing: `rect`, `circle`, `line`, `text`, `image`, `sprite`, with one
  colour vocabulary (name, `#hex`, RGBA) and sizes in pixels.
- ⬜ `self.after(seconds, fn)`, `self.every(seconds, fn)`, `self.score`,
  `self.persist` (a dict that survives a restart), `self.pause()`.
- ⬜ `self.sound(...)`, `self.music(...)`.
- ⬜ A `Sprite` helper: image, x, y, speed, `collides(other)`.
- ⬜ Every method's docstring names the real API it wraps, and the docs show
  the wrapped call beside each one.
- ⬜ Headless tests, plus Pong, Snake and a 2D platformer at ≤120 lines each
  in `examples/python/simple/`.

**Done when:** three complete games fit in 120 lines each and none of them
mentions `ctx`.

## O3. Recipes for the beginner six

The cookbook exists (268 lines) but it is written for someone who already has
a platformer and wants the next thing.

- ⬜ The beginner six get their own section, before the platformer-shaped
  recipes: **move, collide, collect, show text, restart on death, remember a
  best**.
- ⬜ Every recipe ≤15 lines, runnable, and tested where headless allows.
- ⬜ Recipes are linkable from an error message (`see recipe: jump`).
- ⬜ One line at the top of each: the `at.simple` version and the full-API
  version, so the reader sees the whole ladder at once.

**Done when:** "how do I …" for the beginner six is answered by a snippet,
not by a search through 1,487 lines.

## O4. Templates that start playable

- ⬜ `oberon new --template pong|platformer|topdown|twin-stick`, each ≤120
  lines, on `at.simple`, commented the way `PLAYER_3D` already is.
- ⬜ `oberon new` asks one question ("what kind of game?") instead of showing
  a settings wall; the settings stay, one level down.
- ⬜ The 3D template stays as the *advanced* one, not the default.

**Done when:** a new project is playable before the user reads anything.

## O5. Errors that teach

- ⬜ Extend Magnus slice B's "did you mean" work to missing pieces:
  `entity.motor` on an entity without one says *"select Player → Add →
  Character Motor"*, not `AttributeError`.
- ⬜ `at.help("jump")` in the console: one sentence, one snippet, one link.
- ⬜ The five most common first-hour mistakes each get an error that names the
  fix, and a test per message.

**Done when:** those five mistakes explain themselves, and none of them
requires a search.

## O6. Narrow the wide surface

The 24 namespaces are right for the engine and wrong for the first hour. The
fix is presentation, not removal.

- ⬜ `ctx.` completions ordered by level, the beginner six first.
- ⬜ Each namespace's docstring opens with one plain sentence and states its
  level ("start here" / "after your first game" / "when you need it").
- ⬜ A test that the real surface is unchanged — this track may only reorder
  and reword.

**Done when:** a beginner's `ctx.` list reads as six lines, not twenty-four,
and nothing has been taken away.

## O7. Measure it

- ⬜ A written, timed first hour: fresh checkout → playable thing →
  `oberon build` → a file to send a friend.
- ⬜ Watch one real beginner (someone who has not shipped a game) do O1, and
  fix where they stop.
- ⬜ The numbers go in this doc, the way Savant's before/after do.

**Done when:** the measured first hour is under 30 minutes, has no dead ends,
and one beginner has finished it unaided.

---

## Non-goals

- **Not a second engine.** `at.simple` is Python over `ctx`; the engine keeps
  one behaviour and one test suite.
- **Not hiding the real API.** Nothing is removed from `ctx`, the ECS, the 3D
  pipeline or the reference. Levels are ordering and wording.
- **Not a fourth tutorial.** The material exists — masterclass, cookbook, six
  tutorials, 40 examples. Orion orders it and adds the missing door; it does
  not write another 1,000 lines nobody finishes.
- **Not dumbing down.** The same build ships a 40-line Pong and a 3D
  platformer with shadows and a headless suite. Orion is about the road
  between them.

## Order

O1, O2 and O3 are one story — door, layer, recipes — and ship in that order,
because the page needs something to teach. O4 and O5 follow in either order.
O6 rides along with whatever interface pass is open. O7 runs alongside and
again afterwards.

Orion starts **after Magnus M7 closes**: saves, localization and accessibility
are exactly the things the beginner tutorials will teach, so they should be
finished before anyone is taught them. Slices of O1 (a "start here" page that
only reorders what exists) can land earlier if a beginner is stuck before
then.

## Origin

A maintainer's question, kept here because the answer is the plan: *"can we
make the Python API more beginner friendly? I'm a beginner in gamedev too."*
The engine's answer was that it is not too hard — it is too wide, and it
starts in 3D when most first games are 2D. Orion is the fix for both.
