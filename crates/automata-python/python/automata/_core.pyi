"""Type stubs for the native automata._core extension module."""

import os
from typing import Any, Callable, Dict, Iterator, List, Literal, Optional, Sequence, Tuple, Union

#: A custom attribute value: bool, int, float, str, a Vec3 or an RGBA color.
AttributeValue = Union[
    bool, int, float, str, tuple[float, float, float], tuple[float, float, float, float]
]

__version__: str
__build__: dict[str, Any]
"""Which build of the engine this is: ``version``, ``built`` (when its code
was committed, Unix seconds; 0 unknown) and ``source`` (a hash of the
engine sources; "" unknown). Versions stay the same between releases while
fixes land; ``built`` and ``source`` tell builds apart."""

Vec3 = tuple[float, float, float]
Vec2 = tuple[float, float]

class Error(Exception):
    """An error raised by the AUTOMATA engine runtime."""

class Transform:
    """Position, rotation, and scale of an entity, relative to its parent."""

    def __init__(
        self,
        position: Vec3 = (0.0, 0.0, 0.0),
        rotation_euler: Vec3 = (0.0, 0.0, 0.0),
        scale: Vec3 = (1.0, 1.0, 1.0),
    ) -> None: ...
    @property
    def position(self) -> Vec3: ...
    @position.setter
    def position(self, value: Vec3) -> None: ...
    @property
    def rotation_euler(self) -> Vec3: ...
    @rotation_euler.setter
    def rotation_euler(self, value: Vec3) -> None: ...
    @property
    def scale(self) -> Vec3: ...
    @scale.setter
    def scale(self, value: Vec3) -> None: ...
    def copy(self) -> "Transform": ...

class TransformRef:
    """A live handle to an entity's transform; writes apply after the callback."""

    @property
    def position(self) -> Vec3: ...
    @position.setter
    def position(self, value: Vec3) -> None: ...
    @property
    def rotation_euler(self) -> Vec3: ...
    @rotation_euler.setter
    def rotation_euler(self, value: Vec3) -> None: ...
    @property
    def scale(self) -> Vec3: ...
    @scale.setter
    def scale(self, value: Vec3) -> None: ...
    def set(self, transform: "Transform") -> None: ...
    def copy(self) -> Transform: ...

class Camera3D:
    """A perspective 3D camera."""

    def __init__(
        self,
        position: Vec3 = (0.0, 0.0, 0.0),
        target: Vec3 = (0.0, 0.0, -1.0),
        fov: float = 60.0,
    ) -> None: ...
    @property
    def position(self) -> Vec3: ...
    @property
    def target(self) -> Vec3: ...
    @property
    def fov(self) -> float: ...
    def to_screen(
        self, point: Any, size: tuple[float, float] = (1280.0, 720.0)
    ) -> Optional[tuple[float, float]]:
        """Where a point (or an entity) shows on a screen ``size`` pixels
        big, in pixels from the top-left; None behind the eye."""
    def frame_group(
        self,
        targets: list[Any],
        direction: Optional[Vec3] = None,
        padding: float = 1.2,
        min_distance: float = 3.0,
        max_distance: float = 60.0,
        size: tuple[float, float] = (1280.0, 720.0),
    ) -> Camera3D:
        """The camera that keeps ``targets`` (points, entities, or
        ``(target, weight[, radius])``) in frame."""
    def pick(
        self,
        candidates: list[Any],
        current: Optional[int] = None,
        step: Optional[str] = None,
        max_distance: Optional[float] = None,
        max_angle: Optional[float] = None,
        size: tuple[float, float] = (1280.0, 720.0),
    ) -> Optional[int]:
        """The index of the candidate nearest the middle of the screen, or
        with ``step="left"``/``"right"`` the next one from ``current``."""
    def eased(self, goal: Camera3D, rate: float, dt: float) -> Camera3D:
        """Part of the way to ``goal``: ``1 - e^(-rate*dt)`` of the gap."""

class Camera2D:
    """An orthographic 2D camera."""

    def __init__(
        self, center: Vec2 = (0.0, 0.0), half_height: float = 100.0
    ) -> None: ...
    @property
    def center(self) -> Vec2: ...
    @property
    def half_height(self) -> float: ...

class MeshRenderer:
    """A mesh rendered in 3D: a built-in primitive with a flat color, or a
    model file (``MeshRenderer.model("models/tree.glb")``).

    Plain data — the engine materializes it on the GPU in windowed mode;
    headless runs ignore it. The entity's Transform scale sizes it.
    """

    kind: str
    color: tuple[float, float, float, float]
    path: str | None
    bounds: tuple[tuple[float, float, float], tuple[float, float, float]] | None
    roughness: float | None
    """0 = mirror-smooth .. 1 = chalky; None = the default (0.6) or the model's own."""
    metallic: float | None
    """0 = plastic, wood, stone .. 1 = bare metal; None = default (0) / the model's own."""
    emissive: tuple[float, float, float]
    """RGB light the surface gives off (times emissive_strength)."""
    emissive_strength: float
    """How much the glow lights nearby surfaces (1 = like a real glowing
    object of this size, 0 = not at all)."""
    glow_light: float
    """Whether objects block the glow's light, casting shadows (HIGH and up)."""
    glow_shadows: bool
    draw_distance: float
    """Beyond this camera distance (metres) it isn't drawn, shadow included;
    it dithers out over the last tenth. 0 = any distance."""
    material: str | None
    """The material file (``"materials/brick.mat.ron"``) it draws with
    instead of its color and surface, or None. Every constructor takes
    ``material=``; entities naming the same file share it."""
    @classmethod
    def model(
        cls,
        path: str,
        color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0),
        *,
        roughness: float | None = None,
        metallic: float | None = None,
        emissive: tuple[float, float, float] = (0.0, 0.0, 0.0),
        emissive_strength: float = 1.0,
        glow_light: float = 1.0,
        glow_shadows: bool = True,
        draw_distance: float = 0.0,
        material: str | None = None,
    ) -> MeshRenderer:
        """A glTF 2.0 (.glb / .gltf) or .obj model, tinted by `color`.

        Relative paths resolve against the asset root (the scene's folder,
        else the running script's folder). Unset `roughness` / `metallic`
        keep the file's materials; `emissive` adds to its glow.
        `material` replaces every part's material with a .mat.ron file.
        Raises FileNotFoundError or ValueError.
        """
        ...
    @classmethod
    def cube(
        cls,
        size: float = 1.0,
        color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0),
        *,
        roughness: float | None = None,
        metallic: float | None = None,
        emissive: tuple[float, float, float] = (0.0, 0.0, 0.0),
        emissive_strength: float = 1.0,
        glow_light: float = 1.0,
        glow_shadows: bool = True,
        draw_distance: float = 0.0,
        material: str | None = None,
    ) -> MeshRenderer:
        """A cube `size` units a side. `roughness`/`metallic` 0..1; `emissive`
        with `emissive_strength` above 1 glows (and blooms on BEAUTIFUL), and
        lights its surroundings (scaled by `glow_light`; 0 turns that off),
        casting shadows from objects in the way on HIGH and up unless
        `glow_shadows=False`."""
        ...
    @classmethod
    def sphere(
        cls,
        size: float = 1.0,
        color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0),
        *,
        roughness: float | None = None,
        metallic: float | None = None,
        emissive: tuple[float, float, float] = (0.0, 0.0, 0.0),
        emissive_strength: float = 1.0,
        glow_light: float = 1.0,
        glow_shadows: bool = True,
        draw_distance: float = 0.0,
        material: str | None = None,
    ) -> MeshRenderer:
        """A smooth sphere `size` units across."""
        ...
    @classmethod
    def quad(
        cls,
        size: float = 1.0,
        color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0),
        *,
        roughness: float | None = None,
        metallic: float | None = None,
        emissive: tuple[float, float, float] = (0.0, 0.0, 0.0),
        emissive_strength: float = 1.0,
        glow_light: float = 1.0,
        glow_shadows: bool = True,
        draw_distance: float = 0.0,
        material: str | None = None,
    ) -> MeshRenderer: ...

class DirectionalLight:
    """The scene's directional sun: parallel light rays plus ambient fill.

    Attach to any entity; the first entity carrying one lights the frame.
    Shadows are shadow-mapped and on by default.
    """

    direction: Vec3
    color: tuple[float, float, float]
    ambient: float
    shadows: bool
    shadow_distance: float
    """How far from the camera shadows reach (metres); shorter is sharper."""
    shadow_softness: float
    """Shadow edge softness: 0 sharpest, 1 default, up to 8."""
    def __init__(
        self,
        direction: Vec3 = (-0.5, -1.0, -0.35),
        color: tuple[float, float, float] = (1.0, 1.0, 1.0),
        ambient: float = 0.3,
        shadows: bool = True,
        *,
        shadow_distance: float = 120.0,
        shadow_softness: float = 1.0,
    ) -> None: ...

class PointLight:
    """A placed light shining every way from its entity's position.

    It fades with the square of the distance and ends at `range` (0 picks
    it from the brightness). `intensity` 1 lights a surface 1 m away as
    brightly as a white sun overhead. With `shadows` objects block it (the
    nearest few shadowed lights, on High and up).
    """

    color: tuple[float, float, float]
    intensity: float
    range: float
    radius: float
    """The glowing source's size (metres): bigger is softer up close."""
    shadows: bool
    def __init__(
        self,
        color: tuple[float, float, float] = (1.0, 0.85, 0.65),
        intensity: float = 3.0,
        range: float = 0.0,
        *,
        radius: float = 0.05,
        shadows: bool = True,
    ) -> None: ...

ParticleShape = Literal["point", "sphere", "box", "cone"]
ParticleSprite = Literal["dot", "spark", "star", "flame", "puff"]
ParticlePreset = Literal[
    "fire", "smoke", "sparks", "dust", "splash", "magic", "motes", "embers",
    "fireworks", "starburst", "debris", "swirl", "waterfall", "spell",
]
ParticleCollision = Literal["none", "bounce", "die", "stick"]
ParticleSimulation = Literal["auto", "cpu", "gpu"]

class ParticleEmitter:
    """Makes particles: fire, smoke, sparks, dust, splashes, magic, motes.

    Start from a preset and change what you like
    (``ParticleEmitter.preset("fire", rate=60)``), or set fields by keyword
    (the rest default: 20 white dots a second rising in a 25° cone).
    Particles leave within `cone_angle` of the entity's up (+Y) axis
    (spheres fly outward), slow by `drag`, fall by `gravity` (negative
    rises), and over their life go from `size[0]` to `size[1]` and from
    `color` to `color_end`.
    """

    emitting: bool
    rate: float
    """New particles per second."""
    burst: int
    """Particles made all at once when it starts."""
    duration: float
    """Seconds it makes particles for; 0 = forever."""
    one_shot: bool
    """Despawns the entity once it's done and the last particle is gone."""
    max_particles: int
    lifetime: tuple[float, float]
    shape: ParticleShape
    shape_size: tuple[float, float, float]
    """A sphere's or cone's radius (x), a box's half extents (m)."""
    cone_angle: float
    """How far from straight up they may leave (degrees; 180 = any way)."""
    speed: tuple[float, float]
    gravity: float
    """Downward acceleration (m/s²; negative rises)."""
    drag: float
    size: tuple[float, float]
    """Size at birth and at death (m)."""
    size_spread: float
    color: tuple[float, float, float, float]
    """Linear RGBA at birth; over 1 glows on Beautiful."""
    color_end: tuple[float, float, float, float]
    fade_in: float
    fade_out: float
    spin: float
    stretch: float
    """Streaks particles back along their motion (seconds of travel)."""
    blend: Literal["alpha", "additive"]
    lit: bool
    soft: float
    """Fade over this many metres where they meet the scene (0 = hard)."""
    sprite: ParticleSprite
    texture: str
    """An image file instead of the built-in sprite (empty = none)."""
    sheet: tuple[int, int]
    """The image's frames, columns by rows; played over each life."""
    world_space: bool
    follow_camera: bool
    """Fills a box of `shape_size` around the camera instead of the entity,
    wrapping particles to the far side as it moves (dust in the air)."""
    size_curve: list[tuple[float, float]]
    """(time, blend) keys over a life, time 0..1: blend 0 = `size[0]`,
    1 = `size[1]` ([(0, 0), (0.5, 1), (1, 0)] grows then shrinks)."""
    gradient: list[tuple[float, tuple[float, float, float, float]]]
    """(time, (r, g, b, a)) keys over a life; replaces `color`/`color_end`."""
    opacity_curve: list[tuple[float, float]]
    """(time, opacity) keys, on top of `fade_in` and `fade_out`."""
    speed_curve: list[tuple[float, float]]
    """(time, factor) keys on how fast they move (a burst that hangs)."""
    sheet_fps: float
    """Plays the texture's frames at this many a second, looping (0 = once a life)."""
    sheet_random: bool
    """Starts each particle on a random frame."""
    wind: float
    """How much the Environment's wind pushes them (1 = a gale at 6 m/s²)."""
    turbulence: float
    """A swirling, noisy push (m/s²)."""
    turbulence_scale: float
    """The size of the turbulence's swirls (m)."""
    vortex: float
    """Spins them around the emitter's up axis (negative the other way)."""
    attract: float
    """Pulls them toward the emitter (m/s²; negative pushes)."""
    collision: ParticleCollision
    """What they do when they hit the `floor` or a collider."""
    bounce: float
    """How much speed a bounce keeps, 0..1."""
    friction: float
    """How much sliding speed a bounce loses, 0..1."""
    floor: Optional[float]
    """A flat floor at this world height they hit too; None = colliders only."""
    sub_emitters: list[dict[str, Any]]
    """Effects set off where particles are born, die or hit something: dicts
    with `on` ("birth", "death", "collision"), `effect` (a preset or a
    `.particles` file), `count` (0 = the effect's own), `chance` (0..1) and
    `align` (fly along the particle's motion). At most 8."""
    trail: float
    """Each particle leaves a trail this many seconds long (0 = none)."""
    trail_width: float
    """A trail's or ribbon's width, times the particle's size."""
    ribbon: bool
    """Joins the particles into one ribbon, oldest to newest."""
    mesh: str
    """Draws each as a small mesh: "cube", "sphere" or a model file (empty = sprites)."""
    lights: int
    """Up to this many of the particles light their surroundings (at most 16)."""
    light_intensity: float
    light_range: float
    """How far their light reaches (m)."""
    simulation: ParticleSimulation
    """Where they're simulated: "auto" (the GPU for emitters of 2048 or more
    particles that need nothing the CPU does), "cpu" (scripts can read every
    particle) or "gpu" (whenever the device and emitter allow)."""
    lod_distance: float
    """Past this distance from the camera (m) it makes fewer particles, down
    to a tenth at ten times it (0 = always all)."""
    cull_distance: float
    """Past this distance from the camera (m) it makes and draws none (0 = never)."""
    preset_name: Optional[str]
    """The preset this is exactly, or None."""
    def __init__(self, **fields: Any) -> None: ...
    @staticmethod
    def preset(name: ParticlePreset, **fields: Any) -> ParticleEmitter: ...
    @staticmethod
    def presets() -> list[str]: ...
    @staticmethod
    def effect(name: str, **fields: Any) -> ParticleEmitter:
        """A preset or a `.particles` file (relative to the scene's folder),
        with `fields` changed."""
    @staticmethod
    def load(path: str, **fields: Any) -> ParticleEmitter:
        """An effect from a `.particles` file, with `fields` changed."""
    def save(self, path: str) -> None:
        """Writes the effect to a `.particles` file."""
    def replace(self, **fields: Any) -> ParticleEmitter:
        """A copy with `fields` changed."""

class SpotLight:
    """A placed light shining in a cone along its entity's forward (-Z) axis.

    Full strength inside `inner_angle` (degrees from the axis; three
    quarters of `outer_angle` unless given), faded out by `outer_angle`
    (at most 80). Brightness as for `PointLight`, on the axis.
    """

    color: tuple[float, float, float]
    intensity: float
    outer_angle: float
    inner_angle: float
    range: float
    radius: float
    shadows: bool
    def __init__(
        self,
        color: tuple[float, float, float] = (1.0, 1.0, 1.0),
        intensity: float = 8.0,
        outer_angle: float = 30.0,
        inner_angle: float | None = None,
        range: float = 0.0,
        *,
        radius: float = 0.05,
        shadows: bool = True,
    ) -> None: ...

