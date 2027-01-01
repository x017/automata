"""AUTOMATA — a Rust game engine with a Python gameplay interface.

Quick start (object-oriented, decorator style):

    import automata as at

    game = at.Game(title="Demo", resolution=(1280, 720))

    scene = (at.Scene()
        .add(at.Entity("cube").add(at.Transform(position=(0, 0, 0))))
        .add(at.Entity("camera").add(at.Camera3D(position=(0, 0.5, 4),
                                                 target=(0, 0, 0)))))
    game.load_scene(scene)

    @game.update
    def tick(ctx):
        if ctx.input.just_pressed("escape"):
            ctx.quit()
        cube = ctx.scene["cube"]            # KeyError if missing
        cube.transform.position = (0, 0, 0)  # buffered; applies after tick

    @game.on_event("hit")
    def handle_hit(payload):
        print("hit!", payload)

    game.run()

The same pieces support procedural style (`game.run(tick)` with a plain
function) and functional style (`game.run(lambda ctx: ctx.quit(),
max_frames=10)`).

Conventions:

- `ctx` reads observe start-of-frame state; writes (transforms, spawns,
  despawns, events) are buffered and applied right after the callback
  returns, visible from the next frame.
- Engine failures raise `automata.Error`; exceptions raised inside
  callbacks propagate unchanged out of `game.run`.
- Angles are radians in `Transform.rotation_euler`, degrees in
  `Camera3D(fov=...)`.

Subclassing (OOP) style:

    class MyGame(automata.Game):
        title = "Demo"

        def on_start(self):        # once, before the first frame
            self.load_scene(...)

        def on_update(self, ctx):  # every frame
            if ctx.input.just_pressed("escape"):
                ctx.quit()

        def on_hit(self, payload):  # auto-registered "hit" event handler
            ...

    MyGame().run()

    `on_<event>` methods fire once per matching event; events are readable
    on the frame after they're sent.

`Entity` and `Scene` are subclassable too — build reusable archetypes and
levels as classes (see docs/api.md and examples/python/oop_platformer.py).
"""

import sys
from typing import Any, Callable, Dict, List, Optional, Tuple, TypeVar, Union, cast

# `__new__` returns the class being constructed; without this every
# `Subclass()` would type as the base (Entity/Scene/Game) and pyright
# would reject the subclass's own attributes.
_EntityT = TypeVar("_EntityT", bound="Entity")
_SceneT = TypeVar("_SceneT", bound="Scene")
_GameT = TypeVar("_GameT", bound="Game")

from . import _core
from .enums import GamepadAxis, GamepadButton, GraphicsQuality, Key, MouseButton
from ._core import (
    ActionMap,
    Animation,
    AnimationRef,
    Attach,
    Attributes,
    Audio,
    AxisBinding,
    Audio,
    AudioSource,
    Binding,
    Camera2D,
    Camera3D,
    CharacterController,
    Clip,
    CharacterVelocity,
    Cutscene,
    CutscenePlayer,
    FrameCutscene,
    FrameWeather,
    Weather,
    Hidden,
    Collider2D,
    Collider3D,
    DirectionalLight,
    EntityView,
    Environment,
    Error,
    Events,
    FrameContext,
    FrameTime,
    Gamepad,
    GamepadEvent,
    Gamepads,
    Grass,
    Input,
    Joint,
    JointMotor,
    JointRef,
    ForceZone,
    CharacterMotor,
    HitVolume,
    Projectile,
    ProjectileHit,
    FrameProjectiles,
    FogVolume,
    Vehicle,
    Wheel,
    MeshRenderer,
    Modifiers,
    NavAgent,
    NavLink,
    Navigation,
    ParticleEmitter,
    Physics,
    Physics2D,
    PhysicsSnapshot,
    PointLight,
    Prefab,
    Ragdoll,
    Resources,
    RigidBody,
    Scatter,
    SceneView,
    Screen,
    SpotLight,
    Sprite,
    SpriteClip,
    Terrain,
    TerrainLayer,
    Tilemap,
    AutoTile,
    TileRule,
    TileRules,
    Layer2D,
    Layers2D,
    Block,
    BlockFace,
    PrefabBrush,
    SnapPoint,
    WorldStreamer,
    WorldFile,
    FrameWorld,
    CameraFollow2D,
    Touch,
    Transform,
    TransformRef,
    NetSession,
    NetworkObject,
    Video,
    VideoPlayer,
    Water,
    PostShader,
    ShaderGraph,
    PhysicsSettings,
    __version__,
    __build__,
    asset_root,
    check_shader,
    check_video,
    determinism_check,
    set_asset_root,
    bake_world,
)

