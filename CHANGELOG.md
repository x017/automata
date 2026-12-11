# Changelog

## How versions count

Versions are `x.y.z`.

- **Every huge feature adds one to `z`**: a new engine system the size of a
  [roadmap](ROADMAP.md) track, such as multiplayer or world streaming.
  Fixes and small additions don't get a version of their own. They come
  out with the next one.
- **Every 10 `z`s, `y` goes up by one and `z` starts again at 0**. So
  0.1.9 is followed by 0.2.0, not 0.1.10.
- `x` stays 0 until we decide otherwise.

The version is set once, in `[workspace.package]` in `Cargo.toml`. Every
crate and the Python wheel (`automata-engine`) take it from there.

## 0.1.1 (in progress): physics you can trust

- **Every physics call works in Oberon's Play.** `ctx.physics.velocity`,
  `set_velocity`, `apply_impulse`, `apply_force`, `gravity()`,
  `set_gravity`, `body_count()`, `zone_force`, `launch`, `ground`,
  `cast_ray`/`ray_result`, `cast_shape`, `overlap` and `splash`, and
  `ctx.physics2d`, used to work only under `run_scene` and stopped a
  script in Play with an error. They now work in Play, `run_scene` and
  exports alike. The script conformance scenario `physics_bodies` runs one
  script through both and checks they give the same answers.
- **Fixed:** `apply_force` pushed forever instead of for one physics step
  (3D and 2D).

## 0.1.0

The first version: everything on the [roadmap](ROADMAP.md), 92 phases in
twelve tracks.

- **Engine core:** a Rust workspace with a fixed-timestep loop, a
  windowed and a headless runtime, an ECS scene with events, and
  [wgpu](https://wgpu.rs) rendering. There's Python scripting through PyO3
  in three styles (decorators, plain functions and subclasses), and behaviour
  scripts behave the same in Oberon's Play and in `run_scene`.
- **Graphics (A):** a sky and sun, PBR materials, shadows, water, grass,
  terrain, quality presets, post effects and custom WGSL shaders.
- **Animation and characters (B):** skeletal animation, animation graphs,
  attachments and IK, ragdolls and spring bones.
- **Gameplay systems (C):** navigation meshes and agents, AI helpers
  (state machines, behaviour trees, sight and hearing), and a 2D toolkit
  (sprites, tilemaps, 2D cameras).
- **UI and editor (D):** HUD text, a game UI system, localization with
  right-to-left text, and Oberon, the editor: a scene view, Inspector,
  code editor with LSP, and graph editors for animation and shaders.
- **Platforms (E):** builds for Windows, Linux, macOS, Android and the
  web, plus Steam.
- **Multiplayer and video (F):** connections, replication, LAN and
  dedicated servers, browser players, a join-code relay, competitive play
  with prediction and lag compensation, and video playback.
- **Cutscenes (G):** keyframe animation, cutscenes with subtitles, weather
  and letterbox bars, and cutscenes inside cutscenes.
- **Physics (H):** physics settings, body settings, one-way platforms,
  force zones, vehicles and collision layers.
- **Level editor (I):** blocks with subtraction, prefab brushes and snap
  points.
- **AI game-making (J):** Puck, an MCP server for making games with AI
  assistants.
- **Effects (K):** particles, weather, and shader graphs with an editor.
- **Building blocks for bigger games (L):** hit volumes, time control and
  input buffering, projectiles, camera targeting, world streaming with
  Oberon's World view, and switching colliders from scripts
  (`entity.solid`).
- **Examples:** 35 Oberon examples (from Coin Run to The Old Road and
  Machine Requiem) and Python examples, each with tests that run on CI.
- **Fixed before release:** an entity attached to a bone of a *scaled*
  character (and a hit volume riding it) sat where the bone would be at
  scale 1, short of the hand the model draws; hits from a hit volume on an
  entity spawned while the game runs came with `hit.other` None (and a
  character standing on a spawned platform had no `entity.ground`); and
  `hit.projectile` raised on a hit volume's hit instead of being None.
