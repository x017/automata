//! Python bindings for projectiles: the `Projectile` component a prefab's
//! first entity carries, and `ctx.projectiles` to fire them.
//!
//! ```python
//! arrow = Entity("Arrow").add(Transform()).add(MeshRenderer.model("arrow.glb"))
//! arrow.add(Projectile(speed=40, gravity=1, on_contact="stick", name="arrow"))
//!
//! def update(ctx):
//!     if ctx.input.is_mouse_pressed("left"):
//!         ctx.projectiles.fire("prefabs/arrow.prefab", (0, 1.5, 0), direction=(0, 0, -1))
//!     for hit in ctx.projectiles.hits:
//!         print(hit.name, "struck", hit.other, "at", hit.point)
//! ```

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use automata_physics::{
    FireRequest, OnContact, Projectile, ProjectileEdit, ProjectileHit, MAX_PROJECTILES,
};
use automata_scene::{Entity as EntityId, SceneWorld};
use glam::{EulerRot, Quat, Vec3};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

/// How a prefab's shots fly: put it on a prefab's first entity (its model
/// or sprite), then fire the prefab with `ctx.projectiles.fire`.
///
/// Shots aren't rigid bodies: every physics step each one moves and sweeps
/// its `radius` along the move, so even a very fast one never passes
/// through a thin wall. `speed` (m/s) is the launch speed when firing
/// with a direction; `gravity` a share of the world's (0: straight, 1:
/// falls like a ball); `drag` slows it (per second); it ends after
/// `lifetime` seconds or `range` metres (0: no limit). `homing` turns it
/// towards its target by up to that many degrees a second.
/// `on_contact` is ``"vanish"``, ``"stop"``, ``"stick"`` or
/// ``"bounce"`` (up to `bounces` times, keeping `restitution` of its speed
/// into the surface). `align` turns it to face where it's going; `push`
/// nudges dynamic bodies it strikes (an impulse, N·s).
#[pyclass(name = "Projectile", module = "automata._core", frozen)]
#[derive(Debug, Clone)]
pub struct PyProjectile {
    inner: Projectile,
}

impl PyProjectile {
    /// The engine component value.
    pub(crate) fn inner(&self) -> Projectile {
        self.inner.clone()
    }

    /// Wraps an engine projectile for Python.
    pub fn from_inner(inner: Projectile) -> Self {
        Self { inner }
    }
}

#[pymethods]
impl PyProjectile {
    #[new]
    #[pyo3(signature = (speed = 20.0, *, radius = 0.05, gravity = 0.0, drag = 0.0, lifetime = 5.0, range = 0.0, homing = 0.0, on_contact = "vanish", bounces = 3, restitution = 0.6, align = true, push = 0.0, name = String::new(), layer = String::new(), collides_with = None, sensors = false))]
    #[allow(clippy::too_many_arguments, clippy::needless_pass_by_value)] // Python keyword arguments
    fn new(
        speed: f32,
        radius: f32,
        gravity: f32,
        drag: f32,
        lifetime: f32,
        range: f32,
        homing: f32,
        on_contact: &str,
        bounces: u32,
        restitution: f32,
        align: bool,
        push: f32,
        name: String,
        layer: String,
        collides_with: Option<Vec<String>>,
        sensors: bool,
    ) -> PyResult<Self> {
        let on_contact = OnContact::from_name(on_contact).ok_or_else(|| {
            PyValueError::new_err(format!(
                "on_contact is one of {}, not {on_contact:?}",
                OnContact::NAMES.join(", ")
            ))
        })?;
        let inner = Projectile {
            name,
            radius,
            speed,
            gravity,
            drag,
            lifetime,
            range,
            homing,
            on_contact,
            bounces,
            restitution,
            align,
            push,
            layer: String::new(),
            collides_with,
            sensors,
        }
        .on_layer(&layer);
        if let Some(problem) = inner.problem() {
            return Err(PyValueError::new_err(format!(
                "a projectile's {}",
                &problem[4..]
            )));
        }
        Ok(Self { inner })
    }

    /// Launch speed (m/s) when fired with a direction.
    #[getter]
    fn speed(&self) -> f32 {
        self.inner.speed
    }

    /// The radius swept along each move (0: a thin ray).
    #[getter]
    fn radius(&self) -> f32 {
        self.inner.radius
    }

    /// Its share of the world's gravity.
    #[getter]
    fn gravity(&self) -> f32 {
        self.inner.gravity
    }

    /// How quickly it slows (per second).
    #[getter]
    fn drag(&self) -> f32 {
        self.inner.drag
    }

    /// Seconds before it ends.
    #[getter]
    fn lifetime(&self) -> f32 {
        self.inner.lifetime
    }

