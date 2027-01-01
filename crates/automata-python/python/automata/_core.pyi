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

ParticleShape = Literal["point", "sphere", "box", "cone"]
ParticleSprite = Literal["dot", "spark", "star", "flame", "puff"]
ParticlePreset = Literal[
    "fire", "smoke", "sparks", "dust", "splash", "magic", "motes", "embers",
    "fireworks", "starburst", "debris", "swirl", "waterfall", "spell",
]
ParticleCollision = Literal["none", "bounce", "die", "stick"]
ParticleSimulation = Literal["auto", "cpu", "gpu"]


class Transform:
    """Position, rotation, and scale of an entity, relative to its parent.

    Rotation is exposed as Euler angles in radians, applied in XYZ order.
    For parented entities the values are local; the engine computes the
    world-space transform every frame.

    Properties are mutable: `t.position = (1, 2, 0)`.
    """

    def __init__(self, position: Vec3 = (0.0, 0.0, 0.0), rotation_euler: Vec3 = (0.0, 0.0, 0.0), scale: Vec3 = (1.0, 1.0, 1.0)) -> None:
        """Creates a transform. All parameters are optional 3-tuples."""
        ...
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
    def copy(self) -> Transform:
        """A detached copy of this transform."""
        ...
    def __repr__(self) -> str: ...

class TransformRef:
    """A live handle to an entity's local transform.

    Reads see pending writes made earlier in the same frame, falling back to
    the start-of-frame value; attribute writes
    (`tref.position = (1, 0, 0)`) compose field-by-field into a pending
    transform that the engine applies right after the update callback
    returns.
    """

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
    def set(self, transform: Any) -> None:
        """Replaces the whole transform (applied after the callback returns)."""
        ...
    def copy(self) -> Transform:
        """A detached [`Transform`] copy of the current value."""
        ...
    def __repr__(self) -> str: ...

class Camera3D:
    """A perspective 3D camera. The first entity carrying one becomes the
    frame's 3D camera.
    """

    def __init__(self, position: Vec3 = (0.0, 0.0, 0.0), target: Vec3 = (0.0, 0.0, -1.0), fov: float = 60.0) -> None:
        """Creates a camera at `position` looking at `target`."""
        ...
    @property
    def position(self) -> Vec3: ...
    @property
    def target(self) -> Vec3: ...
    @property
    def fov(self) -> float: ...
    def to_screen(self, point: Any, size: Vec2 = (1280.0, 720.0)) -> Vec2 | None:
        """Where `point` (a point or an entity) shows on a screen `size`
        pixels big: `(x, y)` in pixels from the top-left, like the HUD's
        (off screen outside it), or None behind the eye.
        """
        ...
    def frame_group(self, targets: list[Any], direction: Vec3 | None = None, padding: float = 1.2, min_distance: float = 3.0, max_distance: float = 60.0, size: Vec2 = (1280.0, 720.0)) -> Camera3D:
        """The camera that keeps `targets` in frame: each a point, an entity,
        or `(point_or_entity, weight)` / `(point_or_entity, weight, radius)`
        (weight 1 and a 1 m margin otherwise). It looks at their weighted
        centre along `direction` (else its own) from just far enough back
        that all fit on a screen `size` pixels big, times `padding`,
        between the distance limits. Ease towards it with :meth:`eased`.
        """
        ...
    def pick(self, candidates: list[Any], current: int | None = None, step: str | None = None, max_distance: float | None = None, max_angle: float | None = None, size: Vec2 = (1280.0, 720.0)) -> int | None:
        """The index of the candidate (points or entities) nearest the middle
        of the screen, in front and on screen (or within `max_angle`
        degrees of the view), within `max_distance` of the eye; with
        `step="left"` / `"right"`, the next one that side of `current` (an
        index). None when nothing qualifies. Leave out what can't be seen
        (a raycast) before asking.
        """
        ...
    def eased(self, goal: Camera3D, rate: float, dt: float) -> Camera3D:
        """This camera moved part of the way to `goal` (eye, target and field
        of view), closing `1 - e^(-rate·dt)` of the gap: the same at any
        frame rate, never overshooting. `rate` 0 snaps.
        """
        ...
    def __repr__(self) -> str: ...

class Camera2D:
    """An orthographic 2D camera. The first entity carrying one becomes the
    frame's 2D camera.
    """

    def __init__(self, center: Vec2 = (0.0, 0.0), half_height: float = 100.0) -> None:
        """Creates a 2D camera centered at `center` whose vertical view spans
        `2 * half_height` world units.
        """
        ...
    @property
    def center(self) -> Vec2: ...
    @property
    def half_height(self) -> float: ...

class MeshRenderer:
    """A mesh rendered in 3D: a built-in primitive with a flat color, or a
    model file (`MeshRenderer.model("models/tree.glb")`).

    This is a plain-data visual: no GPU handles cross into Python. The
    engine's windowed loop materializes it on the first frame; in headless
    mode it is inert. The entity's `Transform` scale sizes it.
    """

    @classmethod
    def cube(cls, size: float = 1.0, color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0), *, roughness: float | None = None, metallic: float | None = None, emissive: Vec3 = (0.0, 0.0, 0.0), emissive_strength: float = 1.0, glow_light: float = 1.0, glow_shadows: bool = True, draw_distance: float = 0.0, material: str | None = None) -> MeshRenderer:
        """A cube centered on the entity, `size` units on a side before scaling.

        The keyword-only surface arguments are shared by every constructor:
        `roughness` (0 = mirror-smooth, 1 = chalky; default 0.6),
        `metallic` (0 = plastic/wood/stone, 1 = bare metal; default 0),
        `emissive` (RGB light the surface gives off),
        `emissive_strength` (its multiplier; above 1 it glows and blooms) and
        `glow_light` (how much the glow lights nearby surfaces: 1 like a
        real glowing object of that size, 0 not at all) and `glow_shadows`
        (whether objects block that light; on High and up).

        `material` names a material file (`"materials/brick.mat.ron"`,
        made in Oberon or by hand) to draw with instead of `color` and the
        surface arguments: its colour, surface and texture maps, shared with
        every entity that uses the same file. Relative paths resolve like
        model paths. Raises `FileNotFoundError` when the file is missing
        and `ValueError` when it isn't a material.

        `draw_distance` (metres; 0 = any distance) hides it, shadow included,
        when the camera is farther away, dithering it out over the last
        tenth. Model files' `_LOD1`, `_LOD2`… levels apply either way.
        """
        ...
    @classmethod
    def sphere(cls, size: float = 1.0, color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0), *, roughness: float | None = None, metallic: float | None = None, emissive: Vec3 = (0.0, 0.0, 0.0), emissive_strength: float = 1.0, glow_light: float = 1.0, glow_shadows: bool = True, draw_distance: float = 0.0, material: str | None = None) -> MeshRenderer:
        """A smooth sphere centered on the entity, `size` units across before
        scaling. Surface arguments as for `cube`.
        """
        ...
    @classmethod
    def capsule(cls, radius: float = 0.5, height: float = 2.0, color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0), *, roughness: float | None = None, metallic: float | None = None, emissive: Vec3 = (0.0, 0.0, 0.0), emissive_strength: float = 1.0, glow_light: float = 1.0, glow_shadows: bool = True, draw_distance: float = 0.0, material: str | None = None) -> MeshRenderer:
        """A standing capsule (a bean) centered on the entity: `radius` across
        its round caps and `height` tall end to end before scaling, like
        Unity's default character. A `height` under the two caps (`4 *
        radius`) is a sphere. Surface arguments as for `cube`.
        """
        ...
    @classmethod
    def quad(cls, size: float = 1.0, color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0), *, roughness: float | None = None, metallic: float | None = None, emissive: Vec3 = (0.0, 0.0, 0.0), emissive_strength: float = 1.0, glow_light: float = 1.0, glow_shadows: bool = True, draw_distance: float = 0.0, material: str | None = None) -> MeshRenderer:
        """A quad centered on the entity, facing +Z, `size` units on a side
        before scaling. Surface arguments as for `cube`.
        """
        ...
    @classmethod
    def model(cls, path: str, color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0), *, roughness: float | None = None, metallic: float | None = None, emissive: Vec3 = (0.0, 0.0, 0.0), emissive_strength: float = 1.0, glow_light: float = 1.0, glow_shadows: bool = True, draw_distance: float = 0.0, material: str | None = None) -> MeshRenderer:
        """A model file: glTF 2.0 (`.glb`, `.gltf`) or Wavefront `.obj`. Every
        part keeps its own colors and textures; `color` tints them all
        (white keeps the file's look).

        Relative paths resolve against the asset root: the open scene's
        folder (set by `Scene.load`), else the folder of the script you ran,
        else the working directory. See `set_asset_root`.

        Surface arguments as for `cube`, except that unset `roughness` and
        `metallic` keep each part's values from the file, and `emissive`
        adds to the file's own glow.

        Raises `FileNotFoundError` when the file is missing and `ValueError`
        when it isn't a readable model.
        """
        ...
    @property
    def kind(self) -> str: ...
    @property
    def color(self) -> tuple[float, float, float, float]: ...
    @property
    def roughness(self) -> float | None: ...
    @property
    def metallic(self) -> float | None: ...
    @property
    def emissive(self) -> Vec3: ...
    @property
    def emissive_strength(self) -> float: ...
    @property
    def glow_light(self) -> float: ...
    @property
    def glow_shadows(self) -> bool: ...
    @property
    def draw_distance(self) -> float: ...
    @property
    def material(self) -> str | None: ...
    @property
    def path(self) -> str | None: ...
    @property
    def bounds(self) -> tuple[Any, ...] | None: ...
    def __repr__(self) -> str: ...

class DirectionalLight:
    """The scene's directional sun: parallel light rays plus ambient fill.

    Attach it to any entity; the first entity carrying one lights the frame.
    With `shadows=True` (the default) the sun casts shadow-mapped shadows.

    ```python
    scene.add(at.Entity("sun").add(at.DirectionalLight(
    direction=(-0.4, -1.0, -0.3), color=(1.0, 0.95, 0.85), ambient=0.35)))
    ```
    """

    def __init__(self, direction: Vec3 = (-0.5, -1.0, -0.35), color: Vec3 = (1.0, 1.0, 1.0), ambient: float = 0.3, shadows: bool = True, *, shadow_distance: float = 120.0, shadow_softness: float = 1.0) -> None:
        """Creates a sun shining along `direction`. `shadow_distance` is how
        far from the camera its shadows reach (metres;
        shorter is sharper) and `shadow_softness` how soft their edges are
        (0 sharpest, 1 default, up to 8).
        """
        ...
    @property
    def direction(self) -> Vec3: ...
    @property
    def color(self) -> Vec3: ...
    @property
    def ambient(self) -> float: ...
    @property
    def shadows(self) -> bool: ...
    @property
    def shadow_distance(self) -> float: ...
    @property
    def shadow_softness(self) -> float: ...
    def __repr__(self) -> str: ...

class PointLight:
    """A light placed in the scene shining every way from its entity's
    position: a torch, a lamp, a campfire. It fades with the square of the
    distance and reaches nothing past `range` (0 picks it from the
    brightness). `intensity` 1 lights a surface 1 m away as brightly as a
    white sun overhead.

    ```python
    scene.add(at.Entity("torch").add(at.Transform(position=(0, 2, -3)))
    .add(at.PointLight(color=(1.0, 0.6, 0.3), intensity=4.0)))
    ```
    """

    def __init__(self, color: Vec3 = (1.0, 0.85, 0.65), intensity: float = 3.0, range: float = 0.0, *, radius: float = 0.05, shadows: bool = True) -> None:
        """Creates a point light. `radius` is the glowing source's size
        (bigger is softer up close); `shadows` lets objects block it (the
        nearest few shadowed lights get shadows on High and up).
        """
        ...
    @property
    def color(self) -> Vec3: ...
    @property
    def intensity(self) -> float: ...
    @property
    def range(self) -> float: ...
    @property
    def radius(self) -> float: ...
    @property
    def shadows(self) -> bool: ...
    def __repr__(self) -> str: ...