class PostShader:
    """A post effect: your WGSL ``fn post(in: PostInput) -> vec3<f32>`` (or a
    ``.shader.ron`` graph of kind ``"post"``) run on every pixel of the
    finished frame, under the HUD (the first entity carrying one draws it).
    ``params`` (up to eight) reach the shader as ``in.p0`` / ``in.p1``; a
    graph's params fill in the ones left out."""

    shader: str
    params: list[float]
    def __init__(self, shader: str, params: Optional[list[float]] = None) -> None: ...

class ShaderGraph:
    """A shader graph: nodes wired together that compile to a material shader
    (``"material"``) or a post effect (``"post"``). Save it as
    ``<name>.shader.ron`` and name it where a ``.wgsl`` goes (a material
    file's ``shader``, a ``PostShader``).

    Methods add a node or set an output and return the graph, so calls
    chain. Node inputs are keyword arguments: a string links to a node by id
    (or parts of one: ``"tex.a"``, ``"tint.rgb"``), a number or 1 to 4
    numbers is a value. ``ShaderGraph.ops()`` lists the operations.
    """

    kind: str
    """``"material"`` or ``"post"``."""
    nodes: list[tuple[str, str]]
    """``(id, op)`` for each node."""
    params: list[tuple[str, str, list[float]]]
    """``(name, slots, default)`` for each exposed number; ``slots`` is where
    it goes (``"p0.xyz"``), which is also its keyframe path after
    ``material.``. Empty while the graph has problems."""
    groups: list[tuple[str, list[str]]]
    """``(title, node ids)`` for each group box on the editor's canvas."""
    comments: list[tuple[str, tuple[float, float]]]
    """``(text, (x, y))`` for each note on the editor's canvas."""
    def __init__(self, kind: str = "material") -> None: ...
    @staticmethod
    def template(kind: str = "material") -> ShaderGraph:
        """The graph Oberon starts from: glowing edges, or a tinted frame."""
        ...
    @staticmethod
    def load(path: str | os.PathLike[str]) -> ShaderGraph: ...
    @staticmethod
    def ops(kind: Optional[str] = None) -> list[str]:
        """The operations nodes can run (just those working in ``kind``)."""
        ...
    @staticmethod
    def describe(op: str) -> str:
        """What ``op`` does, and its input names."""
        ...
    def node(
        self, id: str, op: str, at: Optional[tuple[float, float]] = None, **inputs: Any
    ) -> ShaderGraph: ...
    def param(
        self,
        id: str,
        default: float | Sequence[float],
        name: str = "",
        at: Optional[tuple[float, float]] = None,
    ) -> ShaderGraph:
        """An exposed number: 1 to 4 numbers, shown on the material as
        ``name``; params take the shader numbers p0, p1 in the order added."""
        ...
    def number(
        self, id: str, value: float | Sequence[float], at: Optional[tuple[float, float]] = None
    ) -> ShaderGraph: ...
    def input(self, id: str, name: str, at: Optional[tuple[float, float]] = None) -> ShaderGraph:
        """A scene input: ``"normal"``, ``"uv"``, ``"color"``, ``"time"``..."""
        ...
    def output(self, name: str, value: str | float | Sequence[float]) -> ShaderGraph:
        """Material graphs: color, alpha, normal, roughness, metallic,
        emissive, cutout; post graphs: color."""
        ...
    def group(self, title: str, nodes: Sequence[str]) -> ShaderGraph:
        """Boxes nodes under a title on the editor's canvas (the shader is
        unchanged); ``ValueError`` for an unknown id."""
        ...
    def comment(self, text: str, at: tuple[float, float] = (0.0, 0.0)) -> ShaderGraph:
        """A note on the editor's canvas."""
        ...
    def tidy(self) -> ShaderGraph:
        """Lays the nodes out in columns, each left of what reads it."""
        ...
    def defaults(self) -> list[float]:
        """The eight shader numbers when a material sets none."""
        ...
    def wgsl(self, name: str = "graph") -> str:
        """The WGSL it compiles to; ``ValueError`` listing its problems when
        it doesn't."""
        ...
    def problems(self) -> list[str]:
        """What's wrong (by node), the engine's checks included."""
        ...
    def save(self, path: str | os.PathLike[str]) -> None: ...
    def to_ron(self) -> str: ...

class PhysicsSettings:
    """Scene-wide physics (one per scene, usually on an entity called
    "Physics"). ``rate`` is physics steps per second (10 to 240; 60 when a
    scene has none). ``smooth`` shows bodies and characters part-way between
    steps so they move as smoothly as the screen draws.

    ``layers`` names up to 15 collision layers after ``"Default"``;
    ``ignore`` lists pairs of layers that pass through each other, e.g.
    ``PhysicsSettings(layers=["Player", "Coins"], ignore=[("Coins", "Coins")])``.
    """

    rate: int
    smooth: bool
    timestep: float
    layers: list[str]
    """The collision layers after Default."""
    ignore: list[tuple[str, str]]
    """The pairs of layers that pass through each other."""
    def __init__(
        self,
        rate: int = 60,
        smooth: bool = True,
        layers: list[str] = ...,
        ignore: list[tuple[str, str]] = ...,
    ) -> None: ...
    def collides(self, a: str, b: str) -> bool:
        """Whether colliders on layers ``a`` and ``b`` collide."""

class Environment:
    """Scene-wide look: sky and sun, ambient, exposure, tone mapping, fog
    (optionally height fog lying low), god rays and depth of field
    (Beautiful), and post effects (bloom, colour grading, vignette, grain,
    chromatic aberration; Medium graphics and up).

    Attach to any entity; the first entity carrying one sets the frame's look.
    """

    sky_color: tuple[float, float, float]
    ground_color: tuple[float, float, float]
    background: tuple[float, float, float]
    exposure: float
    tonemapping: str
    fog: bool
    fog_color: tuple[float, float, float]
    fog_density: float
    fog_start: float
    sky: bool
    """Draw a sky dome with a sun; ``background`` becomes the horizon."""
    zenith_color: tuple[float, float, float]
    sun_size: float
    """The sun disk's apparent diameter in degrees."""
    sun_glow: float
    clouds: float
    """Cloud cover, 0 (clear) to 1 (overcast)."""
    lens_flare: float
    """Lens flare strength when looking at the sun (``"beautiful"`` only)."""
    ambient_occlusion: float
    """How much creases and the ground under objects darken, 0 (off) to 2
    (``"beautiful"`` only)."""
    fog_height: float
    """Height fog: full density below this height (m) ..."""
    fog_falloff: float
    """... thinning by e per 1/falloff metres above it (0 = even fog)."""
    fog_sun: float
    """How much the fog glows toward the sun, 0 to 4."""
    god_rays: float
    """Sun shafts past geometry, 0 (off) to 2 (``"beautiful"`` only)."""
    depth_of_field: float
    """Blur away from the focus, 0 (off) to 4 (``"beautiful"`` only)."""
    focus_distance: float
    """Metres from the camera kept sharp; 0 = the camera's target."""
    focus_range: float
    """Metres either side of the focus that stay sharp too."""
    toon_bands: int
    """Toon shading: the light in this many flat bands (0 = smooth)."""
    toon_softness: float
    """Softness of the edges between toon bands, 0 (crisp) to 1."""
    shadow_tint: tuple[float, float, float]
    """The colour of shade (white = none)."""
    rim_light: float
    """Light along objects' edges, 0 (none) to 2."""
    painted_sky: bool
    """Banded sky gradient, flat clouds and a flat sun disk."""
    outline: float
    """Outline width in pixels on a 720-pixel-tall screen (0 = none;
    ``"medium"`` and up)."""
    outline_color: tuple[float, float, float]
    pixelate: float
    """Pixel art: pixel size on a 720-pixel-tall screen (0 or 1 = off;
    ``"medium"`` and up)."""
    palette: int
    """Dithered levels per colour channel (0 = full colour; ``"medium"``
    and up)."""
    wind: float
    """How hard the wind blows, 0 (still) to 1 (a gale): grass sways and
    spring bones stream with it."""
    wind_direction: float
    """Which way the wind blows, degrees around +Y (0 = toward +X)."""
    weather: dict[str, Any]
    """The weather as a dict of fields (all 0 for clear skies; see
    :meth:`weather_fields`)."""
    weather_preset: str | None
    """The weather preset this is exactly, or None."""
    style_name: str
    """The style this environment is exactly, or ``"Custom"``."""
    bloom: float
    """Glow around bright things, 0 (off) to 4 (``"high"`` and up)."""
    contrast: float
    """Contrast around mid grey (1 = unchanged)."""
    saturation: float
    """0 = black and white, 1 = unchanged, up to 3."""
    temperature: float
    """White balance, -1 (cool) to 1 (warm)."""
    tint: float
    """White balance, -1 (green) to 1 (magenta)."""
    lift: tuple[float, float, float]
    """Added to the shadows per channel (0 = none)."""
    gamma: tuple[float, float, float]
    """Midtone power per channel (1 = unchanged, above 1 brightens)."""
    gain: tuple[float, float, float]
    """Highlight multiplier per channel (1 = unchanged)."""
    vignette: float
    """Darkened corners, 0 (none) to 1."""
    grain: float
    """Animated film grain, 0 (none) to 1."""
    chromatic_aberration: float
    """Colour fringes toward the frame's edges, 0 (none) to 1."""
    def __init__(
        self,
        sky_color: tuple[float, float, float] = (1.0, 1.0, 1.0),
        ground_color: tuple[float, float, float] = (1.0, 1.0, 1.0),
        background: tuple[float, float, float] = (0.012, 0.012, 0.012),
        exposure: float = 1.0,
        tonemapping: str = "none",
        fog: bool = False,
        fog_color: tuple[float, float, float] = (0.5, 0.55, 0.6),
        fog_density: float = 0.02,
        fog_start: float = 0.0,
        sky: bool = False,
        zenith_color: tuple[float, float, float] = (0.16, 0.34, 0.78),
        sun_size: float = 2.0,
        sun_glow: float = 1.0,
        clouds: float = 0.0,
        lens_flare: float = 1.0,
        ambient_occlusion: float = 1.0,
        fog_height: float = 0.0,
        fog_falloff: float = 0.0,
        fog_sun: float = 0.0,
        god_rays: float = 0.0,
        depth_of_field: float = 0.0,
        focus_distance: float = 0.0,
        focus_range: float = 1.0,
        toon_bands: int = 0,
        toon_softness: float = 0.15,
        shadow_tint: tuple[float, float, float] = (1.0, 1.0, 1.0),
        rim_light: float = 0.0,
        painted_sky: bool = False,
        outline: float = 0.0,
        outline_color: tuple[float, float, float] = (0.05, 0.04, 0.06),
        pixelate: float = 0.0,
        palette: int = 0,
        wind: float = 0.0,
        wind_direction: float = 0.0,
        post: str | None = None,
        bloom: float | None = None,
        contrast: float | None = None,
        saturation: float | None = None,
        temperature: float | None = None,
        tint: float | None = None,
        lift: tuple[float, float, float] | None = None,
        gamma: tuple[float, float, float] | None = None,
        gain: tuple[float, float, float] | None = None,
        vignette: float | None = None,
        grain: float | None = None,
        chromatic_aberration: float | None = None,
        weather: "str | Weather | dict[str, Any] | None" = None,
    ) -> None:
        """``post`` starts the post effects from a named look (see
        :meth:`post_presets`); the other post keywords then change single
        fields."""
        ...
    @staticmethod
    def preset(name: str) -> Environment:
        """``"neutral"``, ``"daylight"``, ``"dusk"``, or ``"night"``."""
        ...
    def with_post(
        self,
        post: str | None = None,
        *,
        bloom: float | None = None,
        contrast: float | None = None,
        saturation: float | None = None,
        temperature: float | None = None,
        tint: float | None = None,
        lift: tuple[float, float, float] | None = None,
        gamma: tuple[float, float, float] | None = None,
        gain: tuple[float, float, float] | None = None,
        vignette: float | None = None,
        grain: float | None = None,
        chromatic_aberration: float | None = None,
    ) -> Environment:
        """A copy with post effects from the look ``post`` (None keeps the
        current ones), plus any field changed by keyword."""
        ...
    @staticmethod
    def post_presets() -> list[str]:
        """``["neutral", "bleached", "vivid", "film", "noir"]``."""
        ...
    def with_weather(
        self, weather: "str | Weather | dict[str, Any] | None" = None, **fields: Any
    ) -> Environment:
        """A copy with the weather from a preset or a dict of fields (None
        keeps the current), plus any field changed by keyword."""
        ...
    @staticmethod
    def weather_presets() -> list[str]:
        """``["clear", "rain", "storm", "snow", "sandstorm", "fog", "windy"]``."""
        ...
    @staticmethod
    def weather_fields() -> list[str]:
        """The weather's field names, each 0..1 (``haze_color`` an RGB)."""
        ...
    @staticmethod
    def style(name: str, base: Environment | None = None) -> Environment:
        """``base`` (default: a plain environment) in the style ``name``:
        ``"realistic"``, ``"semi-realistic"``, ``"botw"``, ``"a short
        hike"`` or ``"nier"``. Keeps the base's colours, fog colour and
        density, sky and clouds."""
        ...
    def with_style(self, name: str) -> Environment:
        """A copy of this environment in the style ``name``."""
        ...
    @staticmethod
    def styles() -> list[str]:
        """The style names, in the editor's order."""
        ...

class Water:
    """An animated water surface centred on its entity's transform.

    Waves, sky reflections and sun glints on every preset; refraction,
    depth-based color and shoreline foam on ``"beautiful"`` graphics.
    """

    size: tuple[float, float]
    deep_color: tuple[float, float, float]
    shallow_color: tuple[float, float, float]
    clarity: float
    wave_height: float
    wave_length: float
    wave_speed: float
    wave_direction: float
    foam: float
    density: float
    """Buoyancy against colliders' density (2.0; colliders default to 1.0)."""
    drag: float
    """How much the water slows what moves and spins in it (1.0)."""
    endless: bool
    """The surface carries on to the horizon past ``size`` (oceans)."""
    caustics: float
    """Sunlight dancing on what's under the water, 0..2 (1.0)."""
    wind: float
    """Wind over the water, 0..1 (0.0); from 0.5 up spray blows off crests.
    The ``Environment``'s wind blows here too (spray follows the stronger)."""
    def __init__(
        self,
        size: Optional[tuple[float, float]] = None,
        deep_color: Optional[tuple[float, float, float]] = None,
        shallow_color: Optional[tuple[float, float, float]] = None,
        clarity: Optional[float] = None,
        wave_height: Optional[float] = None,
        wave_length: Optional[float] = None,
        wave_speed: Optional[float] = None,
        wave_direction: Optional[float] = None,
        foam: Optional[float] = None,
        density: Optional[float] = None,
        drag: Optional[float] = None,
        endless: Optional[bool] = None,
        caustics: Optional[float] = None,
        wind: Optional[float] = None,
    ) -> None: ...
    @staticmethod
    def preset(name: str) -> Water:
        """``"pond"`` or ``"ocean"``."""
        ...