    /// Metres before it ends (0: no limit).
    #[getter]
    fn range(&self) -> f32 {
        self.inner.range
    }

    /// Degrees a second it turns towards its target.
    #[getter]
    fn homing(&self) -> f32 {
        self.inner.homing
    }

    /// ``"vanish"``, ``"stop"``, ``"stick"`` or ``"bounce"``.
    #[getter]
    fn on_contact(&self) -> &'static str {
        self.inner.on_contact.name()
    }

    /// How many bounces before it ends.
    #[getter]
    fn bounces(&self) -> u32 {
        self.inner.bounces
    }

    /// The share of its speed into a surface it keeps when bouncing.
    #[getter]
    fn restitution(&self) -> f32 {
        self.inner.restitution
    }

    /// Whether it turns to face where it's going.
    #[getter]
    fn align(&self) -> bool {
        self.inner.align
    }

    /// The impulse it gives dynamic bodies it strikes.
    #[getter]
    fn push(&self) -> f32 {
        self.inner.push
    }

    /// Reported with each hit ("": the entity's name).
    #[getter]
    fn name(&self) -> &str {
        &self.inner.name
    }

    /// The collision layer it's on ("": Default).
    #[getter]
    fn layer(&self) -> &str {
        &self.inner.layer
    }

    /// Only these layers, or None for whatever its layer touches.
    #[getter]
    fn collides_with(&self) -> Option<Vec<String>> {
        self.inner.collides_with.clone()
    }

    /// Whether it strikes trigger colliders too.
    #[getter]
    fn sensors(&self) -> bool {
        self.inner.sensors
    }

    fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
        other
            .cast::<Self>()
            .is_ok_and(|o| o.get().inner == self.inner)
    }

    fn __repr__(&self) -> String {
        use std::fmt::Write;
        let p = &self.inner;
        let mut s = format!("Projectile(speed={:?}", p.speed);
        let d = Projectile::default();
        let mut num = |k: &str, v: f32, base: f32| {
            if (v - base).abs() > f32::EPSILON {
                let _ = write!(s, ", {k}={v:?}");
            }
        };
        num("radius", p.radius, d.radius);
        num("gravity", p.gravity, d.gravity);
        num("drag", p.drag, d.drag);
        num("lifetime", p.lifetime, d.lifetime);
        num("range", p.range, d.range);
        num("homing", p.homing, d.homing);
        if p.on_contact != d.on_contact {
            let _ = write!(s, ", on_contact={:?}", p.on_contact.name());
        }
        if !p.name.is_empty() {
            let _ = write!(s, ", name={:?}", p.name);
        }
        if !p.layer.is_empty() {
            let _ = write!(s, ", layer={:?}", p.layer);
        }
        s + ")"
    }
}

/// One thing a shot struck (`ctx.projectiles.hits`).
#[pyclass(name = "ProjectileHit", module = "automata._core", frozen)]
#[derive(Debug, Clone)]
pub struct PyProjectileHit {
    /// The shot's entity id.
    #[pyo3(get)]
    projectile: u64,
    /// Who fired it (an entity id), or None.
    #[pyo3(get)]
    owner: Option<u64>,
    /// What it struck (an entity id).
    #[pyo3(get)]
    other: u64,
    /// Where, on the surface.
    #[pyo3(get)]
    point: (f32, f32, f32),
    /// The surface's normal there (pointing out of it).
    #[pyo3(get)]
    normal: (f32, f32, f32),
    /// Which way the shot was going (unit length).
    #[pyo3(get)]
    direction: (f32, f32, f32),
    /// Its velocity as it struck (m/s).
    #[pyo3(get)]
    velocity: (f32, f32, f32),
    /// The Projectile's name, else the shot entity's.
    #[pyo3(get)]
    name: String,
    /// This shot's hit number, from 1.
    #[pyo3(get)]
    seq: u64,
    /// What the shot did: ``"flying"`` (it bounced), ``"resting"``,
    /// ``"stuck"`` or ``"parked"`` (it's gone).
    #[pyo3(get)]
    outcome: &'static str,
}

impl PyProjectileHit {
    fn new(h: &ProjectileHit) -> Self {
        Self {
            projectile: h.projectile.to_bits().get(),
            owner: h.owner.map(|o| o.to_bits().get()),
            other: h.other.to_bits().get(),
            point: h.point.into(),
            normal: h.normal.into(),
            direction: h.direction.into(),
            velocity: h.velocity.into(),
            name: h.name.clone(),
            seq: h.seq,
            outcome: h.outcome,
        }
    }
}