class ParticleEmitter:
    """Makes particles: fire, smoke, sparks, dust, splashes, magic, motes.

    Start from a preset and change what you like, or set fields from
    scratch (any field below, by keyword):

    ```python
    fire = at.ParticleEmitter.preset("fire")
    embers = at.ParticleEmitter.preset("sparks", rate=6.0, one_shot=False)
    mist = at.ParticleEmitter(rate=4, sprite="puff", lit=True, size=(1, 3),
    color=(1, 1, 1, 0.3), color_end=(1, 1, 1, 0))
    scene.add(at.Entity("campfire").add(at.Transform()).add(fire))
    ```

    Fields: `emitting`, `rate` (per second), `burst` (at start),
    `duration` (s, 0 = forever), `one_shot` (despawn when done),
    `max_particles`, `lifetime` (min, max s), `shape` ("point", "sphere",
    "box", "cone"), `shape_size` (radius or half extents, m), `cone_angle`
    (degrees from up), `speed` (min, max m/s), `gravity` (m/s² down;
    negative rises), `drag`, `size` (at birth, at death, m), `size_spread`,
    `color` and `color_end` (RGBA; over 1 glows), `fade_in` and `fade_out`
    (shares of life), `spin` (rad/s), `stretch` (s of travel), `blend`
    ("alpha", "additive"), `lit`, `soft` (m), `sprite` ("dot", "spark",
    "star", "flame", "puff"), `texture` (image file), `sheet` (columns,
    rows), `world_space`, `follow_camera` (fill the air around the camera:
    the emitter's box repeats through space, for dust motes or snow).

    Over a particle's life: `size_curve`, `opacity_curve` and `speed_curve`
    (lists of `(time, value)` keys, time 0..1), `gradient` (`(time, (r, g,
    b, a))` keys), `sheet_fps` (frames a second, 0 = once over its life),
    `sheet_random`. Forces: `wind` (how much the Environment's wind pushes),
    `turbulence` (m/s²) and `turbulence_scale` (m), `vortex`, `attract`.
    Collisions: `collision` ("none", "bounce", "die", "stick"), `bounce`,
    `friction`, `floor` (world Y, or None for colliders only).
    `sub_emitters`: a list of dicts with `on` ("birth", "death",
    "collision"), `effect` (a preset or `.particles` file), `count`,
    `chance`, `align`. Trails: `trail` (s), `trail_width`, `ribbon`. `mesh`
    ("cube", "sphere" or a model file). Light: `lights` (how many particles
    light their surroundings), `light_intensity`, `light_range` (m).
    Performance: `simulation` ("auto", "cpu", "gpu": big emitters run on
    the GPU where they can), `lod_distance` (m; fewer particles past it),
    `cull_distance` (m; none past it).

    ```python
    rockets = at.ParticleEmitter.preset("fireworks")
    sparks = at.ParticleEmitter.preset("sparks", collision="bounce", lights=4,
    sub_emitters=[{"on": "collision", "effect": "smoke", "chance": 0.2}])
    ```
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
    def __init__(self, **fields: Any) -> None:
        """An emitter with the given fields (the rest default: 20 white dots a
        second rising in a 25° cone).
        """
        ...
    @staticmethod
    def preset(name: str, **fields: Any) -> ParticleEmitter:
        """A built-in look (any case; see `presets()`): "fire", "smoke",
        "sparks", "dust", "splash", "magic", "motes", "embers", "fireworks",
        "starburst", "debris", "swirl", "waterfall" or "spell", with
        `fields` changed.
        """
        ...
    @staticmethod
    def load(path: str, **fields: Any) -> ParticleEmitter:
        """An effect from a `.particles` file (as the Particle editor saves
        it), with `fields` changed.
        """
        ...
    def save(self, path: str) -> None:
        """Writes the effect to a `.particles` file, for the Particle editor,
        sub-emitters and `ctx.particles.burst`.
        """
        ...
    @staticmethod
    def effect(name: str, **fields: Any) -> ParticleEmitter:
        """An effect by name: a preset (as `preset`) or a `.particles` file
        (relative to the scene's folder), with `fields` changed.
        """
        ...
    @staticmethod
    def presets() -> list[str]:
        """The built-in presets' names."""
        ...
    def replace(self, **fields: Any) -> ParticleEmitter:
        """A copy with `fields` changed."""
        ...
    def preset_name(self) -> str | None:
        """The preset this is exactly (lowercase), or None."""
        ...
    def __getattr__(self, name: str) -> Any: ...
    def __dir__(self) -> list[str]: ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class SpotLight:
    """A light placed in the scene shining in a cone along its entity's
    forward direction (local -Z, turned by the entity's rotation): a
    flashlight, a headlight, a stage light. Full strength inside
    `inner_angle` (degrees from the axis; three quarters of `outer_angle`
    unless given), faded out by `outer_angle` (at most 80).

    ```python
    scene.add(at.Entity("headlight")
    .add(at.Transform(position=(0, 0.7, 2), rotation_euler=(-0.1, 0, 0)))
    .add(at.SpotLight(intensity=20.0, outer_angle=25.0)))
    ```
    """

    def __init__(self, color: Vec3 = (1.0, 1.0, 1.0), intensity: float = 8.0, outer_angle: float = 30.0, inner_angle: float | None = None, range: float = 0.0, *, radius: float = 0.05, shadows: bool = True) -> None:
        """Creates a spotlight."""
        ...
    @property
    def color(self) -> Vec3: ...
    @property
    def intensity(self) -> float: ...
    @property
    def outer_angle(self) -> float: ...
    @property
    def inner_angle(self) -> float: ...
    @property
    def range(self) -> float: ...
    @property
    def radius(self) -> float: ...
    @property
    def shadows(self) -> bool: ...
    def __repr__(self) -> str: ...

class PostShader:
    """A post effect: your WGSL ``fn post(in: PostInput) -> vec3<f32>`` run on
    every pixel of the finished frame, under the HUD. The first entity
    carrying one draws it. ``params`` (up to eight numbers) reach the shader
    as ``in.p0`` (first four) and ``in.p1``. A shader that doesn't pass the
    checks logs why and the frame keeps its standard look; saving the file
    shows the change at once.

    ```python
    scene.add(at.Entity("look").add(at.PostShader("shaders/crt.wgsl", params=[0.3, 2.0])))
    ```
    """

    def __init__(self, shader: str, params: list[float] | None = None) -> None:
        """A post effect from a ``.wgsl`` file (relative to the scene folder)."""
        ...
    @property
    def shader(self) -> str: ...
    @property
    def params(self) -> list[float]: ...
    def __repr__(self) -> str: ...

class ShaderGraph:
    """A shader graph: nodes wired together that compile to a material shader
    or a post effect. Save it as `<name>.shader.ron` and name it where a
    `.wgsl` goes: a material file's `shader`, or a `PostShader`.

    Each method adds a node (or sets an output) and returns the graph, so
    calls chain. Node inputs are keyword arguments: a string links to
    another node by id (or parts of one: `"tex.a"`, `"tint.rgb"`), a
    number or tuple of 1 to 4 numbers is a value. Inputs left out take
    their defaults. `ShaderGraph.ops()` lists the operations.

    ```python
    shield = (at.ShaderGraph("material")
    .param("tint", (0.3, 0.8, 1.0), name="Tint")
    .node("rim", "fresnel", power=2.5)
    .node("flow", "panner", speed=(0.0, 0.4))
    .node("bands", "noise", p="flow", scale=6.0)
    .node("glow", "multiply", a="tint", b="rim")
    .output("emissive", "glow"))
    shield.save("shaders/shield.shader.ron")
    print(shield.wgsl())
    ```
    """

    def __init__(self, kind: str = "material") -> None:
        """An empty graph: `"material"` (a surface) or `"post"` (the frame)."""
        ...
    @staticmethod
    def template(kind: str = "material") -> ShaderGraph:
        """The starting graph Oberon makes: a material whose edges glow, or a
        post effect that tints the frame.
        """
        ...
    @staticmethod
    def load(path: str) -> ShaderGraph:
        """Reads a `.shader.ron` file."""
        ...
    @staticmethod
    def ops(kind: str | None = None) -> list[str]:
        """The operation names nodes can run (`kind`: just those working in
        `"material"` or `"post"` graphs).
        """
        ...
    @staticmethod
    def describe(op: str) -> str:
        """What operation `op` does, and its inputs with their defaults."""
        ...
    def node(self, id: str, op: str, at: Vec2 | None = None, **inputs: Any) -> Any:
        """Adds node `id` running `op`; keyword arguments feed its inputs.
        `at` places it on the editor's canvas.
        """
        ...
    def param(self, id: str, default: Any, name: str = "", at: Vec2 | None = None) -> Any:
        """Adds an exposed number `id`: `default` is 1 to 4 numbers (a colour
        is 3 or 4), `name` the label the material editor shows (the id when
        omitted). Params take the shader numbers p0, p1 in the order added.
        """
        ...
    def number(self, id: str, value: Any, at: Vec2 | None = None) -> Any:
        """Adds a constant `id`: a number or 1 to 4 numbers."""
        ...
    def input(self, id: str, name: str, at: Vec2 | None = None) -> Any:
        """Adds a scene input `id` reading `name` (`"normal"`, `"uv"`,
        `"color"`, `"time"`…).
        """
        ...
    def output(self, name: str, value: Any) -> Any:
        """Sets output `name` (material graphs: color, alpha, normal,
        roughness, metallic, emissive, cutout; post graphs: color) from a
        node or a value.
        """
        ...
    def group(self, title: str, nodes: list[str]) -> Any:
        """Boxes nodes (by id) under a title on the editor's canvas. Groups
        only tidy the canvas: they don't change the shader. Raises
        `ValueError` for an unknown id.
        """
        ...
    def comment(self, text: str, at: Vec2 = (0.0, 0.0)) -> Any:
        """A note on the editor's canvas at `at`."""
        ...
    def tidy(self) -> Any:
        """Lays the nodes out in columns, each left of what reads it (like
        the editor's Tidy), so a graph built without places reads well.
        """
        ...
    @property
    def groups(self) -> list[tuple[str, list[str]]]: ...
    @property
    def comments(self) -> list[tuple[Any, ...]]: ...
    @property
    def kind(self) -> str: ...
    @property
    def nodes(self) -> list[tuple[str, str]]: ...
    @property
    def params(self) -> list[tuple[str, str, list[float]]]: ...
    def defaults(self) -> list[float]:
        """The eight shader numbers it runs with when a material sets none
        (its params' defaults).
        """
        ...
    def wgsl(self, name: str = "graph") -> str:
        """The WGSL it compiles to (`name` goes in the header comment).
        Raises `ValueError` listing its problems when it doesn't.
        """
        ...
    def problems(self) -> list[str]:
        """What's wrong with it (by node), including the engine's checks on
        the code it makes; empty when it loads.
        """
        ...
    def save(self, path: str) -> None:
        """Writes the graph to `path` (a `.shader.ron` file; folders are made)."""
        ...
    def to_ron(self) -> str:
        """The file's text (what `save` writes)."""
        ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class PhysicsSettings:
    """Scene-wide physics settings (one per scene, usually on an entity called
    "Physics"). ``rate`` is physics steps per second (10 to 240; 60 when a
    scene has none): 30 is cheaper, 120 steadier for fast objects and tall
    stacks, and the game runs at the same speed either way. ``smooth``
    shows bodies and characters part-way between steps, so they move as
    smoothly as the screen draws.

    ``layers`` names the scene's collision layers after ``"Default"`` (up to
    15), and ``ignore`` lists pairs of them that pass through each other;
    every other pair collides. Colliders pick a layer with
    ``Collider2D.ball(0.5).layer("Coins")``.

    ```python
    scene.add(at.Entity("Physics").add(at.PhysicsSettings(
    rate=120,
    layers=["Player", "Enemies", "Bullets"],
    ignore=[("Bullets", "Bullets"), ("Player", "Bullets")],
    )))
    ```
    """

    def __init__(self, rate: int = 60, smooth: bool = True, layers: list[str] = [], ignore: list[tuple[str, str]] = []) -> None:
        """Physics settings; see the class docs."""
        ...
    @property
    def layers(self) -> list[str]: ...
    @property
    def ignore(self) -> list[tuple[str, str]]: ...
    def collides(self, a: str, b: str) -> bool:
        """Whether colliders on layers ``a`` and ``b`` collide."""
        ...
    @property
    def rate(self) -> int: ...
    @property
    def smooth(self) -> bool: ...
    @property
    def timestep(self) -> float: ...
    def __repr__(self) -> str: ...

class Environment:
    """Scene-wide look: sky/ground ambient, background, exposure, tone mapping,
    and distance fog. The first entity carrying one sets the frame's look.

    ```python
    scene.add(at.Entity("environment").add(at.Environment.preset("dusk")))
    scene.add(at.Entity("environment").add(at.Environment(
    tonemapping="aces", exposure=1.2, fog=True, fog_density=0.02)))
    ```
    """

    def __init__(self, sky_color: Vec3 = (1.0, 1.0, 1.0), ground_color: Vec3 = (1.0, 1.0, 1.0), background: Vec3 = (0.012, 0.012, 0.012), exposure: float = 1.0, tonemapping: str = "none", fog: bool = False, fog_color: Vec3 = (0.5, 0.55, 0.6), fog_density: float = 0.02, fog_start: float = 0.0, sky: bool = False, zenith_color: Vec3 = (0.16, 0.34, 0.78), sun_size: float = 2.0, sun_glow: float = 1.0, clouds: float = 0.0, lens_flare: float = 1.0, ambient_occlusion: float = 1.0, global_illumination: float = 1.0, fog_height: float = 0.0, fog_falloff: float = 0.0, fog_sun: float = 0.0, god_rays: float = 0.0, depth_of_field: float = 0.0, focus_distance: float = 0.0, focus_range: float = 1.0, toon_bands: int = 0, toon_softness: float = 0.15, shadow_tint: Vec3 = (1.0, 1.0, 1.0), rim_light: float = 0.0, painted_sky: bool = False, outline: float = 0.0, outline_color: Vec3 = (0.05, 0.04, 0.06), pixelate: float = 0.0, palette: int = 0, wind: float = 0.0, wind_direction: float = 0.0, post: str | None = None, bloom: float | None = None, contrast: float | None = None, saturation: float | None = None, temperature: float | None = None, tint: float | None = None, lift: Vec3 | None = None, gamma: Vec3 | None = None, gain: Vec3 | None = None, vignette: float | None = None, grain: float | None = None, chromatic_aberration: float | None = None, weather: Any | None = None) -> None:
        """Creates an environment. Defaults reproduce the plain look (white
        ambient, no fog, no tone mapping).
        """
        ...
    def with_weather(self, weather: Any | None = None, **fields: Any) -> Environment:
        """A copy with the weather changed: a preset (``"rain"``, ``"storm"``,
        ``"snow"``, ``"sandstorm"``, ``"fog"``, ``"windy"``, ``"clear"``)
        or a dict of fields (see ``Environment.weather_fields()``), with
        keywords set over it (``env.with_weather("rain", wetness=0.4)``).
        """
        ...
    @property
    def weather(self) -> dict[Any, Any]: ...
    @property
    def weather_preset(self) -> str | None: ...
    @staticmethod
    def weather_presets() -> list[str]:
        """The weather preset names, for ``weather=``."""
        ...
    @staticmethod
    def weather_fields() -> list[str]:
        """The weather's field names, for ``weather=`` dicts."""
        ...
    @staticmethod
    def style(name: str, base: Environment | None = None) -> Environment:
        """A style: ``"realistic"``, ``"semi-realistic"``, ``"botw"``,
        ``"a short hike"`` or ``"nier"`` (case, spaces and dashes don't
        matter). Applied to ``base`` (the default environment if omitted):
        it sets tone mapping, exposure, the lens, the height fog's shape,
        shading, outlines, pixelation and post effects, and keeps the
        base's colours, fog colour and density, sky and clouds.
        """
        ...
    def with_style(self, name: str) -> Environment:
        """A copy of this environment in the style ``name`` (see
        :meth:`style`).
        """
        ...
    @staticmethod
    def styles() -> list[str]:
        """The style names, in the editor's order."""
        ...
    @property
    def style_name(self) -> str: ...
    @property
    def toon_bands(self) -> int: ...
    @property
    def toon_softness(self) -> float: ...
    @property
    def shadow_tint(self) -> Vec3: ...
    @property
    def rim_light(self) -> float: ...
    @property
    def painted_sky(self) -> bool: ...
    @property
    def outline(self) -> float: ...
    @property
    def outline_color(self) -> Vec3: ...
    @property
    def pixelate(self) -> float: ...
    @property
    def palette(self) -> int: ...
    def with_post(self, post: str | None = None, *, bloom: float | None = None, contrast: float | None = None, saturation: float | None = None, temperature: float | None = None, tint: float | None = None, lift: Vec3 | None = None, gamma: Vec3 | None = None, gain: Vec3 | None = None, vignette: float | None = None, grain: float | None = None, chromatic_aberration: float | None = None) -> Environment:
        """A copy with post effects: start from the named look ``post``
        (``"neutral"``, ``"bleached"``, ``"vivid"``, ``"film"``, ``"noir"``;
        ``None`` keeps the current ones) and change any field by keyword.
        """
        ...
    @staticmethod
    def post_presets() -> list[str]:
        """The names of the post-effect looks, for ``post=``."""
        ...
    @property
    def fog_height(self) -> float: ...
    @property
    def fog_falloff(self) -> float: ...
    @property
    def fog_sun(self) -> float: ...
    @property
    def god_rays(self) -> float: ...
    @property
    def depth_of_field(self) -> float: ...
    @property
    def focus_distance(self) -> float: ...
    @property
    def focus_range(self) -> float: ...
    @property
    def bloom(self) -> float: ...
    @property
    def contrast(self) -> float: ...
    @property
    def saturation(self) -> float: ...
    @property
    def temperature(self) -> float: ...
    @property
    def tint(self) -> float: ...
    @property
    def lift(self) -> Vec3: ...
    @property
    def gamma(self) -> Vec3: ...
    @property
    def gain(self) -> Vec3: ...
    @property
    def vignette(self) -> float: ...
    @property
    def grain(self) -> float: ...
    @property
    def chromatic_aberration(self) -> float: ...
    @staticmethod
    def preset(name: str) -> Environment:
        """A named look: ``"neutral"``, ``"daylight"``, ``"dusk"``, or ``"night"``."""
        ...
    @property
    def sky_color(self) -> Vec3: ...
    @property
    def ground_color(self) -> Vec3: ...
    @property
    def background(self) -> Vec3: ...
    @property
    def exposure(self) -> float: ...
    @property
    def tonemapping(self) -> str: ...
    @property
    def fog(self) -> bool: ...
    @property
    def fog_color(self) -> Vec3: ...
    @property
    def fog_density(self) -> float: ...
    @property
    def wind(self) -> float: ...
    @property
    def wind_direction(self) -> float: ...
    @property
    def fog_start(self) -> float: ...
    @property
    def sky(self) -> bool: ...
    @property
    def zenith_color(self) -> Vec3: ...
    @property
    def sun_size(self) -> float: ...
    @property
    def sun_glow(self) -> float: ...
    @property
    def clouds(self) -> float: ...
    @property
    def lens_flare(self) -> float: ...
    @property
    def ambient_occlusion(self) -> float: ...
    @property
    def global_illumination(self) -> float: ...
    def __repr__(self) -> str: ...

class Water:
    """An animated water surface, centred on its entity's transform: Gerstner
    waves, sky reflections and sun glints on every preset; refraction,
    depth-based color and shoreline foam on ``"beautiful"`` graphics.
    Under it: caustics, and a blue-green view when the camera dives in.

    ```python
    scene.add(at.Entity("lake").add(at.Transform(position=(0, -0.5, 0)))
    .add(at.Water.preset("pond")))
    scene.add(at.Entity("sea").add(at.Transform()).add(at.Water(
    size=(300, 300), wave_height=0.6, wave_length=18.0)))
    ```
    """

    def __init__(self, size: Vec2 | None = None, deep_color: Vec3 | None = None, shallow_color: Vec3 | None = None, clarity: float | None = None, wave_height: float | None = None, wave_length: float | None = None, wave_speed: float | None = None, wave_direction: float | None = None, foam: float | None = None, density: float | None = None, drag: float | None = None, endless: bool | None = None, caustics: float | None = None, wind: float | None = None) -> None:
        """Creates a water surface; unspecified settings use the defaults."""
        ...
    @staticmethod
    def preset(name: str) -> Water:
        """A named surface: ``"pond"`` (calm, clear) or ``"ocean"`` (big swell)."""
        ...
    @property
    def size(self) -> Vec2: ...
    @property
    def deep_color(self) -> Vec3: ...
    @property
    def shallow_color(self) -> Vec3: ...
    @property
    def clarity(self) -> float: ...
    @property
    def wave_height(self) -> float: ...
    @property
    def wave_length(self) -> float: ...
    @property
    def wave_speed(self) -> float: ...
    @property
    def wave_direction(self) -> float: ...
    @property
    def foam(self) -> float: ...
    @property
    def density(self) -> float: ...
    @property
    def drag(self) -> float: ...
    @property
    def endless(self) -> bool: ...
    @property
    def caustics(self) -> float: ...
    @property
    def wind(self) -> float: ...
    def __repr__(self) -> str: ...

class Grass:
    """A field of grass: blades that sway in the ``Environment``'s wind and
    bend away from characters and moving bodies walking through them.

    Grow it over a rectangle centred on the entity (``area``, metres along
    its X and Z), paint it on with ``paint`` (a soft brush disc, in the
    entity's space, lying on a surface facing ``normal``), and cut it out
    again with ``erase``. Past ``draw_distance`` metres from the camera
    it's gone, thinning out over the way there.

    ```python
    meadow = at.Grass(area=(30, 30), height=0.7, tip_color=(0.6, 0.7, 0.2))
    meadow = meadow.erase((0, 0, 0), radius=3)       # a clearing
    scene.add(at.Entity("meadow").add(at.Transform()).add(meadow))
    scene.add(at.Entity("sky").add(at.Environment(sky=True, wind=0.4)))
    ```
    """

    def __init__(self, area: Vec2 | None = None, density: float | None = None, height: float | None = None, height_variation: float | None = None, width: float | None = None, base_color: Any | None = None, tip_color: Any | None = None, color_variation: float | None = None, draw_distance: float | None = None, seed: int | None = None, follow_terrain: bool | None = None) -> None:
        """Creates a field; unspecified settings use the defaults."""
        ...
    def paint(self, position: Any, radius: float = 2.0, normal: Any = (0.0, 1.0, 0.0), strength: float = 1.0) -> Grass:
        """A copy with grass painted in a soft disc of ``radius`` metres at
        ``position`` (the entity's space) on a surface facing ``normal``.
        ``strength`` (0..1) is how full it gets.
        """
        ...
    def erase(self, position: Any, radius: float = 2.0, strength: float = 1.0) -> Grass:
        """A copy with the grass in a soft disc of ``radius`` metres at
        ``position`` cut away (``strength`` 0..1 of it).
        """
        ...
    @property
    def area(self) -> Vec2: ...
    @property
    def density(self) -> float: ...
    @property
    def height(self) -> float: ...
    @property
    def height_variation(self) -> float: ...
    @property
    def width(self) -> float: ...
    @property
    def base_color(self) -> Any: ...
    @property
    def tip_color(self) -> Any: ...
    @property
    def color_variation(self) -> float: ...
    @property
    def draw_distance(self) -> float: ...
    @property
    def seed(self) -> int: ...
    @property
    def follow_terrain(self) -> bool: ...
    @property
    def strokes(self) -> int: ...
    def blade_count(self) -> int:
        """How many blades it grows on an entity at the origin."""
        ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class Scatter:
    """Foliage scatter: draws the entity's model (its ``MeshRenderer``) at many
    spots on the ground instead of once, for rocks, flowers and bushes.

    ``density`` copies per square metre, over ``area`` and whatever's
    painted (``paint``/``erase``, as on ``Grass``), each turned at random,
    scaled between ``scale[0]`` and ``scale[1]`` and tilted ``align`` of
    the way to the ground's slope. Copies aren't solid.

    ```python
    scene.add(at.Entity("flowers").add(at.Transform())
    .add(at.MeshRenderer.model("models/flower.glb"))
    .add(at.Scatter(area=(20, 20), density=0.5, scale=(0.8, 1.2))))
    ```
    """

    def __init__(self, area: Vec2 | None = None, density: float | None = None, scale: Vec2 | None = None, align: float | None = None, seed: int | None = None, follow_terrain: bool | None = None) -> None:
        """Creates a scatter; unspecified settings use the defaults."""
        ...
    def paint(self, position: Any, radius: float = 2.0, normal: Any = (0.0, 1.0, 0.0), strength: float = 1.0) -> Scatter:
        """A copy with copies painted in a soft disc (see ``Grass.paint``)."""
        ...
    def erase(self, position: Any, radius: float = 2.0, strength: float = 1.0) -> Scatter:
        """A copy with the copies in a soft disc cut away (see
        ``Grass.erase``).
        """
        ...
    @property
    def area(self) -> Vec2: ...
    @property
    def density(self) -> float: ...
    @property
    def scale(self) -> Vec2: ...
    @property
    def align(self) -> float: ...
    @property
    def seed(self) -> int: ...
    @property
    def follow_terrain(self) -> bool: ...
    @property
    def strokes(self) -> int: ...
    def count(self) -> int:
        """How many copies it places."""
        ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class TerrainLayer:
    """One of a terrain's four ground materials: a colour, optionally an image
    tiled across the ground every ``tile`` metres.

    ```python
    sand = at.TerrainLayer(color=(0.8, 0.7, 0.5), tile=3)
    rock = at.TerrainLayer(texture="textures/rock.png", tile=6)
    ```
    """

    def __init__(self, color: Any = (1.0, 1.0, 1.0), texture: str = "", tile: float = 4.0) -> None:
        """A layer; ``color`` multiplies ``texture`` (an image path relative to
        the asset root, or none for a plain colour with a little grain).
        """
        ...
    @property
    def color(self) -> Any: ...
    @property
    def texture(self) -> str: ...
    @property
    def tile(self) -> float: ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class Terrain:
    """A heightmap ground: hills, valleys and cliffs over a square ``size``
    metres a side, centred on the entity, painted with four blended
    ``layers`` (grass, rock, sand and dirt to start with).

    It's solid when ``collide`` is on (bodies, characters and ray casts
    meet it), and ``Grass`` and scattered models standing over it follow
    its surface. Shape it with the same brushes as Oberon's Inspector —
    each returns a changed copy:

    ```python
    island = at.Terrain(size=96, resolution=129)
    island = island.sculpt("raise", (0, 0), radius=30, amount=12)
    island = island.sculpt("noise", (0, 0), radius=40, amount=2)
    island = island.auto_paint(water_level=0.0)   # sand by the sea, rock on cliffs
    scene.add(at.Entity("island").add(at.Transform(position=(0, -2, 0))).add(island))
    ```
    """

    def __init__(self, size: float = 64.0, resolution: int = 129, layers: list[Any] | None = None, roughness: float = 0.9, collide: bool = True, collision_layer: str = "") -> None:
        """A flat terrain ``size`` metres a side with ``resolution`` height
        samples a side (3..1025: 129 gives a sample every half metre on a
        64 m terrain).
        """
        ...
    def shape(self, height: Any) -> Terrain:
        """A copy with every height set by ``height(x, z)`` (metres, in the
        entity's space; ``x`` and ``z`` run from ``-size/2`` to ``size/2``).
        """
        ...
    def sculpt(self, tool: str, center: Vec2, radius: float = 4.0, amount: float = 1.0, height: float | None = None) -> Terrain:
        """A copy with one brush dab at ``center`` (``(x, z)`` in the entity's
        space), fading out to ``radius`` metres. Tools: ``"raise"`` and
        ``"lower"`` (by ``amount`` metres), ``"smooth"`` (``amount`` 0..1),
        ``"flatten"`` (``amount`` 0..1 of the way to ``height``, by default
        the ground's height at ``center``) and ``"noise"`` (bumps up to
        ``amount`` metres).
        """
        ...
    def paint(self, layer: Any, center: Vec2, radius: float = 4.0, strength: float = 1.0) -> Terrain:
        """A copy with ``layer`` (0..3 or ``"grass"``, ``"rock"``, ``"sand"``,
        ``"dirt"``) painted in a soft disc at ``center`` (``strength``
        0..1 of the way to all that layer).
        """
        ...
    def auto_paint(self, water_level: float = 0.0, beach: float = 1.5, cliff: float = 38.0) -> Terrain:
        """A copy painted by shape: sand up to ``beach`` metres above
        ``water_level``, rock on slopes steeper than ``cliff`` degrees, dirt
        on the slopes leading up to them, grass elsewhere (heights in the
        entity's space).
        """
        ...
    def load_heightmap(self, path: str, low: float = 0.0, high: float = 10.0) -> Terrain:
        """A copy with heights from a greyscale image (8- or 16-bit PNG and
        the like, relative to the asset root): black is ``low`` metres,
        white ``high``. The image is resampled to the terrain's resolution.
        """
        ...
    def with_resolution(self, resolution: int) -> Terrain:
        """A copy resampled to ``resolution`` samples a side, keeping its shape."""
        ...
    def height_at(self, x: float, z: float) -> float:
        """The ground's height at ``(x, z)`` (entity space; edges clamp)."""
        ...
    def normal_at(self, x: float, z: float) -> Vec3:
        """The ground's up-facing normal at ``(x, z)``."""
        ...
    def weights_at(self, x: float, z: float) -> tuple[float, float, float, float]:
        """How much of each layer shows at ``(x, z)``: four weights summing to 1."""
        ...
    @property
    def size(self) -> float: ...
    @property
    def resolution(self) -> int: ...
    @property
    def spacing(self) -> float: ...
    @property
    def heights(self) -> list[float]: ...
    @property
    def height_range(self) -> Vec2: ...
    @property
    def layers(self) -> list[TerrainLayer]: ...
    @property
    def roughness(self) -> float: ...
    @property
    def collide(self) -> bool: ...
    @property
    def collision_layer(self) -> str: ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class Entity:
    def __init__(self, name: str | None = None) -> None:
        """Creates an entity with an optional name for later lookup. Names
        can't contain `:`, which separates the parts of a script key
        (`"Player:animation:clip"`).
        """
        ...
    @property
    def attributes(self) -> Attributes: ...
    @attributes.setter
    def attributes(self, value: Any) -> None: ...
    @property
    def script(self) -> str | None: ...
    @script.setter
    def script(self, value: str | None) -> None: ...
    @property
    def prefab(self) -> str | None: ...
    @prefab.setter
    def prefab(self, value: str | None) -> None: ...
    @property
    def name(self) -> str | None: ...
    @name.setter
    def name(self, value: str | None) -> None: ...
    def add(self, component: Any) -> Any:
        """Attaches a component (`Transform`, `MeshRenderer`, a light, …),
        replacing one of the same kind. Returns the entity so calls can
        chain.
        """
        ...
    def components(self) -> list[Any]:
        """The staged components as fresh Python objects, for editors that need
        to inspect a scene's contents (Oberon). Each call rebuilds the list.
        """
        ...
    def __repr__(self) -> str: ...

class Attributes:
    """An entity's custom attributes, used like a dict:

    ```python
    hp = entity.attributes.get("health", 100)
    entity.attributes["health"] = hp - 10
    "team" in entity.attributes
    ```

    Values are `bool`, `int`, `float`, `str`, or 3/4-tuples (vectors and
    colors) — the same types Oberon's inspector edits.
    """

    def __getitem__(self, key: str) -> Any: ...
    def __setitem__(self, key: str, value: Any) -> None: ...
    def __delitem__(self, key: str) -> None: ...
    def __contains__(self, key: str) -> bool: ...
    def __len__(self) -> int: ...
    def __iter__(self) -> Any: ...
    def get(self, key: str, default: Any | None = None) -> Any:
        """The value for `key`, or `default` when missing."""
        ...
    def keys(self) -> list[str]:
        """The attribute names, sorted."""
        ...
    def values(self) -> list[Any]:
        """The values, in name order."""
        ...
    def items(self) -> list[tuple[str, Any]]:
        """`(name, value)` pairs, in name order."""
        ...
    def update(self, values: Any) -> None:
        """Sets several attributes from a dict."""
        ...
    def clear(self) -> Any:
        """Removes every attribute."""
        ...
    def to_dict(self) -> dict[Any, Any]:
        """A plain `dict` copy."""
        ...
    def __repr__(self) -> str: ...

class Prefab:
    """A reusable entity template (Oberon's `.prefab` files).

    ```python
    crate = at.Prefab.load("prefabs/crate.prefab")
    scene.add(crate.instantiate(position=(2, 0, 0)))   # staged
    ctx.scene.spawn(crate, position=(0, 5, 0))          # at runtime
    ```

    Build one from code with `Prefab(entity)` and write it with `save`.
    """

    def __init__(self, entities: Any | None = None) -> None:
        """A prefab from one `Entity` or a list of them."""
        ...
    @classmethod
    def from_ron(cls: type, text: str) -> Prefab:
        """Parses a prefab from RON text (the scene-file format)."""
        ...
    @classmethod
    def load(cls: type, path: str) -> Prefab:
        """Loads a `.prefab` file."""
        ...
    def to_ron(self) -> str:
        """Serializes the prefab to RON text."""
        ...
    @property
    def path(self) -> str | None: ...
    def save(self, path: str) -> None:
        """Writes the prefab to `path`."""
        ...
    def entities(self) -> list[Entity]:
        """Fresh copies of the template's entities."""
        ...
    def __len__(self) -> int: ...
    def instantiate(self, position: Vec3 | None = None, name: str | None = None) -> Entity:
        """A staged copy of the prefab's root (first) entity, optionally placed
        at `position` and renamed. Raises `ValueError` for empty prefabs.
        """
        ...
    def instantiate_all(self, position: Vec3 | None = None) -> list[Entity]:
        """Staged copies of every entity, moved together so the root lands at
        `position`.
        """
        ...
    def __repr__(self) -> str: ...

class Scene:
    """A collection of entities, ready to load into a game.

    Staging a scene in Python and loading it in one shot avoids
    per-entity FFI traffic at startup. Methods chain: `Scene().add(a).add(b)`.
    """

    def __init__(self) -> None:
        """Creates an empty scene."""
        ...
    def add(self, entity: Any) -> Any:
        """Stages an entity (the builder is copied; later edits to it do not
        affect the scene), or every entity of a `Prefab`. Returns the scene
        so calls can chain.
        """
        ...
    @property
    def entity_count(self) -> int: ...
    def __len__(self) -> int: ...
    def entities(self) -> list[Entity]:
        """The staged entities as fresh `Entity` objects, for editors that need
        to walk a loaded scene (Oberon). Order matches the scene file.
        """
        ...
    def find(self, name: str) -> Entity | None:
        """Finds the first staged entity named `name` (a copy), or `None`."""
        ...
    def to_ron(self) -> str:
        """Serializes the staged scene to RON text (the scene-file format)."""
        ...
    def save(self, path: str) -> None:
        """Writes the staged scene to `path` as a RON scene file."""
        ...
    @classmethod
    def from_ron(cls: type, text: str) -> Scene:
        """Parses a staged scene from RON text.

        Raises `ValueError` for malformed files or files written by a newer
        engine version.
        """
        ...
    @classmethod
    def load(cls: type, path: str) -> Scene:
        """Loads a staged scene from a RON scene file at `path`.

        Raises `ValueError` for malformed files and `IOError` for unreadable
        paths.
        """
        ...

class FrameTime:
    """Frame timing information, and the world's time scale."""

    delta: Any
    elapsed: Any
    frame: Any
    game_delta: Any
    @property
    def scale(self) -> float: ...
    @scale.setter
    def scale(self, value: float) -> None: ...
    def freeze(self, seconds: float) -> None:
        """Stops game time for `seconds` of real time (a hit-stop, a photo
        mode), from the next frame. A longer freeze already running stays.
        """
        ...
    def unfreeze(self) -> Any:
        """Ends a freeze (from the next frame)."""
        ...
    @property
    def frozen_for(self) -> float: ...
    def __repr__(self) -> str: ...

class Modifiers:
    """Modifier key state at the start of the frame.

    Four independent flags are the natural representation here.
    """

    shift: Any
    ctrl: Any
    alt: Any
    super_key: Any

class Touch:
    """One finger on the screen, from `ctx.input.touches`.

    Three flags for one moment of a finger's life read best as flags.
    """

    finger: Any
    position: Any
    start: Any
    just_started: Any
    just_ended: Any
    primary: Any
    @property
    def moved(self) -> Vec2: ...
    def __repr__(self) -> str: ...

class Input:
    """Keyboard, mouse, and gamepad state at the start of the frame.

    Keys are addressed by lowercase `snake_case` names (`"w"`, `"arrow_left"`,
    `"f1"`, `"space"`, `"escape"`, ...); mouse buttons by `"left"`,
    `"right"`, `"middle"`, `"back"`, `"forward"`. Gamepads live under
    [`gamepads`](PyInput::gamepads).
    """

    cursor: Vec2 | None
    scroll: Any
    mouse_delta: Any
    modifiers: Any
    gamepads: Any
    touches: list[Touch]
    @property
    def keys_down(self) -> list[str]: ...
    @property
    def keys_just_pressed(self) -> list[str]: ...
    @property
    def keys_just_released(self) -> list[str]: ...
    @property
    def buttons_down(self) -> list[str]: ...
    @property
    def buttons_just_pressed(self) -> list[str]: ...
    @property
    def buttons_just_released(self) -> list[str]: ...
    def pressed(self, key: str) -> bool:
        """Whether the key is currently held."""
        ...
    def just_pressed(self, key: str) -> bool:
        """Whether the key was pressed during this frame."""
        ...
    def just_released(self, key: str) -> bool:
        """Whether the key was released during this frame."""
        ...
    def mouse_pressed(self, button: str) -> bool:
        """Whether the mouse button is currently held."""
        ...
    def mouse_just_pressed(self, button: str) -> bool:
        """Whether the mouse button was pressed during this frame."""
        ...
    def mouse_just_released(self, button: str) -> bool:
        """Whether the mouse button was released during this frame."""
        ...

class Gamepad:
    """One connected gamepad's state at the start of the frame."""

    id: Any
    name: Any
    def pressed(self, button: str) -> bool:
        """Whether the button is currently held."""
        ...
    def axis(self, axis: str) -> float:
        """Current value of the axis (0.0 when resting)."""
        ...
    def left_stick(self) -> Vec2:
        """Left stick position as `(x, y)`."""
        ...
    def right_stick(self) -> Vec2:
        """Right stick position as `(x, y)`."""
        ...
    def __repr__(self) -> str: ...

class GamepadEvent:
    """A gamepad event: connection, disconnection, or a button/axis change.

    `kind` is `"connected"`, `"disconnected"`, `"button"`, or `"axis"`;
    only the fields relevant to the kind are set.
    """

    kind: Any
    id: Any
    name: str | None
    button: str | None
    pressed: bool | None
    axis: str | None
    value: float | None
    def __repr__(self) -> str: ...

class Gamepads:
    """Gamepad state at the start of the frame.

    Buttons and axes are addressed by lowercase `snake_case` names
    (`"south"`, `"dpad_up"`, `"left_stick_x"`, ...). The `*_any` methods
    query across all connected gamepads — the common single-player case.
    """

    events: list[GamepadEvent]
    def ids(self) -> list[int]:
        """The ids of all connected gamepads, sorted."""
        ...
    def get(self, id: int) -> Gamepad | None:
        """The gamepad with `id`, or `None` when not connected."""
        ...
    def primary(self) -> Gamepad | None:
        """The first connected gamepad, if any (single-player convenience)."""
        ...
    def any_connected(self) -> bool:
        """Whether any gamepad is connected."""
        ...
    def pressed(self, id: int, button: str) -> bool:
        """Whether the button is held on gamepad `id`."""
        ...
    def pressed_any(self, button: str) -> bool:
        """Whether the button is held on any connected gamepad."""
        ...
    def axis(self, id: int, axis: str) -> float:
        """Current value of the axis on gamepad `id` (0.0 when disconnected)."""
        ...
    def axis_any(self, axis: str) -> float:
        """Current value of the axis on the primary gamepad (0.0 when none)."""
        ...
    def __len__(self) -> int: ...
    def __iter__(self) -> Any:
        """Iterates over the connected gamepads."""
        ...

class Binding:
    """A physical input that can trigger an action.

    Construct with the class methods: `Binding.key("space")`,
    `Binding.mouse("left")`, `Binding.gamepad_button("south")`,
    `Binding.gamepad_axis_positive("left_stick_x")`, ...
    """

    name: Any
    @property
    def kind(self) -> str: ...
    @classmethod
    def key(cls: type, name: str) -> Binding:
        """A keyboard key binding (`Binding.key("space")`)."""
        ...
    @classmethod
    def mouse(cls: type, name: str) -> Binding:
        """A mouse button binding (`Binding.mouse("left")`)."""
        ...
    @classmethod
    def gamepad_button(cls: type, name: str) -> Binding:
        """A gamepad button binding, any connected pad (`Binding.gamepad_button("south")`)."""
        ...
    @classmethod
    def gamepad_axis_positive(cls: type, name: str) -> Binding:
        """A gamepad axis past +0.5 counts as pressed (e.g. analog triggers)."""
        ...
    @classmethod
    def gamepad_axis_negative(cls: type, name: str) -> Binding:
        """A gamepad axis past -0.5 counts as pressed."""
        ...
    def __repr__(self) -> str: ...

class AxisBinding:
    """An analog axis source for [`PyActionMap::axis`].

    Construct with the class methods: `AxisBinding.gamepad_axis("left_stick_x")`,
    `AxisBinding.key_pair("a", "d")`, `AxisBinding.button_pair(neg, pos)`.
    """

    @property
    def kind(self) -> str: ...
    @property
    def name(self) -> str | None: ...
    @property
    def scale(self) -> float | None: ...
    @property
    def negative(self) -> Binding | None: ...
    @property
    def positive(self) -> Binding | None: ...
    @classmethod
    def gamepad_axis(cls, name: str, scale: float = 1.0) -> AxisBinding:
        """A gamepad axis with a scale multiplier (use -1.0 to invert)."""
        ...
    @classmethod
    def button_pair(cls: type, negative: Any, positive: Any) -> AxisBinding:
        """Two action-like bindings forming an axis: positive minus negative."""
        ...
    @classmethod
    def key_pair(cls: type, negative: str, positive: str) -> AxisBinding:
        """WASD-style: two keys forming an axis (`AxisBinding.key_pair("a", "d")`)."""
        ...
    def __repr__(self) -> str: ...

class ActionMap:
    """Named actions and axes bound to physical controls.

    The map is game-owned: create it before `game.run()` (or store it in
    `ctx.resources`), then query it inside the update callback against
    `ctx.input`. Bindings are changeable at any time, so control-remapping
    UIs can live entirely in game code.
    """

    def __init__(self) -> None:
        """An empty action map."""
        ...
    def bind(self, action: str, binding: Any) -> Any:
        """Binds `action` to a physical input (stacking with existing bindings)."""
        ...
    def bind_axis(self, name: str, axis: Any) -> Any:
        """Binds a named analog axis (stacking with existing bindings).

        Multiple bindings for one axis — a WASD pair, an arrow-key pair,
        and a gamepad stick — are summed and clamped to -1.0..=1.0, so
        every bound device can drive it.
        """
        ...
    def unbind_axis(self, name: str) -> Any:
        """Removes all bindings for the axis `name`."""
        ...
    def rebind(self, action: str, bindings: list[Any]) -> Any:
        """Replaces an action's bindings (for control-remapping UIs)."""
        ...
    def unbind(self, action: str) -> Any:
        """Removes all bindings for `action`."""
        ...
    def bindings(self, action: str) -> list[Binding]:
        """The bindings for an action."""
        ...
    def actions(self) -> list[str]:
        """All action names currently bound."""
        ...
    def axis_names(self) -> list[str]:
        """All axis names currently bound."""
        ...
    def pressed(self, action: str, input: Input) -> bool:
        """Whether any binding for `action` is active in `input`."""
        ...
    def just_pressed(self, action: str, input: Input) -> bool:
        """Whether any binding for `action` became active this frame.

        Gamepad bindings fall back to `pressed` (the snapshot has no pad
        edges), matching `automata_input::ActionMap`.
        """
        ...
    def axis(self, name: str, input: Input) -> float:
        """Current value of a named axis, -1.0..=1.0 (0.0 when unbound).

        All bindings stacked under `name` contribute; the sum is clamped.
        """
        ...
    def axis_pair(self, x: str, y: str, input: Input) -> Vec2:
        """Convenience: a 2D move vector from two named axes."""
        ...
    def __len__(self) -> int: ...
    def __contains__(self, action: str) -> bool: ...

class EntityView:
    """A handle to one entity inside [`SceneView`]."""

    @property
    def id(self) -> int: ...
    @property
    def name(self) -> str | None: ...
    @property
    def transform(self) -> TransformRef | None: ...
    @transform.setter
    def transform(self, value: Any) -> None: ...
    @property
    def visible(self) -> bool: ...
    @visible.setter
    def visible(self, value: bool) -> None: ...
    @property
    def solid(self) -> bool: ...
    @solid.setter
    def solid(self, value: bool) -> None: ...
    @property
    def time_scale(self) -> float | None: ...
    @time_scale.setter
    def time_scale(self, value: float | None) -> None: ...
    @property
    def character_velocity(self) -> Vec3 | None: ...
    @character_velocity.setter
    def character_velocity(self, value: Any) -> None: ...
    @property
    def camera_3d(self) -> Camera3D | None: ...
    @camera_3d.setter
    def camera_3d(self, value: Any) -> None: ...
    @property
    def attributes(self) -> Attributes: ...
    @attributes.setter
    def attributes(self, value: Any) -> None: ...
    @property
    def script(self) -> str | None: ...
    @property
    def audio_source(self) -> Any | None: ...
    @property
    def video_player(self) -> Any | None: ...
    @property
    def network_object(self) -> Any | None: ...
    @property
    def net(self) -> tuple[int, int, bool] | None: ...
    @property
    def joint(self) -> Any | None: ...
    @property
    def animation(self) -> Any | None: ...
    def attach(self, to: str, bone: str = "", offset: Any | None = None) -> None:
        """Attaches the entity to `bone` of the entity named `to` (no bone:
        the entity itself), sitting at `offset` (a `Transform`, default
        none) in the bone's space: a sword picked up into a hand. Applied
        after the callback returns; from then on it follows the bone.
        """
        ...
    def detach(self) -> Any:
        """Stops following a bone, staying where it is (applied after the
        callback returns).
        """
        ...
    @property
    def attached_to(self) -> tuple[str, str] | None: ...
    @property
    def nav_state(self) -> dict[Any, Any] | None: ...
    def nav_edit(self, **changes: Any) -> None:
        """Changes the nav agent (applied after the callback returns):
        `go` sends it to a point, an entity's name, or (`None`) nowhere;
        `speed`, `stop_distance` and `hover` change those. Arguments left out stay
        as they are. Behaviour scripts use `entity.nav.go(...)`.
        """
        ...
    @property
    def ragdoll_state(self) -> dict[Any, Any] | None: ...
    @property
    def zone_state(self) -> dict[Any, Any] | None: ...
    def zone_edit(self, **changes: Any) -> None:
        """Changes the Force Zone (applied after the callback returns): `on`
        switches it, `strength` and `direction` (2 or 3 numbers) retune it.
        Behaviour scripts use `entity.zone.enabled = False` and the like.
        """
        ...
    @property
    def motor_state(self) -> dict[Any, Any] | None: ...
    def motor_edit(self, **changes: Any) -> None:
        """Asks the Character Motor (applied after the callback returns):
        `move` (x, z) walks, `jump=True` jumps, `velocity` (3 numbers) sets
        how it moves, and any setting by name (`speed=8.0`) retunes it.
        Behaviour scripts use `entity.motor.move(x, z)` and the like.
        """
        ...
    @property
    def hit_volume_state(self) -> dict[Any, Any] | None: ...
    def hit_volume_edit(self, active: bool | None = None, restart: bool = False) -> Any:
        """Switches the hit volume (applied after the callback returns):
        `active` on or off; `restart=True` starts a new activation (on, and
        what it hit can be hit again). Behaviour scripts use
        `entity.hit_volume.active = True` and `entity.hit_volume.restart()`.
        """
        ...
    @property
    def vehicle_state(self) -> dict[Any, Any] | None: ...
    def vehicle_edit(self, **changes: Any) -> None:
        """Sets the vehicle's inputs (applied after the callback returns):
        `throttle` (-1..1), `steer` (-1..1, positive right), `brake` (0..1),
        and `controls` to hand it to the default keys and gamepad or take
        it back. Setting an input hands the vehicle to the script.
        Behaviour scripts use `entity.vehicle.throttle = 1` and the like.
        """
        ...
    def ragdoll_edit(self, **changes: Any) -> None:
        """Changes the ragdoll (applied after the callback returns): `on`
        switches it, `mass` / `stiffness` / `blend_time` retune it, `push`
        is `(impulse, bone)` (bone `None`: the whole body) for the next
        physics step. Behaviour scripts use `entity.ragdoll.on()` and the
        like.
        """
        ...
    def drop_through(self, seconds: float = ...) -> None:
        """Lets the entity fall (or move) through one-way colliders for
        `seconds` (applied after the callback returns). Behaviour scripts
        use `entity.drop_through()`.
        """
        ...
    @property
    def sprite_state(self) -> dict[Any, Any] | None: ...
    def sprite_edit(self, **changes: Any) -> None:
        """Changes the sprite (applied after the callback returns): `play` is
        `(clip, restart)`, `stop`, `frame`, `flip_x`, `flip_y`, `color`,
        `layer`, `image`, `size`. Behaviour scripts use
        `entity.sprite.play("run")` and the like.
        """
        ...
    def despawn(self) -> None:
        """Queues the entity (and its children) for despawn after the callback."""
        ...
    def __repr__(self) -> str: ...

class SceneView:
    """Read access to the scene during the update callback.

    Reads observe the world as it was at the start of the frame. Writes
    (`spawn`, `despawn`, entity `transform` assignments) are buffered and
    applied right after the callback returns — they are visible from the
    next frame onward.
    """

    @property
    def entity_count(self) -> int: ...
    def find(self, name: str) -> EntityView | None:
        """Finds the first entity with the given name, or `None`."""
        ...
    def __getitem__(self, name: str) -> EntityView:
        """`scene["name"]` — like [`find`] but raises `KeyError` when missing."""
        ...
    def __iter__(self) -> Any:
        """Iterates over all entities alive at the start of the frame."""
        ...
    def names(self) -> list[str]:
        """The names of all named entities at the start of the frame."""
        ...
    def spawn(self, entity: Any, position: Vec3 | None = None, rotation: Vec3 | None = None, scale: Vec3 | None = None, name: str | None = None, attributes: Any | None = None, owner: int | None = None) -> int:
        """Spawns a staged entity, or every entity of a `Prefab` (applied
        after the callback returns; look it up by name from the next frame
        onward). `position` places the entity / the prefab's root;
        `rotation` (Euler radians, XYZ) and `scale` set the root's, `name`
        renames it and `attributes` (a dict) are set on it over its own.

        Returns a ticket: next frame, `ctx.scene.spawned[ticket]` is the
        id of the root entity it made.

        In a network game the server's spawns of a prefab file whose first
        entity has a `NetworkObject` appear for every player; `owner` (a
        player id) is who simulates an `"owner"` object.
        """
        ...
    def replicate(self, session: Any) -> Any:
        """Replicates the scene's `NetworkObject`s over `session` from the next
        frame on (the script host calls it once a game goes online).
        """
        ...
    @property
    def spawned(self) -> list[int]: ...
    def burst(self, emitter: Any, position: Vec3, direction: Vec3 | None = None, count: int | None = None) -> None:
        """A one-off particle effect at `position` (applied after the
        callback returns): `emitter` is a preset name ("sparks") or an
        `at.ParticleEmitter`, its up axis turned to `direction`, making
        `count` particles (default: its own `burst`, or a second of its
        `rate`). It cleans up after
        itself.
        """
        ...
    def burst_emitter(self, id: int, count: int) -> None:
        """Makes `count` extra particles from entity `id`'s own emitter next
        frame (nothing if it has none).
        """
        ...
    def despawn(self, id: int) -> None:
        """Despawns an entity by id (applied after the callback returns)."""
        ...
    def load(self, scene: Scene) -> Any:
        """Switches to another scene: every current entity goes and the staged
        `Scene`'s entities replace them, after the callback returns. Other
        writes to this frame's entities are dropped; entities spawned this
        frame land in the new scene. `Game.load_scene` calls this while the
        game is running.
        """
        ...

class Events:
    """Event access during the update callback.

    `read` observes events sent in earlier frames. `send` buffers the event
    and publishes it right after the callback returns, so it is readable
    throughout the *next* frame — exactly one frame — and then expires.
    """

    def send(self, name: str, payload: Any | None = None) -> Any:
        """Sends a named event with an arbitrary payload (default `None`)."""
        ...
    def read(self, name: str) -> list[Any]:
        """The payloads of all readable events with the given name, oldest
        first.
        """
        ...

class Resources:
    """Named, game-owned storage for arbitrary Python objects.

    Resources persist across frames and are destroyed with the game. Unlike
    the scene view, reads and writes take effect immediately.
    """

    def set(self, name: str, value: Any) -> Any:
        """Stores a value under `name`, replacing any previous value."""
        ...
    def get(self, name: str) -> Any | None:
        """The value stored under `name`, or `None`."""
        ...
    def remove(self, name: str) -> Any | None:
        """Removes and returns the value stored under `name`, or `None`."""
        ...
    def clear(self) -> Any:
        """Removes all resources."""
        ...
    def names(self) -> list[str]:
        """The names of all stored resources."""
        ...
    def __contains__(self, name: str) -> bool: ...
    def __len__(self) -> int: ...

class FrameContext:
    """The per-frame update context: timing, input, scene, events, resources,
    and quit control.

    Valid only inside the update callback; reads observe start-of-frame
    state and writes are applied right after the callback returns.
    """

    time: Any
    input: Any
    scene: Any
    events: Any
    physics: Any
    physics2d: Any
    audio: Any
    screen: Any
    video: Any
    cutscene: Any
    weather: Any
    projectiles: Any
    world: Any
    resources: Any
    run: RunControl | None
    def quit(self) -> Any:
        """Requests game shutdown; the loop stops after this frame."""
        ...

class RunControl:
    """`ctx.run`: the frame's exact clock and controls, and the levers a replay
    pulls (see `automata.script_api.Replay`). Games use `ctx.replay`
    instead.
    """

    delta_ns: Any
    drive: Vec3 | None
    skipped: Any
    windowed: Any
    def feed(self, delta_ns: int | None = None, drive: Vec3 | None = None, feed_drive: bool = False) -> Any:
        """Feeds the next frame: its time step in nanoseconds (None: the
        clock's) and, with `feed_drive`, the default vehicle controls
        (`drive` None: drive none).
        """
        ...
    def skip_video(self, skip: bool | None = None) -> Any:
        """Whether this frame skips a skippable full-screen video (instead of
        the live input deciding); None gives it back to the input.
        """
        ...
    def restart(self) -> Any:
        """Starts the simulation over once this frame's writes are applied:
        fresh physics worlds, no carried-over time, sounds and videos
        stopped, `ctx.resources` emptied. Load the scene again in the same
        frame (`ctx.scene.load`).
        """
        ...

class AudioSource:
    """A sound attached to an entity: what Oberon's Inspector calls an Audio
    Source. `clip` is a sound file (`.ogg`, `.wav`, `.mp3`, `.flac`),
    relative to the scene's folder. Behaviour scripts start it with
    `entity.audio.play()`; `play_on_start` starts it with the scene.
    `spatial` sources fade out with distance from the camera (silent at
    `range` metres) and pan left/right.

    ```python
    at.Entity("Radio").add(at.Transform()).add(
    at.AudioSource("sounds/music.ogg", looping=True, play_on_start=True))
    ```
    """

    def __init__(self, clip: str, volume: float = 1.0, pitch: float = 1.0, looping: bool = False, play_on_start: bool = False, spatial: bool = False, range: float = 20.0) -> None:
        """Creates an audio source."""
        ...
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
    def __repr__(self) -> str: ...

class NetSession:
    """One machine's side of a network game: offline, hosting, connecting or
    a client. Call `update(dt)` at the start of a frame (it returns what
    happened) and `flush()` at the end (it sends what the frame queued).

    Events are tuples: `("connected", me)`, `("player_joined", id, name)`,
    `("player_left", id, name, reason)`, `("disconnected", reason)` and
    `("message", sender, name, data)`, with `data` as bytes.
    """

    def __init__(self) -> None:
        """An offline session."""
        ...
    def host(self, port: int = 7777, max_players: int = 4, name: str = "", game: str = "", version: str = "", memory: bool = False, dedicated: bool = False, relay: str | None = None) -> None:
        """Starts hosting on UDP `port` (0 picks a free one; see `port`), or on
        the in-process network when `memory` is true. Players must have the
        same `game` and `version`. Failure (a port in use) arrives as a
        `"disconnected"` event. `dedicated`: the server isn't a player (a
        dedicated server): it isn't in `players`, gets no `"player_joined"`
        for itself, and `max_players` counts only those who join.
        `relay`: host through the relay at that address instead
        (`automata-cli relay`; `port` and `memory` don't apply), which gives
        the game a join code (`code`).
        """
        ...
    @property
    def code(self) -> str | None: ...
    def search_lan(self, on: bool = True, game: str = "", version: str = "", memory: bool = False) -> None:
        """Starts (or with `on=False`, stops) looking for `game`'s servers on
        the local network: hosts on ports 7777 to 7786, here and on the
        LAN (`memory`: the in-process network). Each `update` advances it;
        `lan_games` lists what it found. Hosting or joining stops it.
        """
        ...
    @property
    def searching_lan(self) -> bool: ...
    @property
    def lan_games(self) -> list[tuple[str, str, int, int, bool, bool, float]]: ...
    @property
    def dedicated(self) -> bool: ...
    def join(self, address: str, name: str = "", game: str = "", version: str = "", relay: str | None = None) -> Any:
        """Joins the game at `address`: `"192.168.1.20:7777"`, a host name
        (port 7777 unless given), `"memory:<port>"`, or a join code
        (`"ABCD-12"`) on the relay at `relay` (or `"ABCD-12@relay"`).
        """
        ...
    def host_steam(self, me: int, max_players: int = 4, name: str = "", game: str = "", version: str = "", dedicated: bool = False) -> None:
        """Hosts over Steam networking as the Steam user `me` (this machine's
        Steam ID; see `automata.steam`). Players join with `join_steam` and
        this ID. The packets go through `steam_take`, `steam_deliver` and
        `steam_failed`, which the game's Steam binding calls each frame.
        """
        ...
    def join_steam(self, me: int, host: int, name: str = "", game: str = "", version: str = "") -> Any:
        """Joins the game the Steam user `host` hosts over Steam, as the Steam
        user `me`.
        """
        ...
    def steam_take(self) -> list[tuple[int, bytes]]:
        """The packets for Steam to send since the last call, as
        `(steam_id, bytes)` (empty when no game went over Steam).
        """
        ...
    def steam_deliver(self, sender: int, packet: Any) -> Any:
        """A packet Steam received from the Steam user `sender`."""
        ...
    def steam_failed(self, user: int, reason: str = "") -> Any:
        """Steam gave up on the session with the Steam user `user`, for
        `reason`.
        """
        ...
    @property
    def steam_me(self) -> int | None: ...
    @property
    def steam_host(self) -> int | None: ...
    def leave(self, quiet: bool = False) -> Any:
        """Leaves the game (a host closes it for everyone). `quiet`: without
        the `"disconnected"` event.
        """
        ...
    def kick(self, player: int) -> bool:
        """The host drops a player; whether there was one."""
        ...
    def send(self, name: str, data: Any, to: Any | None = None, reliable: bool = True) -> None:
        """Sends `data` (bytes) as message `name` to `to`: `"all"` (the
        default, you included), `"others"`, `"server"` or a player id.
        """
        ...
    def update(self, dt: float) -> list[tuple[Any, ...]]:
        """Advances `dt` seconds, takes in what arrived, and returns the
        events (see the class docs).
        """
        ...
    def flush(self) -> Any:
        """Sends what this frame queued."""
        ...
    def simulate(self, latency: float = 0.0, jitter: float = 0.0, loss: float = 0.0, duplicate: float = 0.0) -> Any:
        """Makes what this session sends arrive late (`latency`, plus or minus
        `jitter` seconds), get lost (`loss`, 0 to 1) or arrive twice
        (`duplicate`), for trying a game over a bad connection. All zero
        turns it off.
        """
        ...
    def set_timeout(self, seconds_: float) -> None:
        """How many seconds of silence drop a connection (5 by default)."""
        ...
    @property
    def mode(self) -> str: ...
    @property
    def me(self) -> int: ...
    @property
    def players(self) -> list[tuple[int, str]]: ...
    @property
    def port(self) -> int | None: ...
    def rtt(self, player: int | None = None) -> float:
        """The round-trip time in seconds: to the server (a client) or to
        `player` (the host).
        """
        ...
    @property
    def bandwidth(self) -> Vec2: ...
    def __repr__(self) -> str: ...

class NetRelay:
    """A relay for join codes (`automata-cli relay` in Python): hosts get a
    code from it and players join with the code, with no ports opened on
    their routers. Call `update()` often (every few milliseconds); what
    arrives waits for it. Not in the web build, which can't run servers.
    """

    def __init__(self, port: int = ..., memory: bool = False) -> None:
        """A relay on UDP `port` and WebSockets on the same TCP port (`0`
        picks a free one; see `port`), or on the in-process network
        (`memory:<port>`) when `memory` is true.
        """
        ...
    def update(self) -> list[str]:
        """Passes on what arrived; returns what happened since the last call
        (games opening and closing), as lines for a log.
        """
        ...
    @property
    def port(self) -> int: ...
    @property
    def games(self) -> int: ...
    @property
    def players(self) -> int: ...
    def __repr__(self) -> str: ...

class NetworkObject:
    """Marks an entity as part of the network game, copied to every player:
    what Oberon's Inspector calls Network. `authority` is `"server"` (the
    server simulates it: enemies, doors, the score), `"owner"` (the
    player who owns it does: their avatar) or `"predicted"` (the server
    moves it from its owner's inputs and the owner predicts it: a
    competitive game's avatar, with a Character Controller). `transform`,
    `velocity` and `animation` choose what's copied, `attributes` names
    the attributes copied, and `max_speed` (metres per second, 0 for none)
    stops owners moving their objects faster, or teleporting them (for
    predicted ones, walking faster). `range` (metres, 0 for everywhere)
    only sends it to players with something of theirs that close.

    Spawn owned objects on the server with
    `ctx.scene.spawn("prefabs/player.prefab", owner=player)`.

    ```python
    at.Entity("Door").add(at.NetworkObject(attributes=["open"]))
    ```
    """

    def __init__(self, authority: str = "server", transform: bool = True, velocity: bool = False, animation: bool = True, attributes: list[str] = [], max_speed: float = 0.0, range: float = 0.0) -> None:
        """Creates the component."""
        ...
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
    def __repr__(self) -> str: ...

class VideoPlayer:
    """A video attached to an entity: what Oberon's Inspector calls a Video
    Player. `clip` is an AV1 video (`.webm`, `.mkv` or `.ivf`) relative to
    the scene's folder; a `WebM`'s Vorbis sound plays with it. `target` is
    `"screen"` (full screen, under the HUD: intros and cutscenes) or
    `"mesh"` (on the entity's mesh: a TV, a cinema screen). Full-screen
    videos are skipped by any key, click, tap or gamepad button while
    `skippable`, and fit the screen by `fit`: `"contain"` (black bars),
    `"cover"` (cropped) or `"stretch"`.

    ```python
    at.Entity("Intro").add(at.VideoPlayer("videos/intro.webm", play_on_start=True))
    ```
    """

    def __init__(self, clip: str, target: str = "screen", play_on_start: bool = False, looping: bool = False, volume: float = 1.0, skippable: bool = True, fit: str = "contain") -> None:
        """Creates a video player."""
        ...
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
    def __repr__(self) -> str: ...

class Video:
    """Plays entities' Video Players (`ctx.video`). States are from the start
    of the frame; requests apply after it.

    ```python
    def update(ctx):
    intro = ctx.scene.find("Intro")
    state = ctx.video.state(intro)
    if state and state["finished"]:
    ...  # on to the menu
    ```
    """

    def play(self, entity: Any) -> None:
        """Starts (or restarts) an entity's Video Player."""
        ...
    def pause(self, entity: Any) -> None:
        """Holds it at the current frame."""
        ...
    def resume(self, entity: Any) -> None:
        """Carries on after a pause."""
        ...
    def stop(self, entity: Any) -> None:
        """Stops it and takes it off the screen (or mesh)."""
        ...
    def skip(self, entity: Any) -> None:
        """Ends it now, as if it had played to the end (`skipped` is set)."""
        ...
    def seek(self, entity: Any, time: float) -> None:
        """Jumps to `time` seconds."""
        ...
    def state(self, entity: Any) -> dict[Any, Any] | None:
        """Where an entity's video is: a dict with `playing`, `paused`,
        `finished`, `skipped`, `time` and `duration`, or None if it hasn't
        been played.
        """
        ...
    def playing(self, entity: Any) -> bool:
        """Whether an entity's video is playing."""
        ...
    @property
    def covering(self) -> bool: ...

class Animation:
    """Which clip an animated model plays: what Oberon's Inspector calls an
    Animation. The model is the entity's `MeshRenderer.model(...)`; `clip`
    names one of its animations (empty: the rest pose). `play_on_start`
    plays it as the scene starts; off, the model holds the clip's first
    frame until a script plays something. `root_motion` lets the clip's own
    travel across the ground move the entity (through its character
    controller, if it has one) instead of sliding the model away from it.
    `graph` names an animation graph (`.anim.ron`) that picks the clips
    from parameters scripts set; then `clip` only matters if it doesn't
    load. `clip_files` lists keyframe clips (`.clip.ron`, see `at.Clip`)
    played next to the model's clips by their file names; they animate the
    entity's properties, so an entity without a model can have an
    Animation with only clip files.

    ```python
    robot = at.Entity("Robot").add(at.Transform()).add(
    at.MeshRenderer.model("models/robot.glb")).add(at.Animation("Idle"))
    hero.add(at.Animation(graph="anims/robot.anim.ron"))
    door.add(at.Animation("door_open", play_on_start=False,
    clip_files=["anims/door_open.clip.ron"]))
    ```
    """

    def __init__(self, clip: str = "", speed: float = 1.0, looping: bool = True, play_on_start: bool = True, root_motion: bool = False, graph: str = "", foot_ik: bool = False, clip_files: list[str] = []) -> None:
        """Creates an animation component."""
        ...
    @property
    def clip_files(self) -> list[str]: ...
    @property
    def foot_ik(self) -> bool: ...
    @property
    def graph(self) -> str: ...
    @property
    def root_motion(self) -> bool: ...
    @property
    def clip(self) -> str: ...
    @property
    def speed(self) -> float: ...
    @property
    def looping(self) -> bool: ...
    @property
    def play_on_start(self) -> bool: ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class Clip:
    """A keyframe clip: tracks of keys that animate an entity's properties by
    path (`transform.position`, `mesh_visual.color`,
    `point_light.intensity`, `attributes.hp`, …), with events. Save it in
    `anims/` as `<name>.clip.ron` and list it in an `at.Animation`'s
    `clip_files`; it then plays by that name like a model's clip.

    Values are numbers, `(x, y, z)` vectors (rotations in degrees),
    `(r, g, b, a)` colours or `True`/`False` (flags step). A key's `ease`
    is how its value travels to the next key's: `"linear"` (the default),
    `"step"`, `"smooth"`, or a tween curve such as `"out_cubic"`.
    `target` names another entity to animate (a child, or any entity by
    name); empty animates the entity playing the clip.

    ```python
    door = (at.Clip(looping=False)
    .key("transform.rotation", 0.0, (0, 0, 0), ease="out_cubic", target="Panel")
    .key("transform.rotation", 1.0, (0, 90, 0), target="Panel")
    .event(1.0, "opened"))
    door.save("anims/door_open.clip.ron")
    ```
    """

    def __init__(self, length: float = 0.0, looping: bool = True) -> None:
        """An empty clip. `length` is in seconds (0: up to the last key or
        event); `looping=False` makes it always play once and hold its last
        frame.
        """
        ...
    @staticmethod
    def load(path: str) -> Clip:
        """Reads a `.clip.ron` file."""
        ...
    def key(self, prop: str, time: float, value: Any, ease: str = "linear", target: str = "") -> Clip:
        """Sets a key: `prop` (a property path) is `value` at `time` seconds,
        going on to the next key with `ease`. A key already at that time is
        replaced. Returns the clip, so calls chain.
        """
        ...
    def event(self, time: float, name: str) -> Clip:
        """Adds an event at `time` seconds: scripts hear
        `"<Entity>:animation:<name>"` as the playhead passes it. Returns
        the clip.
        """
        ...
    def save(self, path: str) -> None:
        """Writes the clip to `path` (a `.clip.ron` file; folders are made).
        It plays by the file's name without `.clip.ron`.
        """
        ...
    def to_ron(self) -> str:
        """The file's text (what `save` writes)."""
        ...
    def sample(self, prop: str, time: float, target: str = "") -> Any:
        """The value of `prop` (on `target`) at `time` seconds, as the engine
        plays it; `None` without such a track.
        """
        ...
    def keys(self, prop: str, target: str = "") -> list[tuple[float, Any, str]]:
        """The keys of `prop` (on `target`): `(time, value, ease)` tuples."""
        ...
    @property
    def tracks(self) -> list[tuple[str, str]]: ...
    @property
    def events(self) -> list[tuple[float, str]]: ...
    @property
    def length(self) -> float: ...
    @property
    def looping(self) -> bool: ...
    @property
    def duration(self) -> float: ...
    def problems(self) -> list[str]:
        """What's wrong with it (what `automata check` would say), as
        sentences; empty when nothing is.
        """
        ...
    @staticmethod
    def eases() -> list[str]:
        """Every ease's name."""
        ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class Cutscene:
    """A cutscene: tracks of camera shots, animation clips, keyframes,
    sounds, video requests, show/hide keys, events, subtitles, fades,
    weather, letterbox bars and other cutscenes, bound to scene entities by
    name. Save it as `<name>.cutscene.ron` and
    play it with a `CutscenePlayer` component or
    `ctx.cutscene.play(path)`. Oberon's Timeline edits the same files.

    Each method adds an item to its track (making the track the first
    time) and returns the cutscene, so calls chain:

    ```python
    intro = (at.Cutscene()
    .fade(0.0, (0, 0, 0, 1)).fade(1.0, (0, 0, 0, 0), ease="out_quad")
    .shot(0.0, eye=(0, 2, 8), target=(0, 1, 0))
    .shot(3.0, eye=(4, 1.6, 3), target=(0, 1.4, 0), blend=1.5, ease="in_out_sine")
    .play(0.5, "Hero", "Wave", fade=0.3)
    .sound(0.0, "music/theme.ogg", fade_in=1.0, keep=True)
    .subtitle(1.0, "intro.hello", 2.5)
    .show(2.0, "Ghost")
    .event(4.0, "door_slam")
    .weather(2.0, "storm", fade=6.0)
    .letterbox(0.0, 0.0).letterbox(1.0, 1.0, ease="in_out_sine")
    .cutscene(5.0, "cutscenes/door_opens.cutscene.ron"))
    intro.save("cutscenes/intro.cutscene.ron")
    ```
    """

    def __init__(self, length: float = 0.0) -> None:
        """An empty cutscene. `length` is in seconds (0: up to its last
        item).
        """
        ...
    @staticmethod
    def load(path: str) -> Cutscene:
        """Reads a `.cutscene.ron` file."""
        ...
    def shot(self, time: float, eye: Vec3 = (0.0, 0.0, 0.0), target: Vec3 = (0.0, 0.0, -1.0), fov: float = 60.0, through: str = "", blend: float = 0.0, ease: str = "linear") -> Cutscene:
        """A camera shot from `time`: from `eye` looking at `target` with a
        `fov`° field of view, or through the entity `through` (its Camera
        3D, or from it along its -Z axis). `blend` seconds travel from the
        previous shot along `ease` (0 cuts).
        """
        ...
    def play(self, time: float, entity: str, clip: str = "", state: str = "", layer: str = "", fade: float = 0.0, speed: float = 1.0, looping: bool = False) -> Cutscene:
        """`entity` plays `clip` from `time` (or goes to its animation
        graph's `state`, on `layer`), crossfading over `fade` seconds.
        """
        ...
    def keyframes(self, clip: Clip, entity: str = "", start: float = 0.0) -> Cutscene:
        """A keyframe clip (`at.Clip`) played from `start` seconds: its tracks
        with an empty target animate `entity`, the others name their own
        (bone tracks don't play in cutscenes).
        """
        ...
    def sound(self, time: float, sound: str, volume: float = 1.0, pitch: float = 1.0, fade_in: float = 0.0, fade_out: float = 0.0, duration: float = 0.0, looping: bool = False, keep: bool = False) -> Cutscene:
        """A sound from `time` (relative to the scene's folder). `duration`
        stops it after that many seconds (0: when it ends, or the cutscene
        does); `keep=True` lets it carry on after the cutscene (music).
        """
        ...
    def video(self, time: float, entity: str, op: str = "play") -> Cutscene:
        """At `time`, `entity`'s Video Player does `op`: `"play"`, `"pause"`,
        `"resume"` or `"stop"`.
        """
        ...
    def show(self, time: float, entity: str) -> Cutscene:
        """Shows `entity` from `time`."""
        ...
    def hide(self, time: float, entity: str) -> Cutscene:
        """Hides `entity` (and what's attached under it) from `time`."""
        ...
    def event(self, time: float, name: str) -> Cutscene:
        """An event at `time`: scripts hear `cutscene:<name>`."""
        ...
    def subtitle(self, time: float, text: str, duration: float) -> Cutscene:
        """A subtitle from `time` for `duration` seconds: a key of the
        project's string tables (`ctx.tr`), or the text itself.
        """
        ...
    def fade(self, time: float, color: tuple[float, float, float, float], ease: str = "linear") -> Cutscene:
        """A fade key: at `time` the screen is covered by `color` (RGBA; alpha
        0 is clear, 1 covered), travelling to the next key along `ease`.
        """
        ...
    def weather(self, time: float, preset: str, fade: float = 0.0) -> Cutscene:
        """A weather cue: at `time` the scene's weather starts turning to
        `preset` (`"clear"`, `"rain"`, `"storm"`, `"snow"`, `"sandstorm"`,
        `"fog"` or `"windy"`), taking `fade` seconds.
        """
        ...
    def letterbox(self, time: float, amount: float, ease: str = "linear") -> Cutscene:
        """A letterbox key: at `time` the cinema bars are `amount` of the way
        in (0 none, 1 a 2.39:1 picture), travelling to the next key along
        `ease`. They're drawn under the subtitles.
        """
        ...
    def cutscene(self, start: float, file: str) -> Cutscene:
        """Another cutscene, played from `start` on this one's clock: its
        shots, sounds, events and the rest happen as if they were this
        one's, moved `start` seconds on; skipping lands its end too.
        `file` is relative to the scene's folder, like a Cutscene Player's.
        """
        ...
    def letterbox_at(self, time: float) -> float:
        """How far the letterbox bars are in at `time` (0 to 1)."""
        ...
    def expanded(self, folder: str | None = None) -> tuple[Cutscene, list[str]]:
        """The cutscene as it plays, with its inner cutscenes read and joined
        in (their files relative to `folder`; the asset root when omitted),
        and a list of what went wrong (missing files, a cutscene inside
        itself...). Its `fade_at`, `letterbox_at`, `subtitle_at` and
        `duration` are what a player sees.
        """
        ...
    def weather_at(self, time: float, base: Any | None = None) -> dict[Any, Any] | None:
        """The weather its cues make at `time` (a dict of weather fields),
        starting from `base` (a preset name or fields dict; clear when
        omitted). `None` without weather cues.
        """
        ...
    def save(self, path: str) -> None:
        """Writes the cutscene to `path` (a `.cutscene.ron` file; folders are
        made).
        """
        ...
    def to_ron(self) -> str:
        """The file's text (what `save` writes)."""
        ...
    @property
    def length(self) -> float: ...
    @length.setter
    def length(self, value: float) -> None: ...
    @property
    def duration(self) -> float: ...
    @property
    def tracks(self) -> list[tuple[str, str]]: ...
    @property
    def entities(self) -> list[str]: ...
    def fade_at(self, time: float) -> tuple[float, float, float, float] | None:
        """The fade covering the screen at `time` (RGBA), or `None`."""
        ...
    def subtitle_at(self, time: float) -> str | None:
        """The subtitle showing at `time`, or `None`."""
        ...
    def problems(self) -> list[str]:
        """What's wrong with it (what `automata check` would say), as
        sentences; empty when nothing is.
        """
        ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class CutscenePlayer:
    """Plays a cutscene file: with the scene (`play_on_start=True`) or when a
    script asks (`ctx.cutscene.play(file)` plays it on this entity). The
    player can skip it (Enter, Space, a gamepad's Start or A) while
    `skippable`; while it plays, `hold_input` keeps the input from scripts
    and the built-in controls.

    ```python
    at.Entity("Intro").add(at.CutscenePlayer("cutscenes/intro.cutscene.ron", play_on_start=True))
    ```
    """

    def __init__(self, file: str, play_on_start: bool = False, skippable: bool = True, hold_input: bool = True) -> None:
        """Creates a cutscene player."""
        ...
    @property
    def file(self) -> str: ...
    @property
    def play_on_start(self) -> bool: ...
    @property
    def skippable(self) -> bool: ...
    @property
    def hold_input(self) -> bool: ...
    def __repr__(self) -> str: ...

class Hidden:
    """Keeps an entity (and what's attached under it) out of the picture and
    out of raycasts and other physics queries; its colliders still block.
    Scripts show it with `entity.visible = True`, cutscenes with a
    Visibility track.

    ```python
    at.Entity("Ghost").add(at.MeshRenderer.cube()).add(at.Hidden())
    ```
    """

    def __init__(self) -> None:
        """The marker."""
        ...
    def __repr__(self) -> str: ...

class FrameCutscene:
    """`ctx.cutscene` in the update callback: the cutscene playing (as of the
    start of the frame), its fade and subtitle, recent news, and requests
    to play, skip or stop (applied after the callback).

    News is `(seq, path, channel)`: `channel` is `"started"`, an event's
    name, `"skipped"`, `"stopped"` or `"finished"`; `seq` grows, so keep the
    last one you handled.
    """

    def play(self, path: str, skippable: bool = True, hold_input: bool = True) -> None:
        """Plays the cutscene file `path` (stopping any playing). Raises when
        the file is missing or isn't a cutscene.
        """
        ...
    def skip(self) -> Any:
        """Jumps the playing cutscene to its end state."""
        ...
    def stop(self) -> Any:
        """Stops the playing cutscene where it is."""
        ...
    @property
    def playing(self) -> bool: ...
    @property
    def path(self) -> str | None: ...
    @property
    def time(self) -> float: ...
    @property
    def length(self) -> float: ...
    @property
    def skippable(self) -> bool: ...
    @property
    def holds_input(self) -> bool: ...
    @property
    def fade(self) -> tuple[float, float, float, float] | None: ...
    @property
    def subtitle(self) -> str | None: ...
    @property
    def letterbox(self) -> float: ...
    @property
    def news(self) -> list[tuple[int, str, str]]: ...
    def __repr__(self) -> str: ...

class FrameWeather:
    """`ctx.weather`: the scene's weather now (as of the start of the frame)
    and where it's heading, and changes to it (applied after the
    callback).
    """

    def set(self, preset: Any | None = None, fade: float = 0.0, **fields: Any) -> None:
        """Fades the weather to the preset `preset` (``"clear"``, ``"rain"``,
        ``"storm"``, ``"snow"``, ``"sandstorm"``, ``"fog"``, ``"windy"``)
        over `fade` seconds, with any fields given as keywords set over it
        (``ctx.weather.set("rain", fade=5, wetness=0.3)``). Without a
        preset, the fields change the weather it's heading to.
        `preset` may also be an `at.Weather`.
        """
        ...
    def clear(self, fade: float = 0.0) -> None:
        """Fades to clear skies over `fade` seconds."""
        ...
    @property
    def current(self) -> dict[Any, Any]: ...
    @property
    def target(self) -> dict[Any, Any]: ...
    @property
    def preset(self) -> str | None: ...
    @property
    def fade_left(self) -> float: ...
    @property
    def fading(self) -> bool: ...
    @property
    def strikes(self) -> int: ...
    @staticmethod
    def presets() -> list[str]:
        """The preset names."""
        ...
    @staticmethod
    def fields() -> list[str]:
        """The field names a weather has."""
        ...
    def __repr__(self) -> str: ...

class Weather:
    """A weather: how much rain, snow, dust, wetness, snow cover, wind,
    gusts, clouds, haze (and its colour), fog banks, dimming and lightning
    there is, each 0 (none) to 1. Made from a preset with fields set over
    it, or from a dict; immutable (`replace` makes a changed copy). Taken
    wherever a weather is: `at.Environment(weather=...)`,
    `ctx.weather.set(...)`, `Cutscene.weather_at(base=...)`.

    ```python
    squall = at.Weather("storm", lightning=0.2, haze=0.3)
    squall.rain            # 1.0
    squall.preset          # None: it isn't exactly a preset any more
    ctx.weather.set(squall, fade=8)
    ```
    """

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
    def __init__(self, preset: Any | None = None, **fields: Any) -> None:
        """`preset` is a preset's name, a dict of fields, another `Weather`,
        or `None` (clear skies); keywords set fields over it.
        """
        ...
    def __getattr__(self, name: str) -> Any:
        """A field by name: `w.rain`, `w.haze_color` (an `(r, g, b)`)."""
        ...
    @property
    def preset(self) -> str | None: ...
    @property
    def is_clear(self) -> bool: ...
    def replace(self, **fields: Any) -> Weather:
        """A copy with the fields given as keywords changed."""
        ...
    def lerp(self, other: Weather, t: float) -> Weather:
        """The weather `t` (0 to 1) of the way to `other` (straight, not
        eased; a haze colour fades in from nothing).
        """
        ...
    def to_dict(self) -> dict[Any, Any]:
        """Its fields as a dict."""
        ...
    @staticmethod
    def presets() -> list[str]:
        """The preset names."""
        ...
    @staticmethod
    def fields() -> list[str]:
        """The field names."""
        ...
    def __repr__(self) -> str: ...

class FogVolume:
    """A box of fog placed in the scene (a misty hollow, steam over a pool, a
    smoky room): `size` metres across, centred on the entity (scaled by its
    transform), `density` fog per metre inside, lit by the scene's ambient
    light, thinning toward its top by `falloff` (0 even, 1 gone at the top).

    ```python
    at.Entity("Hollow mist").add(at.Transform(position=(0, 1, 0))).add(
    at.FogVolume(size=(20, 3, 20), density=0.2))
    ```
    """

    def __init__(self, size: Vec3 = (10.0, 3.0, 10.0), density: float = 0.15, color: Vec3 = (0.75, 0.78, 0.82), falloff: float = 0.5, enabled: bool = True) -> None: ...
    @property
    def size(self) -> Vec3: ...
    @property
    def density(self) -> float: ...
    @property
    def color(self) -> Vec3: ...
    @property
    def falloff(self) -> float: ...
    @property
    def enabled(self) -> bool: ...
    def __repr__(self) -> str: ...

class Attach:
    """Follows a bone of another entity's animated model: a sword in a hand,
    a hat on a head. The entity's `Transform` is then where it sits in the
    bone's space; it keeps its own size.

    ```python
    sword = at.Entity("Sword").add(at.Transform(rotation=...)).add(
    at.MeshRenderer.model("models/sword.glb")).add(at.Attach("Robot", "Palm2.R"))
    ```
    """

    def __init__(self, to: str, bone: str = "") -> None:
        """Follows `bone` of the entity named `to` (no bone: the entity itself)."""
        ...
    @property
    def to(self) -> str: ...
    @property
    def bone(self) -> str: ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class NavAgent:
    """An entity that finds its own way around the navigation mesh (what
    Oberon's Inspector calls a Nav Agent). Scripts send it somewhere with
    `entity.nav.go(target)`; it walks the shortest way, steering round
    corners and other agents and taking jump links. With a
    `CharacterController` it moves through the controller (and falls);
    otherwise it glides `hover` metres above the mesh.

    ```python
    at.Entity("Robot").add(at.Transform()).add(at.NavAgent(speed=3.0, radius=0.4))
    ```
    """

    def __init__(self, speed: float = 3.5, acceleration: float = 12.0, radius: float = 0.4, hover: float = 0.0, stop_distance: float = 0.1, avoid: bool = True, turn: bool = True) -> None:
        """`speed` is the top speed (m/s), `acceleration` how quickly it gets
        there and turns (m/s²), `radius` the room it takes among other
        agents (m), `hover` how high a non-character floats above the
        mesh (m), `stop_distance` how near counts as arrived (m); `avoid`
        steers clear of other agents and `turn` faces where it's going.
        """
        ...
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
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class Ragdoll:
    """An animated model that can go limp (what Oberon's Inspector calls a
    Ragdoll): physics throws its skeleton about, one capsule per big bone
    joined at the knees, elbows, hips and so on, worked out from the
    model. Switching it off blends back to the animation over
    `blend_time` seconds, the entity standing where the hips came down.

    `active` starts it limp, `mass` is the whole body's (kg), `stiffness`
    (0 to 1) how hard the joints hold the pose it had when it went limp.

    ```python
    at.Entity("Robot").add(at.MeshRenderer.model("robot.glb")).add(at.Animation("Idle")).add(at.Ragdoll(mass=80))
    ```
    """

    def __init__(self, active: bool = False, mass: float = 70.0, stiffness: float = 0.0, blend_time: float = 0.5) -> None: ...
    @property
    def active(self) -> bool: ...
    @property
    def mass(self) -> float: ...
    @property
    def stiffness(self) -> float: ...
    @property
    def blend_time(self) -> float: ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class SpriteClip:
    """A named run of sprite-sheet frames, ``first`` to ``last`` (inclusive),
    played at ``fps``; ``looping=False`` holds the last frame.

    ```python
    at.SpriteClip("run", 4, 9, fps=12)
    ```
    """

    def __init__(self, name: str, first: int = 0, last: int | None = None, fps: float = 10.0, looping: bool = True) -> None: ...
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
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class Sprite:
    """A 2D image on the entity: centred on its position, turned by its Z
    rotation, ``size`` world units (times its scale). Empty ``image`` draws
    a plain ``color`` rectangle.

    A sprite sheet is ``columns × rows`` equal frames (counted left to
    right, top to bottom); ``frame`` picks one and ``clips`` animate them —
    ``play`` names the clip that starts on its own, and behaviour scripts
    switch with ``entity.sprite.play("run")``.

    ``layer`` orders sprites (higher draws on top, then higher Z);
    ``pixelated`` keeps pixel art crisp. Sprites draw through the scene's
    ``Camera2D``.

    ```python
    at.Entity("Hero").add(at.Transform(position=(0, 2, 0))).add(
    at.Sprite("art/hero.png", columns=4, rows=2, play="idle",
    clips=[at.SpriteClip("idle", 0, 3, fps=6), at.SpriteClip("run", 4, 7, fps=12)]))
    ```
    """

    def __init__(self, image: str = "", size: Vec2 = (1.0, 1.0), color: Any = (1.0, 1.0, 1.0, 1.0), flip_x: bool = False, flip_y: bool = False, pixelated: bool = True, layer: int = 0, columns: int = 1, rows: int = 1, frame: int = 0, clips: list[Any] = [], play: str = "") -> None: ...
    @property
    def image(self) -> str: ...
    @property
    def size(self) -> Vec2: ...
    @property
    def color(self) -> Any: ...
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
    def clips(self) -> list[SpriteClip]: ...
    @property
    def play(self) -> str: ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class AutoTile:
    """16 tiles of a tileset painted as one: each cell picks its tile from
    which neighbours (up, right, down, left) hold the same auto-tile. The
    tiles follow each other from ``first``, ordered by the neighbour mask
    ``up·1 + right·2 + down·4 + left·8``.

    With ``rules`` (a ``.rules.ron`` file, see ``TileRules``) it's a rule
    tile instead: 8-neighbour patterns, the 47-tile blob set, random
    variants and animation.
    """

    def __init__(self, name: str, first: int = 0, rules: str = "") -> None: ...
    @property
    def rules(self) -> str: ...
    @property
    def name(self) -> str: ...
    @property
    def first(self) -> int: ...
    def __repr__(self) -> str: ...

class TileRule:
    """One rule of a ``TileRules``: a ``pattern`` over a cell's 8 neighbours,
    three rows of three, top first. ``#`` means that neighbour holds the
    same rule tile, ``.`` that it doesn't and ``?`` either; the middle is
    the cell itself. A matching rule shows one of ``tiles`` (tileset tiles
    counting from 0): picked at random by ``weights`` but always the same
    for a cell, or with ``fps`` played as an animation. ``turns`` also
    matches the pattern turned (each quarter turn clockwise) and
    ``mirror`` mirrored left to right; the tile is drawn turned to match.

    ```python
    at.TileRule(["?.?", "#*#", "?#?"], [1, 2, 3], weights=[6, 1, 1])
    ```
    """

    def __init__(self, pattern: list[str], tiles: list[int], weights: list[float] = [], fps: float = 0.0, turns: bool = False, mirror: bool = False) -> None: ...
    @property
    def pattern(self) -> list[str]: ...
    @property
    def tiles(self) -> list[int]: ...
    @property
    def weights(self) -> list[float]: ...
    @property
    def fps(self) -> float: ...
    @property
    def turns(self) -> bool: ...
    @property
    def mirror(self) -> bool: ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class TileRules:
    """A rule tile's rules, saved as a ``.rules.ron`` file next to the
    tileset and used by ``AutoTile(name, rules="ground.rules.ron")``. The
    first rule that matches a cell's neighbours picks its tile;
    ``fallback`` shows when none does. ``edges_join`` counts the outside of
    the map as the same tile.

    ```python
    at.TileRules.blob47("Ground", first=0).save("tiles/ground.rules.ron")
    at.TileRules.animated("Water", [40, 41, 42, 43], fps=6)
    ```
    """

    def __init__(self, name: str, rules: list[Any] = [], fallback: int | None = None, edges_join: bool = False) -> None: ...
    @staticmethod
    def blob47(name: str, first: int = 0) -> TileRules:
        """The 47-tile blob set: tile ``first + i`` for the ``i``-th of
        ``TileRules.blob47_masks()``, so every cell gets its edges and
        inner corners.
        """
        ...
    @staticmethod
    def blob47_masks() -> list[int]:
        """The blob set's 47 neighbour masks in tile order (N 1, NE 2, E 4,
        SE 8, S 16, SW 32, W 64, NW 128; a corner counts only with both its
        sides).
        """
        ...
    @staticmethod
    def random(name: str, tiles: list[int], weights: list[float] = []) -> TileRules:
        """One rule that picks among ``tiles`` at random by ``weights``."""
        ...
    @staticmethod
    def animated(name: str, tiles: list[int], fps: float = 6.0) -> TileRules:
        """One rule that plays ``tiles`` at ``fps``."""
        ...
    @staticmethod
    def load(path: str) -> TileRules:
        """Reads a ``.rules.ron`` file."""
        ...
    def save(self, path: str) -> None:
        """Writes the rules as a ``.rules.ron`` file."""
        ...
    @property
    def name(self) -> str: ...
    @property
    def rules(self) -> list[TileRule]: ...
    @property
    def fallback(self) -> int | None: ...
    @property
    def edges_join(self) -> bool: ...
    def tiles(self) -> list[int]:
        """Every tile the rules can show."""
        ...
    def resolve(self, neighbours: tuple[bool, ...], at: tuple[int, int] = (0, 0), time: float = 0.0) -> tuple[int, bool, bool, bool] | None:
        """The tile and its turn for a cell whose ``neighbours`` (8 bools, top
        row left to right, then left, right, then the bottom row) hold the
        same tile: ``(tile, flip_x, flip_y, rotate)``, or None.
        """
        ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class Tilemap:
    """A grid of tiles cut from one ``tileset`` image (``columns × rows``
    tiles), ``width × height`` cells of ``tile_size`` world units starting
    at the entity's position (the bottom-left corner) and growing right and
    up. Solid for 2D physics while ``collide`` is on.

    A cell is 0 (empty), ``n`` (tileset tile ``n - 1``, counting left to
    right, top to bottom) or ``-n`` (auto-tile ``n - 1``: edges and corners
    picked from the neighbours). Edits return a changed copy:

    ```python
    level = at.Tilemap.from_rows(
    ["..........",
    "....##....",
    "##########"],
    legend={"#": -1}, tileset="art/tiles.png", columns=8, rows=4,
    autotiles=[at.AutoTile("Ground", first=16)])
    level = level.set(0, 2, 5)
    ```
    """

    def __init__(self, width: int = 16, height: int = 9, tileset: str = "", columns: int = 1, rows: int = 1, tile_size: float = 1.0, autotiles: list[Any] = [], color: Any = (1.0, 1.0, 1.0, 1.0), pixelated: bool = True, layer: int = 0, collide: bool = True, collision_layer: str = "", one_way: list[int] = []) -> None: ...
    @staticmethod
    def from_rows(rows_text: list[str], legend: dict[str, int], tileset: str = "", columns: int = 1, rows: int = 1, tile_size: float = 1.0, autotiles: list[Any] = [], color: Any = (1.0, 1.0, 1.0, 1.0), pixelated: bool = True, layer: int = 0, collide: bool = True, collision_layer: str = "", one_way: list[int] = []) -> Tilemap:
        """A map drawn as text, top row first; each character is looked up in
        ``legend`` (anything missing is empty). Other keywords as for
        ``Tilemap(...)``.
        """
        ...
    def get(self, x: int, y: int) -> int:
        """The cell at ``(x, y)`` (0 outside the map); a flipped or turned
        tile reads as its tile (``orientation_at`` says how it's turned).
        """
        ...
    def tile_at(self, x: int, y: int) -> int | None:
        """The tileset tile cell ``(x, y)`` shows, auto-tiles worked out
        (None when empty).
        """
        ...
    def set(self, x: int, y: int, value: int, flip_x: bool = False, flip_y: bool = False, rotate: bool = False) -> Tilemap:
        """A copy with cell ``(x, y)`` set to ``value``: a tile mirrored with
        ``flip_x`` / ``flip_y`` and then turned a quarter turn clockwise
        with ``rotate`` (auto-tiles aren't turned).
        """
        ...
    def fill(self, start: tuple[int, int], end: tuple[int, int], value: int, flip_x: bool = False, flip_y: bool = False, rotate: bool = False) -> Tilemap:
        """A copy with every cell from ``start`` to ``end`` (inclusive) set
        (turned like :meth:`set`).
        """
        ...
    def orientation_at(self, x: int, y: int) -> tuple[bool, bool, bool]:
        """How cell ``(x, y)``'s tile lies: ``(flip_x, flip_y, rotate)``."""
        ...
    def region(self, start: tuple[int, int], end: tuple[int, int]) -> list[list[int]]:
        """The cells from ``start`` to ``end`` (inclusive) as rows, top row
        first, for :meth:`stamp` (turned tiles keep their bits).
        """
        ...
    def stamp(self, at: tuple[int, int], rows: list[list[int]]) -> Tilemap:
        """A copy with ``rows`` (top row first, as :meth:`region` gives them)
        painted with their bottom-left cell at ``at``; ``0`` leaves a cell
        as it is.
        """
        ...
    def resize(self, width: int, height: int) -> Tilemap:
        """A copy resized, keeping what's painted at the bottom-left."""
        ...
    def cell_at(self, x: float, y: float) -> tuple[int, int]:
        """The cell holding the map-local point ``(x, y)``."""
        ...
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
    def collision_layer(self) -> str: ...
    @property
    def one_way(self) -> list[int]: ...
    def with_one_way(self, values: list[int]) -> Tilemap:
        """A copy where these cell values are one-way platforms (``[]`` for
        none).
        """
        ...
    @property
    def layer(self) -> int: ...
    @property
    def autotiles(self) -> list[AutoTile]: ...
    @property
    def filled(self) -> int: ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class CameraFollow2D:
    """Makes the entity's ``Camera2D`` follow the entity named ``target``:
    it eases after it (``smoothing`` seconds of lag, 0 to stick), lets it
    move about a ``dead_zone`` (half sizes) without moving, looks at it
    plus ``offset``, and keeps the view inside ``bounds`` (``(min_x, min_y,
    max_x, max_y)``, assuming a 16:9 window) when given.

    ```python
    at.Entity("Camera").add(at.Transform()).add(at.Camera2D(half_height=6)).add(
    at.CameraFollow2D("Player", smoothing=0.2, bounds=(0, 0, 120, 30)))
    ```
    """

    def __init__(self, target: str = "Player", offset: Vec2 = (0.0, 1.0), smoothing: float = 0.15, dead_zone: Vec2 = (0.5, 0.5), bounds: tuple[float, float, float, float] | None = None) -> None: ...
    @property
    def target(self) -> str: ...
    @property
    def offset(self) -> Vec2: ...
    @property
    def smoothing(self) -> float: ...
    @property
    def dead_zone(self) -> Vec2: ...
    @property
    def bounds(self) -> tuple[float, float, float, float] | None: ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class Layer2D:
    """One 2D layer of a ``Layers2D``: a name and look for draw layer
    ``order`` (the ``layer`` of sprites and tilemaps). ``opacity`` fades
    everything on it; ``parallax`` is how much of the camera's movement it
    follows across and up (1 moves with the level, 0 stays on screen, a
    far sky is about 0.2) from ``origin``; ``repeat_x`` repeats each sprite
    and map side by side to fill the view. ``hidden`` and ``locked`` are
    for the editor only.
    """

    def __init__(self, name: str, order: int = 0, opacity: float = 1.0, parallax: Vec2 = (1.0, 1.0), origin: Vec2 = (0.0, 0.0), repeat_x: bool = False, hidden: bool = False, locked: bool = False) -> None: ...
    @property
    def name(self) -> str: ...
    @property
    def order(self) -> int: ...
    @property
    def opacity(self) -> float: ...
    @property
    def parallax(self) -> Vec2: ...
    @property
    def origin(self) -> Vec2: ...
    @property
    def repeat_x(self) -> bool: ...
    @property
    def hidden(self) -> bool: ...
    @property
    def locked(self) -> bool: ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class Layers2D:
    """A scene's 2D layers, kept on one entity (Oberon calls it "Layers"):

    ```python
    at.Entity("Layers").add(at.Layers2D([
    at.Layer2D("Sky", order=-10, parallax=(0.2, 0.1), repeat_x=True),
    at.Layer2D("Ground", order=0),
    ]))
    ```
    """

    def __init__(self, layers: list[Any] = []) -> None: ...
    @property
    def layers(self) -> list[Layer2D]: ...
    def get(self, name: str) -> Layer2D | None:
        """The layer called ``name``, or None."""
        ...
    def __len__(self) -> int: ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class BlockFace:
    """How one side of a block looks: its own material and where its texture
    sits. ``offset`` slides the texture in repeats; ``scale`` 2 makes it
    twice as big.
    """

    def __init__(self, material: str = "", offset: Vec2 = (0.0, 0.0), scale: float = 1.0) -> None: ...
    @property
    def material(self) -> str: ...
    @property
    def offset(self) -> Vec2: ...
    @property
    def scale(self) -> float: ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class Block:
    """A blockout shape centred on its entity: ``"box"``, ``"wedge"`` (a ramp,
    high at the back), ``"stairs"``, ``"cylinder"`` or ``"arch"``, ``size``
    metres across (each shape's own default when left out).

    It draws with the entity's ``MeshRenderer`` colour and material (plain
    grey without one) and collides as static scenery unless
    ``collider=False``. A ``subtract=True`` block draws nothing: it cuts its
    shape out of the blocks it overlaps, for doors and windows. Textures
    are placed in the world, one repeat every ``tile`` metres, so they line
    up across blocks; ``faces`` gives sides their own look:

    ```python
    at.Block("box", size=(6, 0.5, 6), faces={"top": at.BlockFace("grass.mat.ron")})
    ```

    Blocks are baked to triangles once, when the scene loads (or the entity
    spawns): nothing is rebuilt while the game runs.
    """

    def __init__(self, kind: str = "box", size: Vec3 | None = None, *, steps: int = 6, sides: int = 16, thickness: float = 0.5, subtract: bool = False, collider: bool = True, tile: float = 1.0, world_uv: bool = True, faces: dict[str, Any] | None = None) -> None: ...
    @property
    def kind(self) -> str: ...
    @property
    def size(self) -> Vec3: ...
    @property
    def steps(self) -> int | None: ...
    @property
    def sides(self) -> int | None: ...
    @property
    def thickness(self) -> float | None: ...
    @property
    def subtract(self) -> bool: ...
    @property
    def collider(self) -> bool: ...
    @property
    def tile(self) -> float: ...
    @property
    def world_uv(self) -> bool: ...
    @property
    def faces(self) -> dict[str, BlockFace]: ...
    def face(self, side_name: str) -> BlockFace:
        """The look of one side ("top", "front", ...)."""
        ...
    def with_face(self, side_name: str, face: Any) -> Block:
        """This block with ``face`` on ``side``."""
        ...
    def triangle_count(self) -> int:
        """How many triangles the block bakes to on its own (before any cuts)."""
        ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class PrefabBrush:
    """A prefab brush: what Oberon paints copies of prefabs with. Put it on
    an entity (the group); Oberon's Paint brush then drops copies of the
    ``palette`` prefabs onto the terrain and meshes under the cursor, each
    a linked prefab instance attached to the group. Copies are ordinary
    entities: scripts find them, they save with the scene, and moving the
    group moves them all.

    ``palette`` lists prefab files (relative to the scene's folder), or
    ``(path, weight)`` pairs to pick some more often. ``density`` is copies
    per square metre at full strength, ``spacing`` the least distance
    between two, ``turn`` the random turn about up (degrees), ``scale`` the
    random size range, ``align`` how much copies lean with the surface (0
    upright, 1 along its normal), ``offset`` how far they sit above (or,
    negative, sink into) it, and ``max_slope`` the steepest ground they
    land on (degrees).
    """

    def __init__(self, palette: list[Any] | None = None, *, density: float = 0.25, spacing: float = 1.5, turn: float = 360.0, scale: Vec2 = (0.8, 1.2), align: float = 0.0, offset: float = 0.0, max_slope: float = 90.0) -> None: ...
    @property
    def palette(self) -> list[tuple[str, float]]: ...
    @property
    def density(self) -> float: ...
    @property
    def spacing(self) -> float: ...
    @property
    def turn(self) -> float: ...
    @property
    def scale(self) -> Vec2: ...
    @property
    def align(self) -> float: ...
    @property
    def offset(self) -> float: ...
    @property
    def max_slope(self) -> float: ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class WorldStreamer:
    """Streams a big world around the camera: a grid of cells, each its own
    scene file, listed in a world file (`.world.ron`). Cells near the
    camera (or the entity named `focus`) load in the background as it
    comes near and unload behind it; their terrains join at the edges;
    far cells show baked stand-ins (`at.bake_world`). What the player
    changes in a cell (an entity moved, destroyed, hidden, or with other
    attributes) is kept when it unloads, and in saves: a script's
    `ctx.world.save()` puts it in `ctx.save`; a game callback's
    `ctx.world.request_save()` hands it over the next frame. Put it on one entity of the main scene, the one
    with the player, the camera and the sky.
    """

    def __init__(self, file: str, focus: str = "") -> None: ...
    @property
    def file(self) -> str: ...
    @property
    def focus(self) -> str: ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class WorldFile:
    """A world file (`.world.ron`): the grid of cells a big world is made of
    and how they stream. Cell ``(x, z)`` covers ``x * cell_size`` to
    ``(x + 1) * cell_size`` along X (and the same along Z); its scene is
    ``<folder>/<x>_<z>.cell.ron`` next to the world file (`folder`
    defaults to the world file's name without ``.world.ron``). Entities in
    cells are placed in world coordinates.

    ``load_distance`` (0: 1.25 cells) is how near a cell's edge the focus
    comes before it loads; ``unload_distance`` (0: half a cell more) when
    it unloads; ``far_distance`` how far baked stand-ins show (0: none);
    ``spawn_budget_ms`` how long a frame may spend placing a loaded cell's
    entities.
    """

    def __init__(self, cell_size: float = 128.0, cells: list[tuple[int, int]] = [], load_distance: float = 0.0, unload_distance: float = 0.0, far_distance: float = 1000.0, spawn_budget_ms: float = 2.0, folder: str = "") -> None: ...
    @staticmethod
    def load(path: str) -> WorldFile:
        """Reads a world file."""
        ...
    def save(self, path: str) -> None:
        """Writes it to `path` (making its folder if needed)."""
        ...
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
    def cell_scene(self, world_path: str, cell: tuple[int, int]) -> str:
        """The scene file of `cell` for a world file at `world_path`
        (relative paths stay relative).
        """
        ...
    def far_mesh(self, world_path: str, cell: tuple[int, int]) -> str:
        """The far stand-in model of `cell` for a world file at `world_path`."""
        ...
    def cell_at(self, point: Vec3) -> tuple[int, int]:
        """The cell `point` is in."""
        ...
    def cell_bounds(self, cell: tuple[int, int]) -> tuple[Any, ...]:
        """A cell's corners in the XZ plane: ``((min_x, min_z), (max_x, max_z))``."""
        ...
    def cell_centre(self, cell: tuple[int, int]) -> Vec3:
        """The middle of a cell (at height 0)."""
        ...
    def __repr__(self) -> str: ...

class FrameWorld:
    """`ctx.world`: the big world streaming (if the scene has a World
    Streamer): which cells are in, where they load around, and its memory
    for saves.
    """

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
    def focus_on(self, target: Any | None = None) -> None:
        """Loads cells around `target` from the next frame: an entity id, a
        point ``(x, y, z)``, or None for the streamer's own focus.
        """
        ...
    def request_save(self) -> Any:
        """Asks for every world's memory: :meth:`memory` has it next frame."""
        ...
    def memory(self) -> dict[Any, Any] | None:
        """The memory a save asked for last frame, a dict of world file →
        text, or None.
        """
        ...
    def load(self, memory: Any) -> None:
        """Puts back memories from :meth:`memory` (a dict of world file →
        text), after this frame.
        """
        ...
    def forget(self) -> Any:
        """Forgets every change the player made in every world, after this
        frame (a new game).
        """
        ...
    def __repr__(self) -> str: ...

class SnapPoint:
    """A spot on a modular kit piece where other pieces join: a doorway's
    edge, a wall's end. Put it on an entity attached to the piece (a part
    of its prefab). When a piece is dragged in Oberon, its snap points
    jump onto other pieces' points within half a metre. ``kind`` says what
    joins here; points snap when their kinds match (ignoring case) or
    either is empty. A running game ignores snap points.
    """

    def __init__(self, kind: str = "") -> None: ...
    @property
    def kind(self) -> str: ...
    def joins(self, other: SnapPoint) -> bool:
        """Whether this point and ``other`` may join."""
        ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class Navigation:
    """The scene's navigation mesh settings, on one entity (Oberon names it
    "Navigation"): how the walkable floor is worked out from the static
    colliders, and `file`, where Oberon's Bake button saved it (relative
    to the scene). A saved mesh that no longer matches the level, or none
    at all, is baked when the game starts.

    ```python
    at.Entity("Navigation").add(at.Navigation(agent_radius=0.4, jump_distance=0))
    ```
    """

    def __init__(self, file: str = "", agent_radius: float = 0.35, agent_height: float = 1.8, max_climb: float = 0.4, max_slope: float = 45.0, jump_distance: float = 2.5, jump_height: float = 1.2, drop_height: float = 3.0, cell_size: float = 0.2, min_area: float = 0.5) -> None:
        """`agent_radius` keeps the mesh that far from walls, `agent_height`
        is the headroom needed, `max_climb` the highest step walked up,
        `max_slope` the steepest walkable slope (degrees),
        `jump_distance`/`jump_height` the gaps and ledges jumped (0 for
        none), `drop_height` the deepest drop jumped down, `cell_size`
        the detail (smaller is finer but slower), `min_area` the smallest
        island kept (m²).
        """
        ...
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
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class NavLink:
    """A hand-placed shortcut for nav agents: from this entity to the entity
    named `to` (a jump the bake didn't find, a ladder, a teleporter), and
    back too when `two_way`.

    ```python
    at.Entity("LedgeTop").add(at.Transform(position=(4, 3, 0))).add(at.NavLink("LedgeFoot"))
    ```
    """

    def __init__(self, to: str, two_way: bool = True) -> None:
        """Links this entity to the one named `to`."""
        ...
    @property
    def to(self) -> str: ...
    @property
    def two_way(self) -> bool: ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class AnimationRef:
    """A running entity's animation (`view.animation`). Reads show the start
    of the frame; `play`, `stop`, and setting `time` or `speed` apply after
    the update callback returns. With an animation graph, `set`,
    `trigger` and `play_state` steer it (applied the same way).
    """

    def play(self, clip: str, loop: bool, fade: float = 0.0, speed: float | None = None, restart: bool = False) -> None:
        """Plays `clip`, crossfading from the current pose over `fade`
        seconds. Playing the clip that's already playing keeps it going
        unless `restart`. `speed` (if given) sets the playback rate.
        Raises `KeyError` when the model has no such clip.
        """
        ...
    def look_at(self, target: Any | None = None, weight: float = 1.0) -> None:
        """Turns the head to look at `target` (an entity, its name, or a point;
        `None` stops), as far as `weight` (0 to 1). It eases in and out.
        """
        ...
    def reach(self, bone: str, target: Any | None = None, weight: float = 1.0) -> None:
        """Reaches the limb ending at `bone` (a hand, a foot) for `target` (an
        entity, its name, or a point; `None` stops), as far as `weight`.
        """
        ...
    @property
    def foot_ik(self) -> bool: ...
    @foot_ik.setter
    def foot_ik(self, value: bool) -> None: ...
    @property
    def looking(self) -> bool: ...
    @property
    def reaching(self) -> list[str]: ...
    def stop(self, fade: float = 0.0) -> Any:
        """Stops, fading back to the rest pose over `fade` seconds."""
        ...
    @property
    def clip(self) -> str | None: ...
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
    def clips(self) -> list[str]: ...
    @property
    def springs(self) -> bool: ...
    def reset_springs(self) -> Any:
        """Puts the spring bones back at rest, as if the entity had just
        appeared (after moving it somewhere new, say). Big jumps are
        noticed on their own; this is for small ones.
        """
        ...
    @property
    def root_motion(self) -> bool: ...
    @root_motion.setter
    def root_motion(self, value: bool) -> None: ...
    @property
    def recent_events(self) -> list[tuple[int, str, str]]: ...
    def length(self, clip: str | None = None) -> float:
        """A clip's length in seconds (default: the current clip's). Raises
        `KeyError` for an unknown clip.
        """
        ...
    @property
    def graph(self) -> str | None: ...
    @graph.setter
    def graph(self, value: str | None) -> None: ...
    def set(self, name: str, value: Any) -> None:
        """Sets a graph parameter: a number for a float or an int, True or
        False for a bool. Raises `KeyError` for an unknown name and
        `TypeError` for a trigger (use `trigger`).
        """
        ...
    def get(self, name: str) -> Any:
        """A graph parameter's value at the start of the frame: a float, an
        int, or a bool (bools and triggers).
        """
        ...
    def trigger(self, name: str) -> None:
        """Sets a trigger: the next transition that tests it fires (and clears
        it). Raises `KeyError` for an unknown name and `TypeError` for a
        number.
        """
        ...
    def reset_trigger(self, name: str) -> None:
        """Clears a trigger no transition has used yet."""
        ...
    @property
    def parameters(self) -> dict[Any, Any]: ...
    @property
    def state(self) -> str | None: ...
    @property
    def state_time(self) -> float: ...
    @property
    def in_transition(self) -> bool: ...
    @property
    def layers(self) -> list[str]: ...
    def layer_state(self, layer: str) -> str:
        """The state a graph layer is in. Raises `KeyError` for an unknown
        layer.
        """
        ...
    def layer_weight(self, layer: str) -> float:
        """How strongly a graph layer shows over the ones below, 0 to 1."""
        ...
    def set_layer_weight(self, layer: str, weight: float) -> None:
        """Fades a graph layer in or out (0 hides it, 1 shows it fully)."""
        ...
    def play_state(self, state: str, layer: str | None = None, fade: float = 0.0) -> None:
        """Sends a graph layer (default: the first) straight to `state`,
        crossfading over `fade` seconds, whatever its transitions say.
        Raises `KeyError` for an unknown layer or state.
        """
        ...
    def graph_layer_rows(self) -> list[tuple[str, str, float, str | None, float, float, list[str]]]:
        """The graph's layers as `(name, state, time, from, fade, weight,
        states)` rows, for the script runner.
        """
        ...
    def graph_param_rows(self) -> list[tuple[str, str, float]]:
        """The graph's parameters as `(name, kind, value)` rows, for the
        script runner.
        """
        ...
    def __repr__(self) -> str: ...

class Audio:
    """Per-frame audio control, obtained via `ctx.audio`.

    All methods act on the live audio engine immediately. `play` returns a
    sound id usable with the other methods for the rest of the sound's life.
    """

    def play_source(self, entity: Any) -> None:
        """Starts (or restarts) an entity's `AudioSource` after this frame's
        callback.
        """
        ...
    def stop_source(self, entity: Any) -> None:
        """Stops an entity's `AudioSource` after this frame's callback."""
        ...
    def source_playing(self, entity: Any) -> bool:
        """Whether an entity's `AudioSource` was playing at the start of the
        frame.
        """
        ...
    def play_at(self, path: str, volume: float = 1.0, pitch: float = 1.0, position: Vec3 | None = None) -> Any:
        """Plays a sound file once, resolved like `AudioSource` clips (against
        the scene folder). With `position=(x, y, z)` it fades with distance
        from the camera. Missing files are logged, not raised.
        """
        ...
    def play(self, path: str, volume: float = 1.0, loop_: bool = False, playback_rate: float = 1.0, panning: float = 0.0) -> int:
        """Plays a sound file and returns its id.

        `volume` is a linear amplitude (`1.0` = full). `loop_` repeats the
        whole sound. `playback_rate` scales speed and pitch (`1.0` = normal),
        and `panning` is `-1.0` (left) to `1.0` (right).

        Raises `ValueError` if the file cannot be read or decoded.
        """
        ...
    def stop(self, id: int, fade_out: float = 0.0) -> Any:
        """Stops a sound, fading out over `fade_out` seconds (default 0)."""
        ...
    def stop_all(self, fade_out: float = 0.0) -> Any:
        """Stops every live sound, fading out over `fade_out` seconds (default 0)."""
        ...
    def pause(self, id: int, fade: float = 0.0) -> None:
        """Pauses a sound. Raises `KeyError` for an unknown id."""
        ...
    def resume(self, id: int, fade: float = 0.0) -> None:
        """Resumes a paused sound. Raises `KeyError` for an unknown id."""
        ...
    def is_playing(self, id: int) -> bool:
        """Whether the sound is currently playing. `False` for an unknown id."""
        ...
    def position(self, id: int) -> float | None:
        """Playback position in seconds, or `None` for an unknown id."""
        ...
    def seek_to(self, id: int, position: float) -> None:
        """Seeks to `position` seconds. Raises `KeyError` for an unknown id."""
        ...
    def set_volume(self, id: int, volume: float, fade: float = 0.0) -> None:
        """Sets a sound's volume (linear amplitude). Raises `KeyError` for an
        unknown id.
        """
        ...
    def set_playback_rate(self, id: int, rate: float, fade: float = 0.0) -> None:
        """Sets a sound's playback rate. Raises `KeyError` for an unknown id."""
        ...
    def set_panning(self, id: int, panning: float, fade: float = 0.0) -> None:
        """Sets a sound's stereo panning in `-1.0..=1.0`. Raises `KeyError` for
        an unknown id.
        """
        ...
    def set_master_volume(self, volume: float, fade: float = 0.0) -> Any:
        """Sets the master volume (linear amplitude), fading over `fade` seconds."""
        ...
    def sound_count(self) -> int:
        """The number of live sounds (playing or paused)."""
        ...
    def set_low_pass(self, cutoff_hz: float | None = None, fade: float = 0.0) -> Any:
        """Muffles every sound through a low-pass filter at `cutoff_hz` (20 to
        20 000), or lifts it (`None`), fading over `fade` seconds. The
        engine muffles everything by itself while the camera is under
        water.
        """
        ...
    @property
    def low_pass(self) -> float | None: ...
    @property
    def underwater(self) -> bool: ...

class Screen:
    """The screen: size, HUD drawing and the cursor (`ctx.screen`)."""

    @property
    def size(self) -> tuple[int, int]: ...
    @property
    def center(self) -> Vec2: ...
    @property
    def cursor_locked(self) -> bool: ...
    def lock_cursor(self, locked: bool = True) -> Any:
        """Locks (hides and captures) the cursor, or releases it."""
        ...
    def save_picture(self, path: str) -> bool:
        """Asks for a picture of this frame, saved to `path` once the frame is
        drawn: what a save slot keeps beside it (`SaveSlot.thumbnail`). The
        save layer calls this; a game does not have to. Returns whether one
        will be taken.

        The browser build says no: a picture there means reading the drawn
        frame back, and a readback is a wait on a callback the page's own
        event loop runs — inside a frame that loop never gets a turn, so the
        wait never ends and the page hangs instead of saving. A slot on the
        web keeps its values and no picture, which is what a driver with
        nothing to draw answers too.
        """
        ...
    @property
    def graphics(self) -> str: ...
    def set_graphics(self, quality: str) -> None:
        """Switches the graphics quality preset; it takes effect from the next
        frame. Accepts the names above (or an `at.GraphicsQuality`); unknown
        names raise `ValueError`. Headless runs record it but draw nothing.
        """
        ...
    @property
    def render_scale(self) -> float: ...
    def set_render_scale(self, scale: float) -> None:
        """Draws the 3D scene at `scale` of the window and stretches it back
        with the last pass, which is where the frame time comes back on a
        GPU that can't fill the window; `0.5` to `1`, clamped. It takes
        effect from the next frame, and only the `beautiful` preset draws
        below native. Headless runs record it but draw nothing.
        """
        ...
    def image(self, path: str, x: float, y: float, size: Vec2 | None = None, color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0), rotation: float = 0.0, scale: float = 1.0, region: tuple[float, ...] | None = None, fit: str | None = None, slice: tuple[float, ...] | None = None, clip: tuple[float, ...] | None = None, turn: tuple[float, ...] | None = None, warp: tuple[float, ...] | None = None) -> None:
        """Draws an image file centred at `(x, y)` this frame. `size` defaults
        to the image's own, times `scale`; relative paths resolve against
        the scene folder. `region` is the part of the file to draw
        (`x, y, w, h` in its pixels); `fit` how it fills `size`
        (`"stretch"`, `"contain"`, `"cover"`, `"slice"` or `"tile"`);
        `slice` the nine-slice borders (left, top, right, bottom, in the
        image's pixels, drawn `scale` times as big). `clip` (`x, y, w, h`)
        hides what's outside it; `turn` (`radians, pivot x, pivot y`) turns
        it about a point.
        """
        ...
    def rect(self, x: float, y: float, width: float, height: float, color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0), clip: tuple[float, ...] | None = None, turn: tuple[float, ...] | None = None, warp: tuple[float, ...] | None = None) -> None:
        """Draws a solid rectangle centred at `(x, y)` this frame (`clip` and
        `turn` as for `image`).
        """
        ...
    def quads(self, x: float, y: float, points: list[float], color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0), clip: tuple[float, ...] | None = None, turn: tuple[float, ...] | None = None, warp: tuple[float, ...] | None = None) -> None:
        """Draws solid quads this frame: `points` holds eight numbers a quad
        (its four corners' `x, y` in order; a triangle repeats its last
        corner), measured from `(x, y)`. `ctx.hud.line`, `circle`, `arc`,
        `polygon` and `rounded_rect` come here (`clip` and `turn` as for
        `image`).
        """
        ...
    def shape(self, spec: str, clip: tuple[float, ...] | None = None, turn: tuple[float, ...] | None = None, warp: tuple[float, ...] | None = None) -> None:
        """Draws a vector shape this frame: `spec` is its JSON (a rounded
        box, ellipse, path or line with a fill or gradient, border,
        shadow, blur and opacity; see `ctx.hud.shape`, which writes it).
        `clip`, `turn` and `warp` as for `image`.
        """
        ...
    def text(self, text: str, x: float, y: float, size: float = 24.0, color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0), align: str = "left", shadow: tuple[float, float, float, float] | None = None, outline: tuple[float, float, float, float] | None = None, font: str | None = None, fallback: str | None = None, clip: tuple[float, ...] | None = None, turn: tuple[float, ...] | None = None, warp: tuple[float, ...] | None = None) -> None:
        """Draws `text` this frame. `size` is the line height in pixels.
        `align` says where `x` sits on each line: `"left"` (its left edge),
        `"center"` or `"right"`. Lines (split on `\\n`) are centred
        vertically on `y`. `shadow` and `outline` are colours, or `None`
        for no effect. `font` is a `.ttf` / `.otf` file relative to the
        scene folder (`None`: the built-in font); characters it lacks are
        drawn with `fallback` (another font file, such as the language's)
        and then the built-in font. A file that won't load is logged once
        and drawn with the built-in font. `clip` and `turn` as for `image`.
        """
        ...
    def measure_text(self, text: str, size: float = 24.0, font: str | None = None) -> Vec2:
        """The `(width, height)` in pixels that `text(text, ..., size, font=font)`
        covers. Raises `ValueError` when the font file can't be read.
        """
        ...
    def __repr__(self) -> str: ...