class Grass:
    """A field of grass: blades that sway in the ``Environment``'s wind and
    bend away from characters and moving bodies walking through them.

    Grow it over ``area`` (metres along the entity's X and Z, centred on
    it), paint more on with ``paint`` and cut it out with ``erase``. Past
    ``draw_distance`` metres from the camera it's gone, thinning out over
    the way there.
    """

    area: tuple[float, float]
    """The filled rectangle (metres along X and Z; zero for none)."""
    density: float
    """Blades per square metre where fully painted (60)."""
    height: float
    """The tallest blades, metres (0.6)."""
    height_variation: float
    """0..1: how much shorter some blades are (0.45)."""
    width: float
    """Blade width at the root, metres (0.07)."""
    base_color: tuple[float, float, float]
    """Colour at the root (linear RGB)."""
    tip_color: tuple[float, float, float]
    """Colour at the tip (linear RGB)."""
    color_variation: float
    """0..1: how much blades' colours differ (0.3)."""
    draw_distance: float
    """Metres from the camera it's drawn to (60; 0 = any distance)."""
    seed: int
    """Picks which random field grows."""
    follow_terrain: bool
    """Whether blades stand on a ``Terrain`` under them (True) instead of
    on the entity's own plane."""
    strokes: int
    """How many brush strokes (paint and erase dabs) it has."""
    def __init__(
        self,
        area: Optional[tuple[float, float]] = None,
        density: Optional[float] = None,
        height: Optional[float] = None,
        height_variation: Optional[float] = None,
        width: Optional[float] = None,
        base_color: Optional[tuple[float, float, float]] = None,
        tip_color: Optional[tuple[float, float, float]] = None,
        color_variation: Optional[float] = None,
        draw_distance: Optional[float] = None,
        seed: Optional[int] = None,
        follow_terrain: Optional[bool] = None,
    ) -> None: ...
    def paint(
        self,
        position: tuple[float, float, float],
        radius: float = 2.0,
        normal: tuple[float, float, float] = (0.0, 1.0, 0.0),
        strength: float = 1.0,
    ) -> Grass:
        """A copy with grass painted in a soft disc of ``radius`` metres at
        ``position`` (the entity's space) on a surface facing ``normal``."""
        ...
    def erase(
        self, position: tuple[float, float, float], radius: float = 2.0, strength: float = 1.0
    ) -> Grass:
        """A copy with the grass in a soft disc cut away."""
        ...
    def blade_count(self) -> int:
        """How many blades it grows on an entity at the origin."""
        ...

class Scatter:
    """Foliage scatter: draws the entity's model (its ``MeshRenderer``) at
    many spots on the ground instead of once (rocks, flowers, bushes).
    Copies aren't solid."""

    area: tuple[float, float]
    """The filled rectangle (metres along X and Z; zero for none)."""
    density: float
    """Copies per square metre where fully painted (0.2)."""
    scale: tuple[float, float]
    """The smallest and largest scale (0.7, 1.3)."""
    align: float
    """0 = upright, 1 = following the ground's slope (0.3)."""
    seed: int
    """Picks where the copies go."""
    follow_terrain: bool
    """Whether copies stand on a ``Terrain`` under them (True)."""
    strokes: int
    """How many brush strokes it has."""
    def __init__(
        self,
        area: Optional[tuple[float, float]] = None,
        density: Optional[float] = None,
        scale: Optional[tuple[float, float]] = None,
        align: Optional[float] = None,
        seed: Optional[int] = None,
        follow_terrain: Optional[bool] = None,
    ) -> None: ...
    def paint(
        self,
        position: tuple[float, float, float],
        radius: float = 2.0,
        normal: tuple[float, float, float] = (0.0, 1.0, 0.0),
        strength: float = 1.0,
    ) -> Scatter:
        """A copy with copies painted in a soft disc."""
        ...
    def erase(
        self, position: tuple[float, float, float], radius: float = 2.0, strength: float = 1.0
    ) -> Scatter:
        """A copy with the copies in a soft disc cut away."""
        ...
    def count(self) -> int:
        """How many copies it places."""
        ...

class TerrainLayer:
    """One of a terrain's four ground materials: a colour, optionally an
    image tiled across the ground every ``tile`` metres."""

    color: tuple[float, float, float]
    """Its colour (linear RGB), multiplying the texture."""
    texture: str
    """An image path relative to the asset root (empty for a plain colour)."""
    tile: float
    """How wide one repeat is (metres)."""
    def __init__(
        self,
        color: tuple[float, float, float] = (1.0, 1.0, 1.0),
        texture: str = "",
        tile: float = 4.0,
    ) -> None: ...

class Terrain:
    """A heightmap ground ``size`` metres a side, centred on the entity,
    painted with four blended layers (grass, rock, sand, dirt to start).
    Solid when ``collide`` is on; ``Grass`` and ``Scatter`` over it follow
    its surface. Every brush returns a changed copy."""

    size: float
    """The side of the square (metres)."""
    resolution: int
    """Height samples a side."""
    spacing: float
    """Metres between neighbouring samples."""
    heights: list[float]
    """Every height, row by row (rows along Z, from ``-size/2``)."""
    height_range: tuple[float, float]
    """The lowest and highest heights."""
    layers: list[TerrainLayer]
    """The four layers."""
    roughness: float
    """Lighting roughness (0 shiny .. 1 matte)."""
    collide: bool
    """Whether it's solid."""
    collision_layer: str
    """Its collision layer (``""``: Default)."""
    def __init__(
        self,
        size: float = 64.0,
        resolution: int = 129,
        layers: Optional[list[TerrainLayer]] = None,
        roughness: float = 0.9,
        collide: bool = True,
        collision_layer: str = "",
    ) -> None: ...
    def shape(self, height: Callable[[float, float], float]) -> Terrain:
        """A copy with every height set by ``height(x, z)``."""
        ...
    def sculpt(
        self,
        tool: str,
        center: tuple[float, float],
        radius: float = 4.0,
        amount: float = 1.0,
        height: Optional[float] = None,
    ) -> Terrain:
        """A copy with one brush dab: ``"raise"``, ``"lower"``, ``"smooth"``,
        ``"flatten"`` (towards ``height``) or ``"noise"``."""
        ...
    def paint(
        self,
        layer: Union[int, str],
        center: tuple[float, float],
        radius: float = 4.0,
        strength: float = 1.0,
    ) -> Terrain:
        """A copy with a layer (0..3, or "grass", "rock", "sand", "dirt")
        painted in a soft disc."""
        ...
    def auto_paint(
        self, water_level: float = 0.0, beach: float = 1.5, cliff: float = 38.0
    ) -> Terrain:
        """A copy painted by shape: sand by the water, rock on cliffs."""
        ...
    def load_heightmap(self, path: str, low: float = 0.0, high: float = 10.0) -> Terrain:
        """A copy with heights from a greyscale image (black ``low``, white ``high``)."""
        ...
    def with_resolution(self, resolution: int) -> Terrain:
        """A copy resampled to ``resolution`` samples a side."""
        ...
    def height_at(self, x: float, z: float) -> float:
        """The ground's height at ``(x, z)`` in the entity's space."""
        ...
    def normal_at(self, x: float, z: float) -> tuple[float, float, float]:
        """The ground's normal at ``(x, z)``."""
        ...
    def weights_at(self, x: float, z: float) -> tuple[float, float, float, float]:
        """How much of each layer shows at ``(x, z)``."""
        ...

class Entity:
    """A game object builder: attach components, then add it to a Scene."""

    def __init__(self, name: Optional[str] = None) -> None: ...
    @property
    def name(self) -> Optional[str]: ...
    @name.setter
    def name(self, value: Optional[str]) -> None: ...
    def add(self, component: object) -> "Entity":
        """Attaches a component, replacing one of the same kind."""
        ...
    def components(self) -> list[Any]:
        """The staged components as fresh objects."""
        ...
    @property
    def attributes(self) -> "Attributes":
        """Custom attributes, used like a dict (`e.attributes["hp"] = 3`)."""
        ...
    @attributes.setter
    def attributes(self, values: dict[str, AttributeValue]) -> None: ...
    @property
    def script(self) -> Optional[str]:
        """Path of the attached behaviour script, or None."""
        ...
    @script.setter
    def script(self, path: Optional[str]) -> None: ...
    @property
    def prefab(self) -> Optional[str]:
        """The prefab file this entity is an instance of, or None.

        Instances from `Prefab.load(...)` are linked, so a saved scene keeps
        following the file (as in Oberon). Set None to unlink.
        """
        ...
    @prefab.setter
    def prefab(self, path: Optional[str]) -> None: ...

class Attributes:
    """An entity's custom attributes, used like a dict.

    Values are bool, int, float, str, or 3/4-tuples (vectors and colors).
    On live entities, writes are buffered and apply after the callback.
    """

    def __getitem__(self, key: str) -> AttributeValue: ...
    def __setitem__(self, key: str, value: AttributeValue) -> None: ...
    def __delitem__(self, key: str) -> None: ...
    def __contains__(self, key: object) -> bool: ...
    def __len__(self) -> int: ...
    def __iter__(self) -> Iterator[str]: ...
    def get(self, key: str, default: Any = None) -> Any: ...
    def keys(self) -> list[str]: ...
    def values(self) -> list[AttributeValue]: ...
    def items(self) -> list[tuple[str, AttributeValue]]: ...
    def update(self, values: Union[dict[str, AttributeValue], "Attributes"]) -> None: ...
    def clear(self) -> None: ...
    def to_dict(self) -> dict[str, AttributeValue]: ...

class Prefab:
    """A reusable entity template (Oberon's `.prefab` files)."""

    def __init__(self, entities: Union[Entity, list[Entity], None] = None) -> None: ...
    @classmethod
    def load(cls, path: str) -> "Prefab": ...
    @classmethod
    def from_ron(cls, text: str) -> "Prefab": ...
    def to_ron(self) -> str: ...
    @property
    def path(self) -> Optional[str]:
        """The file it was loaded from (instances link to it), or None."""
        ...
    def save(self, path: str) -> None: ...
    def entities(self) -> list[Entity]: ...
    def __len__(self) -> int: ...
    def instantiate(
        self, position: Optional[Vec3] = None, name: Optional[str] = None
    ) -> Entity:
        """A staged copy of the root entity, optionally placed and renamed."""
        ...
    def instantiate_all(self, position: Optional[Vec3] = None) -> list[Entity]: ...

class Scene:
    """A collection of entities, ready to load into a game."""

    def __init__(self) -> None: ...
    def add(self, entity: Union[Entity, Prefab]) -> "Scene": ...
    def entities(self) -> list[Entity]: ...
    def find(self, name: str) -> Optional[Entity]: ...
    @property
    def entity_count(self) -> int: ...
    def __len__(self) -> int: ...
    def to_ron(self) -> str:
        """Serializes the staged scene to RON text (the scene-file format)."""
        ...
    def save(self, path: str) -> None:
        """Writes the staged scene to `path` as a RON scene file."""
        ...
    @classmethod
    def from_ron(cls, text: str) -> "Scene":
        """Parses a staged scene from RON text."""
        ...
    @classmethod
    def load(cls, path: str) -> "Scene":
        """Loads a staged scene from a RON scene file."""
        ...

class FrameTime:
    """Frame timing information, and the world's time scale."""

    delta: float
    """Real seconds since the previous frame."""
    elapsed: float
    frame: int
    game_delta: float
    """Game seconds this frame: ``delta`` through the time scale, minus
    any freeze. Animation, particles, cutscenes, weather and physics ran on
    it."""
    frozen_for: float
    """Real seconds of freeze left (0: not frozen)."""
    @property
    def scale(self) -> float:
        """The world's time scale (1 normal, 0 stopped, up to 20). Setting
        it takes effect from the next frame."""
    @scale.setter
    def scale(self, value: float) -> None: ...
    def freeze(self, seconds: float) -> None:
        """Stops game time for ``seconds`` of real time, from the next
        frame (a longer freeze already running stays)."""
    def unfreeze(self) -> None:
        """Ends a freeze (from the next frame)."""

class Modifiers:
    """Modifier key state at the start of the frame."""

    shift: bool
    ctrl: bool
    alt: bool
    super_key: bool

class Touch:
    """One finger on the screen, from ``Input.touches``. Without a touch
    screen the held left mouse button is finger 0."""

    finger: int
    position: tuple[float, float]
    start: tuple[float, float]
    just_started: bool
    just_ended: bool
    primary: bool
    @property
    def moved(self) -> tuple[float, float]: ...

class Input:
    """Keyboard, mouse, and gamepad state at the start of the frame."""

    cursor: Optional[tuple[float, float]]
    scroll: tuple[float, float]
    mouse_delta: tuple[float, float]
    modifiers: Modifiers
    gamepads: Gamepads
    touches: list[Touch]
    keys_down: list[str]
    keys_just_pressed: list[str]
    keys_just_released: list[str]
    buttons_down: list[str]
    buttons_just_pressed: list[str]
    buttons_just_released: list[str]
    def pressed(self, key: str) -> bool: ...
    def just_pressed(self, key: str) -> bool: ...
    def just_released(self, key: str) -> bool: ...
    def mouse_pressed(self, button: str) -> bool: ...
    def mouse_just_pressed(self, button: str) -> bool: ...
    def mouse_just_released(self, button: str) -> bool: ...

class Gamepad:
    """One connected gamepad's state at the start of the frame."""

    id: int
    name: str
    def pressed(self, button: str) -> bool: ...
    def axis(self, axis: str) -> float: ...
    def left_stick(self) -> tuple[float, float]: ...
    def right_stick(self) -> tuple[float, float]: ...

class GamepadEvent:
    """A gamepad event: connection, disconnection, or a button/axis change.

    `kind` is "connected", "disconnected", "button", or "axis"; only the
    fields relevant to the kind are set. Like all engine events, gamepad
    events are readable for two frames.
    """

    kind: str
    id: int
    name: Optional[str]
    button: Optional[str]
    pressed: Optional[bool]
    axis: Optional[str]
    value: Optional[float]

class Gamepads:
    """Gamepad state at the start of the frame.

    Buttons and axes are addressed by lowercase snake_case names
    ("south", "dpad_up", "left_stick_x", ...). The *_any methods query
    across all connected gamepads.
    """

    events: list[GamepadEvent]
    def ids(self) -> list[int]: ...
    def get(self, id: int) -> Optional[Gamepad]: ...
    def primary(self) -> Optional[Gamepad]: ...
    def any_connected(self) -> bool: ...
    def pressed(self, id: int, button: str) -> bool: ...
    def pressed_any(self, button: str) -> bool: ...
    def axis(self, id: int, axis: str) -> float: ...
    def axis_any(self, axis: str) -> float: ...
    def __len__(self) -> int: ...
    def __iter__(self) -> Iterator[Gamepad]: ...

class Binding:
    """A physical input that can trigger an action."""

    kind: str
    name: str
    @classmethod
    def key(cls, name: str) -> Binding: ...
    @classmethod
    def mouse(cls, name: str) -> Binding: ...
    @classmethod
    def gamepad_button(cls, name: str) -> Binding: ...
    @classmethod
    def gamepad_axis_positive(cls, name: str) -> Binding: ...
    @classmethod
    def gamepad_axis_negative(cls, name: str) -> Binding: ...

class AxisBinding:
    """An analog axis source for ActionMap.axis."""

    kind: str
    name: Optional[str]
    scale: Optional[float]
    negative: Optional[Binding]
    positive: Optional[Binding]
    @classmethod
    def gamepad_axis(cls, name: str, scale: float = 1.0) -> AxisBinding: ...
    @classmethod
    def button_pair(cls, negative: Binding, positive: Binding) -> AxisBinding: ...
    @classmethod
    def key_pair(cls, negative: str, positive: str) -> AxisBinding: ...

class ActionMap:
    """Named actions and axes bound to physical controls.

    Game-owned: create it before game.run(), then query it inside the
    update callback against ctx.input. Bindings are changeable at any
    time, so control-remapping UIs can live entirely in game code.
    """

    def __init__(self) -> None: ...
    def bind(self, action: str, binding: Binding) -> None: ...
    def bind_axis(self, name: str, axis: AxisBinding) -> None: ...
    def rebind(self, action: str, bindings: list[Binding]) -> None: ...
    def unbind(self, action: str) -> None: ...
    def unbind_axis(self, name: str) -> None: ...
    def bindings(self, action: str) -> list[Binding]: ...
    def actions(self) -> list[str]: ...
    def axis_names(self) -> list[str]: ...
    def pressed(self, action: str, input: Input) -> bool: ...
    def just_pressed(self, action: str, input: Input) -> bool: ...
    def axis(self, name: str, input: Input) -> float: ...
    def axis_pair(self, x: str, y: str, input: Input) -> tuple[float, float]: ...
    def __len__(self) -> int: ...
    def __contains__(self, action: str) -> bool: ...