#[pymethods]
impl PyProjectileHit {
    fn __repr__(&self) -> String {
        format!(
            "ProjectileHit(name={:?}, other={}, point={:?}, outcome={:?})",
            self.name, self.other, self.point, self.outcome
        )
    }
}

/// A queued `ctx.projectiles` request.
#[derive(Debug, Clone)]
enum Command {
    Fire(FireRequest),
    Clear(Option<String>),
    Steer(EntityId, ProjectileEdit),
}

/// `ctx.projectiles` between frames: queued requests, the hits already
/// handed out (the event queue keeps each for two frames) and the prefab
/// files read.
#[derive(Debug, Default)]
pub struct ProjectileState {
    commands: Vec<Command>,
    seen: HashSet<(u64, u32, u64)>,
    told: HashSet<String>,
    prefabs: automata_core::projectiles::PrefabCache,
}

/// Shared `ctx.projectiles` state.
pub type ProjectileQueue = Rc<RefCell<ProjectileState>>;

/// Where relative prefab paths start: the asset root, else the working
/// folder.
fn prefab_root() -> PathBuf {
    automata_assets::root().unwrap_or_else(|| PathBuf::from("."))
}

/// Carries out the frame's `ctx.projectiles` requests in order. Shots
/// that can't be fired are logged (once per problem).
pub fn apply_projectile_commands(world: &mut SceneWorld, queue: &ProjectileQueue) {
    apply_commands_from(world, queue, &prefab_root());
}

fn apply_commands_from(world: &mut SceneWorld, queue: &ProjectileQueue, root: &Path) {
    let mut state = queue.borrow_mut();
    let commands = std::mem::take(&mut state.commands);
    let mut fires = Vec::new();
    let flush = |world: &mut SceneWorld,
                 fires: &mut Vec<FireRequest>,
                 state: &mut ProjectileState| {
        if fires.is_empty() {
            return;
        }
        let results =
            automata_core::projectiles::fire_from_prefabs(world, root, &mut state.prefabs, fires);
        for e in results.into_iter().filter_map(Result::err) {
            // Once per problem: a gun firing a bad prefab every frame
            // shouldn't fill the log.
            if state.told.insert(e.clone()) {
                tracing::warn!("ctx.projectiles.fire: {e}");
                eprintln!("automata: ctx.projectiles.fire: {e}");
            }
        }
        fires.clear();
    };
    for command in commands {
        match command {
            Command::Fire(request) => fires.push(request),
            Command::Clear(prefab) => {
                flush(world, &mut fires, &mut state);
                automata_physics::clear_projectiles(world, prefab.as_deref());
            }
            Command::Steer(entity, edit) => {
                flush(world, &mut fires, &mut state);
                edit.apply(world, entity);
            }
        }
    }
    flush(world, &mut fires, &mut state);
}

/// `ctx.projectiles`: fire shots from prefabs that have a `Projectile`,
/// steer or end them, and read what they struck.
#[pyclass(name = "FrameProjectiles", module = "automata._core", unsendable)]
#[derive(Debug, Clone)]
pub struct PyFrameProjectiles {
    queue: ProjectileQueue,
    counts: Vec<(String, usize)>,
    hits: Vec<PyProjectileHit>,
}

impl PyFrameProjectiles {
    /// This frame's view: the shots out in `world`, and the hits among
    /// `events` not handed out last frame.
    pub fn for_frame(
        world: &SceneWorld,
        events: &automata_scene::Events,
        queue: ProjectileQueue,
    ) -> Self {
        let mut hits = Vec::new();
        {
            let mut state = queue.borrow_mut();
            let mut now = HashSet::new();
            for h in events.read::<ProjectileHit>() {
                let key = (h.projectile.to_bits().get(), h.shot, h.seq);
                if now.insert(key) && !state.seen.contains(&key) {
                    hits.push(PyProjectileHit::new(h));
                }
            }
            state.seen = now;
        }
        Self {
            queue,
            counts: automata_physics::live_counts(world),
            hits,
        }
    }

    /// Outside a run (no world).
    pub fn empty() -> Self {
        Self {
            queue: Rc::default(),
            counts: Vec::new(),
            hits: Vec::new(),
        }
    }
}

/// Three numbers.
fn vec3(v: Option<&[f32]>, what: &str) -> PyResult<Option<Vec3>> {
    match v {
        None => Ok(None),
        Some([x, y]) => Ok(Some(Vec3::new(*x, *y, 0.0))),
        Some([x, y, z]) if x.is_finite() && y.is_finite() && z.is_finite() => {
            Ok(Some(Vec3::new(*x, *y, *z)))
        }
        Some(v) => Err(PyValueError::new_err(format!(
            "{what} is 2 or 3 numbers, got {v:?}"
        ))),
    }
}