class PhysicsSnapshot:
    """A saved physics world (`ctx.physics.snapshot()`): give it to
    `ctx.physics.restore` to rewind. Taken where the frame's physics changes
    land, so `step` is `None` until the frame ends.
    """

    @property
    def step(self) -> int | None: ...
    def __repr__(self) -> str: ...

class Physics:
    """Per-frame 3D physics view: queries against the stepped world plus queued
    mutations. Obtained via `ctx.physics`.
    """

    @property
    def step(self) -> int: ...
    def hash(self) -> str:
        """A fingerprint of both physics worlds as the frame starts, as 16 hex
        digits: the step number and every body's pose and velocity, bit for
        bit. The same inputs give the same hash on every platform.
        """
        ...
    def snapshot(self) -> PhysicsSnapshot:
        """Saves both physics worlds where this frame's physics changes land
        (after the callback, before them). Returns the snapshot at once;
        its `step` reads `None` until the frame ends.
        """
        ...
    def restore(self, snapshot: PhysicsSnapshot) -> Any:
        """Rewinds both physics worlds to `snapshot` where this frame's
        physics changes land (they then apply on top). A snapshot taken
        this same frame is taken first, so restoring it changes nothing.
        """
        ...
    @property
    def nav_ready(self) -> bool: ...
    def nav_path(self, start: Vec3, end: Vec3, partial: bool = False) -> list[tuple[float, float, float, bool]] | None:
        """The shortest way over the navigation mesh from `start` to `end`:
        the corners as `(x, y, z, link)` tuples (`link` where a jump link
        starts), both ends included; or `None` when there's no way (or no
        mesh). With `partial`, an unreachable `end` gives the way to the
        nearest point that can be reached.
        """
        ...
    def nav_nearest(self, point: Vec3, max_distance: float = 5.0) -> Vec3 | None:
        """The nearest point on the navigation mesh to `point`, no further
        than `max_distance`, or `None`.
        """
        ...
    def raycast(self, origin: Vec3, direction: Vec3, max_distance: float = 1000.0, exclude: Any | None = None, layers: list[str] | None = None, at: int | None = None) -> tuple[Any, ...] | None:
        """Casts a ray right now and returns the closest hit as `(entity,
        point, normal, distance)`, or `None`. Tests the colliders as they
        were at the start of the frame (after the physics step); sensors
        are skipped. `exclude` (an entity or id) ignores the caster itself.
        `layers` (collision layer names) only sees colliders on those layers.
        `at` (a player id), on a network game's server, tests the network
        objects where they were on that player's screen (lag compensation).
        """
        ...
    def cast_shape(self, shape: str, size: list[float], origin: Vec3, direction: Vec3, max_distance: float = 1000.0, exclude: Any | None = None, layers: list[str] | None = None, rotation: Vec3 = (0.0, 0.0, 0.0)) -> tuple[Any, ...] | None:
        """Sweeps a shape and returns the first collider it touches as
        `(entity, point, normal, distance)`, or `None`. `shape` is
        `"sphere"` (`size` = `[radius]`), `"box"` (half sizes `[x, y, z]`,
        turned by the XYZ Euler `rotation` in radians), `"circle"` or
        `"box2d"` (half sizes `[x, y]`, turned by `rotation`'s Z) — the last
        two ask the 2D world. `point` is where it touches the collider,
        `normal` that collider's surface there and `distance` how far the
        shape moved. Sensors are skipped.
        """
        ...
    def overlap(self, shape: str, size: list[float], center: Vec3, exclude: Any | None = None, layers: list[str] | None = None, rotation: Vec3 = (0.0, 0.0, 0.0)) -> list[int]:
        """The entities (ids) whose colliders overlap a shape placed at
        `center`, nearest first. Shapes as for [`Self::cast_shape`].
        """
        ...
    def point(self, point: Vec3, exclude: Any | None = None, layers: list[str] | None = None) -> list[int]:
        """The entities (ids) whose colliders contain `point`: the 3D ones,
        then the 2D ones (which use its X and Y), each nearest first.
        """
        ...
    @property
    def debug(self) -> bool: ...
    @debug.setter
    def debug(self, value: bool) -> None: ...
    def water_height(self, x: float, z: float) -> float | None:
        """The height of the water surface at world `(x, z)`, waves included
        (what floating bodies ride), or `None` where there's no water.
        """
        ...
    def splash(self, position: Vec3, strength: float = 1.0) -> Any:
        """Make a splash in the water at `position`: rings spread from it and
        foam gathers. `strength` 1 is about a crate dropped from a couple of
        metres (0 to 10). Shows from the next physics step.
        """
        ...
    def cast_ray(self, origin: Vec3, direction: Vec3, max_distance: float = 1000.0, exclude: Any | None = None, layers: list[str] | None = None) -> int:
        """Queue a raycast; returns a result key. The hit is readable **next
        frame** via [`ray_result`](Self::ray_result).

        `direction` need not be normalized; `layers` (collision layer names)
        only sees colliders on those layers.
        """
        ...
    def ray_result(self, key: int) -> tuple[Any, ...] | None:
        """The result of a raycast queued last frame: `(entity, point, normal,
        distance)` or `None` (miss, or the key isn't from last frame).
        """
        ...
    def apply_impulse(self, entity: Any, impulse: Vec3) -> None:
        """Apply an impulse to a dynamic body."""
        ...
    def apply_force(self, entity: Any, force: Vec3) -> None:
        """Apply a force (cleared each step) to a dynamic body."""
        ...
    def velocity(self, entity: Any) -> Vec3:
        """Current linear velocity of an entity's body."""
        ...
    def set_velocity(self, entity: Any, velocity: Vec3) -> None:
        """Set a kinematic-velocity body's velocity."""
        ...
    def grounded(self, entity: Any) -> bool:
        """Whether the entity's character controller was grounded last step."""
        ...
    def zone_force(self, entity: Any) -> Vec3:
        """The push (m/s²) Force Zones give a character now; `(0, 0, 0)`
        outside them.
        """
        ...
    def launch(self, entity: Any) -> Vec3 | None:
        """The take-off velocity a jump pad gave a character this frame, or
        `None`.
        """
        ...
    def ground(self, entity: Any) -> int | None:
        """The id of what a character stands on, or `None`."""
        ...
    def gravity(self) -> Vec3:
        """World gravity."""
        ...
    def set_gravity(self, gravity: Vec3) -> Any:
        """Set world gravity."""
        ...
    def body_count(self) -> int:
        """Number of bodies in the 3D world."""
        ...