try:  # not in the web build, which can't run servers
    from ._core import NetRelay
except ImportError:  # pragma: no cover
    NetRelay = None  # type: ignore[assignment,misc]


#: Anything `Entity.add` accepts. Grows as the engine gains components.
Component = Union[
    Transform,
    Camera2D,
    Camera3D,
    DirectionalLight,
    PointLight,
    SpotLight,
    Environment,
    MeshRenderer,
    RigidBody,
    Collider2D,
    Collider3D,
    CharacterController,
    CharacterVelocity,
    AudioSource,
    VideoPlayer,
    NetworkObject,
    ParticleEmitter,
    Water,
    PostShader,
    PhysicsSettings,
    Animation,
    Grass,
    Scatter,
    Terrain,
    Joint,
    ForceZone,
    CharacterMotor,
    HitVolume,
    Projectile,
    FogVolume,
    Vehicle,
    Attach,
    NavAgent,
    Navigation,
    NavLink,
    Ragdoll,
    Sprite,
    Tilemap,
    CameraFollow2D,
    Layers2D,
    Block,
    PrefabBrush,
    SnapPoint,
    WorldStreamer,
]

#: A per-frame update callback.
UpdateFn = Callable[[FrameContext], None]

#: An event handler receiving one payload.
EventFn = Callable[[Any], None]


class Entity(_core.Entity):
    """A game object builder, subclassable.

    Attach components with `.add(component)` and place the entity in a
    scene with `Scene.add(entity)`. Subclass to bundle a reusable
    archetype::

        class Player(at.Entity):
            def __init__(self):
                super().__init__("player")
                self.add(at.Transform(position=(0.0, 1.15, 0.0)))
                self.add(at.RigidBody.kinematic_velocity())

    The native constructor runs in `__new__`, so the `name` argument given
    to the subclass constructor reaches it automatically; the `__init__`
    here exists so `super().__init__(name)` chains cleanly.
    """

    def __new__(cls: type[_EntityT], name: Optional[str] = None,
                *args: Any, **kwargs: Any) -> _EntityT:
        # Subclass constructors may declare their own parameters (e.g.
        # `Crate(position=...)`); those are not for the native constructor.
        # Direct construction stays strict so typos don't pass silently.
        if cls is Entity and (args or kwargs):
            raise TypeError(f"unexpected Entity arguments: {args}{sorted(kwargs)}")
        return cast(_EntityT, super().__new__(cls, name))

    def __init__(self, name: Optional[str] = None) -> None:
        # Constructed by _core.Entity.__new__; apply the name here too so
        # subclass constructors can pass it through super().__init__(name)
        # even when their own constructor takes no positional arguments.
        if name is not None:
            self.name = name

    def add(self, component: Component) -> "Entity":
        """Attaches a component; returns the entity so calls can chain."""
        return cast("Entity", super().add(component))