class EntityView:
    """A handle to one entity inside a SceneView."""

    @property
    def id(self) -> int: ...
    @property
    def name(self) -> Optional[str]: ...
    @property
    def transform(self) -> Optional[TransformRef]: ...
    @transform.setter
    def transform(self, value: Transform) -> None: ...
    @property
    def visible(self) -> bool:
        """Whether it's drawn and seen by physics queries (its colliders
        still block; see `solid`). Setting it shows or hides it after the
        callback."""
    @visible.setter
    def visible(self, value: bool) -> None: ...
    @property
    def solid(self) -> bool:
        """Whether its collider is on: it blocks, is struck by shots and hit
        volumes, and is seen by rays. True without a collider. Setting it
        switches the collider after the callback."""
    @solid.setter
    def solid(self, value: bool) -> None: ...
    @property
    def time_scale(self) -> Optional[float]:
        """Its own pace (a share of real time, kept through the world's
        slow motion and freezes), or None on the world's clock. Setting it
        applies after the callback."""
    @time_scale.setter
    def time_scale(self, value: Optional[float]) -> None: ...
    @property
    def character_velocity(self) -> Optional[Vec3]: ...
    @character_velocity.setter
    def character_velocity(self, value: Vec3) -> None: ...
    @property
    def camera_3d(self) -> Optional[Camera3D]: ...
    @camera_3d.setter
    def camera_3d(self, value: Camera3D) -> None: ...
    @property
    def attributes(self) -> Attributes: ...
    @attributes.setter
    def attributes(self, values: dict[str, AttributeValue]) -> None: ...
    @property
    def script(self) -> Optional[str]: ...
    @property
    def audio_source(self) -> Optional[AudioSource]: ...
    @property
    def video_player(self) -> Optional[VideoPlayer]: ...
    @property
    def network_object(self) -> Optional[NetworkObject]: ...
    @property
    def net(self) -> Optional[tuple[int, int, str, bool, Optional[Vec3], bool]]:
        """``(id, owner, authority, mine, velocity, relevant)`` in a network game."""
    @property
    def animation(self) -> Optional[AnimationRef]: ...
    @property
    def joint(self) -> Optional[JointRef]:
        """The entity's joint (``angle``, ``broken``, ``motor_target``...), or None."""
    def attach(self, to: str, bone: str = "", offset: Optional[Transform] = None) -> None: ...
    def detach(self) -> None: ...
    @property
    def attached_to(self) -> Optional[tuple[str, str]]: ...
    @property
    def nav_state(self) -> Optional[dict[str, Any]]: ...
    def nav_edit(self, **changes: Any) -> None: ...
    @property
    def ragdoll_state(self) -> Optional[dict[str, Any]]: ...
    def ragdoll_edit(self, **changes: Any) -> None: ...
    @property
    def zone_state(self) -> Optional[dict[str, Any]]:
        """The Force Zone as ``{"kind", "dir", "str", "fall", "on"}``, or None."""
    def zone_edit(self, **changes: Any) -> None:
        """Change the Force Zone: ``on``, ``strength``, ``direction``."""
    @property
    def motor_state(self) -> Optional[dict[str, Any]]:
        """The Character Motor as ``{"g", "v", "w", <settings>}``, or None."""
    def motor_edit(self, **changes: Any) -> None:
        """Ask the Character Motor: ``move``, ``jump``, ``velocity``, settings."""
    @property
    def hit_volume_state(self) -> Optional[dict[str, Any]]:
        """The hit volume as ``{"name", "shape", "on", "n", "own", "hits"}``,
        or None."""
    def hit_volume_edit(self, active: Optional[bool] = None, restart: bool = False) -> None:
        """Switch the hit volume on or off, or start a new activation."""
    @property
    def vehicle_state(self) -> Optional[dict[str, Any]]:
        """The Vehicle's inputs and state (``t``, ``s``, ``b``, ``speed``,
        ``gnd``, ``wheels`` ...), or None."""
    def vehicle_edit(self, **changes: Any) -> None:
        """Set the Vehicle's ``throttle``, ``steer``, ``brake`` or ``controls``."""
    def drop_through(self, seconds: float = 0.3) -> None: ...
    @property
    def sprite_state(self) -> Optional[dict[str, Any]]: ...
    def sprite_edit(self, **changes: Any) -> None: ...
    def despawn(self) -> None: ...

class SceneView:
    """Read access to the scene during the update callback."""

    @property
    def entity_count(self) -> int: ...
    def find(self, name: str) -> Optional[EntityView]: ...
    def names(self) -> list[str]: ...
    def spawn(
        self,
        entity: Union[Entity, Prefab],
        position: Optional[Vec3] = None,
        rotation: Optional[Vec3] = None,
        scale: Optional[Vec3] = None,
        name: Optional[str] = None,
        attributes: Optional[dict[str, Any]] = None,
        owner: Optional[int] = None,
    ) -> int:
        """Spawns after the callback; returns a ticket into next frame's `spawned`."""
    def replicate(self, session: NetSession) -> None:
        """Copies the scene's Network Objects over ``session`` from next frame."""
    @property
    def spawned(self) -> list[int]:
        """Root entity ids the previous frame's spawns made, by ticket."""
    def despawn(self, id: int) -> None: ...
    def burst(
        self,
        emitter: Union[str, ParticleEmitter],
        position: Vec3,
        direction: Optional[Vec3] = None,
        count: Optional[int] = None,
    ) -> None:
        """A one-off particle effect at `position` that cleans up after itself."""
    def burst_emitter(self, id: int, count: int) -> None:
        """Extra particles from an entity's own emitter next frame."""
    def load(self, scene: Scene) -> None: ...
    def __getitem__(self, name: str) -> EntityView: ...
    def __iter__(self) -> Iterator[EntityView]: ...

class Events:
    """Named events with arbitrary payloads, readable for two frames."""

    def send(self, name: str, payload: Any = None) -> None: ...
    def read(self, name: str) -> list[Any]: ...

class Resources:
    """Named, game-owned storage for arbitrary Python objects."""

    def set(self, name: str, value: Any) -> None: ...
    def get(self, name: str) -> Optional[Any]: ...
    def remove(self, name: str) -> Optional[Any]: ...
    def clear(self) -> None: ...
    def names(self) -> list[str]: ...
    def __contains__(self, name: str) -> bool: ...
    def __len__(self) -> int: ...

class FrameContext:
    """The per-frame update context passed to the update callback."""

    time: FrameTime
    input: Input
    scene: SceneView
    events: Events
    resources: Resources
    physics: Physics
    physics2d: Physics2D
    audio: Audio
    screen: Screen
    video: Video
    cutscene: FrameCutscene
    weather: FrameWeather
    projectiles: FrameProjectiles
    world: FrameWorld
    run: RunControl
    def quit(self) -> None: ...

class RunControl:
    """``ctx.run``: the frame's exact clock and controls, and the levers a
    replay pulls (games use ``ctx.replay``)."""

    @property
    def delta_ns(self) -> int: ...
    @property
    def drive(self) -> tuple[float, float, float] | None: ...
    @property
    def skipped(self) -> bool: ...
    @property
    def windowed(self) -> bool: ...
    def feed(
        self,
        delta_ns: int | None = None,
        drive: tuple[float, float, float] | None = None,
        feed_drive: bool = False,
    ) -> None: ...
    def skip_video(self, skip: bool | None) -> None: ...
    def restart(self) -> None: ...

class AudioSource:
    """A sound attached to an entity (Oberon's Audio Source component)."""

    def __init__(
        self,
        clip: str,
        volume: float = 1.0,
        pitch: float = 1.0,
        looping: bool = False,
        play_on_start: bool = False,
        spatial: bool = False,
        range: float = 20.0,
    ) -> None: ...
    @property
    def clip(self) -> str: ...
    @property
    def volume(self) -> float: ...
    @property
    def pitch(self) -> float: ...
    @property
    def looping(self) -> bool: ...
    @property
    def play_on_start(self) -> bool: ...
    @property
    def spatial(self) -> bool: ...
    @property
    def range(self) -> float: ...

class NetSession:
    """One machine's side of a network game (``ctx.net`` drives one per
    game). ``update(dt)`` at the start of a frame returns events:
    ``("connected", me)``, ``("player_joined", id, name)``,
    ``("player_left", id, name, reason)``, ``("disconnected", reason)``,
    ``("message", sender, name, data: bytes)``; ``flush()`` at the end
    sends what the frame queued."""

    def __init__(self) -> None: ...
    def host(
        self,
        port: int = 7777,
        max_players: int = 4,
        name: str = "",
        game: str = "",
        version: str = "",
        memory: bool = False,
        dedicated: bool = False,
        relay: str | None = None,
    ) -> None: ...
    @property
    def code(self) -> str | None: ...
    def join(
        self,
        address: str,
        name: str = "",
        game: str = "",
        version: str = "",
        relay: str | None = None,
    ) -> None: ...
    def search_lan(
        self, on: bool = True, game: str = "", version: str = "", memory: bool = False
    ) -> None: ...
    @property
    def searching_lan(self) -> bool: ...
    @property
    def lan_games(self) -> list[tuple[str, str, int, int, bool, bool, float]]: ...
    @property
    def dedicated(self) -> bool: ...
    def host_steam(
        self, me: int, max_players: int = 4, name: str = "", game: str = "", version: str = "",
        dedicated: bool = False,
    ) -> None: ...
    def join_steam(self, me: int, host: int, name: str = "", game: str = "",
                   version: str = "") -> None: ...
    def steam_take(self) -> list[tuple[int, bytes]]: ...
    def steam_deliver(self, sender: int, packet: bytes) -> None: ...
    def steam_failed(self, user: int, reason: str = "") -> None: ...
    @property
    def steam_me(self) -> int | None: ...
    @property
    def steam_host(self) -> int | None: ...
    def leave(self, quiet: bool = False) -> None: ...
    def kick(self, player: int) -> bool: ...
    def send(
        self, name: str, data: bytes, to: str | int | None = None, reliable: bool = True
    ) -> None: ...
    def update(self, dt: float) -> list[tuple[Any, ...]]: ...
    def flush(self) -> None: ...
    def simulate(
        self, latency: float = 0.0, jitter: float = 0.0, loss: float = 0.0, duplicate: float = 0.0
    ) -> None: ...
    def set_timeout(self, seconds_: float) -> None: ...
    @property
    def mode(self) -> str: ...
    @property
    def me(self) -> int: ...
    @property
    def players(self) -> list[tuple[int, str]]: ...
    @property
    def port(self) -> int | None: ...
    def rtt(self, player: int | None = None) -> float: ...
    @property
    def bandwidth(self) -> tuple[float, float]: ...

class NetRelay:
    """A relay for join codes (``automata-cli relay`` in Python): hosts get a
    code from it and players join with the code. Call ``update()`` every
    few milliseconds. Not in the web build."""

    def __init__(self, port: int = 7778, memory: bool = False) -> None: ...
    def update(self) -> list[str]: ...
    @property
    def port(self) -> int: ...
    @property
    def games(self) -> int: ...
    @property
    def players(self) -> int: ...

class NetworkObject:
    """Copied to every player in a network game (Oberon's Network
    component): ``authority`` is ``"server"``, ``"owner"`` or
    ``"predicted"`` (the server moves it from its owner's inputs; the
    owner predicts it). ``range`` (metres, 0 for everywhere) only sends it
    to players with something of theirs that close."""

    def __init__(
        self,
        authority: str = "server",
        transform: bool = True,
        velocity: bool = False,
        animation: bool = True,
        attributes: list[str] = ...,
        max_speed: float = 0.0,
        range: float = 0.0,
    ) -> None: ...
    @property
    def authority(self) -> str: ...
    @property
    def transform(self) -> bool: ...
    @property
    def velocity(self) -> bool: ...
    @property
    def animation(self) -> bool: ...
    @property
    def attributes(self) -> list[str]: ...
    @property
    def max_speed(self) -> float: ...
    @property
    def range(self) -> float: ...

class VideoPlayer:
    """A video attached to an entity (Oberon's Video Player component): an
    AV1 ``.webm``/``.mkv``/``.ivf`` full screen (``target="screen"``) or on
    the entity's mesh (``target="mesh"``)."""

    def __init__(
        self,
        clip: str,
        target: str = "screen",
        play_on_start: bool = False,
        looping: bool = False,
        volume: float = 1.0,
        skippable: bool = True,
        fit: str = "contain",
    ) -> None: ...
    @property
    def clip(self) -> str: ...
    @property
    def target(self) -> str: ...
    @property
    def play_on_start(self) -> bool: ...
    @property
    def looping(self) -> bool: ...
    @property
    def volume(self) -> float: ...
    @property
    def skippable(self) -> bool: ...
    @property
    def fit(self) -> str: ...

class Video:
    """Plays entities' Video Players (``ctx.video``)."""

    def play(self, entity: Union[int, EntityView]) -> None: ...
    def pause(self, entity: Union[int, EntityView]) -> None: ...
    def resume(self, entity: Union[int, EntityView]) -> None: ...
    def stop(self, entity: Union[int, EntityView]) -> None: ...
    def skip(self, entity: Union[int, EntityView]) -> None: ...
    def seek(self, entity: Union[int, EntityView], time: float) -> None: ...
    def state(self, entity: Union[int, EntityView]) -> Optional[Dict[str, Any]]:
        """``playing``, ``paused``, ``finished``, ``skipped``, ``time`` and
        ``duration``, or None if it hasn't been played."""
    def playing(self, entity: Union[int, EntityView]) -> bool: ...
    @property
    def covering(self) -> bool:
        """Whether a full-screen video is showing."""

class Animation:
    """Which clip an animated model plays (Oberon's Animation component)."""

    def __init__(
        self,
        clip: str = "",
        speed: float = 1.0,
        looping: bool = True,
        play_on_start: bool = True,
        root_motion: bool = False,
        graph: str = "",
        foot_ik: bool = False,
        clip_files: List[str] = ...,
    ) -> None: ...
    @property
    def clip(self) -> str: ...
    @property
    def clip_files(self) -> List[str]:
        """Keyframe clips (``.clip.ron``) played next to the model's clips,
        by their file names."""
    @property
    def foot_ik(self) -> bool:
        """Whether the feet follow the ground (slopes, stairs)."""
    @property
    def graph(self) -> str:
        """The animation graph (``.anim.ron``) picking the clips; empty
        plays ``clip``."""
    @property
    def speed(self) -> float: ...
    @property
    def looping(self) -> bool: ...
    @property
    def play_on_start(self) -> bool: ...
    @property
    def root_motion(self) -> bool: ...

class Clip:
    """A keyframe clip (``.clip.ron``): tracks of keys animating entity
    properties by path, with events. See ``at.Animation(clip_files=...)``."""

    def __init__(self, length: float = 0.0, looping: bool = True) -> None: ...
    @staticmethod
    def load(path: Union[str, "os.PathLike[str]"]) -> "Clip": ...
    def key(
        self,
        prop: str,
        time: float,
        value: Union[float, bool, Tuple[float, float, float], Tuple[float, float, float, float]],
        ease: str = "linear",
        target: str = "",
    ) -> "Clip": ...
    def event(self, time: float, name: str) -> "Clip": ...
    def save(self, path: Union[str, "os.PathLike[str]"]) -> None: ...
    def to_ron(self) -> str: ...
    def sample(self, prop: str, time: float, target: str = "") -> Any: ...
    def keys(self, prop: str, target: str = "") -> List[Tuple[float, Any, str]]: ...
    def problems(self) -> List[str]: ...
    @staticmethod
    def eases() -> List[str]: ...
    @property
    def tracks(self) -> List[Tuple[str, str]]: ...
    @property
    def events(self) -> List[Tuple[float, str]]: ...
    @property
    def length(self) -> float: ...
    @property
    def looping(self) -> bool: ...
    @property
    def duration(self) -> float: ...