class Physics2D:
    """Per-frame 2D physics view. Obtained via `ctx.physics2d`."""

    def apply_impulse(self, entity: Any, impulse: Vec2) -> None:
        """Apply an impulse to a 2D dynamic body."""
        ...
    def grounded(self, entity: Any) -> bool:
        """Whether the entity's 2D character controller was grounded last step."""
        ...
    def zone_force(self, entity: Any) -> Vec3:
        """The push (m/s², `z` = 0) 2D Force Zones give a character now."""
        ...
    def launch(self, entity: Any) -> Vec3 | None:
        """The take-off velocity a 2D jump pad gave a character this frame."""
        ...
    def ground(self, entity: Any) -> int | None:
        """The id of what a 2D character stands on, or `None`."""
        ...
    def body_count(self) -> int:
        """Number of bodies in the 2D world."""
        ...

class RigidBody:
    """A rigid body: `RigidBody("dynamic" | "static" | "kinematic_velocity" | "kinematic_position")`.

    ```python
    ball = Entity("ball").add(RigidBody.dynamic()).add(Collider3D.ball(0.5))
    ```
    """

    def __init__(self, body_type: str = "dynamic", *, gravity_scale: float = 1.0, linear_damping: float = 0.0, angular_damping: float = 0.0, enabled: bool = True, lock_position: Any | None = None, lock_rotation: Any | None = None, fast: bool = False, max_speed: float = 0.0) -> None: ...
    @classmethod
    def dynamic(cls: type) -> RigidBody:
        """A free-moving body affected by gravity."""
        ...
    @classmethod
    def fixed(cls: type) -> RigidBody:
        """An immovable body (floors, walls)."""
        ...
    @classmethod
    def kinematic_velocity(cls: type) -> RigidBody:
        """A kinematic body driven by velocity (moving platforms)."""
        ...
    @classmethod
    def kinematic_position(cls: type) -> RigidBody:
        """A kinematic body driven by its transform."""
        ...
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
    def __repr__(self) -> str: ...

