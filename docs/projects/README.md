# Projects

The work is organised by three standing plans. Each one is both a roadmap and
a working label: commits that belong to one say so (`Savant/S3: split the
renderer's frame`, `Magnus/M7: a picture beside the save slot`, `Orion/O2: …`).

| Plan | The question it answers | State |
| --- | --- | --- |
| [Savant](savant.md) | How do we keep what exists legible, fast and maintainable? | in progress |
| [Magnus](magnus.md) | What do we add, so shipping a commercial game needs no other tool? | in progress (M14) |
| [Orion](orion.md) | Can someone who has never shipped a game build one here, and enjoy it? | planned, after Magnus |

They are ordered by dependency, not by importance:

1. **Savant** keeps the house in order — one blessed path, conventions written
   down, tests that hold them.
2. **Magnus** adds what is missing, deep rather than wide: Python gameplay on a
   native engine, everything as diffable text, runnable headless.
3. **Orion** teaches it: the first hour, in the order a game is built, without
   hiding the engine underneath.

A feature is not done because the code runs; it is done because somebody can
find it, understand it and use it. Orion is where that sentence gets the same
kind of checklist the other two have.