/// An optional entity (an id or an `EntityView`).
fn maybe_entity(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Option<EntityId>> {
    match obj {
        Some(o) if !o.is_none() => crate::physics::entity_id(o).map(Some),
        _ => Ok(None),
    }
}

#[pymethods]
impl PyFrameProjectiles {
    /// Fires a shot of `prefab` (a `.prefab` file whose first entity has a
    /// `Projectile`; relative to the asset folder) from `position`.
    /// `velocity` (m/s) sets how it leaves, else `direction` at the
    /// Projectile's speed, else the prefab's facing. `owner` (who fired
    /// it) is never struck and hears its hits; `target` is what a homing
    /// shot turns towards; `rotation` (Euler radians) faces it otherwise
    /// than along its flight. The shot appears after this frame; finished
    /// ones are reused.
    #[pyo3(signature = (prefab, position, velocity = None, direction = None, owner = None, target = None, rotation = None))]
    #[allow(clippy::too_many_arguments, clippy::needless_pass_by_value)] // Python keyword arguments
    fn fire(
        &self,
        prefab: &str,
        position: Vec<f32>,
        velocity: Option<Vec<f32>>,
        direction: Option<Vec<f32>>,
        owner: Option<&Bound<'_, PyAny>>,
        target: Option<&Bound<'_, PyAny>>,
        rotation: Option<(f32, f32, f32)>,
    ) -> PyResult<()> {
        let prefab = prefab.trim();
        if prefab.is_empty() {
            return Err(PyValueError::new_err("fire needs a prefab file"));
        }
        let position = vec3(Some(&position), "position")?.unwrap_or_default();
        let request = FireRequest {
            prefab: prefab.to_string(),
            position,
            rotation: rotation.map(|(x, y, z)| Quat::from_euler(EulerRot::XYZ, x, y, z)),
            velocity: vec3(velocity.as_deref(), "velocity")?,
            direction: vec3(direction.as_deref(), "direction")?,
            owner: maybe_entity(owner)?,
            target: maybe_entity(target)?,
        };
        let mut state = self.queue.borrow_mut();
        let queued = state
            .commands
            .iter()
            .filter(|c| matches!(c, Command::Fire(_)))
            .count();
        if queued >= MAX_PROJECTILES {
            return Err(PyValueError::new_err(format!(
                "too many shots in one frame (at most {MAX_PROJECTILES})"
            )));
        }
        state.commands.push(Command::Fire(request));
        Ok(())
    }

    /// Ends every shot, or only `prefab`'s.
    #[pyo3(signature = (prefab = None))]
    fn clear(&self, prefab: Option<String>) {
        self.queue
            .borrow_mut()
            .commands
            .push(Command::Clear(prefab.map(|p| p.trim().to_string())));
    }

    /// Changes a shot in flight (`shot`: its entity): a new `velocity`, a
    /// new homing `target`, `stop_homing=True`, or `vanish=True` to end
    /// it.
    #[pyo3(signature = (shot, velocity = None, target = None, vanish = false, *, stop_homing = false))]
    #[allow(clippy::needless_pass_by_value)] // pyo3 extracts owned values
    fn steer(
        &self,
        shot: &Bound<'_, PyAny>,
        velocity: Option<Vec<f32>>,
        target: Option<&Bound<'_, PyAny>>,
        vanish: bool,
        stop_homing: bool,
    ) -> PyResult<()> {
        let entity = crate::physics::entity_id(shot)?;
        let target = if stop_homing {
            Some(None)
        } else {
            maybe_entity(target)?.map(Some)
        };
        let edit = ProjectileEdit {
            velocity: vec3(velocity.as_deref(), "velocity")?,
            target,
            vanish,
        };
        self.queue
            .borrow_mut()
            .commands
            .push(Command::Steer(entity, edit));
        Ok(())
    }

    /// How many shots are out (of `prefab`, or all) as the frame began.
    #[pyo3(signature = (prefab = None))]
    fn count(&self, prefab: Option<&str>) -> usize {
        self.counts
            .iter()
            .filter(|(p, _)| prefab.is_none_or(|want| want.trim() == p))
            .map(|(_, n)| n)
            .sum()
    }

    /// Shots out from each prefab as the frame began (prefabs with none
    /// left out).
    #[getter]
    fn counts(&self) -> std::collections::HashMap<String, usize> {
        self.counts.iter().cloned().collect()
    }

    /// What shots struck since the last frame, oldest first.
    #[getter]
    fn hits(&self) -> Vec<PyProjectileHit> {
        self.hits.clone()
    }
}