class Collider3D:
    """A 3D collider: `Collider3D.ball(r)`, `.cuboid(x, y, z)`, `.capsule(hh, r)`.
    Sizes and the offset are in the entity's own units: it scales with the
    entity, like its mesh.
    """

    @classmethod
    def ball(cls: type, radius: float) -> Collider3D:
        """A spherical collider of the given radius."""
        ...
    @classmethod
    def cuboid(cls: type, x: float, y: float, z: float) -> Collider3D:
        """A box collider with full extents (x, y, z)."""
        ...
    @classmethod
    def capsule(cls: type, half_height: float, radius: float) -> Collider3D:
        """A capsule collider (Y-aligned) with the given half-height and radius."""
        ...
    @classmethod
    def mesh(cls: type, model: str) -> Collider3D:
        """A collider made of a model's exact triangles, built at the entity's
        scale. For static scenery (no body, or a static or kinematic one);
        on a dynamic body it plays as its convex hull. An empty path means
        the entity's own mesh (what its `MeshRenderer` draws).
        """
        ...
    @classmethod
    def convex_hull(cls: type, model: str) -> Collider3D:
        """A collider shaped like the convex hull of a model's vertices, built
        at the entity's scale: the shape for moving bodies a box fits badly.
        """
        ...
    def sensor(self, sensor: bool) -> Collider3D:
        """A sensor detects overlaps without producing contact response."""
        ...
    def density(self, density: float) -> Collider3D:
        """Set the collider's density (kg/m³)."""
        ...
    def friction(self, friction: float) -> Collider3D:
        """Set the collider's friction."""
        ...
    def restitution(self, restitution: float) -> Collider3D:
        """Set the collider's restitution (bounciness)."""
        ...
    def offset(self, x: float, y: float, z: float) -> Collider3D:
        """Move the shape's centre away from the entity's origin (local axes,
        world units): e.g. up by half its height for a model whose pivot is
        at its feet.
        """
        ...
    def layer(self, name: str) -> Collider3D:
        """Put it on a collision layer (a name from the scene's
        ``PhysicsSettings(layers=...)``; ``""`` or ``"Default"`` for the
        default one).
        """
        ...
    def collides_with(self, layers: list[str] | None) -> Collider3D:
        """Only collide with these layers (and only those whose layer lets
        them). ``None`` goes back to whatever its layer collides with.
        """
        ...
    def one_way(self, direction: list[float] | None = [0.0, 1.0, 0.0]) -> Collider3D:
        """Make it one-way: things pass through it moving along ``direction``
        and land on that side, like a platform you jump up through. The
        direction turns with the entity; ``None`` makes it solid again.
        """
        ...
    @property
    def one_way_direction(self) -> list[float] | None: ...
    def surface_speed(self, speed: list[float]) -> Collider3D:
        """Give it a surface speed (m/s, its own axes): what touches it is
        carried along, like a conveyor belt or a treadmill. ``(0, 0, 0)``
        stops it.
        """
        ...
    @property
    def conveyor_speed(self) -> Vec3: ...
    def __repr__(self) -> str: ...