class Cutscene:
    """A cutscene file (``.cutscene.ron``): camera shots, animation, keyframe
    clips, sounds, videos, show/hide, events, subtitles, fades, weather,
    letterbox bars and other cutscenes on one clock, bound to scene entities by name. Played by a
    :class:`CutscenePlayer` or ``ctx.cutscene.play(path)``. Builders return
    the cutscene, so calls chain."""

    def __init__(self, length: float = 0.0) -> None: ...
    @staticmethod
    def load(path: Union[str, "os.PathLike[str]"]) -> "Cutscene": ...
    def shot(
        self,
        time: float,
        eye: Vec3 = (0.0, 0.0, 0.0),
        target: Vec3 = (0.0, 0.0, -1.0),
        fov: float = 60.0,
        through: str = "",
        blend: float = 0.0,
        ease: str = "linear",
    ) -> "Cutscene": ...
    def play(
        self,
        time: float,
        entity: str,
        clip: str = "",
        state: str = "",
        layer: str = "",
        fade: float = 0.0,
        speed: float = 1.0,
        looping: bool = False,
    ) -> "Cutscene": ...
    def keyframes(self, clip: Clip, entity: str = "", start: float = 0.0) -> "Cutscene": ...
    def sound(
        self,
        time: float,
        sound: str,
        volume: float = 1.0,
        pitch: float = 1.0,
        fade_in: float = 0.0,
        fade_out: float = 0.0,
        duration: float = 0.0,
        looping: bool = False,
        keep: bool = False,
    ) -> "Cutscene": ...
    def video(self, time: float, entity: str, op: str = "play") -> "Cutscene": ...
    def show(self, time: float, entity: str) -> "Cutscene": ...
    def hide(self, time: float, entity: str) -> "Cutscene": ...
    def event(self, time: float, name: str) -> "Cutscene": ...
    def subtitle(self, time: float, text: str, duration: float) -> "Cutscene": ...
    def fade(
        self, time: float, color: Tuple[float, float, float, float], ease: str = "linear"
    ) -> "Cutscene": ...
    def weather(self, time: float, preset: str, fade: float = 0.0) -> "Cutscene":
        """At ``time`` the weather starts turning to ``preset`` over
        ``fade`` seconds."""
        ...
    def weather_at(
        self, time: float, base: Union[str, Dict[str, Any], None] = None
    ) -> Optional[Dict[str, Any]]:
        """The weather the cues make at ``time``, from ``base`` (clear when
        omitted); ``None`` without weather cues."""
        ...
    def letterbox(self, time: float, amount: float, ease: str = "linear") -> "Cutscene":
        """At ``time`` the cinema bars are ``amount`` (0 to 1) of the way in,
        travelling to the next key along ``ease``."""
        ...
    def cutscene(self, start: float, file: str) -> "Cutscene":
        """Plays the cutscene in ``file`` from ``start``, on this one's clock."""
        ...
    def letterbox_at(self, time: float) -> float: ...
    def expanded(
        self, folder: Union[str, "os.PathLike[str]", None] = None
    ) -> Tuple["Cutscene", List[str]]:
        """The cutscene as it plays, inner cutscenes read (relative to
        ``folder``) and joined in, and what went wrong."""
        ...
    def save(self, path: Union[str, "os.PathLike[str]"]) -> None: ...
    def to_ron(self) -> str: ...
    def fade_at(self, time: float) -> Optional[Tuple[float, float, float, float]]: ...
    def subtitle_at(self, time: float) -> Optional[str]: ...
    def problems(self) -> List[str]: ...
    @property
    def length(self) -> float: ...
    @length.setter
    def length(self, value: float) -> None: ...
    @property
    def duration(self) -> float: ...
    @property
    def tracks(self) -> List[Tuple[str, str]]: ...
    @property
    def entities(self) -> List[str]: ...

class CutscenePlayer:
    """Plays a cutscene file (Oberon's Cutscene Player component): on
    start, or when a script calls ``ctx.cutscene.play``."""

    def __init__(
        self,
        file: str,
        play_on_start: bool = False,
        skippable: bool = True,
        hold_input: bool = True,
    ) -> None: ...
    @property
    def file(self) -> str: ...
    @property
    def play_on_start(self) -> bool: ...
    @property
    def skippable(self) -> bool: ...
    @property
    def hold_input(self) -> bool: ...

class Hidden:
    """Starts the entity hidden: not drawn and not seen by physics queries
    until a script (``view.visible = True``) or a cutscene shows it."""

    def __init__(self) -> None: ...

class FrameCutscene:
    """``ctx.cutscene``: the cutscene playing, and play/skip/stop requests
    (applied after the callback)."""

    def play(self, path: str, skippable: bool = True, hold_input: bool = True) -> None: ...
    def skip(self) -> None: ...
    def stop(self) -> None: ...
    @property
    def playing(self) -> bool: ...
    @property
    def path(self) -> Optional[str]: ...
    @property
    def time(self) -> float: ...
    @property
    def length(self) -> float: ...
    @property
    def skippable(self) -> bool: ...
    @property
    def holds_input(self) -> bool: ...
    @property
    def fade(self) -> Optional[Tuple[float, float, float, float]]: ...
    @property
    def subtitle(self) -> Optional[str]: ...
    @property
    def letterbox(self) -> float: ...
    @property
    def news(self) -> List[Tuple[int, str, str]]:
        """Recent news as ``(seq, path, what)``: ``started``, an event's
        name, ``skipped``, ``stopped``, ``finished``. Numbers grow, so
        keep the last you handled."""

class FrameWeather:
    """``ctx.weather``: the scene's weather now and where it's heading, and
    fades to another (applied after the callback)."""

    def set(
        self, preset: "str | Weather | None" = None, fade: float = 0.0, **fields: Any
    ) -> None:
        """Fades to ``preset`` (``"clear"``, ``"rain"``, ``"storm"``,
        ``"snow"``, ``"sandstorm"``, ``"fog"``, ``"windy"``, or an
        :class:`Weather`) over ``fade`` seconds, with ``fields`` set over
        it; no preset changes the weather it's heading to."""
    def clear(self, fade: float = 0.0) -> None: ...
    @property
    def current(self) -> dict[str, Any]:
        """The weather now, plus ``flash`` and ``gust``."""
    @property
    def target(self) -> dict[str, Any]: ...
    @property
    def preset(self) -> Optional[str]: ...
    @property
    def fade_left(self) -> float: ...
    @property
    def fading(self) -> bool: ...
    @property
    def strikes(self) -> int: ...
    @staticmethod
    def presets() -> list[str]: ...
    @staticmethod
    def fields() -> list[str]: ...

class Weather:
    """A weather: rain, snow, dust, wetness, snow cover, wind, gusts,
    clouds, haze (and its colour), fog banks, dimming and lightning, each
    0 to 1. ``Weather("storm", lightning=0.2)``; immutable (``replace``
    makes a changed copy)."""

    def __init__(
        self, preset: "str | Weather | Dict[str, Any] | None" = None, **fields: Any
    ) -> None: ...
    rain: float
    snow: float
    dust: float
    wetness: float
    snow_cover: float
    wind: float
    gusts: float
    clouds: float
    haze: float
    haze_color: Tuple[float, float, float]
    fog_noise: float
    dim: float
    lightning: float
    @property
    def preset(self) -> Optional[str]:
        """The preset it is exactly, or ``None``."""
    @property
    def is_clear(self) -> bool: ...
    def replace(self, **fields: Any) -> "Weather": ...
    def lerp(self, other: "Weather", t: float) -> "Weather": ...
    def to_dict(self) -> Dict[str, Any]: ...
    @staticmethod
    def presets() -> List[str]: ...
    @staticmethod
    def fields() -> List[str]: ...

class FogVolume:
    """A box of fog, ``size`` metres across around the entity (scaled by
    its transform), ``density`` fog per metre inside, thinning toward its
    top by ``falloff``."""

    def __init__(
        self,
        size: tuple[float, float, float] = (10.0, 3.0, 10.0),
        density: float = 0.15,
        color: tuple[float, float, float] = (0.75, 0.78, 0.82),
        falloff: float = 0.5,
        enabled: bool = True,
    ) -> None: ...
    @property
    def size(self) -> tuple[float, float, float]: ...
    @property
    def density(self) -> float: ...
    @property
    def color(self) -> tuple[float, float, float]: ...
    @property
    def falloff(self) -> float: ...
    @property
    def enabled(self) -> bool: ...

class Attach:
    """Follows a bone of another entity's animated model: a sword in a
    hand, a hat on a head. The entity's ``Transform`` is its offset in the
    bone's space."""

    def __init__(self, to: str, bone: str = "") -> None: ...
    @property
    def to(self) -> str: ...
    @property
    def bone(self) -> str: ...

class NavAgent:
    """Finds its own way around the navigation mesh (Oberon's Nav Agent).
    Scripts send it somewhere with ``entity.nav.go(target)``."""

    def __init__(
        self,
        speed: float = 3.5,
        acceleration: float = 12.0,
        radius: float = 0.4,
        hover: float = 0.0,
        stop_distance: float = 0.1,
        avoid: bool = True,
        turn: bool = True,
    ) -> None: ...
    @property
    def speed(self) -> float: ...
    @property
    def acceleration(self) -> float: ...
    @property
    def radius(self) -> float: ...
    @property
    def hover(self) -> float: ...
    @property
    def stop_distance(self) -> float: ...
    @property
    def avoid(self) -> bool: ...
    @property
    def turn(self) -> bool: ...

class Ragdoll:
    """An animated model that can go limp (Oberon's Ragdoll). Scripts
    switch it with ``entity.ragdoll.on()`` / ``off()``."""

    def __init__(
        self,
        active: bool = False,
        mass: float = 70.0,
        stiffness: float = 0.0,
        blend_time: float = 0.5,
    ) -> None: ...
    @property
    def active(self) -> bool: ...
    @property
    def mass(self) -> float: ...
    @property
    def stiffness(self) -> float: ...
    @property
    def blend_time(self) -> float: ...

class SpriteClip:
    """A named run of sprite-sheet frames ``first..=last`` played at
    ``fps`` (``looping=False`` holds the last frame)."""

    def __init__(
        self,
        name: str,
        first: int = 0,
        last: Optional[int] = None,
        fps: float = 10.0,
        looping: bool = True,
    ) -> None: ...
    @property
    def name(self) -> str: ...
    @property
    def first(self) -> int: ...
    @property
    def last(self) -> int: ...
    @property
    def fps(self) -> float: ...
    @property
    def looping(self) -> bool: ...

class Sprite:
    """A 2D image on the entity (optionally a sprite sheet of
    ``columns x rows`` frames animated by ``clips``). Scripts play clips
    with ``entity.sprite.play("run")``."""

    def __init__(
        self,
        image: str = "",
        size: tuple[float, float] = (1.0, 1.0),
        color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0),
        flip_x: bool = False,
        flip_y: bool = False,
        pixelated: bool = True,
        layer: int = 0,
        columns: int = 1,
        rows: int = 1,
        frame: int = 0,
        clips: List[SpriteClip] = ...,
        play: str = "",
    ) -> None: ...
    @property
    def image(self) -> str: ...
    @property
    def size(self) -> tuple[float, float]: ...
    @property
    def color(self) -> tuple[float, float, float, float]: ...
    @property
    def flip_x(self) -> bool: ...
    @property
    def flip_y(self) -> bool: ...
    @property
    def pixelated(self) -> bool: ...
    @property
    def layer(self) -> int: ...
    @property
    def columns(self) -> int: ...
    @property
    def rows(self) -> int: ...
    @property
    def frame(self) -> int: ...
    @property
    def clips(self) -> List[SpriteClip]: ...
    @property
    def play(self) -> str: ...

class AutoTile:
    """16 tileset tiles from ``first`` painted as one; each cell picks its
    tile from its neighbours (mask up 1, right 2, down 4, left 8). With
    ``rules`` (a ``.rules.ron`` file) it's a rule tile instead."""

    def __init__(self, name: str, first: int = 0, rules: str = "") -> None: ...
    @property
    def name(self) -> str: ...
    @property
    def first(self) -> int: ...
    @property
    def rules(self) -> str: ...

class TileRule:
    """A pattern over a cell's 8 neighbours (three rows, top first; ``#``
    same, ``.`` not, ``?`` either) and the tiles it shows."""

    def __init__(
        self,
        pattern: List[str],
        tiles: List[int],
        weights: List[float] = ...,
        fps: float = 0.0,
        turns: bool = False,
        mirror: bool = False,
    ) -> None: ...
    @property
    def pattern(self) -> List[str]: ...
    @property
    def tiles(self) -> List[int]: ...
    @property
    def weights(self) -> List[float]: ...
    @property
    def fps(self) -> float: ...
    @property
    def turns(self) -> bool: ...
    @property
    def mirror(self) -> bool: ...

class TileRules:
    """A rule tile's rules (a ``.rules.ron`` file); first match wins."""

    def __init__(
        self,
        name: str,
        rules: List[TileRule] = ...,
        fallback: Optional[int] = None,
        edges_join: bool = False,
    ) -> None: ...
    @staticmethod
    def blob47(name: str, first: int = 0) -> "TileRules": ...
    @staticmethod
    def blob47_masks() -> List[int]: ...
    @staticmethod
    def random(name: str, tiles: List[int], weights: List[float] = ...) -> "TileRules": ...
    @staticmethod
    def animated(name: str, tiles: List[int], fps: float = 6.0) -> "TileRules": ...
    @staticmethod
    def load(path: Union[str, "os.PathLike[str]"]) -> "TileRules": ...
    def save(self, path: Union[str, "os.PathLike[str]"]) -> None: ...
    @property
    def name(self) -> str: ...
    @property
    def rules(self) -> List[TileRule]: ...
    @property
    def fallback(self) -> Optional[int]: ...
    @property
    def edges_join(self) -> bool: ...
    def tiles(self) -> List[int]: ...
    def resolve(
        self,
        neighbours: List[bool],
        at: tuple[int, int] = (0, 0),
        time: float = 0.0,
    ) -> Optional[tuple[int, bool, bool, bool]]: ...

class Tilemap:
    """A grid of tiles from one tileset image; cell 0 is empty, ``n`` tile
    ``n - 1``, ``-n`` auto-tile ``n - 1``. Edits return a changed copy."""

    def __init__(
        self,
        width: int = 16,
        height: int = 9,
        tileset: str = "",
        columns: int = 1,
        rows: int = 1,
        tile_size: float = 1.0,
        autotiles: List[AutoTile] = ...,
        color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0),
        pixelated: bool = True,
        layer: int = 0,
        collide: bool = True,
        collision_layer: str = "",
        one_way: List[int] = ...,
    ) -> None: ...
    @staticmethod
    def from_rows(
        rows_text: List[str],
        legend: Dict[str, int],
        tileset: str = "",
        columns: int = 1,
        rows: int = 1,
        tile_size: float = 1.0,
        autotiles: List[AutoTile] = ...,
        color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0),
        pixelated: bool = True,
        layer: int = 0,
        collide: bool = True,
        collision_layer: str = "",
        one_way: List[int] = ...,
    ) -> "Tilemap": ...
    def get(self, x: int, y: int) -> int: ...
    def tile_at(self, x: int, y: int) -> Optional[int]: ...
    def set(
        self, x: int, y: int, value: int, flip_x: bool = False, flip_y: bool = False,
        rotate: bool = False,
    ) -> "Tilemap": ...
    def fill(
        self, start: tuple[int, int], end: tuple[int, int], value: int, flip_x: bool = False,
        flip_y: bool = False, rotate: bool = False,
    ) -> "Tilemap": ...
    def orientation_at(self, x: int, y: int) -> tuple[bool, bool, bool]: ...
    def region(self, start: tuple[int, int], end: tuple[int, int]) -> list[list[int]]: ...
    def stamp(self, at: tuple[int, int], rows: list[list[int]]) -> "Tilemap": ...
    def resize(self, width: int, height: int) -> "Tilemap": ...
    def cell_at(self, x: float, y: float) -> tuple[int, int]: ...
    @property
    def width(self) -> int: ...
    @property
    def height(self) -> int: ...
    @property
    def tileset(self) -> str: ...
    @property
    def columns(self) -> int: ...
    @property
    def rows(self) -> int: ...
    @property
    def tile_size(self) -> float: ...
    @property
    def collide(self) -> bool: ...
    @property
    def collision_layer(self) -> str:
        """Its collision layer (``""``: Default)."""
    @property
    def one_way(self) -> List[int]:
        """Cell values that are one-way platforms: jumped up through from
        below, stood on from above (``entity.drop_through()`` drops off)."""
    def with_one_way(self, values: List[int]) -> "Tilemap": ...
    @property
    def layer(self) -> int: ...
    @property
    def autotiles(self) -> List[AutoTile]: ...
    @property
    def filled(self) -> int: ...