class Scene(_core.Scene):
    """A collection of staged entities, subclassable.

    Subclass and build the level in `__init__`::

        class Level(at.Scene):
            def __init__(self):
                super().__init__()
                self.add(Floor())
                self.add(Player())
    """

    def __new__(cls: type[_SceneT], *args: Any, **kwargs: Any) -> _SceneT:
        # See Entity.__new__: subclass constructors may take their own
        # parameters; direct construction takes none.
        if cls is Scene and (args or kwargs):
            raise TypeError("Scene takes no arguments")
        return cast(_SceneT, super().__new__(cls))

    def __init__(self) -> None:
        pass

    def add(self, entity: Union[Entity, Prefab]) -> "Scene":
        """Stages an entity (or a prefab's entities); returns the scene."""
        return cast("Scene", super().add(entity))

__all__ = [
    "ScriptContext",
    "ScriptEntity",
    "run_scene",
    "ActionMap",
    "Animation",
    "Clip",
    "Cutscene",
    "CutscenePlayer",
    "FrameCutscene",
    "FrameWeather",
    "Weather",
    "Hidden",
    "AnimationRef",
    "Attach",
    "Attributes",
    "Audio",
    "AxisBinding",
    "Binding",
    "Camera2D",
    "Audio",
    "AudioSource",
    "Camera3D",
    "CharacterController",
    "CharacterVelocity",
    "Collider2D",
    "Collider3D",
    "DirectionalLight",
    "Entity",
    "Component",
    "EntityView",
    "Environment",
    "Error",
    "Events",
    "FrameContext",
    "FrameTime",
    "Game",
    "GamepadAxis",
    "Gamepad",
    "GamepadButton",
    "GamepadEvent",
    "Gamepads",
    "GraphicsQuality",
    "Grass",
    "Input",
    "Joint",
    "JointMotor",
    "JointRef",
    "ForceZone",
    "CharacterMotor",
    "HitVolume",
    "Projectile",
    "ProjectileHit",
    "FrameProjectiles",
    "FogVolume",
    "Vehicle",
    "Wheel",
    "Key",
    "MeshRenderer",
    "NavAgent",
    "NavLink",
    "Navigation",
    "MouseButton",
    "Modifiers",
    "ParticleEmitter",
    "Physics",
    "Physics2D",
    "PhysicsSnapshot",
    "Ragdoll",
    "PointLight",
    "Prefab",
    "Resources",
    "RigidBody",
    "Scatter",
    "Scene",
    "SceneView",
    "Screen",
    "SpotLight",
    "Sprite",
    "SpriteClip",
    "Terrain",
    "TerrainLayer",
    "Tilemap",
    "AutoTile",
    "TileRule",
    "TileRules",
    "Layer2D",
    "Layers2D",
    "Block",
    "BlockFace",
    "PrefabBrush",
    "SnapPoint",
    "WorldStreamer",
    "WorldFile",
    "FrameWorld",
    "CameraFollow2D",
    "Touch",
    "Transform",
    "TransformRef",
    "Video",
    "VideoPlayer",
    "NetSession",
    "NetRelay",
    "NetworkObject",
    "Water",
    "PostShader",
    "ShaderGraph",
    "PhysicsSettings",
    "__version__",
    "__build__",
    "build_label",
    "asset_root",
    "check_shader",
    "determinism_check",
    "check_video",
    "set_asset_root",
    "bake_world",
]