class Collider2D:
    """A 2D collider: `Collider2D.ball(r)`, `.cuboid(x, y)`, `.capsule(hh, r)`,
    `.polygon(points)`, `.segment(a, b)`, `.polyline(points, closed)` or
    `.outline(image, size)` (traced from a picture's opaque pixels). It
    scales with the entity, like its sprite.
    """

    @classmethod
    def ball(cls: type, radius: float) -> Collider2D:
        """A circular collider of the given radius."""
        ...
    @classmethod
    def cuboid(cls: type, x: float, y: float) -> Collider2D:
        """A box collider with full extents (x, y)."""
        ...
    @classmethod
    def capsule(cls: type, half_height: float, radius: float) -> Collider2D:
        """A capsule collider (Y-aligned) with the given half-height and radius."""
        ...
    @classmethod
    def polygon(cls: type, points: list[Vec2]) -> Collider2D:
        """A solid polygon through ``points`` (``[(x, y), ...]``, at least 3).
        Concave outlines work: they're split into convex parts.
        """
        ...
    @classmethod
    def segment(cls: type, a: Vec2, b: Vec2) -> Collider2D:
        """A thin line from ``a`` to ``b``, for ground, slopes and walls."""
        ...
    @classmethod
    def polyline(cls, points: list[Vec2], closed: bool = False) -> Collider2D:
        """Thin lines through ``points`` (at least 2), and back to the first
        when ``closed``: hills, cave walls. Hollow, so for things that
        don't fall.
        """
        ...
    @classmethod
    def outline(cls, image: str, size: Vec2 = (1.0, 1.0), *, columns: int = 1, rows: int = 1, frame: int = 0, flip_x: bool = False, flip_y: bool = False, alpha: float = 0.5, tolerance: float = 1.0) -> Collider2D:
        """A polygon traced round the opaque pixels of ``image`` (a PNG or
        JPEG; relative paths resolve like a sprite's), sized and centred
        like a sprite of ``size``. ``columns``/``rows``/``frame`` pick one
        frame of a sheet; ``alpha`` is how opaque a pixel must be (0 to 1);
        ``tolerance`` is how many pixels the outline may cut corners by.
        """
        ...
    @property
    def shape(self) -> str: ...
    @property
    def points(self) -> list[Vec2] | None: ...
    @property
    def closed(self) -> bool: ...
    def sensor(self, sensor: bool) -> Collider2D:
        """A sensor detects overlaps without producing contact response."""
        ...
    def density(self, density: float) -> Collider2D:
        """Set the collider's density."""
        ...
    def friction(self, friction: float) -> Collider2D:
        """Set the collider's friction."""
        ...
    def restitution(self, restitution: float) -> Collider2D:
        """Set the collider's restitution (bounciness)."""
        ...
    def offset(self, x: float, y: float) -> Collider2D:
        """Move the shape's centre away from the entity's origin."""
        ...
    def layer(self, name: str) -> Collider2D:
        """Put it on a collision layer (a name from the scene's
        ``PhysicsSettings(layers=...)``; ``""`` or ``"Default"`` for the
        default one).
        """
        ...
    def collides_with(self, layers: list[str] | None) -> Collider2D:
        """Only collide with these layers (and only those whose layer lets
        them). ``None`` goes back to whatever its layer collides with.
        """
        ...
    def one_way(self, direction: list[float] | None = [0.0, 1.0]) -> Collider2D:
        """Make it one-way: things pass through it moving along ``direction``
        and land on that side, like a platform you jump up through. The
        direction turns with the entity; ``None`` makes it solid again.
        """
        ...
    @property
    def one_way_direction(self) -> list[float] | None: ...
    def surface_speed(self, speed: list[float]) -> Collider2D:
        """Give it a surface speed (m/s, its own axes): what touches it is
        carried along, like a conveyor belt. ``(0, 0)`` stops it.
        """
        ...
    @property
    def conveyor_speed(self) -> Vec2: ...
    def __repr__(self) -> str: ...