class CameraFollow2D:
    """Moves the entity's Camera2D after the entity named ``target``."""

    def __init__(
        self,
        target: str = "Player",
        offset: tuple[float, float] = (0.0, 1.0),
        smoothing: float = 0.15,
        dead_zone: tuple[float, float] = (0.5, 0.5),
        bounds: Optional[tuple[float, float, float, float]] = None,
    ) -> None: ...
    @property
    def target(self) -> str: ...
    @property
    def offset(self) -> tuple[float, float]: ...
    @property
    def smoothing(self) -> float: ...
    @property
    def dead_zone(self) -> tuple[float, float]: ...
    @property
    def bounds(self) -> Optional[tuple[float, float, float, float]]: ...

class Layer2D:
    """A name and look for draw layer ``order``: opacity, parallax, repeat;
    ``hidden`` and ``locked`` are for the editor."""

    def __init__(
        self,
        name: str,
        order: int = 0,
        opacity: float = 1.0,
        parallax: tuple[float, float] = (1.0, 1.0),
        origin: tuple[float, float] = (0.0, 0.0),
        repeat_x: bool = False,
        hidden: bool = False,
        locked: bool = False,
    ) -> None: ...
    @property
    def name(self) -> str: ...
    @property
    def order(self) -> int: ...
    @property
    def opacity(self) -> float: ...
    @property
    def parallax(self) -> tuple[float, float]: ...
    @property
    def origin(self) -> tuple[float, float]: ...
    @property
    def repeat_x(self) -> bool: ...
    @property
    def hidden(self) -> bool: ...
    @property
    def locked(self) -> bool: ...

class Layers2D:
    """A scene's 2D layers, on one entity."""

    def __init__(self, layers: List[Layer2D] = ...) -> None: ...
    @property
    def layers(self) -> List[Layer2D]: ...
    def get(self, name: str) -> Optional[Layer2D]: ...
    def __len__(self) -> int: ...

class BlockFace:
    """How one side of a block looks: its own material and texture placement."""

    def __init__(
        self, material: str = "", offset: Tuple[float, float] = (0.0, 0.0), scale: float = 1.0
    ) -> None: ...
    @property
    def material(self) -> str: ...
    @property
    def offset(self) -> Tuple[float, float]: ...
    @property
    def scale(self) -> float: ...

class Block:
    """A blockout shape: box, wedge (ramp), stairs, cylinder or arch.

    Draws with the entity's mesh look and collides as static scenery; a
    ``subtract=True`` block cuts its shape out of the blocks it overlaps.
    Baked to triangles once, when the scene loads.
    """

    def __init__(
        self,
        kind: str = "box",
        size: Optional[Tuple[float, float, float]] = None,
        *,
        steps: int = 6,
        sides: int = 16,
        thickness: float = 0.5,
        subtract: bool = False,
        collider: bool = True,
        tile: float = 1.0,
        world_uv: bool = True,
        faces: Optional[Dict[str, BlockFace]] = None,
    ) -> None: ...
    @property
    def kind(self) -> str: ...
    @property
    def size(self) -> Tuple[float, float, float]: ...
    @property
    def steps(self) -> Optional[int]: ...
    @property
    def sides(self) -> Optional[int]: ...
    @property
    def thickness(self) -> Optional[float]: ...
    @property
    def subtract(self) -> bool: ...
    @property
    def collider(self) -> bool: ...
    @property
    def tile(self) -> float: ...
    @property
    def world_uv(self) -> bool: ...
    @property
    def faces(self) -> Dict[str, BlockFace]: ...
    def face(self, side_name: str) -> BlockFace: ...
    def with_face(self, side_name: str, face: BlockFace) -> "Block": ...
    def triangle_count(self) -> int: ...

class PrefabBrush:
    """What Oberon paints copies of prefabs with: a palette and placement rules.

    Copies are linked prefab instances attached to the brush's entity.
    """

    def __init__(
        self,
        palette: Optional[List[Union[str, Tuple[str, float]]]] = None,
        *,
        density: float = 0.25,
        spacing: float = 1.5,
        turn: float = 360.0,
        scale: Tuple[float, float] = (0.8, 1.2),
        align: float = 0.0,
        offset: float = 0.0,
        max_slope: float = 90.0,
    ) -> None: ...
    @property
    def palette(self) -> List[Tuple[str, float]]: ...
    @property
    def density(self) -> float: ...
    @property
    def spacing(self) -> float: ...
    @property
    def turn(self) -> float: ...
    @property
    def scale(self) -> Tuple[float, float]: ...
    @property
    def align(self) -> float: ...
    @property
    def offset(self) -> float: ...
    @property
    def max_slope(self) -> float: ...

class WorldStreamer:
    """Streams a big world around the camera (or the entity named
    ``focus``): a grid of cells, each its own scene file, listed in a
    world file (``.world.ron``). Cells load in the background as the focus
    comes near and unload behind it; terrains join at cell edges; far
    cells show baked stand-ins (:func:`bake_world`); what the player
    changes in a cell is kept (``ctx.world.save()`` puts it in saves)."""

    def __init__(self, file: str, focus: str = "") -> None: ...
    @property
    def file(self) -> str: ...
    @property
    def focus(self) -> str: ...

class WorldFile:
    """A world file (``.world.ron``): the grid of cells a big world is
    made of. Cell ``(x, z)`` covers ``x * cell_size`` to
    ``(x + 1) * cell_size`` along X and Z; its scene is
    ``<folder>/<x>_<z>.cell.ron`` next to the world file, with entities
    placed in world coordinates."""

    def __init__(
        self,
        cell_size: float = 128.0,
        cells: list[tuple[int, int]] = ...,
        load_distance: float = 0.0,
        unload_distance: float = 0.0,
        far_distance: float = 1000.0,
        spawn_budget_ms: float = 2.0,
        folder: str = "",
    ) -> None: ...
    @staticmethod
    def load(path: str) -> WorldFile: ...
    def save(self, path: str) -> None: ...
    @property
    def cell_size(self) -> float: ...
    @property
    def cells(self) -> list[tuple[int, int]]: ...
    @property
    def load_distance(self) -> float: ...
    @property
    def unload_distance(self) -> float: ...
    @property
    def far_distance(self) -> float: ...
    def cell_scene(self, world_path: str, cell: tuple[int, int]) -> str: ...
    def far_mesh(self, world_path: str, cell: tuple[int, int]) -> str: ...
    def cell_at(self, point: Vec3) -> tuple[int, int]: ...
    def cell_bounds(self, cell: tuple[int, int]) -> tuple[tuple[float, float], tuple[float, float]]: ...
    def cell_centre(self, cell: tuple[int, int]) -> Vec3: ...

class FrameWorld:
    """``ctx.world`` in the update callback: the big world streaming."""

    @property
    def active(self) -> bool: ...
    @property
    def file(self) -> str: ...
    @property
    def cell_size(self) -> float: ...
    @property
    def loaded(self) -> list[tuple[int, int]]: ...
    @property
    def ready(self) -> bool: ...
    @property
    def pending(self) -> int: ...
    @property
    def just_loaded(self) -> list[tuple[int, int]]: ...
    @property
    def just_unloaded(self) -> list[tuple[int, int]]: ...
    @property
    def focus(self) -> Vec3: ...
    @property
    def stand_ins(self) -> int: ...
    def focus_on(self, target: int | Vec3 | None = None) -> None:
        """Loads cells around an entity id or a point from the next frame
        (None: the streamer's own focus)."""
    def request_save(self) -> None:
        """Asks for every world's memory; :meth:`memory` has it next frame."""
    def memory(self) -> dict[str, str] | None: ...
    def load(self, memory: dict[str, str]) -> None: ...
    def forget(self) -> None: ...

class SnapPoint:
    """Where modular kit pieces join: Oberon snaps dragged pieces' points
    onto other pieces' points within half a metre. Points join when their
    kinds match (ignoring case) or either is empty."""

    def __init__(self, kind: str = "") -> None: ...
    @property
    def kind(self) -> str: ...
    def joins(self, other: SnapPoint) -> bool: ...

class Navigation:
    """The scene's navigation mesh settings and where it's baked to."""

    def __init__(
        self,
        file: str = "",
        agent_radius: float = 0.35,
        agent_height: float = 1.8,
        max_climb: float = 0.4,
        max_slope: float = 45.0,
        jump_distance: float = 2.5,
        jump_height: float = 1.2,
        drop_height: float = 3.0,
        cell_size: float = 0.2,
        min_area: float = 0.5,
    ) -> None: ...
    @property
    def file(self) -> str: ...
    @property
    def agent_radius(self) -> float: ...
    @property
    def agent_height(self) -> float: ...
    @property
    def max_climb(self) -> float: ...
    @property
    def max_slope(self) -> float: ...
    @property
    def jump_distance(self) -> float: ...
    @property
    def drop_height(self) -> float: ...
    @property
    def cell_size(self) -> float: ...

class NavLink:
    """A hand-placed shortcut for nav agents to the entity named ``to``."""

    def __init__(self, to: str, two_way: bool = True) -> None: ...
    @property
    def to(self) -> str: ...
    @property
    def two_way(self) -> bool: ...

class AnimationRef:
    """A running entity's animation (``view.animation``)."""

    def play(
        self,
        clip: str,
        loop: bool = True,
        fade: float = 0.0,
        speed: Optional[float] = None,
        restart: bool = False,
    ) -> None: ...
    def stop(self, fade: float = 0.0) -> None: ...
    def length(self, clip: Optional[str] = None) -> float: ...
    @property
    def clip(self) -> Optional[str]: ...
    @property
    def time(self) -> float: ...
    @time.setter
    def time(self, value: float) -> None: ...
    @property
    def duration(self) -> float: ...
    @property
    def playing(self) -> bool: ...
    @property
    def speed(self) -> float: ...
    @speed.setter
    def speed(self, value: float) -> None: ...
    @property
    def looping(self) -> bool: ...
    @property
    def clips(self) -> List[str]: ...
    @property
    def springs(self) -> bool: ...
    def reset_springs(self) -> None: ...
    @property
    def root_motion(self) -> bool: ...
    @root_motion.setter
    def root_motion(self, on: bool) -> None: ...
    @property
    def recent_events(self) -> List[tuple[int, str, str]]: ...
    # Animation graphs (see the Animation graphs manual).
    @property
    def graph(self) -> Optional[str]: ...
    @graph.setter
    def graph(self, path: Optional[str]) -> None: ...
    def set(self, name: str, value: float | int | bool) -> None: ...
    def get(self, name: str) -> float | int | bool: ...
    def trigger(self, name: str) -> None: ...
    def reset_trigger(self, name: str) -> None: ...
    @property
    def parameters(self) -> Dict[str, float | int | bool]: ...
    @property
    def state(self) -> Optional[str]: ...
    @property
    def state_time(self) -> float: ...
    @property
    def in_transition(self) -> bool: ...
    @property
    def layers(self) -> List[str]: ...
    def layer_state(self, layer: str) -> str: ...
    def layer_weight(self, layer: str) -> float: ...
    def set_layer_weight(self, layer: str, weight: float) -> None: ...
    def play_state(
        self, state: str, layer: Optional[str] = None, fade: float = 0.0
    ) -> None: ...
    # Inverse kinematics (see the Attachments and IK manual).
    def look_at(
        self,
        target: Optional[str | EntityView | tuple[float, float, float]] = None,
        weight: float = 1.0,
    ) -> None: ...
    def reach(
        self,
        bone: str,
        target: Optional[str | EntityView | tuple[float, float, float]] = None,
        weight: float = 1.0,
    ) -> None: ...
    @property
    def foot_ik(self) -> bool: ...
    @foot_ik.setter
    def foot_ik(self, on: bool) -> None: ...
    @property
    def looking(self) -> bool: ...
    @property
    def reaching(self) -> List[str]: ...

class Audio:
    """Sound playback for the current frame (ctx.audio)."""

    def play(
        self,
        path: str,
        volume: float = 1.0,
        loop_: bool = False,
        playback_rate: float = 1.0,
        panning: float = 0.0,
    ) -> int: ...
    def play_at(
        self,
        path: str,
        volume: float = 1.0,
        pitch: float = 1.0,
        position: Optional[tuple[float, float, float]] = None,
    ) -> None: ...
    def play_source(self, entity: int | EntityView) -> None: ...
    def stop_source(self, entity: int | EntityView) -> None: ...
    def source_playing(self, entity: int | EntityView) -> bool: ...
    def stop(self, id: int, fade_out: float = 0.0) -> None: ...
    def stop_all(self, fade_out: float = 0.0) -> None: ...
    def pause(self, id: int, fade: float = 0.0) -> None: ...
    def resume(self, id: int, fade: float = 0.0) -> None: ...
    def is_playing(self, id: int) -> bool: ...
    def position(self, id: int) -> Optional[float]: ...
    def seek_to(self, id: int, position: float) -> None: ...
    def set_volume(self, id: int, volume: float, fade: float = 0.0) -> None: ...
    def set_playback_rate(self, id: int, rate: float, fade: float = 0.0) -> None: ...
    def set_panning(self, id: int, panning: float, fade: float = 0.0) -> None: ...
    def set_master_volume(self, volume: float, fade: float = 0.0) -> None: ...
    def sound_count(self) -> int: ...
    def set_low_pass(self, cutoff_hz: Optional[float] = None, fade: float = 0.0) -> None:
        """Muffles every sound (low-pass at ``cutoff_hz``) or lifts it (None)."""
        ...
    @property
    def low_pass(self) -> Optional[float]:
        """The low-pass cutoff (Hz) while sound is muffled, else None."""
        ...
    @property
    def underwater(self) -> bool:
        """True while the camera is under water (sound muffled)."""
        ...

class Screen:
    """Window size, HUD drawing and cursor lock (ctx.screen)."""

    @property
    def size(self) -> tuple[int, int]: ...
    @property
    def center(self) -> tuple[float, float]: ...
    @property
    def cursor_locked(self) -> bool: ...
    def lock_cursor(self, locked: bool = True) -> None: ...
    @property
    def graphics(self) -> str: ...
    def set_graphics(self, quality: str) -> None: ...
    def image(
        self,
        path: str,
        x: float,
        y: float,
        size: Optional[tuple[float, float]] = None,
        color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0),
        rotation: float = 0.0,
        scale: float = 1.0,
        region: Optional[tuple[float, float, float, float]] = None,
        fit: Optional[str] = None,
        slice: Optional[tuple[float, float, float, float]] = None,
        clip: Optional[tuple[float, float, float, float]] = None,
        turn: Optional[tuple[float, float, float]] = None,
    ) -> None: ...
    def rect(
        self,
        x: float,
        y: float,
        width: float,
        height: float,
        color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0),
        clip: Optional[tuple[float, float, float, float]] = None,
        turn: Optional[tuple[float, float, float]] = None,
    ) -> None: ...
    def quads(
        self,
        x: float,
        y: float,
        points: list[float],
        color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0),
        clip: Optional[tuple[float, float, float, float]] = None,
        turn: Optional[tuple[float, float, float]] = None,
    ) -> None: ...
    def text(
        self,
        text: str,
        x: float,
        y: float,
        size: float = 24.0,
        color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0),
        align: str = "left",
        shadow: Optional[tuple[float, float, float, float]] = None,
        outline: Optional[tuple[float, float, float, float]] = None,
        font: Optional[str] = None,
        fallback: Optional[str] = None,
        clip: Optional[tuple[float, float, float, float]] = None,
        turn: Optional[tuple[float, float, float]] = None,
    ) -> None: ...
    def measure_text(
        self, text: str, size: float = 24.0, font: Optional[str] = None
    ) -> tuple[float, float]: ...