class Game(_core.Game):
    """The application. Three ways to use it, mixing freely:

    **Object-oriented** — subclass and override the hooks. Engine options
    are class attributes; methods named `on_<event>` are auto-registered as
    event handlers::

        class Platformer(Game):
            title = "Platformer"
            headless = True

            def on_start(self):        # once, before the first frame
                self.load_scene(...)

            def on_update(self, ctx):  # every frame
                if ctx.input.just_pressed("escape"):
                    ctx.quit()

            def on_hit(self, payload):  # once per "hit" event
                ...

        Platformer().run()

    **Decorator** — register plain functions on an instance::

        game = Game(title="Demo")

        @game.update
        def tick(ctx): ...

        @game.on_event("hit")
        def handle(payload): ...

        game.run()

    **Procedural** — pass the callback directly: `game.run(tick)`.

    Note: engine options flow through `__new__` (the native constructor),
    not `__init__`.
    """

    # Engine options as overridable class attributes. `None` means "use the
    # engine default"; keyword arguments to the constructor win over the
    # class attributes.
    title: Optional[str] = None
    resolution: Optional[Tuple[int, int]] = None
    headless: Optional[bool] = None
    resizable: Optional[bool] = None
    vsync: Optional[bool] = None
    log_filter: Optional[str] = None
    target_fps: Optional[int] = None
    clear_color: Optional[Tuple[float, float, float, float]] = None
    graphics: Optional[GraphicsQuality] = None
    fixed_delta: Optional[float] = None
    #: How much of the window the 3D scene draws at (0.5 to 1, native by
    #: default): the setting for a GPU that can't fill the window. Only
    #: ``graphics = "beautiful"`` draws below native.
    render_scale: Optional[float] = None
    #: The player's user-data folder: ``ctx.save``'s slots go in
    #: ``<save_dir>/saves`` and ``ctx.settings`` in ``<save_dir>/settings.json``.
    #: ``None`` (the default) uses the folder named after ``title``, where an
    #: exported game puts them. Tests pass a ``tmp_path``.
    save_dir: Optional[str] = None

    _CONFIG_KEYS = (
        "title",
        "resolution",
        "headless",
        "resizable",
        "vsync",
        "log_filter",
        "target_fps",
        "clear_color",
        "graphics",
        "fixed_delta",
        "render_scale",
    )

    def __new__(cls: type[_GameT], **kwargs: Any) -> _GameT:
        save_dir = kwargs.pop("save_dir", None)
        config: Dict[str, Any] = {}
        for key in cls._CONFIG_KEYS:
            value = kwargs.pop(key, getattr(cls, key, None))
            if value is not None:
                config[key] = value
        # Subclass constructors may declare their own parameters; those are
        # not engine options. Direct construction stays strict.
        if kwargs and cls is Game:
            unknown = ", ".join(sorted(kwargs))
            raise TypeError(f"unknown Game options: {unknown}")
        game = cast(_GameT, super().__new__(cls, **config))
        # Not an engine option: it is where this class keeps ctx.save.
        game._save_dir = save_dir if save_dir is not None else getattr(cls, "save_dir", None)
        game._save = None
        game._settings = None
        game._save_error = None
        # `run_scene` keeps saves through its script host (`SceneScripts`) and
        # turns this off: one slot, one writer, and frames stay the engine's.
        game._own_save = True
        return game

    def __init__(self, **_options: Any) -> None:
        # Construction happened in __new__; the options arrive here too and
        # are intentionally ignored.
        self._update_fn: Optional[UpdateFn] = None
        self._event_handlers: Dict[str, List[EventFn]] = {}
        self._started = False
        self._frame_scene: Optional[SceneView] = None
        self._frame_ctx: Any = None  # the frame running, for its picture
        self._frame_tr: Any = None  # ctx.tr, built on the first frame

    @property
    def save(self) -> Any:
        """The game's save slot — the same object frames get as ``ctx.save``.

        Set ``self.save.version`` and register ``@self.save.on_migrate(1)`` in
        `on_start`, before the first frame reads a slot; the engine's own
        envelope migrations run first either way.
        """
        self._open_store()
        return self._save

    @property
    def settings(self) -> Any:
        """The player's settings (``ctx.settings``), kept beside the slots."""
        self._open_store()
        return self._settings

    def _open_store(self) -> None:
        """Builds the save slot and settings once, where `save_dir` says."""
        if self._save is not None:
            return
        from . import script_api as api  # here: script_api imports this module

        folder = self._save_dir
        if folder is None:
            folder = api.user_data_dir(self.title or "AUTOMATA game")

        def log(level: str, message: str) -> None:
            print(f"automata: {level}: {message}", file=sys.stderr)

        store = api._Store(folder, log)
        preset = getattr(self.graphics, "value", self.graphics) or "high"
        scale = 1.0 if self.render_scale is None else float(self.render_scale)
        self._save = api.SaveData(store, None, self._save_picture)
        # `Settings` asks this for the engine's current preset and scale; the
        # engine applies what the constructor configured, so those are the
        # answers.
        self._settings = api.Settings(store, lambda: preset, lambda: scale)

    def _save_picture(self, path: str, size: Any) -> bool:
        """A slot's picture: the frame being drawn, rendered small once the
        frame ends (see `automata._core.Screen.save_picture`). Headless runs
        have no frame to draw, so they leave the slot without one — and so
        does the browser, whose screen answers that it can't read a frame
        back (the save layer then keeps the values and drops any old
        picture rather than one that shows a different moment)."""
        ctx = self._frame_ctx
        screen = getattr(ctx, "screen", None)
        if screen is None or self.headless:
            return False
        return bool(screen.save_picture(path))

    def load_scene(self, scene: "_core.Scene") -> None:
        """Replaces the world with the entities of `scene`.

        Before `run` (and in `on_start`) the scene loads at once. While the
        game is running, from `on_update` or an `on_<event>` handler, the
        switch happens when the frame's callback returns, so the next frame
        sees the new scene.
        """
        if self._frame_scene is not None:
            self._frame_scene.load(scene)
        else:
            super().load_scene(scene)

    # -- OOP hooks ------------------------------------------------------

    def on_start(self) -> None:
        """Hook called once before the first frame. Override to set up
        state and load scenes."""

    def on_update(self, ctx: FrameContext) -> None:
        """Hook called every frame. Override it, register a function with
        `@game.update`, or pass one to `run()`."""

    # -- Decorator registration -----------------------------------------

    def update(self, fn: UpdateFn) -> UpdateFn:
        """Decorator registering the per-frame update callback."""
        self._update_fn = fn
        return fn

    def on_event(self, name: str) -> Callable[[EventFn], EventFn]:
        """Decorator registering a handler for events named `name`.

        Handlers receive the event payload and run right after the update
        callback, once per matching event. Events are readable on the frame
        after they're sent, then expire.
        """

        def decorator(fn: EventFn) -> EventFn:
            self._event_handlers.setdefault(name, []).append(fn)
            return fn

        return decorator

    # -- Running ----------------------------------------------------------

    def _resolve_update(self, update: Optional[UpdateFn]) -> UpdateFn:
        fn = update if update is not None else self._update_fn
        if fn is None and type(self).on_update is not Game.on_update:
            fn = self.on_update
        if fn is None:
            raise TypeError(
                "no update callback: pass one to run(), register one with "
                "@game.update, or override on_update in a Game subclass"
            )
        return fn

    def _all_event_handlers(self) -> Dict[str, List[EventFn]]:
        """Decorator-registered handlers plus auto-discovered `on_<event>`
        methods from subclasses."""
        handlers = {name: list(cbs) for name, cbs in self._event_handlers.items()}
        for attr in dir(self):
            if not attr.startswith("on_") or attr in ("on_start", "on_update"):
                continue
            method = getattr(self, attr)
            if callable(method):
                handlers.setdefault(attr[3:], []).append(method)
        return handlers

    def run(self, update: Optional[UpdateFn] = None, max_frames: Optional[int] = None) -> int:
        """Runs the main loop; see `automata._core.Game.run`.

        The callback comes from `update`, `@game.update`, or an overridden
        `on_update` — in that order. `on_start()` runs once before the
        first frame; `on_<event>` methods handle matching events.
        """
        fn = self._resolve_update(update)
        handlers = self._all_event_handlers()
        # Before on_start: that is where a game declares its save version.
        save, settings = (self.save, self.settings) if self._own_save else (None, None)
        if not self._started:
            self._started = True
            self.on_start()

        def tick(ctx: FrameContext) -> None:
            self._frame_scene = ctx.scene
            self._frame_ctx = ctx
            frame: Any = ctx
            if save is not None:
                save._tick(ctx.time.delta)
                frame = _SavedFrame(ctx, save, settings, self._texts())
            # Steam's events before the frame, its batched sends after
            # (only once `automata.steam.init` connected).
            steam = _steam._CLIENT
            if steam is not None and steam._lib is None:
                steam = None
            if steam is not None:
                steam._frame()
            try:
                fn(frame)
                for name, callbacks in handlers.items():
                    for payload in ctx.events.read(name):
                        for callback in callbacks:
                            callback(payload)
            finally:
                self._frame_scene = None
                self._frame_ctx = None
                if steam is not None:
                    steam._flush()
                if save is not None:
                    self._persist(save, settings)

        return super().run(tick, max_frames)

    def _texts(self) -> Any:
        """The frame's ``ctx.tr``: the project's ``lang/*.csv`` tables, read
        from the working folder (there is no script host in an `at.Game` to
        read them), in the player's language."""
        if self._frame_tr is None:
            from . import script_api as api  # here: script_api imports this module

            self._frame_tr = api.game_strings(self.settings)
        return self._frame_tr

    def _persist(self, save: Any, settings: Any) -> None:
        """Writes changed saves and settings; a failure is logged once per
        distinct error, never raised into the frame (see `run`)."""
        try:
            save._flush()
            settings._flush()
            self._save_error = None
        except OSError as exc:
            message = f"couldn't save to {self._save_dir}: {exc}"
            if message != self._save_error:
                self._save_error = message
                print(f"automata: warn: {message}", file=sys.stderr)