class CharacterController:
    """A kinematic character controller component.

    ```python
    player = (
    Entity("player")
    .add(Transform(position=(0, 1, 0)))
    .add(RigidBody.kinematic_position())
    .add(Collider3D.capsule(0.5, 0.4))
    .add(CharacterController(snap_to_ground=0.4))
    .add(CharacterVelocity((0, 0, 0)))
    )
    ```
    """

    def __init__(self, *, mode: str = "normal", max_slope_climb_angle: float = ..., min_slope_slide_angle: float = ..., autostep: float | None = None, snap_to_ground: float | None = None, offset: float = 0.05, slide: bool = True) -> None: ...
    def __repr__(self) -> str: ...

class CharacterVelocity:
    """Velocity for a character controller: `CharacterVelocity((vx, vy, vz))`.

    Set a new value each frame (the engine does not clear it):
    `player.get(CharacterVelocity).velocity = (2, 0, 0)`.
    """

    def __init__(self, velocity: Vec3 = (0.0, 0.0, 0.0)) -> None: ...
    @property
    def velocity(self) -> Vec3: ...
    @velocity.setter
    def velocity(self, value: Any) -> None: ...
    def __repr__(self) -> str: ...

class JointMotor:
    """A joint motor: `JointMotor(speed=2.0)` turns at a speed,
    `JointMotor(target=1.2)` pulls to an angle (or slider position).
    """

    def __init__(self, speed: float = 0.0, *, target: float | None = None, stiffness: float = 400.0, damping: float = 80.0, max_force: float = 0.0) -> None: ...
    @property
    def speed(self) -> float: ...
    @property
    def target(self) -> float | None: ...
    @property
    def stiffness(self) -> float: ...
    @property
    def damping(self) -> float: ...
    @property
    def max_force(self) -> float: ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class CharacterMotor:
    """Walks and jumps the character on the same entity (it needs a
    `CharacterController`), as a player character moves: easing up to
    speed and back down, steering less in the air, turning to face where
    it walks, jumping with a little forgiveness (coyote time, a jump
    buffer) and falling under its own gravity. Every physics step, so it
    moves the same at any frame rate.

    Its script only says what it wants: `entity.motor.move(x, z)` and
    `entity.motor.jump()`; `entity.motor.grounded` and
    `entity.motor.velocity` tell how it's going.
    """

    def __init__(self, **settings: Any) -> None:
        """A motor with the `3d` new-project feel; any setting can be given by
        name: `speed`, `acceleration`, `deceleration`, `air_control` (0 to
        1), `turn_speed` (0: never turns), `jump_speed`, `gravity`,
        `max_fall_speed`, `coyote_time`, `jump_buffer`.
        """
        ...
    @classmethod
    def platformer(cls, **settings: Any) -> CharacterMotor:
        """The `2d` new-project feel: a side-on platformer (quicker, higher
        jumps, harder falls, no turning). Settings by name as for the
        constructor.
        """
        ...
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
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class ForceZone:
    """Pushes what's inside the sensor collider on the same entity: a steady
    push along a direction (`ForceZone.directional`: wind, a current), a
    pull toward the centre (`ForceZone.radial`; negative strength pushes
    away) or a launch on entering (`ForceZone.impulse`: a jump pad).

    The collider's layers pick what it pushes. Physics bodies are pushed
    the same whatever they weigh; characters read `entity.zone_force` and
    `entity.launched` in their scripts.
    """

    @classmethod
    def directional(cls, direction: list[float] = [0.0, 1.0, 0.0], strength: float = 10.0, *, falloff: str = "none", enabled: bool = True) -> ForceZone:
        """A steady push of `strength` m/s² along `direction` (the entity's
        own axes): wind, a water current, an updraft.
        """
        ...
    @classmethod
    def radial(cls, strength: float = 10.0, *, falloff: str = "none", enabled: bool = True) -> ForceZone:
        """A pull of `strength` m/s² toward the zone's centre (a gravity well);
        a negative strength pushes away.
        """
        ...
    @classmethod
    def impulse(cls, direction: list[float] = [0.0, 1.0, 0.0], strength: float = 10.0, *, falloff: str = "none", enabled: bool = True) -> ForceZone:
        """A launch along `direction` at `strength` m/s, once, as something
        enters: a jump pad. It tops speed up rather than adding to it.
        """
        ...
    @property
    def kind(self) -> str: ...
    @property
    def direction(self) -> Vec3: ...
    @property
    def strength(self) -> float: ...
    @property
    def falloff(self) -> str: ...
    @property
    def enabled(self) -> bool: ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class Projectile:
    """How a prefab's shots fly: put it on a prefab's first entity (its model
    or sprite), then fire the prefab with `ctx.projectiles.fire`.

    Shots aren't rigid bodies: every physics step each one moves and sweeps
    its `radius` along the move, so even a very fast one never passes
    through a thin wall. `speed` (m/s) is the launch speed when firing
    with a direction; `gravity` a share of the world's (0: straight, 1:
    falls like a ball); `drag` slows it (per second); it ends after
    `lifetime` seconds or `range` metres (0: no limit). `homing` turns it
    towards its target by up to that many degrees a second.
    `on_contact` is ``"vanish"``, ``"stop"``, ``"stick"`` or
    ``"bounce"`` (up to `bounces` times, keeping `restitution` of its speed
    into the surface). `align` turns it to face where it's going; `push`
    nudges dynamic bodies it strikes (an impulse, N·s).
    """

    def __init__(self, speed: float = 20.0, *, radius: float = 0.05, gravity: float = 0.0, drag: float = 0.0, lifetime: float = 5.0, range: float = 0.0, homing: float = 0.0, on_contact: str = "vanish", bounces: int = 3, restitution: float = 0.6, align: bool = True, push: float = 0.0, name: str = "", layer: str = "", collides_with: list[str] | None = None, sensors: bool = False) -> None: ...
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
    def collides_with(self) -> list[str] | None: ...
    @property
    def sensors(self) -> bool: ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class ProjectileHit:
    """One thing a shot struck (`ctx.projectiles.hits`)."""

    projectile: Any
    owner: int | None
    other: Any
    point: Any
    normal: Any
    direction: Any
    velocity: Any
    name: Any
    seq: Any
    outcome: Any
    def __repr__(self) -> str: ...