class PhysicsSnapshot:
    """A saved physics world (``ctx.physics.snapshot()``); give it to
    ``ctx.physics.restore`` to rewind."""

    @property
    def step(self) -> Optional[int]:
        """The physics step it holds (None until the end of the frame that
        took it)."""
        ...

class Physics:
    """3D physics queries for the current frame (ctx.physics)."""

    @property
    def step(self) -> int:
        """The physics step number (a restore rewinds it)."""
        ...
    def hash(self) -> str:
        """Both worlds' fingerprint as the frame starts (16 hex digits)."""
        ...
    def snapshot(self) -> PhysicsSnapshot:
        """Saves both worlds where this frame's physics changes land."""
        ...
    def restore(self, snapshot: PhysicsSnapshot) -> None:
        """Rewinds both worlds to ``snapshot`` where this frame's physics
        changes land (they then apply on top)."""
        ...

    @property
    def nav_ready(self) -> bool: ...
    def nav_path(
        self,
        start: tuple[float, float, float],
        end: tuple[float, float, float],
        partial: bool = False,
    ) -> Optional[list[tuple[float, float, float, bool]]]: ...
    def nav_nearest(
        self, point: tuple[float, float, float], max_distance: float = 5.0
    ) -> Optional[tuple[float, float, float]]: ...

    def raycast(
        self,
        origin: tuple[float, float, float],
        direction: tuple[float, float, float],
        max_distance: float = 1000.0,
        exclude: Optional[int | EntityView] = None,
        layers: Optional[list[str]] = None,
        at: Optional[int] = None,
    ) -> Optional[tuple[int, tuple[float, float, float], tuple[float, float, float], float]]: ...
    def cast_ray(
        self,
        origin: tuple[float, float, float],
        direction: tuple[float, float, float],
        max_distance: float = 1000.0,
        exclude: Optional[int | EntityView] = None,
        layers: Optional[list[str]] = None,
    ) -> int: ...
    def ray_result(
        self, key: int
    ) -> Optional[tuple[int, tuple[float, float, float], tuple[float, float, float], float]]: ...
    def cast_shape(
        self,
        shape: str,
        size: Sequence[float],
        origin: Tuple[float, float, float],
        direction: Tuple[float, float, float],
        max_distance: float = 1000.0,
        exclude: Optional[Entity] = None,
        layers: Optional[List[str]] = None,
        rotation: Tuple[float, float, float] = (0.0, 0.0, 0.0),
    ) -> Optional[Tuple[int, Tuple[float, float, float], Tuple[float, float, float], float]]:
        """Sweeps ``"sphere"`` ([r]), ``"box"`` (half sizes [x, y, z], XYZ
        Euler ``rotation``), ``"circle"`` ([r]) or ``"box2d"`` ([x, y],
        ``rotation``'s Z): ``(entity id, point, normal, distance)`` or None."""
        ...
    def overlap(
        self,
        shape: str,
        size: Sequence[float],
        center: Tuple[float, float, float],
        exclude: Optional[Entity] = None,
        layers: Optional[List[str]] = None,
        rotation: Tuple[float, float, float] = (0.0, 0.0, 0.0),
    ) -> List[int]:
        """Entity ids whose colliders overlap the shape, nearest first."""
        ...
    def point(
        self,
        point: Tuple[float, float, float],
        exclude: Optional[Entity] = None,
        layers: Optional[List[str]] = None,
    ) -> List[int]:
        """Entity ids whose colliders contain the point (3D, then 2D)."""
        ...
    debug: bool
    """Show Colliders: draw every collider over the frame."""
    def water_height(self, x: float, z: float) -> Optional[float]:
        """The water surface height at world (x, z), waves included, or None."""
        ...
    def splash(self, position: tuple[float, float, float], strength: float = 1.0) -> None:
        """A splash in the water at ``position`` (rings and foam), from the
        next physics step. ``strength`` 1 is about a crate dropped from a
        couple of metres (0 to 10)."""
        ...
    def apply_impulse(
        self, entity: int | EntityView, impulse: tuple[float, float, float]
    ) -> None: ...
    def apply_force(
        self, entity: int | EntityView, force: tuple[float, float, float]
    ) -> None: ...
    def velocity(self, entity: int | EntityView) -> tuple[float, float, float]: ...
    def set_velocity(
        self, entity: int | EntityView, velocity: tuple[float, float, float]
    ) -> None: ...
    def grounded(self, entity: int | EntityView) -> bool: ...
    def zone_force(self, entity: int | EntityView) -> tuple[float, float, float]:
        """The push (m/s²) Force Zones give a character now."""
    def launch(self, entity: int | EntityView) -> Optional[tuple[float, float, float]]:
        """A jump pad's take-off velocity for a character this frame, or None."""
    def ground(self, entity: int | EntityView) -> Optional[int]:
        """The id of what a character stands on, or None."""
    def gravity(self) -> tuple[float, float, float]: ...
    def set_gravity(self, gravity: tuple[float, float, float]) -> None: ...
    def body_count(self) -> int: ...

class Physics2D:
    """2D physics queries for the current frame (ctx.physics2d)."""

    def apply_impulse(self, entity: int | EntityView, impulse: tuple[float, float]) -> None: ...
    def grounded(self, entity: int | EntityView) -> bool: ...
    def zone_force(self, entity: int | EntityView) -> tuple[float, float, float]:
        """The push (m/s²) Force Zones give a character now."""
    def launch(self, entity: int | EntityView) -> Optional[tuple[float, float, float]]:
        """A jump pad's take-off velocity for a character this frame, or None."""
    def ground(self, entity: int | EntityView) -> Optional[int]:
        """The id of what a character stands on, or None."""
    def body_count(self) -> int: ...

class RigidBody:
    """A physics rigid body component."""

    def __init__(
        self,
        body_type: str = "dynamic",
        *,
        gravity_scale: float = 1.0,
        linear_damping: float = 0.0,
        angular_damping: float = 0.0,
        enabled: bool = True,
        lock_position: Union[str, tuple[bool, bool, bool], None] = None,
        lock_rotation: Union[str, tuple[bool, bool, bool], None] = None,
        fast: bool = False,
        max_speed: float = 0.0,
    ) -> None:
        """``lock_position`` / ``lock_rotation``: axes it can't move along
        or turn around (``"z"``, ``"xyz"`` or three booleans; in 2D only
        X and Y moves and Z turns count). ``fast``: continuous collision,
        so quick things don't pass through thin or moving things.
        ``max_speed``: the most units per second it moves (0: no limit)."""
    @classmethod
    def dynamic(cls) -> RigidBody: ...
    @classmethod
    def fixed(cls) -> RigidBody: ...
    @classmethod
    def kinematic_velocity(cls) -> RigidBody: ...
    @classmethod
    def kinematic_position(cls) -> RigidBody: ...
    @property
    def body_type(self) -> str: ...
    @property
    def lock_position(self) -> str: ...
    @property
    def lock_rotation(self) -> str: ...
    @property
    def fast(self) -> bool: ...
    @property
    def max_speed(self) -> float: ...
    @property
    def gravity_scale(self) -> float: ...

class Collider3D:
    """A 3D physics collider component. Its sizes and offset are in the
    entity's own units: it scales with the entity, like its mesh."""

    @classmethod
    def ball(cls, radius: float) -> Collider3D: ...
    @classmethod
    def cuboid(cls, x: float, y: float, z: float) -> Collider3D: ...
    @classmethod
    def capsule(cls, half_height: float, radius: float) -> Collider3D: ...
    @classmethod
    def mesh(cls, model: Union[str, os.PathLike[str]]) -> Collider3D:
        """A model's exact triangles, at the entity's scale (static scenery;
        a dynamic body plays it as its convex hull). An empty path: the
        entity's own mesh."""
    @classmethod
    def convex_hull(cls, model: Union[str, os.PathLike[str]]) -> Collider3D:
        """The convex hull of a model's vertices, at the entity's scale."""
    def sensor(self, sensor: bool) -> Collider3D: ...
    def density(self, density: float) -> Collider3D: ...
    def friction(self, friction: float) -> Collider3D: ...
    def restitution(self, restitution: float) -> Collider3D: ...
    def offset(self, x: float, y: float, z: float) -> Collider3D: ...
    def layer(self, name: str) -> Collider3D:
        """Put it on a collision layer from ``PhysicsSettings(layers=...)``
        (``""`` or ``"Default"`` for the default one)."""
    def collides_with(self, layers: Optional[list[str]]) -> Collider3D:
        """Only collide with these layers (and only those whose layer lets
        them); ``None`` goes back to whatever its layer collides with."""
    def surface_speed(self, speed: tuple[float, float, float]) -> Collider3D:
        """Carry what touches it along at ``speed`` m/s (its own axes): a conveyor."""
    @property
    def conveyor_speed(self) -> tuple[float, float, float]:
        """The surface speed (zero: none)."""
    def one_way(self, direction: Optional[tuple[float, float, float]] = (0.0, 1.0, 0.0)) -> Collider3D:
        """One-way: things pass through moving along ``direction`` and land
        on that side (a platform you jump up through). Turns with the
        entity; ``None`` makes it solid again."""
    @property
    def one_way_direction(self) -> Optional[list[float]]: ...

class Collider2D:
    """A 2D physics collider component. Its sizes and offset are in the
    entity's own units: it scales with the entity, like its mesh."""

    @classmethod
    def ball(cls, radius: float) -> Collider2D: ...
    @classmethod
    def cuboid(cls, x: float, y: float) -> Collider2D: ...
    @classmethod
    def capsule(cls, half_height: float, radius: float) -> Collider2D: ...
    @classmethod
    def polygon(cls, points: list[tuple[float, float]]) -> Collider2D:
        """A solid polygon through ``points`` (at least 3, at most 256);
        concave outlines are split into convex parts. ``ValueError`` for
        too few points or points on one line."""
    @classmethod
    def segment(cls, a: tuple[float, float], b: tuple[float, float]) -> Collider2D:
        """A thin line from ``a`` to ``b`` (ground, slopes, walls)."""
    @classmethod
    def polyline(cls, points: list[tuple[float, float]], closed: bool = False) -> Collider2D:
        """Thin lines through ``points`` (at least 2), joined back to the
        first when ``closed``. Hollow: for things that don't fall."""
    @classmethod
    def outline(
        cls,
        image: str,
        size: tuple[float, float] = (1.0, 1.0),
        *,
        columns: int = 1,
        rows: int = 1,
        frame: int = 0,
        flip_x: bool = False,
        flip_y: bool = False,
        alpha: float = 0.5,
        tolerance: float = 1.0,
    ) -> Collider2D:
        """A polygon traced round ``image``'s opaque pixels, sized and
        centred like a sprite of ``size``. ``OSError`` for a missing image,
        ``ValueError`` for a frame with no opaque pixels."""
    @property
    def shape(self) -> str:
        """``"Box"``, ``"Circle"``, ``"Capsule"``, ``"Polygon"``,
        ``"Segment"`` or ``"Polyline"``."""
    @property
    def points(self) -> Optional[list[tuple[float, float]]]: ...
    @property
    def closed(self) -> bool: ...
    def sensor(self, sensor: bool) -> Collider2D: ...
    def density(self, density: float) -> Collider2D: ...
    def friction(self, friction: float) -> Collider2D: ...
    def restitution(self, restitution: float) -> Collider2D: ...
    def offset(self, x: float, y: float) -> Collider2D: ...
    def layer(self, name: str) -> Collider2D:
        """Put it on a collision layer from ``PhysicsSettings(layers=...)``
        (``""`` or ``"Default"`` for the default one)."""
    def collides_with(self, layers: Optional[list[str]]) -> Collider2D:
        """Only collide with these layers (and only those whose layer lets
        them); ``None`` goes back to whatever its layer collides with."""
    def surface_speed(self, speed: tuple[float, float]) -> Collider2D:
        """Carry what touches it along at ``speed`` m/s (its own axes): a conveyor."""
    @property
    def conveyor_speed(self) -> tuple[float, float]:
        """The surface speed (zero: none)."""
    def one_way(self, direction: Optional[tuple[float, float]] = (0.0, 1.0)) -> Collider2D:
        """One-way: things pass through moving along ``direction`` and land
        on that side (a platform you jump up through). Turns with the
        entity; ``None`` makes it solid again."""
    @property
    def one_way_direction(self) -> Optional[list[float]]: ...

class CharacterController:
    """A kinematic character controller component."""

    def __init__(
        self,
        *,
        mode: str = "normal",
        max_slope_climb_angle: float = 0.7853982,
        min_slope_slide_angle: float = 0.5235988,
        autostep: Optional[float] = None,
        snap_to_ground: Optional[float] = None,
        offset: float = 0.05,
        slide: bool = True,
    ) -> None: ...

class CharacterVelocity:
    """Velocity component for a character controller."""

    def __init__(self, velocity: tuple[float, float, float] = (0.0, 0.0, 0.0)) -> None: ...
    @property
    def velocity(self) -> tuple[float, float, float]: ...
    @velocity.setter
    def velocity(self, value: tuple[float, float, float]) -> None: ...

class JointMotor:
    """Drives a hinge or slider: ``JointMotor(2.0)`` turns at 2 rad/s,
    ``JointMotor(target=1.2)`` pulls to 1.2 rad and holds it."""

    def __init__(
        self,
        speed: float = 0.0,
        *,
        target: Optional[float] = None,
        stiffness: float = 400.0,
        damping: float = 80.0,
        max_force: float = 0.0,
    ) -> None: ...
    @property
    def speed(self) -> float: ...
    @property
    def target(self) -> Optional[float]: ...
    @property
    def stiffness(self) -> float: ...
    @property
    def damping(self) -> float: ...
    @property
    def max_force(self) -> float: ...

class CharacterMotor:
    """Walks and jumps the character on the same entity (it needs a
    ``CharacterController``) as a player character moves, every physics
    step. Scripts say ``entity.motor.move(x, z)`` and ``entity.motor.jump()``.

    ``CharacterMotor()`` has the ``3d`` template's feel and
    ``CharacterMotor.platformer()`` the ``2d`` one's; any setting can be
    given by name (``CharacterMotor(speed=8.0)``)."""

    def __init__(
        self,
        *,
        speed: float = 5.0,
        acceleration: float = 40.0,
        deceleration: float = 60.0,
        air_control: float = 0.4,
        turn_speed: float = 14.0,
        jump_speed: float = 7.0,
        gravity: float = 20.0,
        max_fall_speed: float = 50.0,
        coyote_time: float = 0.1,
        jump_buffer: float = 0.12,
    ) -> None: ...
    @classmethod
    def platformer(cls, **settings: float) -> CharacterMotor: ...
    @property
    def speed(self) -> float: ...
    @property
    def acceleration(self) -> float: ...
    @property
    def deceleration(self) -> float: ...
    @property
    def air_control(self) -> float: ...
    @property
    def turn_speed(self) -> float: ...
    @property
    def jump_speed(self) -> float: ...
    @property
    def gravity(self) -> float: ...
    @property
    def max_fall_speed(self) -> float: ...
    @property
    def coyote_time(self) -> float: ...
    @property
    def jump_buffer(self) -> float: ...