class _SavedFrame:
    """What an `at.Game` update callback receives: the engine's frame context
    with the game's `save`, `settings` and `tr` attached — the same objects
    behaviour scripts get as ``ctx.save``, ``ctx.settings`` and ``ctx.tr`` —
    and with ``ctx.cutscene.subtitle`` in the player's language."""

    __slots__ = ("_frame", "save", "settings", "tr")

    def __init__(self, frame: FrameContext, save: Any, settings: Any, tr: Any) -> None:
        self._frame = frame
        self.save = save
        self.settings = settings
        self.tr = tr

    @property
    def cutscene(self) -> Any:
        """The frame's cutscene, its subtitle read in the player's language
        (see `automata.script_api.TranslatedCutscene`)."""
        return api.TranslatedCutscene(self._frame.cutscene, self.tr)

    def __getattr__(self, name: str) -> Any:
        return getattr(self._frame, name)

    def __repr__(self) -> str:
        return f"FrameContext({self._frame!r}, save={self.save!r})"


from . import steam as _steam  # noqa: E402

# Behaviour scripts (Oberon's Inspector → Script) in the real runtime.
from .scripting import ScriptContext, ScriptEntity, run_scene  # noqa: E402

def build_label() -> str:
    """Which build of the engine this is, for logs and bug reports:
    ``"0.1.0 (built 2026-12-12 19:24 UTC, source d2861bdb)"``. The version
    alone stays the same between releases while fixes land."""
    import datetime

    built = int(__build__.get("built") or 0)
    source = str(__build__.get("source") or "")
    parts = []
    if built:
        when = datetime.datetime.fromtimestamp(built, datetime.timezone.utc)
        parts.append("built " + when.strftime("%Y-%m-%d %H:%M UTC"))
    if source:
        parts.append("source " + source[:8])
    return __version__ + (f" ({', '.join(parts)})" if parts else "")


# Replays (ctx.replay): what's refused, a build's fingerprint, a file's summary.
from .script_api import ReplayError, build_hash, replay_info  # noqa: E402
from . import script_api as api  # noqa: E402

__all__ += ["ReplayError", "build_hash", "replay_info"]