class FrameProjectiles:
    """`ctx.projectiles`: fire shots from prefabs that have a `Projectile`,
    steer or end them, and read what they struck.
    """

    def fire(self, prefab: str, position: list[float], velocity: list[float] | None = None, direction: list[float] | None = None, owner: Any | None = None, target: Any | None = None, rotation: Vec3 | None = None) -> None:
        """Fires a shot of `prefab` (a `.prefab` file whose first entity has a
        `Projectile`; relative to the asset folder) from `position`.
        `velocity` (m/s) sets how it leaves, else `direction` at the
        Projectile's speed, else the prefab's facing. `owner` (who fired
        it) is never struck and hears its hits; `target` is what a homing
        shot turns towards; `rotation` (Euler radians) faces it otherwise
        than along its flight. The shot appears after this frame; finished
        ones are reused.
        """
        ...
    def clear(self, prefab: str | None = None) -> Any:
        """Ends every shot, or only `prefab`'s."""
        ...
    def steer(self, shot: Any, velocity: list[float] | None = None, target: Any | None = None, vanish: bool = False, *, stop_homing: bool = False) -> None:
        """Changes a shot in flight (`shot`: its entity): a new `velocity`, a
        new homing `target`, `stop_homing=True`, or `vanish=True` to end
        it.
        """
        ...
    def count(self, prefab: str | None = None) -> int:
        """How many shots are out (of `prefab`, or all) as the frame began."""
        ...
    @property
    def counts(self) -> dict[str, int]: ...
    @property
    def hits(self) -> list[ProjectileHit]: ...

class HitVolume:
    """A shape that reports what it touches while it's **active**: a fist
    mid-punch, a kick, a stomp, a hazard switched on. It isn't a
    collider: nothing bumps into it.

    While active, each physics step it sweeps from where it was to where
    it is now (fast swings don't skip past anything) and reports each
    entity it touches once per activation to `on_hit(entity, ctx, hit)`.
    Animation events (`on_event`, `off_event`), keyframe clips
    (`hit_volume.active`) and scripts (`entity.hit_volume.active`) switch
    it. Collision layers decide what it can touch.
    """

    @classmethod
    def sphere(cls, radius: float = 0.3, *, name: str = "", offset: list[float] | None = None, active: bool = False, on_event: str = "", off_event: str = "", layer: str = "", collides_with: list[str] | None = None, sensors: bool = False) -> HitVolume:
        """A ball of `radius` metres."""
        ...
    @classmethod
    def box(cls, size: list[float] = [1.0, 1.0, 1.0], *, name: str = "", offset: list[float] | None = None, active: bool = False, on_event: str = "", off_event: str = "", layer: str = "", collides_with: list[str] | None = None, sensors: bool = False) -> HitVolume:
        """A box of full size `size` (2 numbers for 2D, or 3)."""
        ...
    @classmethod
    def capsule(cls, half_height: float = 0.5, radius: float = 0.1, *, name: str = "", offset: list[float] | None = None, active: bool = False, on_event: str = "", off_event: str = "", layer: str = "", collides_with: list[str] | None = None, sensors: bool = False) -> HitVolume:
        """A capsule along the entity's Y axis (a limb, a blade): a straight
        part of `half_height` each way with round ends of `radius`.
        """
        ...
    @property
    def shape(self) -> str: ...
    @property
    def size(self) -> list[float]: ...
    @property
    def name(self) -> str: ...
    @property
    def offset(self) -> Vec3: ...
    @property
    def active(self) -> bool: ...
    @property
    def on_event(self) -> str: ...
    @property
    def off_event(self) -> str: ...
    @property
    def layer(self) -> str: ...
    @property
    def collides_with(self) -> list[str] | None: ...
    @property
    def sensors(self) -> bool: ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class Wheel:
    """One wheel of a 3D `Vehicle`: where its suspension hangs from (the
    chassis' own axes, forward is -Z), its radius, spring and grip, whether
    it steers or is driven, and the `node` it turns: a node of the chassis'
    model or the name of an entity attached to the chassis.
    """

    def __init__(self, position: list[float] = [0.0, 0.0, 0.0], radius: float = 0.35, *, suspension: float = 0.3, travel: float = 0.2, stiffness: float = 40.0, damping: float = 4.0, grip: float = 2.0, steers: bool = False, drives: bool = True, node: str = "") -> None: ...
    @property
    def position(self) -> Vec3: ...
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
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class Vehicle:
    """Drives the entity's dynamic body like a car. In 3D it rides on its
    `wheels` (Rapier's ray-cast vehicle: suspension, grip, engine, brakes,
    steering); in 2D it's a top-down car that needs no wheels. Scripts
    drive it through `entity.vehicle.throttle`, `.steer` and `.brake`;
    with `controls` on, the default keys and gamepad drive it until then.
    """

    def __init__(self, wheels: list[Any] = [], *, acceleration: float = 12.0, braking: float = 25.0, top_speed: float = 20.0, reverse_speed: float = 6.0, steer_angle: float = 30.0, grip: float = 30.0, wheelbase: float = 2.0, controls: bool = True) -> None: ...
    @classmethod
    def four_wheels(cls, track: float = 1.6, length: float = 2.6, drop: float = 0.3, radius: float = 0.35, **settings: Any) -> Vehicle:
        """Four wheels at the corners of a `track` × `length` rectangle, their
        centres `drop` below the chassis' centre: the front pair (toward -Z)
        steers, the rear pair drives. Their nodes are `wheel_fl`,
        `wheel_fr`, `wheel_rl` and `wheel_rr`. Other settings as `Vehicle()`.
        """
        ...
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
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class Joint:
    """A joint holding this entity's body to another entity's (named by
    ``connected``) or to the world. See ``docs/physics.md``.
    """

    def __init__(self, kind: str = "hinge", **options: Any) -> None:
        """`Joint("hinge" | "ball" | "slider" | "fixed" | "rope" | "spring", **options)`."""
        ...
    @classmethod
    def hinge(cls, axis: Vec3 = (0.0, 1.0, 0.0), **options: Any) -> Joint:
        """Turns around `axis` (in the entity's space) like a door or a wheel."""
        ...
    @classmethod
    def ball(cls, **options: Any) -> Joint:
        """Swivels freely around a point, like a shoulder or a chain link."""
        ...
    @classmethod
    def slider(cls, axis: Vec3 = (1.0, 0.0, 0.0), **options: Any) -> Joint:
        """Slides along `axis` without turning, like a drawer or a lift."""
        ...
    @classmethod
    def fixed(cls, **options: Any) -> Joint:
        """Welds the two bodies together where they are."""
        ...
    @classmethod
    def rope(cls, length: float = 0.0, **options: Any) -> Joint:
        """Keeps the anchors at most `length` apart (``0`` = as far as they
        start); slack when closer.
        """
        ...
    @classmethod
    def spring(cls, length: float = 0.0, stiffness: float = 30.0, damping: float = 2.0, **options: Any) -> Joint:
        """Pulls the anchors towards `length` apart, bouncing."""
        ...
    def replace(self, **options: Any) -> Joint:
        """A copy with some options changed: `joint.replace(enabled=False)`."""
        ...
    @property
    def kind(self) -> str: ...
    @property
    def connected(self) -> str | None: ...
    @property
    def anchor(self) -> Vec3: ...
    @property
    def connected_anchor(self) -> Vec3 | None: ...
    @property
    def axis(self) -> Vec3: ...
    @property
    def limits(self) -> Vec2 | None: ...
    @property
    def length(self) -> float: ...
    @property
    def stiffness(self) -> float: ...
    @property
    def damping(self) -> float: ...
    @property
    def motor(self) -> JointMotor | None: ...
    @property
    def collide_connected(self) -> bool: ...
    @property
    def break_force(self) -> float: ...
    @property
    def enabled(self) -> bool: ...
    def __eq__(self, other: Any) -> bool: ...
    def __repr__(self) -> str: ...

class JointRef:
    """`entity.joint` in a game's update: the entity's joint and how it's
    holding. Setting a field changes the joint after the callback returns.
    """

    @property
    def kind(self) -> str: ...
    @property
    def component(self) -> Joint: ...
    @property
    def connected(self) -> str | None: ...
    @connected.setter
    def connected(self, value: str | None) -> None: ...
    @property
    def value(self) -> float: ...
    @property
    def angle(self) -> float: ...
    @property
    def attached(self) -> bool: ...
    @property
    def broken(self) -> bool: ...
    @property
    def force(self) -> float: ...
    @property
    def enabled(self) -> bool: ...
    @enabled.setter
    def enabled(self, value: bool) -> None: ...
    @property
    def motor_speed(self) -> float | None: ...
    @motor_speed.setter
    def motor_speed(self, value: float | None) -> None: ...
    @property
    def motor_target(self) -> float | None: ...
    @motor_target.setter
    def motor_target(self, value: float | None) -> None: ...
    @property
    def limits(self) -> Vec2 | None: ...
    @limits.setter
    def limits(self, value: Vec2 | None) -> None: ...
    @property
    def break_force(self) -> float: ...
    @break_force.setter
    def break_force(self, value: float) -> None: ...
    def __repr__(self) -> str: ...

class Game:
    def __init__(self, title: str = "AUTOMATA", resolution: tuple[int, int] = (1280, 720), headless: bool = False, resizable: bool = True, vsync: bool = True, log_filter: str | None = None, target_fps: int | None = None, clear_color: tuple[float, float, float, float] | None = None, graphics: str | None = None, fixed_delta: float | None = None, render_scale: float | None = None) -> None:
        """Creates a game. With `headless=True` no window or GPU is created —
        the loop is sleep-paced; useful for tests, CI, and tooling.

        `clear_color=(r, g, b, a)` sets the color the window is cleared to
        each frame (components 0.0..=1.0); the default is a very dark blue.
        `graphics` is a quality preset: `"low"` (no shadows), `"medium"`,
        `"high"` (default), `"ultra"`, or `"beautiful"`. `render_scale`
        (0.5 to 1, native by default) draws the 3D scene smaller than the
        window and stretches it back — the setting to reach for when the
        GPU can't fill the window; see `ctx.settings.render_scale`.
        `fixed_delta` (headless only)
        advances every frame by exactly that many seconds instead of the
        measured time: deterministic tests, and benchmarks where a slow frame
        mustn't trigger catch-up physics steps.
        """
        ...
    @property
    def state(self) -> str: ...
    def headless_script(self, input: list[Any] | None = None, screenshots: list[tuple[int, str]] | None = None, size: tuple[int, int] = (1280, 720)) -> None:
        """Scripts a headless run, before `run`: `input` is a list of
        `(frame, kind, what, x, y)` events (frame 1 is the first; kind
        `"down"`, `"up"` or `"move"`; `what` a key name like `"w"` or
        `"space"`, or a mouse button like `"mouse_left"`; `x, y` the cursor
        for `"move"`), pressed before that frame's update as if from the
        keyboard. `screenshots` is a list of `(frame, path)` PNGs to save,
        drawn `size` pixels big by an offscreen renderer (the game's
        `ctx.screen.size` then reports `size` too). See `captures` for how
        they went: without a GPU each says so and the run goes on.

        This is what `oberon run --headless --input … --screenshot …` uses.
        """
        ...
    @property
    def captures(self) -> list[tuple[int, str, str | None]]: ...
    def load_scene(self, scene: Scene) -> Any:
        """Loads a staged scene into the engine, replacing the current one.

        Call it before `run`. While the game is running, the Python
        `Game.load_scene` switches scenes through `ctx.scene.load` instead
        (applied when the frame's callback returns).
        """
        ...
    def run(self, update: Any, max_frames: int | None = None) -> int:
        """Runs the main loop, calling `update(ctx)` once per frame.

        The loop ends when `ctx.quit()` is called, the window is closed, or
        `max_frames` is reached. Returns the total number of frames run.
        Engine failures raise `automata.Error`; exceptions raised by
        `update` stop the loop and propagate unchanged.

        On the web the browser owns the loop: `run` starts the game and
        returns 0 at once, and each animation frame runs one frame (see
        `Game.stepping` and `Game.on_finish`).
        """
        ...
    @property
    def stepping(self) -> bool: ...
    def on_finish(self, callback: Any) -> None:
        """Calls `callback()` when a stepped run ends — the cleanup that would
        follow `run` on desktop. Outside a stepped run it is called at once.
        """
        ...
    def quit(self) -> Any:
        """Requests shutdown from outside the update callback (for example from
        a signal handler thread that marshals back onto this one).
        """
        ...
    def scene_to_ron(self) -> str:
        """Serializes the live world — the scene as it currently stands, not as
        it was staged — to RON text. A streamed world's cells stay out:
        they come from their files, with what changed in the world's memory.

        For Oberon this is the save path: physics has run, transforms have
        moved, and the file captures the world as it is now.
        """
        ...
    def save_scene(self, path: str) -> None:
        """Saves the live world to `path` as a RON scene file."""
        ...

def bake_world(path: str, force: bool = False) -> dict[Any, Any]:
    """Bakes the far stand-ins of the world file at `path`: each cell's
    terrain on a coarse grid and its big shapes simplified, written next
    to the cell as ``<x>_<z>.far.obj``. Cells whose stand-in is newer than
    the cell are skipped unless `force`. Returns a dict: ``written`` (the
    stand-ins written), ``up_to_date`` (how many were skipped) and
    ``problems``.
    """
    ...

def set_asset_root(path: str | None) -> Any:
    """Sets the folder relative model paths resolve against. `None` clears it
    (the working directory is used).
    """
    ...

def check_shader(path: str) -> str | None:
    """Checks a shader file by the engine's rules (no GPU needed): ``None``
    when it's fine, else what's wrong as ``"file:line:col: message"``.
    ``.wgsl`` files are a post effect when they define ``fn post(``,
    otherwise a material shader; ``.shader.ron`` graphs say which in their
    ``kind`` (their problems name the node). Relative paths resolve like
    model paths.
    """
    ...

def determinism_check(steps: int = ...) -> str:
    """Runs the cross-platform physics determinism check for `steps` fixed
    steps and returns its fingerprint as 16 hex digits. Every platform the
    engine runs on prints the same (CI compares them).
    """
    ...

def check_video(path: str) -> str | None:
    """Checks a video file by the engine's rules: ``None`` when it plays,
    else what's wrong (not found, not AV1, a broken file). A sound track
    the engine can't play isn't an error (the video runs silent); see
    ``automata check``. Relative paths resolve like model paths.
    """
    ...

def asset_root() -> str | None:
    """The folder relative model paths resolve against, or `None`."""
    ...

def step_running_game() -> bool:
    """Runs one frame of the game in a stepped run. Returns whether a game is
    still running afterwards — `False` once it has quit (and when none
    was).

    # Errors

    An exception from the game's update ends the run and is raised here,
    as is a failure to step (`automata.Error`).
    """
    ...