class ForceZone:
    """Pushes what's inside the sensor collider on the same entity.

    ``ForceZone.directional((1, 0, 0), 6)`` is wind; ``ForceZone.radial(-8)``
    pushes away from the centre; ``ForceZone.impulse((0, 1, 0), 12)`` is a
    jump pad. Physics bodies are pushed whatever they weigh; characters
    read ``entity.zone_force`` and ``entity.launched``."""

    @classmethod
    def directional(
        cls,
        direction: tuple[float, ...] = (0.0, 1.0, 0.0),
        strength: float = 10.0,
        *,
        falloff: str = "none",
        enabled: bool = True,
    ) -> ForceZone: ...
    @classmethod
    def radial(
        cls, strength: float = 10.0, *, falloff: str = "none", enabled: bool = True
    ) -> ForceZone: ...
    @classmethod
    def impulse(
        cls,
        direction: tuple[float, ...] = (0.0, 1.0, 0.0),
        strength: float = 10.0,
        *,
        falloff: str = "none",
        enabled: bool = True,
    ) -> ForceZone: ...
    @property
    def kind(self) -> str: ...
    @property
    def direction(self) -> tuple[float, float, float]: ...
    @property
    def strength(self) -> float: ...
    @property
    def falloff(self) -> str: ...
    @property
    def enabled(self) -> bool: ...

class Projectile:
    """Makes a prefab's entity a shot the engine flies: a bullet, arrow,
    thrown rock or ball. Not a rigid body: each physics step it sweeps
    along its path (it can't pass through thin walls), turned by
    ``gravity`` (1 = the scene's), slowed by ``drag``, steered by
    ``homing`` (towards the middle of its target's collider), and ends after ``lifetime`` seconds or ``range`` metres.
    ``on_contact`` is ``"vanish"``, ``"stop"``, ``"stick"`` or
    ``"bounce"`` (up to ``bounces`` times, keeping ``restitution`` of its
    speed). Fire it with ``ctx.projectiles.fire``."""

    def __init__(
        self,
        speed: float = 20.0,
        *,
        radius: float = 0.05,
        gravity: float = 0.0,
        drag: float = 0.0,
        lifetime: float = 5.0,
        range: float = 0.0,
        homing: float = 0.0,
        on_contact: str = "vanish",
        bounces: int = 3,
        restitution: float = 0.6,
        align: bool = True,
        push: float = 0.0,
        name: str = "",
        layer: str = "",
        collides_with: Optional[list[str]] = None,
        sensors: bool = False,
    ) -> None: ...
    @property
    def speed(self) -> float: ...
    @property
    def radius(self) -> float: ...
    @property
    def gravity(self) -> float: ...
    @property
    def drag(self) -> float: ...
    @property
    def lifetime(self) -> float: ...
    @property
    def range(self) -> float: ...
    @property
    def homing(self) -> float: ...
    @property
    def on_contact(self) -> str: ...
    @property
    def bounces(self) -> int: ...
    @property
    def restitution(self) -> float: ...
    @property
    def align(self) -> bool: ...
    @property
    def push(self) -> float: ...
    @property
    def name(self) -> str: ...
    @property
    def layer(self) -> str: ...
    @property
    def collides_with(self) -> Optional[list[str]]: ...
    @property
    def sensors(self) -> bool: ...

class ProjectileHit:
    """What a shot struck (entity ids; see ``ctx.projectiles.hits``)."""

    projectile: int
    owner: Optional[int]
    other: int
    point: tuple[float, float, float]
    normal: tuple[float, float, float]
    direction: tuple[float, float, float]
    velocity: tuple[float, float, float]
    name: str
    seq: int
    outcome: str
    """``"flying"`` (it bounced), ``"resting"``, ``"stuck"`` or ``"parked"``."""

class FrameProjectiles:
    """``ctx.projectiles``: fires, steers and ends shots (applied after the
    callback) and lists what they struck."""

    def fire(
        self,
        prefab: str,
        position: tuple[float, ...],
        velocity: Optional[tuple[float, ...]] = None,
        direction: Optional[tuple[float, ...]] = None,
        owner: Any = None,
        target: Any = None,
        rotation: Optional[tuple[float, ...]] = None,
    ) -> None:
        """Fires a shot of ``prefab`` (whose first entity has a
        :class:`Projectile`) from ``position``: at ``velocity``, else
        along ``direction`` at its speed, else the prefab's facing."""
    def clear(self, prefab: Optional[str] = None) -> None: ...
    def steer(
        self,
        shot: Any,
        velocity: Optional[tuple[float, ...]] = None,
        target: Any = None,
        vanish: bool = False,
        *,
        stop_homing: bool = False,
    ) -> None: ...
    def count(self, prefab: Optional[str] = None) -> int: ...
    @property
    def counts(self) -> dict[str, int]: ...
    @property
    def hits(self) -> list[ProjectileHit]: ...

class HitVolume:
    """A shape that reports what it touches while it's active: a fist
    mid-punch, a kick, a stomp, a hazard switched on. Not a collider.

    Each physics step while active it sweeps from its last pose to its new
    one and reports each entity it touches once per activation to
    ``on_hit(entity, ctx, hit)``. ``on_event``/``off_event`` (animation
    events), keyframe clips (``hit_volume.active``) and scripts switch it;
    ``layer`` and ``collides_with`` pick what it can touch."""

    @classmethod
    def sphere(
        cls,
        radius: float = 0.3,
        *,
        name: str = "",
        offset: Optional[tuple[float, ...]] = None,
        active: bool = False,
        on_event: str = "",
        off_event: str = "",
        layer: str = "",
        collides_with: Optional[list[str]] = None,
        sensors: bool = False,
    ) -> HitVolume: ...
    @classmethod
    def box(
        cls,
        size: tuple[float, ...] = (1.0, 1.0, 1.0),
        *,
        name: str = "",
        offset: Optional[tuple[float, ...]] = None,
        active: bool = False,
        on_event: str = "",
        off_event: str = "",
        layer: str = "",
        collides_with: Optional[list[str]] = None,
        sensors: bool = False,
    ) -> HitVolume: ...
    @classmethod
    def capsule(
        cls,
        half_height: float = 0.5,
        radius: float = 0.1,
        *,
        name: str = "",
        offset: Optional[tuple[float, ...]] = None,
        active: bool = False,
        on_event: str = "",
        off_event: str = "",
        layer: str = "",
        collides_with: Optional[list[str]] = None,
        sensors: bool = False,
    ) -> HitVolume: ...
    @property
    def shape(self) -> str: ...
    @property
    def size(self) -> list[float]: ...
    @property
    def name(self) -> str: ...
    @property
    def offset(self) -> tuple[float, float, float]: ...
    @property
    def active(self) -> bool: ...
    @property
    def on_event(self) -> str: ...
    @property
    def off_event(self) -> str: ...
    @property
    def layer(self) -> str: ...
    @property
    def collides_with(self) -> Optional[list[str]]: ...
    @property
    def sensors(self) -> bool: ...

class Wheel:
    """One wheel of a 3D ``Vehicle``: where its suspension hangs from (the
    chassis' own axes, forward is -Z), radius, spring, grip, whether it
    steers or is driven, and the ``node`` it turns (a node of the chassis'
    model, or the name of an entity attached to the chassis)."""

    def __init__(
        self,
        position: tuple[float, float, float] = (0.0, 0.0, 0.0),
        radius: float = 0.35,
        *,
        suspension: float = 0.3,
        travel: float = 0.2,
        stiffness: float = 40.0,
        damping: float = 4.0,
        grip: float = 2.0,
        steers: bool = False,
        drives: bool = True,
        node: str = "",
    ) -> None: ...
    @property
    def position(self) -> tuple[float, float, float]: ...
    @property
    def radius(self) -> float: ...
    @property
    def suspension(self) -> float: ...
    @property
    def travel(self) -> float: ...
    @property
    def stiffness(self) -> float: ...
    @property
    def damping(self) -> float: ...
    @property
    def grip(self) -> float: ...
    @property
    def steers(self) -> bool: ...
    @property
    def drives(self) -> bool: ...
    @property
    def node(self) -> str: ...

class Vehicle:
    """Drives the entity's dynamic body like a car: on its ``wheels`` in 3D
    (suspension, grip, engine, brakes, steering), as a top-down car in 2D.
    Scripts drive it with ``entity.vehicle.throttle`` / ``steer`` /
    ``brake``; with ``controls`` on, the default keys and gamepad do until
    then."""

    def __init__(
        self,
        wheels: list[Wheel] = ...,
        *,
        acceleration: float = 12.0,
        braking: float = 25.0,
        top_speed: float = 20.0,
        reverse_speed: float = 6.0,
        steer_angle: float = 30.0,
        grip: float = 30.0,
        wheelbase: float = 2.0,
        controls: bool = True,
    ) -> None: ...
    @classmethod
    def four_wheels(
        cls,
        track: float = 1.6,
        length: float = 2.6,
        drop: float = 0.3,
        radius: float = 0.35,
        **settings: Any,
    ) -> Vehicle: ...
    @property
    def wheels(self) -> list[Wheel]: ...
    @property
    def acceleration(self) -> float: ...
    @property
    def braking(self) -> float: ...
    @property
    def top_speed(self) -> float: ...
    @property
    def reverse_speed(self) -> float: ...
    @property
    def steer_angle(self) -> float: ...
    @property
    def grip(self) -> float: ...
    @property
    def wheelbase(self) -> float: ...
    @property
    def controls(self) -> bool: ...

class Joint:
    """Holds this entity's body to another entity's (``connected``, by
    name) or to the world.

    ``Joint.hinge(axis=(0, 1, 0), connected="Frame", anchor=(-0.5, 0, 0),
    limits=(0, 1.6))`` makes a door; ``Joint.ball(connected="Link 3",
    anchor=(-0.25, 0, 0))`` a chain link; ``Joint.rope(3.0)`` hangs from
    the world."""

    def __init__(
        self,
        kind: str = "hinge",
        *,
        connected: Optional[str] = None,
        anchor: tuple[float, float, float] = (0.0, 0.0, 0.0),
        connected_anchor: Optional[tuple[float, float, float]] = None,
        axis: tuple[float, float, float] = (0.0, 1.0, 0.0),
        limits: Optional[tuple[float, float]] = None,
        length: float = 0.0,
        stiffness: float = 30.0,
        damping: float = 2.0,
        motor: Union[JointMotor, float, None] = None,
        collide_connected: bool = False,
        break_force: float = 0.0,
        enabled: bool = True,
    ) -> None: ...
    @classmethod
    def hinge(cls, axis: tuple[float, float, float] = (0.0, 1.0, 0.0), **options: Any) -> Joint:
        """Turns around ``axis`` like a door or a wheel."""
    @classmethod
    def ball(cls, **options: Any) -> Joint:
        """Swivels freely around a point, like a chain link."""
    @classmethod
    def slider(cls, axis: tuple[float, float, float] = (1.0, 0.0, 0.0), **options: Any) -> Joint:
        """Slides along ``axis`` without turning, like a drawer."""
    @classmethod
    def fixed(cls, **options: Any) -> Joint:
        """Welds the two bodies together where they are."""
    @classmethod
    def rope(cls, length: float = 0.0, **options: Any) -> Joint:
        """At most ``length`` apart (0 = as far as they start); slack closer."""
    @classmethod
    def spring(
        cls, length: float = 0.0, stiffness: float = 30.0, damping: float = 2.0, **options: Any
    ) -> Joint:
        """Pulls towards ``length`` apart, bouncing."""
    def replace(self, **options: Any) -> Joint:
        """A copy with some options changed."""
    @property
    def kind(self) -> str: ...
    @property
    def connected(self) -> Optional[str]: ...
    @property
    def anchor(self) -> tuple[float, float, float]: ...
    @property
    def connected_anchor(self) -> Optional[tuple[float, float, float]]: ...
    @property
    def axis(self) -> tuple[float, float, float]: ...
    @property
    def limits(self) -> Optional[tuple[float, float]]: ...
    @property
    def length(self) -> float: ...
    @property
    def stiffness(self) -> float: ...
    @property
    def damping(self) -> float: ...
    @property
    def motor(self) -> Optional[JointMotor]: ...
    @property
    def collide_connected(self) -> bool: ...
    @property
    def break_force(self) -> float: ...
    @property
    def enabled(self) -> bool: ...

class JointRef:
    """A running entity's joint (``view.joint``). Setting a field changes
    the joint after the update returns."""

    @property
    def kind(self) -> str: ...
    @property
    def component(self) -> Joint: ...
    @property
    def connected(self) -> Optional[str]: ...
    @connected.setter
    def connected(self, name: Optional[str]) -> None: ...
    @property
    def value(self) -> float:
        """Hinge angle (radians), slider position (metres) or anchor distance."""
    @property
    def angle(self) -> float: ...
    @property
    def attached(self) -> bool: ...
    @property
    def broken(self) -> bool: ...
    @property
    def force(self) -> float:
        """The force it held with last step, in newtons."""
    @property
    def enabled(self) -> bool: ...
    @enabled.setter
    def enabled(self, on: bool) -> None: ...
    @property
    def motor_speed(self) -> Optional[float]: ...
    @motor_speed.setter
    def motor_speed(self, speed: Optional[float]) -> None: ...
    @property
    def motor_target(self) -> Optional[float]: ...
    @motor_target.setter
    def motor_target(self, target: Optional[float]) -> None: ...
    @property
    def limits(self) -> Optional[tuple[float, float]]: ...
    @limits.setter
    def limits(self, limits: Optional[tuple[float, float]]) -> None: ...
    @property
    def break_force(self) -> float: ...
    @break_force.setter
    def break_force(self, newtons: float) -> None: ...

class Game:
    """The application: owns the engine, the loaded scene, and the main loop."""

    def __init__(
        self,
        title: str = "AUTOMATA",
        resolution: tuple[int, int] = (1280, 720),
        headless: bool = False,
        resizable: bool = True,
        vsync: bool = True,
        log_filter: Optional[str] = None,
        target_fps: Optional[int] = None,
        clear_color: Optional[tuple[float, float, float, float]] = None,
        graphics: Optional[str] = None,
        fixed_delta: Optional[float] = None,
    ) -> None: ...
    @property
    def state(self) -> str: ...
    def headless_script(
        self,
        input: Optional[list[tuple[int, str, str, float, float]]] = None,
        screenshots: Optional[list[tuple[int, str]]] = None,
        size: tuple[int, int] = (1280, 720),
    ) -> None:
        """Scripts a headless run, before `run`: `input` is `(frame, kind,
        what, x, y)` events (frame 1 is the first; kind "down", "up" or
        "move"; `what` a key like "w" or a button like "mouse_left"; `x, y`
        the cursor for "move"); `screenshots` are `(frame, path)` PNGs drawn
        `size` pixels big on an offscreen GPU. See `captures`."""
        ...
    @property
    def captures(self) -> list[tuple[int, str, Optional[str]]]:
        """How `headless_script`'s screenshots went after `run`: `(frame,
        path, error)`, `error` None when saved (else why: no GPU, say)."""
        ...
    def load_scene(self, scene: Scene) -> None: ...
    def run(
        self,
        update: Callable[[FrameContext], None],
        max_frames: Optional[int] = None,
    ) -> int: ...
    def quit(self) -> None: ...
    def scene_to_ron(self) -> str:
        """Serializes the live world — as it stands now — to RON text."""
        ...
    def save_scene(self, path: str) -> None:
        """Saves the live world to `path` as a RON scene file."""
        ...

def bake_world(path: str, force: bool = False) -> dict[str, Any]:
    """Bakes far stand-ins for every cell of the world file at ``path``
    (``<x>_<z>.far.obj`` next to each cell), skipping up-to-date ones
    unless ``force``: ``{"written", "up_to_date", "problems"}``."""
    ...

def set_asset_root(path: str | None) -> None:
    """Sets the folder relative model paths resolve against."""
    ...

def check_shader(path: str) -> str | None:
    """Checks a shader (``.wgsl`` or a ``.shader.ron`` graph) by the engine's
    rules (no GPU needed): ``None`` when fine, else
    ``"file:line:col: message"`` (a graph's names the node)."""
    ...

def determinism_check(steps: int = 600) -> str:
    """Runs the built-in physics determinism scene for ``steps`` fixed steps
    and returns its fingerprint (16 hex digits): the same on every platform
    the engine runs on."""
    ...

def check_video(path: str) -> str | None:
    """Checks a video file by the engine's rules: ``None`` when it plays
    (AV1 in WebM, MKV or IVF), else what's wrong."""
    ...

def asset_root() -> str | None:
    """The folder relative model paths resolve against, or None."""
    ...
