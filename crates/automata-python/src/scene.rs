//! Python-side scene staging and the per-frame scene view.
//!
//! [`PyScene`] and [`PyEntity`] are plain-data builders: a game assembles
//! them in Python, then [`crate::game::PyGame::load_scene`] materializes
//! them into the ECS world.
//!
//! During the update callback, games see a [`SceneView`]: a start-of-frame
//! snapshot for reads, plus a command buffer for writes (applied by the
//! engine right after the callback returns). This keeps the Python/Rust
//! ownership story simple — no live borrows cross the language boundary.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use automata_core::scene_file::{Attributes, Script};
use automata_physics::CharacterVelocity;
use automata_renderer::Camera3D;
use automata_scene::{EntityId, Name, Scene, Transform};
use pyo3::exceptions::{PyKeyError, PyTypeError, PyValueError};
use pyo3::prelude::*;

use crate::attributes::{map_from_py, AttributeMap, PyAttributes, PyPrefab};
use crate::components::{extract_component, PyCamera3D, PyTransform, StagedComponent};

/// A staged entity: a name plus the components to insert.
#[derive(Debug, Clone, Default)]
pub struct StagedEntity {
    /// Optional name for later lookup.
    pub name: Option<String>,
    /// Components to insert for the entity.
    pub components: Vec<StagedComponent>,
    /// Custom attributes (Oberon's inspector "Attributes" section).
    pub attributes: AttributeMap,
    /// Path of the behaviour script attached in Oberon, if any.
    pub script: Option<String>,
    /// The prefab file this entity is an instance of, if any (kept so a
    /// saved scene stays linked; the game itself ignores it).
    pub prefab: Option<automata_core::PrefabLink>,
}

/// A game object builder. Attach components with [`Entity.add`], then place
/// it in a scene with [`Scene.add`]. Methods chain:
/// `Entity("cube").add(Transform())`.
/// Refuses entity names with `:`, the separator in script keys.
fn check_name(name: Option<&str>) -> PyResult<()> {
    match name {
        Some(n) if n.contains(':') => Err(pyo3::exceptions::PyValueError::new_err(format!(
            "entity names can't contain ':' ({n:?}): it separates the parts of a key \
             like \"Player:animation:clip\""
        ))),
        _ => Ok(()),
    }
}

#[pyclass(name = "Entity", module = "automata._core", subclass)]
#[derive(Debug, Clone, Default)]
pub struct PyEntity {
    staged: StagedEntity,
}

#[pymethods]
impl PyEntity {
    /// Creates an entity with an optional name for later lookup. Names
    /// can't contain `:`, which separates the parts of a script key
    /// (`"Player:animation:clip"`).
    #[new]
    #[pyo3(signature = (name=None))]
    fn new(name: Option<String>) -> PyResult<Self> {
        check_name(name.as_deref())?;
        Ok(Self {
            staged: StagedEntity {
                name,
                ..StagedEntity::default()
            },
        })
    }

    /// The entity's custom attributes, used like a dict
    /// (`entity.attributes["health"] = 100`). Assign a dict to replace them
    /// all.
    #[getter]
    fn attributes(slf: &Bound<'_, Self>) -> PyAttributes {
        PyAttributes::staged(slf.clone().unbind())
    }

    #[setter]
    fn set_attributes(&mut self, values: &Bound<'_, PyAny>) -> PyResult<()> {
        self.staged.attributes = map_from_py(values)?;
        Ok(())
    }

    /// Path of the attached behaviour script (`.py`, relative to the scene
    /// file), or `None`.
    #[getter]
    fn script(&self) -> Option<String> {
        self.staged.script.clone()
    }

    #[setter]
    fn set_script(&mut self, path: Option<String>) {
        self.staged.script = path;
    }

    /// The prefab file this entity is an instance of (relative to the
    /// asset root), or `None`. Instances from `Prefab.load(...)` are
    /// linked: a saved scene keeps following the file, as in Oberon. Set
    /// `None` to unlink, or a path to link.
    #[getter]
    fn prefab(&self) -> Option<String> {
        self.staged.prefab.as_ref().map(|l| l.path.clone())
    }

    #[setter]
    fn set_prefab(&mut self, path: Option<String>) {
        self.staged.prefab = path.map(automata_core::PrefabLink::new);
    }

    /// The entity's name, if any.
    #[getter]
    fn name(&self) -> Option<String> {
        self.staged.name.clone()
    }

    /// Sets the entity's name. Staging is plain data, so renaming before
    /// the entity is spawned is always safe. (Also used by the Python
    /// `Entity` wrapper so subclass constructors can pass the name through
    /// `super().__init__(name)`.)
    #[setter]
    fn set_name(&mut self, name: Option<String>) -> PyResult<()> {
        check_name(name.as_deref())?;
        self.staged.name = name;
        Ok(())
    }

    /// Attaches a component (`Transform`, `MeshRenderer`, a light, …),
    /// replacing one of the same kind. Returns the entity so calls can
    /// chain.
    fn add<'py>(
        mut slf: PyRefMut<'py, Self>,
        component: &Bound<'_, PyAny>,
    ) -> PyResult<PyRefMut<'py, Self>> {
        // One of each kind: adding a second Transform (say) replaces the
        // first, so a copied entity can be re-dressed.
        let component = extract_component(component)?;
        let kind = std::mem::discriminant(&component);
        let staged = &mut slf.staged.components;
        match staged
            .iter_mut()
            .find(|c| std::mem::discriminant(*c) == kind)
        {
            Some(existing) => *existing = component,
            None => staged.push(component),
        }
        Ok(slf)
    }

    /// The staged components as fresh Python objects, for editors that need
    /// to inspect a scene's contents (Oberon). Each call rebuilds the list.
    #[allow(clippy::too_many_lines)] // one step per kind of component
    fn components(&self, py: Python<'_>) -> PyResult<Vec<Py<PyAny>>> {
        use crate::components::{
            PyCamera2D, PyCamera3D, PyDirectionalLight, PyMeshRenderer, PyTransform,
        };
        use crate::physics_components::{
            PyCharacterController, PyCharacterVelocity, PyCollider2D, PyCollider3D, PyRigidBody,
        };
        self.staged
            .components
            .iter()
            .map(|c| {
                Ok(match c {
                    StagedComponent::Transform(v) => {
                        Py::new(py, PyTransform::from_inner(*v))?.into_any()
                    }
                    StagedComponent::Camera3D(v) => {
                        Py::new(py, PyCamera3D::from_inner(*v))?.into_any()
                    }
                    StagedComponent::Camera2D(v) => {
                        Py::new(py, PyCamera2D::from_inner(*v))?.into_any()
                    }
                    StagedComponent::RigidBody(v) => {
                        Py::new(py, PyRigidBody::from_inner(v.clone()))?.into_any()
                    }
                    StagedComponent::Collider3D(v) => {
                        Py::new(py, PyCollider3D::from_inner(v.clone()))?.into_any()
                    }
                    StagedComponent::Collider2D(v) => {
                        Py::new(py, PyCollider2D::from_inner(v.clone()))?.into_any()
                    }
                    StagedComponent::CharacterController(v) => {
                        Py::new(py, PyCharacterController::from_inner(v.clone()))?.into_any()
                    }
                    StagedComponent::CharacterVelocity(v) => {
                        Py::new(py, PyCharacterVelocity::from_inner(*v))?.into_any()
                    }
                    StagedComponent::MeshVisual(v) => {
                        Py::new(py, PyMeshRenderer::from_inner(v.clone()))?.into_any()
                    }
                    StagedComponent::DirectionalLight(v) => {
                        Py::new(py, PyDirectionalLight::from_inner(*v))?.into_any()
                    }
                    StagedComponent::PointLight(v) => {
                        Py::new(py, crate::components::PyPointLight::from_inner(*v))?.into_any()
                    }
                    StagedComponent::SpotLight(v) => {
                        Py::new(py, crate::components::PySpotLight::from_inner(*v))?.into_any()
                    }
                    StagedComponent::Environment(v) => {
                        Py::new(py, crate::components::PyEnvironment::from_inner(v))?.into_any()
                    }
                    StagedComponent::Water(v) => {
                        Py::new(py, crate::components::PyWater::from_inner(*v))?.into_any()
                    }
                    StagedComponent::PostShader(v) => {
                        Py::new(py, crate::components::PyPostShader::from_inner(v.clone()))?
                            .into_any()
                    }
                    StagedComponent::PhysicsSettings(v) => Py::new(
                        py,
                        crate::components::PyPhysicsSettings::from_inner(v.clone()),
                    )?
                    .into_any(),
                    StagedComponent::AudioSource(v) => {
                        Py::new(py, crate::components::PyAudioSource::from_inner(v.clone()))?
                            .into_any()
                    }
                    StagedComponent::VideoPlayer(v) => {
                        Py::new(py, crate::video::PyVideoPlayer::from_inner(v.clone()))?.into_any()
                    }
                    StagedComponent::CutscenePlayer(v) => {
                        Py::new(py, crate::cutscene::PyCutscenePlayer::from_inner(v.clone()))?
                            .into_any()
                    }
                    StagedComponent::Hidden => Py::new(py, crate::cutscene::PyHidden)?.into_any(),
                    StagedComponent::NetworkObject(v) => {
                        Py::new(py, crate::net::PyNetworkObject::from_inner(v.clone()))?.into_any()
                    }
                    StagedComponent::ParticleEmitter(v) => Py::new(
                        py,
                        crate::particles::PyParticleEmitter::from_inner(v.clone()),
                    )?
                    .into_any(),
                    StagedComponent::Animation(v) => {
                        Py::new(py, crate::animation::PyAnimation::from_inner(v.clone()))?
                            .into_any()
                    }
                    StagedComponent::Grass(v) => {
                        Py::new(py, crate::foliage::PyGrass::from_inner(v.clone()))?.into_any()
                    }
                    StagedComponent::Scatter(v) => {
                        Py::new(py, crate::foliage::PyScatter::from_inner(v.clone()))?.into_any()
                    }
                    StagedComponent::Terrain(v) => {
                        Py::new(py, crate::terrain::PyTerrain::from_inner(v.clone()))?.into_any()
                    }
                    StagedComponent::Joint(v) => {
                        Py::new(py, crate::joints::PyJoint::from_inner(v.clone()))?.into_any()
                    }
                    StagedComponent::ForceZone(v) => {
                        Py::new(py, crate::zones::PyForceZone::from_inner(v.clone()))?.into_any()
                    }
                    StagedComponent::CharacterMotor(v) => {
                        Py::new(py, crate::motor::PyCharacterMotor::from_inner(v.clone()))?
                            .into_any()
                    }
                    StagedComponent::HitVolume(v) => {
                        Py::new(py, crate::hit_volumes::PyHitVolume::from_inner(v.clone()))?
                            .into_any()
                    }
                    StagedComponent::Projectile(v) => {
                        Py::new(py, crate::projectiles::PyProjectile::from_inner(v.clone()))?
                            .into_any()
                    }
                    StagedComponent::FogVolume(v) => {
                        Py::new(py, crate::weather::PyFogVolume::from_inner(*v))?.into_any()
                    }
                    StagedComponent::Vehicle(v) => {
                        Py::new(py, crate::vehicles::PyVehicle::from_inner(v.clone()))?.into_any()
                    }
                    StagedComponent::Attach(v) => {
                        Py::new(py, crate::animation::PyAttach { inner: v.clone() })?.into_any()
                    }
                    StagedComponent::NavAgent(v) => {
                        Py::new(py, crate::nav::PyNavAgent { inner: v.clone() })?.into_any()
                    }
                    StagedComponent::Navigation(v) => {
                        Py::new(py, crate::nav::PyNavigation { inner: v.clone() })?.into_any()
                    }
                    StagedComponent::NavLink(v) => {
                        Py::new(py, crate::nav::PyNavLink { inner: v.clone() })?.into_any()
                    }
                    StagedComponent::Ragdoll(v) => {
                        Py::new(py, crate::ragdoll::PyRagdoll { inner: v.clone() })?.into_any()
                    }
                    StagedComponent::Sprite(v) => {
                        Py::new(py, crate::sprite2d::PySprite { inner: v.clone() })?.into_any()
                    }
                    StagedComponent::Tilemap(v) => {
                        Py::new(py, crate::sprite2d::PyTilemap { inner: v.clone() })?.into_any()
                    }
                    StagedComponent::CameraFollow2D(v) => {
                        Py::new(py, crate::sprite2d::PyCameraFollow2D { inner: v.clone() })?
                            .into_any()
                    }
                    StagedComponent::Layers2D(v) => {
                        Py::new(py, crate::sprite2d::PyLayers2D { inner: v.clone() })?.into_any()
                    }
                    StagedComponent::Block(v) => {
                        Py::new(py, crate::blocks::PyBlock { inner: v.clone() })?.into_any()
                    }
                    StagedComponent::SnapPoint(v) => {
                        Py::new(py, crate::snap::PySnapPoint { inner: v.clone() })?.into_any()
                    }
                    StagedComponent::WorldStreamer(v) => Py::new(
                        py,
                        crate::world_stream::PyWorldStreamer::from_inner(v.clone()),
                    )?
                    .into_any(),
                    StagedComponent::PrefabBrush(v) => {
                        Py::new(py, crate::prefab_brush::PyPrefabBrush { inner: v.clone() })?
                            .into_any()
                    }
                })
            })
            .collect()
    }

    fn __repr__(&self) -> String {
        match &self.staged.name {
            Some(name) => format!(
                "Entity({name:?}, {} components)",
                self.staged.components.len()
            ),
            None => format!("Entity({} components)", self.staged.components.len()),
        }
    }
}

/// A collection of entities, ready to load into a game.
///
/// Staging a scene in Python and loading it in one shot avoids
/// per-entity FFI traffic at startup. Methods chain: `Scene().add(a).add(b)`.
#[pyclass(name = "Scene", module = "automata._core", subclass)]
#[derive(Debug, Clone, Default)]
pub struct PyScene {
    entities: Vec<StagedEntity>,
}

#[pymethods]
impl PyScene {
    /// Creates an empty scene.
    #[new]
    fn new() -> Self {
        Self::default()
    }

    /// Stages an entity (the builder is copied; later edits to it do not
    /// affect the scene), or every entity of a `Prefab`. Returns the scene
    /// so calls can chain.
    fn add<'py>(
        mut slf: PyRefMut<'py, Self>,
        entity: &Bound<'_, PyAny>,
    ) -> PyResult<PyRefMut<'py, Self>> {
        let staged = staged_from_py(entity, None)?;
        slf.entities.extend(staged);
        Ok(slf)
    }

    /// The number of staged entities.
    #[getter]
    fn entity_count(&self) -> usize {
        self.entities.len()
    }

    fn __len__(&self) -> usize {
        self.entities.len()
    }

    /// The staged entities as fresh `Entity` objects, for editors that need
    /// to walk a loaded scene (Oberon). Order matches the scene file.
    fn entities(&self) -> Vec<PyEntity> {
        self.entities
            .iter()
            .map(|staged| PyEntity {
                staged: staged.clone(),
            })
            .collect()
    }

    /// Finds the first staged entity named `name` (a copy), or `None`.
    fn find(&self, name: &str) -> Option<PyEntity> {
        self.entities
            .iter()
            .find(|e| e.name.as_deref() == Some(name))
            .cloned()
            .map(PyEntity::from_staged)
    }

    /// Serializes the staged scene to RON text (the scene-file format).
    fn to_ron(&self) -> PyResult<String> {
        crate::serialize::scene_to_ron(&self.entities)
            .map_err(|err| pyo3::exceptions::PyValueError::new_err(err.to_string()))
    }

    /// Writes the staged scene to `path` as a RON scene file.
    fn save(&self, path: &str) -> PyResult<()> {
        let text = self.to_ron()?;
        std::fs::write(path, text)
            .map_err(|err| pyo3::exceptions::PyIOError::new_err(err.to_string()))
    }

    /// Parses a staged scene from RON text.
    ///
    /// Raises `ValueError` for malformed files or files written by a newer
    /// engine version.
    #[classmethod]
    fn from_ron(_cls: &Bound<'_, pyo3::types::PyType>, text: &str) -> PyResult<Self> {
        let entities = crate::serialize::scene_from_ron(text)
            .map_err(|err| pyo3::exceptions::PyValueError::new_err(err.to_string()))?;
        Ok(Self { entities })
    }

    /// Loads a staged scene from a RON scene file at `path`.
    ///
    /// Raises `ValueError` for malformed files and `IOError` for unreadable
    /// paths.
    #[classmethod]
    fn load(cls: &Bound<'_, pyo3::types::PyType>, path: &str) -> PyResult<Self> {
        let text = std::fs::read_to_string(path)
            .map_err(|err| pyo3::exceptions::PyIOError::new_err(err.to_string()))?;
        // Model paths in the scene are relative to its folder (and so are
        // prefab links, whose instances follow their prefab files).
        if let Ok(abs) = std::path::absolute(path) {
            automata_assets::set_root(abs.parent());
        }
        let _ = cls;
        let entities =
            crate::serialize::scene_from_file_text(&text, &crate::serialize::link_root())
                .map_err(|err| pyo3::exceptions::PyValueError::new_err(err.to_string()))?;
        Ok(Self { entities })
    }
}

impl PyEntity {
    /// Wraps staged data in a Python-visible builder.
    pub fn from_staged(staged: StagedEntity) -> Self {
        Self { staged }
    }

    /// The staged data.
    pub fn staged(&self) -> &StagedEntity {
        &self.staged
    }

    /// The staged data, mutably.
    pub fn staged_mut(&mut self) -> &mut StagedEntity {
        &mut self.staged
    }
}

/// Staged entities from an `Entity` or a `Prefab` argument, the prefab
/// optionally placed at `position`.
fn staged_from_py(
    obj: &Bound<'_, PyAny>,
    position: Option<(f32, f32, f32)>,
) -> PyResult<Vec<StagedEntity>> {
    if let Ok(prefab) = obj.cast::<PyPrefab>() {
        return Ok(prefab.borrow().instances(position, None));
    }
    let entity = obj
        .cast::<PyEntity>()
        .map_err(|_| PyTypeError::new_err("expected an Entity or a Prefab"))?;
    let mut staged = entity.borrow().staged.clone();
    if let Some((x, y, z)) = position {
        let at = glam::Vec3::new(x, y, z);
        let mut found = false;
        for component in &mut staged.components {
            if let StagedComponent::Transform(t) = component {
                t.position = at;
                found = true;
            }
        }
        if !found {
            staged
                .components
                .push(StagedComponent::Transform(Transform::from_position(at)));
        }
    }
    Ok(vec![staged])
}

impl PyScene {
    /// The staged entities (Rust-side accessor; the Python-visible method
    /// is [`PyScene::entities`]).
    pub fn staged_entities(&self) -> &[StagedEntity] {
        &self.entities
    }
}

/// Replaces the contents of an ECS scene with staged entities.
pub fn load_staged(scene: &mut Scene, staged: &[StagedEntity]) {
    // Despawn one by one rather than `clear()`: clearing resets the entity
    // allocator, so the new scene would reuse the old entities' exact ids
    // and systems keyed by entity (physics bodies) would mistake them for
    // the old ones. Despawning bumps each id's generation.
    let old: Vec<EntityId> = scene.world().iter().map(|e| e.entity()).collect();
    for entity in old {
        let _ = scene.world_mut().despawn(entity);
    }
    for entity in staged {
        spawn_staged(scene, entity);
    }
    // Every block at once, so subtract blocks cut wherever they're listed.
    automata_scene::bake_blocks(scene.world_mut());
    // Attached entities start where they follow (physics builds their
    // colliders on the first step, before anything else moves them).
    automata_scene::attach_to_bones(scene.world_mut());
}

/// Spawns one staged entity into the ECS scene.
#[allow(clippy::too_many_lines)] // one step per kind of component
fn spawn_staged(scene: &mut Scene, staged: &StagedEntity) -> EntityId {
    let id = scene.spawn(());
    if let Some(name) = &staged.name {
        let _ = scene.world_mut().insert_one(id, Name::new(name.clone()));
    }
    for component in &staged.components {
        match component {
            StagedComponent::Transform(t) => {
                let _ = scene.world_mut().insert_one(id, *t);
            }
            StagedComponent::Camera3D(c) => {
                let _ = scene.world_mut().insert_one(id, *c);
            }
            StagedComponent::Camera2D(c) => {
                let _ = scene.world_mut().insert_one(id, *c);
            }
            StagedComponent::RigidBody(c) => {
                let _ = scene.world_mut().insert_one(id, c.clone());
            }
            StagedComponent::Collider3D(c) => {
                let _ = scene.world_mut().insert_one(id, c.clone());
            }
            StagedComponent::Collider2D(c) => {
                let _ = scene.world_mut().insert_one(id, c.clone());
            }
            StagedComponent::CharacterController(c) => {
                let _ = scene.world_mut().insert_one(id, c.clone());
            }
            StagedComponent::CharacterVelocity(c) => {
                let _ = scene.world_mut().insert_one(id, *c);
            }
            StagedComponent::MeshVisual(c) => {
                let _ = scene.world_mut().insert_one(id, c.clone());
            }
            StagedComponent::DirectionalLight(c) => {
                let _ = scene.world_mut().insert_one(id, *c);
            }
            StagedComponent::PointLight(c) => {
                let _ = scene.world_mut().insert_one(id, *c);
            }
            StagedComponent::SpotLight(c) => {
                let _ = scene.world_mut().insert_one(id, *c);
            }
            StagedComponent::ParticleEmitter(c) => {
                let _ = scene.world_mut().insert_one(id, c.clone());
            }
            StagedComponent::Environment(c) => drop(scene.world_mut().insert_one(id, *c)),
            StagedComponent::Water(c) => drop(scene.world_mut().insert_one(id, *c)),
            StagedComponent::PostShader(c) => drop(scene.world_mut().insert_one(id, c.clone())),
            StagedComponent::PhysicsSettings(c) => {
                drop(scene.world_mut().insert_one(id, c.clone()));
            }
            StagedComponent::AudioSource(c) => {
                let _ = scene.world_mut().insert_one(id, c.clone());
            }
            StagedComponent::VideoPlayer(c) => {
                let _ = scene.world_mut().insert_one(id, c.clone());
            }
            StagedComponent::CutscenePlayer(c) => {
                let _ = scene.world_mut().insert_one(id, c.clone());
            }
            StagedComponent::Hidden => {
                let _ = scene.world_mut().insert_one(id, automata_scene::Hidden);
            }
            StagedComponent::NetworkObject(c) => {
                let _ = scene.world_mut().insert_one(id, c.clone());
            }
            StagedComponent::Animation(c) => {
                let _ = scene.world_mut().insert_one(id, c.clone());
            }
            StagedComponent::Grass(c) => drop(scene.world_mut().insert_one(id, c.clone())),
            StagedComponent::Scatter(c) => drop(scene.world_mut().insert_one(id, c.clone())),
            StagedComponent::Terrain(c) => drop(scene.world_mut().insert_one(id, c.clone())),
            StagedComponent::Joint(c) => {
                let _ = scene.world_mut().insert_one(id, c.clone());
            }
            StagedComponent::ForceZone(c) => {
                let _ = scene.world_mut().insert_one(id, c.clone());
            }
            StagedComponent::CharacterMotor(c) => {
                let _ = scene.world_mut().insert_one(id, c.clone());
            }
            StagedComponent::HitVolume(c) => {
                let _ = scene.world_mut().insert_one(id, c.clone());
            }
            StagedComponent::Projectile(c) => {
                let _ = scene.world_mut().insert_one(id, c.clone());
            }
            StagedComponent::FogVolume(c) => drop(scene.world_mut().insert_one(id, *c)),
            StagedComponent::Vehicle(c) => {
                let _ = scene.world_mut().insert_one(id, c.clone());
            }
            StagedComponent::Attach(a) => {
                let offset = staged
                    .components
                    .iter()
                    .find_map(|c| match c {
                        StagedComponent::Transform(t) => Some(*t),
                        _ => None,
                    })
                    .unwrap_or_default();
                let attachment = automata_scene::Attachment::new(&a.to, &a.bone, offset);
                let _ = scene.world_mut().insert_one(id, attachment);
            }
            StagedComponent::NavAgent(c) => {
                let _ = scene.world_mut().insert_one(id, c.clone());
            }
            StagedComponent::Navigation(c) => {
                let _ = scene.world_mut().insert_one(id, c.clone());
            }
            StagedComponent::NavLink(c) => {
                let _ = scene.world_mut().insert_one(id, c.clone());
            }
            StagedComponent::Ragdoll(c) => {
                let _ = scene.world_mut().insert_one(id, c.sanitized());
            }
            StagedComponent::Sprite(c) => drop(scene.world_mut().insert_one(id, c.clone())),
            StagedComponent::Tilemap(c) => drop(scene.world_mut().insert_one(id, c.clone())),
            StagedComponent::CameraFollow2D(c) => {
                let _ = scene.world_mut().insert_one(id, c.clone());
            }
            StagedComponent::Layers2D(c) => drop(scene.world_mut().insert_one(id, c.clone())),
            StagedComponent::Block(c) => {
                // A new block bakes afresh.
                let _ = scene.world_mut().insert_one(id, c.clone());
                let _ = scene
                    .world_mut()
                    .remove_one::<automata_scene::BakedBlock>(id);
            }
            StagedComponent::PrefabBrush(c) => drop(scene.world_mut().insert_one(id, c.clone())),
            StagedComponent::SnapPoint(c) => drop(scene.world_mut().insert_one(id, c.clone())),
            StagedComponent::WorldStreamer(c) => drop(scene.world_mut().insert_one(id, c.clone())),
        }
    }
    if !staged.attributes.is_empty() {
        let _ = scene
            .world_mut()
            .insert_one(id, Attributes(staged.attributes.clone()));
    }
    if let Some(path) = &staged.script {
        let _ = scene
            .world_mut()
            .insert_one(id, Script { path: path.clone() });
    }
    id
}

/// Buffered scene writes for one frame. Recorded during the Python update
/// callback and applied by the engine immediately after it returns.
#[derive(Debug, Default)]
pub struct FrameWrites {
    /// Pending local transforms, keyed by entity bits. Attribute-level
    /// writes compose: the entry starts as the entity's snapshot transform
    /// and each write updates one field.
    pub transforms: HashMap<u64, Transform>,
    /// Pending character-controller velocities, keyed by entity bits.
    pub character_velocities: HashMap<u64, CharacterVelocity>,
    /// Pending 3D camera replacements, keyed by entity bits.
    pub cameras_3d: HashMap<u64, Camera3D>,
    /// Pending attribute maps (whole-map replacements), keyed by entity
    /// bits.
    pub attributes: HashMap<u64, AttributeMap>,
    /// Entities to spawn.
    pub spawns: Vec<StagedEntity>,
    /// The owners asked for (`spawn(owner=...)`), by index into `spawns`.
    pub spawn_owners: HashMap<usize, u64>,
    /// A network session to replicate the scene over from now on
    /// (`SceneView.replicate`); the game loop takes it.
    pub net: Option<crate::net::SharedSession>,
    /// The entities the last [`apply_writes`] spawned, one per entry of
    /// `spawns` (entity bits), for the next frame's `ctx.scene.spawned`.
    pub spawned: Vec<u64>,
    /// Entities to despawn (recursively).
    pub despawns: Vec<EntityId>,
    /// A whole scene to switch to. Replaces the world before this frame's
    /// spawns are applied; writes aimed at the old scene's entities are
    /// dropped.
    pub load: Option<Vec<StagedEntity>>,
    /// One-off particle effects to spawn: emitter, position, direction,
    /// particle count.
    pub bursts: Vec<(
        automata_scene::ParticleEmitter,
        glam::Vec3,
        Option<glam::Vec3>,
        Option<u32>,
    )>,
    /// Extra particles from entities' own emitters.
    pub emitter_bursts: Vec<(EntityId, u32)>,
    /// Animation requests (play, stop, seek, speed), in call order.
    pub animations: Vec<(u64, automata_scene::AnimationCommand)>,
    /// Changes to entities' joints, in call order.
    pub joints: Vec<(u64, automata_physics::JointEdit)>,
    /// Changes to entities' Force Zones, in call order.
    pub zones: Vec<(u64, automata_physics::ZoneEdit)>,
    /// Requests to entities' Character Motors (walk, jump, retune), in
    /// call order.
    pub motors: Vec<(u64, automata_physics::MotorEdit)>,
    /// Hit volumes switched on, off or restarted, in call order.
    pub hit_volumes: Vec<(u64, automata_physics::HitVolumeEdit)>,
    /// Vehicle inputs set by scripts, in call order.
    pub vehicles: Vec<(u64, automata_physics::VehicleEdit)>,
    /// Attaching entities to bones (`None` detaches), in call order.
    pub attachments: Vec<(u64, Option<automata_scene::Attachment>)>,
    /// Changes to nav agents (targets, speeds), in call order.
    pub navs: Vec<(u64, automata_nav::NavEdit)>,
    /// Ragdolls switched on or off, retuned and pushed, in call order.
    pub ragdolls: Vec<(u64, automata_scene::RagdollEdit)>,
    /// Sprite clips played and sprites flipped or retinted, in call order.
    pub sprites: Vec<(u64, automata_scene::SpriteEdit)>,
    /// Entities dropping through one-way colliders, for how many seconds.
    pub drops: Vec<(u64, f32)>,
    /// Entities given their own pace (`Some(scale)`) or put back on the
    /// world's clock (`None`), in call order.
    pub time_scales: Vec<(u64, Option<f32>)>,
    /// Entities shown (`true`) or hidden, keyed by entity bits.
    pub visibility: HashMap<u64, bool>,
    /// Colliders switched on (`true`) or off, keyed by entity bits.
    pub solidity: HashMap<u64, bool>,
}

/// Shared write buffer between the per-frame views and the game loop.
pub type WriteQueue = Rc<RefCell<FrameWrites>>;

/// A write map's entries in entity order.
fn by_entity<T>(map: HashMap<u64, T>) -> Vec<(u64, T)> {
    let mut entries: Vec<(u64, T)> = map.into_iter().collect();
    entries.sort_unstable_by_key(|(bits, _)| *bits);
    entries
}

/// Applies buffered writes to the ECS scene.
#[allow(clippy::too_many_lines)] // one step per kind of component
pub fn apply_writes(scene: &mut Scene, writes: &WriteQueue) {
    let drained = {
        let mut writes = writes.borrow_mut();
        std::mem::take(&mut *writes)
    };
    if let Some(staged) = drained.load {
        load_staged(scene, &staged);
        let spawned = drained
            .spawns
            .iter()
            .map(|s| spawn_staged(scene, s).to_bits().get())
            .collect();
        writes.borrow_mut().spawned = spawned;
        return;
    }
    for (bits, transform) in drained.transforms {
        if let Some(entity) = EntityId::from_bits(bits) {
            if let Ok(mut current) = scene.world_mut().get::<&mut Transform>(entity) {
                *current = transform;
            }
        }
    }
    // Inserting a component can move an entity to another archetype, which
    // changes iteration order; go by entity, not hash order, so a run
    // repeats exactly.
    for (bits, visible) in by_entity(drained.visibility) {
        if let Some(entity) = EntityId::from_bits(bits) {
            automata_scene::set_visible(scene.world_mut(), entity, visible);
        }
    }
    for (bits, solid) in by_entity(drained.solidity) {
        if let Some(entity) = EntityId::from_bits(bits) {
            automata_physics::set_solid(scene.world_mut(), entity, solid);
        }
    }
    for (bits, velocity) in by_entity(drained.character_velocities) {
        if let Some(entity) = EntityId::from_bits(bits) {
            let _ = scene.world_mut().insert_one(entity, velocity);
        }
    }
    for (bits, camera) in by_entity(drained.cameras_3d) {
        if let Some(entity) = EntityId::from_bits(bits) {
            let _ = scene.world_mut().insert_one(entity, camera);
        }
    }
    for (bits, map) in by_entity(drained.attributes) {
        if let Some(entity) = EntityId::from_bits(bits) {
            if scene.world().contains(entity) {
                let _ = scene.world_mut().insert_one(entity, Attributes(map));
            }
        }
    }
    let spawned = drained
        .spawns
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let e = spawn_staged(scene, s);
            mark_network_spawn(scene, e, s, drained.spawn_owners.get(&i).copied());
            e.to_bits().get()
        })
        .collect();
    writes.borrow_mut().spawned = spawned;
    for (emitter, position, direction, count) in drained.bursts {
        automata_scene::spawn_burst(scene.world_mut(), emitter, position, direction, count);
    }
    for (entity, count) in drained.emitter_bursts {
        automata_scene::burst(scene.world_mut(), entity, count);
    }
    for (bits, command) in drained.animations {
        if let Some(entity) = EntityId::from_bits(bits) {
            automata_scene::command_animation(scene.world_mut(), entity, &command);
        }
    }
    for (bits, edit) in drained.joints {
        if let Some(entity) = EntityId::from_bits(bits) {
            if let Ok(mut joint) = scene
                .world_mut()
                .get::<&mut automata_physics::Joint>(entity)
            {
                edit.apply(&mut joint);
            }
        }
    }
    for (bits, edit) in drained.zones {
        if let Some(entity) = EntityId::from_bits(bits) {
            if let Ok(mut zone) = scene
                .world_mut()
                .get::<&mut automata_physics::ForceZone>(entity)
            {
                edit.apply(&mut zone);
            }
        }
    }
    for (bits, edit) in drained.motors {
        if let Some(entity) = EntityId::from_bits(bits) {
            if let Ok(mut motor) = scene
                .world_mut()
                .get::<&mut automata_physics::CharacterMotor>(entity)
            {
                edit.apply(&mut motor);
            }
        }
    }
    for (bits, edit) in drained.hit_volumes {
        if let Some(entity) = EntityId::from_bits(bits) {
            if let Ok(mut volume) = scene
                .world_mut()
                .get::<&mut automata_physics::HitVolume>(entity)
            {
                edit.apply(&mut volume);
            }
        }
    }
    for (bits, edit) in drained.vehicles {
        if let Some(entity) = EntityId::from_bits(bits) {
            if let Ok(mut vehicle) = scene
                .world_mut()
                .get::<&mut automata_physics::Vehicle>(entity)
            {
                edit.apply(&mut vehicle);
            }
        }
    }
    for (bits, attachment) in drained.attachments {
        if let Some(entity) = EntityId::from_bits(bits) {
            let world = scene.world_mut();
            match attachment {
                Some(a) if world.contains(entity) => {
                    if world.get::<&Transform>(entity).is_err() {
                        let _ = world.insert_one(entity, Transform::IDENTITY);
                    }
                    let _ = world.insert_one(entity, a);
                }
                Some(_) => {}
                None => {
                    let _ = world.remove_one::<automata_scene::Attachment>(entity);
                }
            }
        }
    }
    for (bits, edit) in drained.navs {
        if let Some(entity) = EntityId::from_bits(bits) {
            if let Ok(mut agent) = scene.world_mut().get::<&mut automata_nav::NavAgent>(entity) {
                edit.apply(&mut agent);
            }
        }
    }
    for (bits, edit) in drained.ragdolls {
        if let Some(entity) = EntityId::from_bits(bits) {
            edit.apply(scene.world_mut(), entity);
        }
    }
    for (bits, scale) in drained.time_scales {
        if let Some(entity) = EntityId::from_bits(bits) {
            let world = scene.world_mut();
            match scale {
                Some(scale) if world.contains(entity) => {
                    let own = automata_scene::TimeScale::new(scale);
                    if let Ok(mut have) = world.get::<&mut automata_scene::TimeScale>(entity) {
                        have.scale = own.scale;
                        continue;
                    }
                    let _ = world.insert_one(entity, own);
                }
                Some(_) => {}
                None => {
                    let _ = world.remove_one::<automata_scene::TimeScale>(entity);
                }
            }
        }
    }
    for (bits, seconds) in drained.drops {
        if let Some(entity) = EntityId::from_bits(bits) {
            if scene.world().contains(entity) {
                // The physics world picks this up on its next sync.
                let _ = scene
                    .world_mut()
                    .insert_one(entity, automata_physics::DropThrough { seconds });
            }
        }
    }
    for (bits, edit) in drained.sprites {
        if let Some(entity) = EntityId::from_bits(bits) {
            if let Ok(mut sprite) = scene
                .world_mut()
                .get::<&mut automata_scene::Sprite2D>(entity)
            {
                edit.apply(&mut sprite);
            }
        }
    }
    for entity in drained.despawns {
        if scene.world().contains(entity) {
            scene.despawn_recursive(entity);
        }
    }
}

/// A spawned prefab's first entity with a `NetworkObject` gets a
/// [`automata_core::NetSpawn`], so a server's replicator shares it.
fn mark_network_spawn(
    scene: &mut Scene,
    entity: EntityId,
    staged: &StagedEntity,
    owner: Option<u64>,
) {
    let Some(link) = &staged.prefab else {
        return;
    };
    let networked = staged
        .components
        .iter()
        .any(|c| matches!(c, StagedComponent::NetworkObject(_)));
    if link.index == 0 && networked {
        let _ = scene.world_mut().insert_one(
            entity,
            automata_core::NetSpawn {
                prefab: link.path.clone(),
                owner: owner.unwrap_or(0),
            },
        );
    }
}

/// One entity's start-of-frame state, as seen by the update callback.
#[derive(Debug, Clone)]
pub struct EntitySnapshot {
    id: EntityId,
    name: Option<String>,
    transform: Option<Transform>,
    character_velocity: Option<CharacterVelocity>,
    camera_3d: Option<Camera3D>,
    attributes: AttributeMap,
    script: Option<String>,
    audio_source: Option<automata_core::AudioSource>,
    video_player: Option<automata_core::VideoPlayer>,
    network_object: Option<automata_core::NetworkObject>,
    net: Option<automata_core::NetIdentity>,
    animation: Option<automata_scene::AnimationState>,
    joint: Option<(automata_physics::Joint, automata_physics::JointState)>,
    zone: Option<automata_physics::ForceZone>,
    motor: Option<automata_physics::CharacterMotor>,
    hit_volume: Option<HitVolumeSnapshot>,
    vehicle: Option<(automata_physics::Vehicle, automata_physics::VehicleState)>,
    attached: Option<(String, String)>,
    nav_agent: Option<automata_nav::NavAgent>,
    ragdoll: Option<automata_scene::RagdollStatus>,
    sprite: Option<automata_scene::Sprite2D>,
    hidden: bool,
    solid: bool,
    time_scale: Option<f32>,
}

/// A hit volume, its state and its owner (entity bits, when that isn't
/// itself), as of the frame's start.
type HitVolumeSnapshot = (
    automata_physics::HitVolume,
    automata_physics::HitVolumeState,
    Option<u64>,
);

fn hit_volume_snapshot(
    world: &automata_scene::SceneWorld,
    id: EntityId,
) -> Option<HitVolumeSnapshot> {
    let volume = world.get::<&automata_physics::HitVolume>(id).ok()?;
    let state = world
        .get::<&automata_physics::HitVolumeState>(id)
        .map(|s| (*s).clone())
        .unwrap_or_default();
    let owner = automata_physics::hit_volume::owner_root(world, id);
    Some((
        (*volume).clone(),
        state,
        (owner != id).then(|| owner.to_bits().get()),
    ))
}

/// Read access to the scene during the update callback.
///
/// Reads observe the world as it was at the start of the frame. Writes
/// (`spawn`, `despawn`, entity `transform` assignments) are buffered and
/// applied right after the callback returns — they are visible from the
/// next frame onward.
#[pyclass(name = "SceneView", unsendable, module = "automata._core")]
#[derive(Debug, Clone)]
pub struct SceneView {
    snapshot: Vec<Rc<EntitySnapshot>>,
    writes: WriteQueue,
    /// What the previous frame's spawns made (see [`FrameWrites::spawned`]).
    spawned: Vec<u64>,
}

impl SceneView {
    /// Builds a view over the scene's current state.
    pub fn snapshot(scene: &Scene, writes: WriteQueue) -> Self {
        let world = scene.world();
        let snapshot = world
            .query::<(
                EntityId,
                Option<&Name>,
                Option<&Transform>,
                Option<&CharacterVelocity>,
                Option<&Camera3D>,
                Option<&Attributes>,
                Option<&Script>,
                Option<&automata_core::AudioSource>,
            )>()
            .iter()
            .map(
                |(id, name, transform, velocity, camera, attributes, script, audio)| {
                    Rc::new(EntitySnapshot {
                        id,
                        name: name.map(|n| n.0.clone()),
                        transform: transform.copied(),
                        character_velocity: velocity.copied(),
                        camera_3d: camera.copied(),
                        attributes: attributes.map(|a| a.0.clone()).unwrap_or_default(),
                        script: script.map(|s| s.path.clone()),
                        audio_source: audio.cloned(),
                        video_player: world
                            .get::<&automata_core::VideoPlayer>(id)
                            .ok()
                            .map(|v| (*v).clone()),
                        network_object: world
                            .get::<&automata_core::NetworkObject>(id)
                            .ok()
                            .map(|n| (*n).clone()),
                        net: world
                            .get::<&automata_core::NetIdentity>(id)
                            .ok()
                            .map(|n| (*n).clone()),
                        animation: automata_scene::animation_state(world, id),
                        joint: world.get::<&automata_physics::Joint>(id).ok().map(|j| {
                            let state = world
                                .get::<&automata_physics::JointState>(id)
                                .map(|s| *s)
                                .unwrap_or_default();
                            ((*j).clone(), state)
                        }),
                        zone: world
                            .get::<&automata_physics::ForceZone>(id)
                            .ok()
                            .map(|z| (*z).clone()),
                        motor: world
                            .get::<&automata_physics::CharacterMotor>(id)
                            .ok()
                            .map(|m| (*m).clone()),
                        hit_volume: hit_volume_snapshot(world, id),
                        vehicle: world.get::<&automata_physics::Vehicle>(id).ok().map(|v| {
                            let state = world
                                .get::<&automata_physics::VehicleState>(id)
                                .map_or_else(
                                    |_| automata_physics::VehicleState::resting(&v),
                                    |s| (*s).clone(),
                                );
                            ((*v).clone(), state)
                        }),
                        attached: world
                            .get::<&automata_scene::Attachment>(id)
                            .ok()
                            .map(|a| (a.to.clone(), a.bone.clone())),
                        nav_agent: world
                            .get::<&automata_nav::NavAgent>(id)
                            .ok()
                            .map(|a| (*a).clone()),
                        ragdoll: automata_scene::ragdoll_status(world, id),
                        sprite: world
                            .get::<&automata_scene::Sprite2D>(id)
                            .ok()
                            .map(|s| (*s).clone()),
                        hidden: world.satisfies::<&automata_scene::Hidden>(id),
                        solid: automata_physics::solid(world, id),
                        time_scale: world
                            .get::<&automata_scene::TimeScale>(id)
                            .ok()
                            .map(|t| t.scale),
                    })
                },
            )
            .collect();
        let spawned = std::mem::take(&mut writes.borrow_mut().spawned);
        Self {
            snapshot,
            writes,
            spawned,
        }
    }
}

#[pymethods]
impl SceneView {
    /// The number of live entities at the start of the frame.
    #[getter]
    fn entity_count(&self) -> usize {
        self.snapshot.len()
    }

    /// Finds the first entity with the given name, or `None`.
    fn find(&self, name: &str) -> Option<EntityView> {
        self.snapshot
            .iter()
            .find(|e| e.name.as_deref() == Some(name))
            .map(|e| EntityView::from_snapshot(e, Rc::clone(&self.writes)))
    }

    /// `scene["name"]` — like [`find`] but raises `KeyError` when missing.
    fn __getitem__(&self, name: &str) -> PyResult<EntityView> {
        self.find(name)
            .ok_or_else(|| PyKeyError::new_err(format!("no entity named {name:?}")))
    }

    /// Iterates over all entities alive at the start of the frame.
    fn __iter__(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let views: Vec<EntityView> = self
            .snapshot
            .iter()
            .map(|e| EntityView::from_snapshot(e, Rc::clone(&self.writes)))
            .collect();
        let list = pyo3::types::PyList::new(py, views)?;
        Ok(list.as_any().try_iter()?.unbind().into_any())
    }

    /// Every entity alive at the start of the frame with what the script
    /// runner reads of each every frame, in one call: `(view, id, name,
    /// script, time_scale, flags)`, where flags has bit 1 for an animation,
    /// 2 for a joint and 4 for a hit volume. (Internal: what
    /// `automata.scripting` uses instead of asking each view.)
    #[allow(clippy::type_complexity)]
    #[pyo3(name = "_rows")]
    fn frame_rows(
        &self,
    ) -> Vec<(
        EntityView,
        u64,
        Option<String>,
        Option<String>,
        Option<f32>,
        u8,
    )> {
        self.snapshot
            .iter()
            .map(|e| {
                let flags = u8::from(e.animation.is_some())
                    | (u8::from(e.joint.is_some()) << 1)
                    | (u8::from(e.hit_volume.is_some()) << 2);
                (
                    EntityView::from_snapshot(e, Rc::clone(&self.writes)),
                    e.id.to_bits().get(),
                    e.name.clone(),
                    e.script.clone(),
                    e.time_scale,
                    flags,
                )
            })
            .collect()
    }

    /// The names of all named entities at the start of the frame.
    fn names(&self) -> Vec<String> {
        self.snapshot
            .iter()
            .filter_map(|e| e.name.clone())
            .collect()
    }

    /// Spawns a staged entity, or every entity of a `Prefab` (applied
    /// after the callback returns; look it up by name from the next frame
    /// onward). `position` places the entity / the prefab's root;
    /// `rotation` (Euler radians, XYZ) and `scale` set the root's, `name`
    /// renames it and `attributes` (a dict) are set on it over its own.
    ///
    /// Returns a ticket: next frame, `ctx.scene.spawned[ticket]` is the
    /// id of the root entity it made.
    ///
    /// In a network game the server's spawns of a prefab file whose first
    /// entity has a `NetworkObject` appear for every player; `owner` (a
    /// player id) is who simulates an `"owner"` object.
    #[pyo3(signature = (entity, position=None, rotation=None, scale=None, name=None, attributes=None, owner=None))]
    #[allow(clippy::too_many_arguments)] // Python keyword arguments
    fn spawn(
        &self,
        entity: &Bound<'_, PyAny>,
        position: Option<(f32, f32, f32)>,
        rotation: Option<(f32, f32, f32)>,
        scale: Option<(f32, f32, f32)>,
        name: Option<String>,
        attributes: Option<&Bound<'_, PyAny>>,
        owner: Option<u64>,
    ) -> PyResult<usize> {
        check_name(name.as_deref())?;
        let mut staged = staged_from_py(entity, position)?;
        let root = staged
            .first_mut()
            .ok_or_else(|| pyo3::exceptions::PyValueError::new_err("the prefab is empty"))?;
        if rotation.is_some() || scale.is_some() {
            let has_transform = root
                .components
                .iter()
                .any(|c| matches!(c, StagedComponent::Transform(_)));
            if !has_transform {
                root.components
                    .push(StagedComponent::Transform(Transform::default()));
            }
            for component in &mut root.components {
                if let StagedComponent::Transform(t) = component {
                    if let Some((x, y, z)) = rotation {
                        t.rotation = glam::Quat::from_euler(glam::EulerRot::XYZ, x, y, z);
                    }
                    if let Some((x, y, z)) = scale {
                        t.scale = glam::Vec3::new(x, y, z);
                    }
                }
            }
        }
        if name.is_some() {
            root.name = name;
        }
        if let Some(values) = attributes {
            root.attributes.extend(map_from_py(values)?);
        }
        let mut writes = self.writes.borrow_mut();
        let ticket = writes.spawns.len();
        writes.spawns.extend(staged);
        if let Some(owner) = owner {
            writes.spawn_owners.insert(ticket, owner);
        }
        Ok(ticket)
    }

    /// Replicates the scene's `NetworkObject`s over `session` from the next
    /// frame on (the script host calls it once a game goes online).
    fn replicate(&self, session: &crate::net::PyNetSession) {
        self.writes.borrow_mut().net = Some(session.shared());
    }

    /// The ids of the root entities the previous frame's `spawn` calls
    /// made, indexed by the tickets those calls returned.
    #[getter]
    fn spawned(&self) -> Vec<u64> {
        self.spawned.clone()
    }

    /// A one-off particle effect at `position` (applied after the
    /// callback returns): `emitter` is a preset name ("sparks") or an
    /// `at.ParticleEmitter`, its up axis turned to `direction`, making
    /// `count` particles (default: its own `burst`, or a second of its
    /// `rate`). It cleans up after
    /// itself.
    #[pyo3(signature = (emitter, position, direction=None, count=None))]
    fn burst(
        &self,
        emitter: &Bound<'_, PyAny>,
        position: (f32, f32, f32),
        direction: Option<(f32, f32, f32)>,
        count: Option<u32>,
    ) -> PyResult<()> {
        let emitter = crate::particles::emitter_from(emitter)?;
        self.writes.borrow_mut().bursts.push((
            emitter,
            position.into(),
            direction.map(Into::into),
            count,
        ));
        Ok(())
    }

    /// Makes `count` extra particles from entity `id`'s own emitter next
    /// frame (nothing if it has none).
    fn burst_emitter(&self, id: u64, count: u32) -> PyResult<()> {
        let entity = entity_from_bits(id)?;
        self.writes
            .borrow_mut()
            .emitter_bursts
            .push((entity, count));
        Ok(())
    }

    /// Despawns an entity by id (applied after the callback returns).
    fn despawn(&self, id: u64) -> PyResult<()> {
        let entity = entity_from_bits(id)?;
        self.writes.borrow_mut().despawns.push(entity);
        Ok(())
    }

    /// Switches to another scene: every current entity goes and the staged
    /// `Scene`'s entities replace them, after the callback returns. Other
    /// writes to this frame's entities are dropped; entities spawned this
    /// frame land in the new scene. `Game.load_scene` calls this while the
    /// game is running.
    fn load(&self, scene: &PyScene) {
        self.writes.borrow_mut().load = Some(scene.staged_entities().to_vec());
    }
}

/// A handle to one entity inside [`SceneView`].
#[pyclass(name = "EntityView", unsendable, module = "automata._core")]
#[derive(Debug, Clone)]
pub struct EntityView {
    id: u64,
    /// The frame's snapshot of the entity, shared by every view of it
    /// (copied only when a view edits it: see `DerefMut`).
    snap: Rc<EntitySnapshot>,
    writes: WriteQueue,
}

impl std::ops::Deref for EntityView {
    type Target = EntitySnapshot;
    fn deref(&self) -> &EntitySnapshot {
        &self.snap
    }
}

impl std::ops::DerefMut for EntityView {
    fn deref_mut(&mut self) -> &mut EntitySnapshot {
        Rc::make_mut(&mut self.snap)
    }
}

impl EntityView {
    fn from_snapshot(snapshot: &Rc<EntitySnapshot>, writes: WriteQueue) -> Self {
        Self {
            id: snapshot.id.to_bits().get(),
            snap: Rc::clone(snapshot),
            writes,
        }
    }

    /// The entity's bit representation (for the physics views).
    pub(crate) fn id_bits(&self) -> u64 {
        self.id
    }
}

#[pymethods]
impl EntityView {
    /// The entity's stable id (valid while the entity is alive).
    #[getter]
    fn id(&self) -> u64 {
        self.id
    }

    /// The entity's name, if any.
    #[getter]
    fn name(&self) -> Option<String> {
        self.name.clone()
    }

    /// The entity's local transform at the start of the frame, if any.
    ///
    /// The returned [`TransformRef`] is live: attribute writes on it buffer
    /// engine commands (`view.transform.position = (1, 0, 0)`).
    #[getter]
    fn transform(&self) -> Option<TransformRef> {
        self.transform
            .map(|t| TransformRef::new(self.id, t, Rc::clone(&self.writes)))
    }

    /// Queues a new local transform for the entity (applied after the
    /// callback returns). Accepts a `Transform` or a `TransformRef`.
    #[setter]
    fn set_transform(&self, transform: &Bound<'_, PyAny>) -> PyResult<()> {
        let transform = extract_transform(transform)?;
        self.writes
            .borrow_mut()
            .transforms
            .insert(self.id, transform);
        Ok(())
    }

    /// Whether the entity is drawn and seen by physics queries (at the
    /// start of the frame). `False` hides it and what's attached under it;
    /// its colliders still block.
    #[getter]
    fn visible(&self) -> bool {
        !self.hidden
    }

    /// Queues showing or hiding the entity (applied after the callback).
    #[setter]
    fn set_visible(&self, visible: bool) {
        self.writes.borrow_mut().visibility.insert(self.id, visible);
    }

    /// Whether its collider is on (at the start of the frame): it blocks,
    /// is struck by shots and hit volumes, and is seen by rays. `True`
    /// without a collider.
    #[getter]
    fn solid(&self) -> bool {
        self.solid
    }

    /// Queues switching its collider on or off (applied after the
    /// callback; nothing happens without a collider).
    #[setter]
    fn set_solid(&self, solid: bool) {
        self.writes.borrow_mut().solidity.insert(self.id, solid);
    }

    /// The entity's own time scale (a `TimeScale`, at the start of the
    /// frame): it runs at that share of real time whatever the world's
    /// scale, freezes included. `None` follows the world's clock.
    #[getter]
    fn time_scale(&self) -> Option<f32> {
        self.time_scale
    }

    /// Queues giving the entity its own pace (`1.0`: full speed while the
    /// world is slowed or frozen) or, with `None`, putting it back on the
    /// world's clock (applied after the callback).
    #[setter]
    fn set_time_scale(&mut self, scale: Option<f32>) -> PyResult<()> {
        if scale.is_some_and(|s| !s.is_finite() || s < 0.0) {
            return Err(pyo3::exceptions::PyValueError::new_err(format!(
                "time_scale is a number from 0 (or None), not {}",
                scale.unwrap_or_default()
            )));
        }
        let scale = scale.map(|s| s.min(automata_scene::MAX_TIME_SCALE));
        self.time_scale = scale;
        self.writes.borrow_mut().time_scales.push((self.id, scale));
        Ok(())
    }

    /// The entity's character-controller velocity at the start of the
    /// frame, or `None` when the entity has no `CharacterVelocity`.
    #[getter]
    fn character_velocity(&self) -> Option<(f32, f32, f32)> {
        self.character_velocity
            .map(|v| (v.velocity.x, v.velocity.y, v.velocity.z))
    }

    /// Queues a character-controller velocity for the entity (applied after
    /// the callback returns). Accepts a `(vx, vy, vz)` tuple or a
    /// `CharacterVelocity`. This is the per-frame drive input for kinematic
    /// characters: set it every frame from the action map.
    #[setter]
    fn set_character_velocity(&self, value: &Bound<'_, PyAny>) -> PyResult<()> {
        let velocity = if let Ok(tuple) = value.extract::<(f32, f32, f32)>() {
            CharacterVelocity::new(glam::Vec3::new(tuple.0, tuple.1, tuple.2))
        } else if let Ok(c) = value.cast::<crate::physics_components::PyCharacterVelocity>() {
            c.borrow().inner()
        } else {
            let typename = value.get_type().name()?.to_string();
            return Err(PyTypeError::new_err(format!(
                "expected a (vx, vy, vz) tuple or CharacterVelocity, got {typename}"
            )));
        };
        self.writes
            .borrow_mut()
            .character_velocities
            .insert(self.id, velocity);
        Ok(())
    }

    /// The entity's 3D camera at the start of the frame, or `None` when
    /// the entity has no `Camera3D`.
    #[getter]
    fn camera_3d(&self) -> Option<PyCamera3D> {
        self.camera_3d.map(PyCamera3D::from_inner)
    }

    /// Queues a new 3D camera for the entity (applied after the callback
    /// returns). Accepts a `Camera3D`; this is how follow cameras move:
    /// set it every frame from the followed entity's position.
    #[setter]
    fn set_camera_3d(&self, camera: &Bound<'_, PyAny>) -> PyResult<()> {
        let camera = if let Ok(c) = camera.cast::<PyCamera3D>() {
            c.borrow().inner()
        } else {
            let typename = camera.get_type().name()?.to_string();
            return Err(PyTypeError::new_err(format!(
                "expected a Camera3D, got {typename}"
            )));
        };
        self.writes.borrow_mut().cameras_3d.insert(self.id, camera);
        Ok(())
    }

    /// The entity's custom attributes, used like a dict. Reads see the
    /// start-of-frame values plus this frame's writes; writes apply after
    /// the callback returns.
    #[getter]
    fn attributes(&self) -> PyAttributes {
        PyAttributes::live(self.id, self.attributes.clone(), Rc::clone(&self.writes))
    }

    /// Queues a whole new attribute map (a dict), applied after the
    /// callback returns.
    #[setter]
    fn set_attributes(&self, values: &Bound<'_, PyAny>) -> PyResult<()> {
        let map = map_from_py(values)?;
        self.writes.borrow_mut().attributes.insert(self.id, map);
        Ok(())
    }

    /// The start-of-frame attributes as a new dict. (Internal: the script
    /// runner's fast read, without the live `attributes` mapping.)
    #[pyo3(name = "_attrs_dict")]
    fn attrs_dict<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, pyo3::types::PyDict>> {
        let dict = pyo3::types::PyDict::new(py);
        for (key, value) in &self.attributes {
            dict.set_item(key, crate::attributes::value_to_py(py, value)?)?;
        }
        Ok(dict)
    }

    /// `transform.position` without making a `TransformRef`, or `None`
    /// without a transform. (Internal: the script runner's fast read.)
    #[pyo3(name = "_position")]
    fn fast_position(&self) -> Option<(f32, f32, f32)> {
        let base = self.transform?;
        let p = self
            .writes
            .borrow()
            .transforms
            .get(&self.id)
            .map_or(base.position, |t| t.position);
        Some((p.x, p.y, p.z))
    }

    /// Sets `transform.position` without making a `TransformRef`: false
    /// (and nothing set) without a transform. (Internal: the script
    /// runner's fast write.)
    #[pyo3(name = "_set_position")]
    fn set_fast_position(&self, position: (f32, f32, f32)) -> bool {
        let Some(base) = self.transform else {
            return false;
        };
        let mut writes = self.writes.borrow_mut();
        let entry = writes.transforms.entry(self.id).or_insert(base);
        entry.position = glam::Vec3::new(position.0, position.1, position.2);
        true
    }

    /// Path of the behaviour script attached in Oberon, or `None`.
    #[getter]
    fn script(&self) -> Option<String> {
        self.script.clone()
    }

    /// The entity's `AudioSource`, or `None`. Play it with
    /// `ctx.audio.play_source(view)`.
    #[getter]
    fn audio_source(&self) -> Option<crate::components::PyAudioSource> {
        self.audio_source
            .clone()
            .map(crate::components::PyAudioSource::from_inner)
    }

    /// The entity's `VideoPlayer`, or `None`. Play it with
    /// `ctx.video.play(view)`.
    #[getter]
    fn video_player(&self) -> Option<crate::video::PyVideoPlayer> {
        self.video_player
            .clone()
            .map(crate::video::PyVideoPlayer::from_inner)
    }

    /// The entity's `NetworkObject`, or `None`.
    #[getter]
    fn network_object(&self) -> Option<crate::net::PyNetworkObject> {
        self.network_object
            .clone()
            .map(crate::net::PyNetworkObject::from_inner)
    }

    /// The entity's place in the network game: `(id, owner, authority,
    /// mine, velocity, relevant)`, or `None` offline or when it's no
    /// network object. `velocity` is the copied one (a tuple) or `None`;
    /// `relevant` is false while the server isn't sending it here (out of
    /// range).
    #[getter]
    #[allow(clippy::type_complexity)]
    fn net(&self) -> Option<(u32, u64, &'static str, bool, Option<(f32, f32, f32)>, bool)> {
        self.net.as_ref().map(|n| {
            (
                n.id,
                n.owner,
                n.authority.name(),
                n.mine,
                n.velocity.map(|v| (v[0], v[1], v[2])),
                n.relevant,
            )
        })
    }

    /// The entity's joint (`angle`, `broken`, `force`, `enabled`,
    /// `motor_speed`, `motor_target`, ...), or `None` without a Joint.
    #[getter]
    fn joint(&self) -> Option<crate::joints::PyJointRef> {
        self.joint.clone().map(|(joint, state)| {
            crate::joints::PyJointRef::new(self.id, joint, state, Rc::clone(&self.writes))
        })
    }

    /// The entity's animation (`play`, `stop`, `clip`, `time`, ...), or
    /// `None` when its mesh isn't an animated model.
    #[getter]
    fn animation(&self) -> Option<crate::animation::PyAnimationRef> {
        self.animation.clone().map(|state| {
            crate::animation::PyAnimationRef::new(self.id, state, Rc::clone(&self.writes))
        })
    }

    /// Attaches the entity to `bone` of the entity named `to` (no bone:
    /// the entity itself), sitting at `offset` (a `Transform`, default
    /// none) in the bone's space: a sword picked up into a hand. Applied
    /// after the callback returns; from then on it follows the bone.
    #[pyo3(signature = (to, bone="", offset=None))]
    fn attach(&self, to: &str, bone: &str, offset: Option<&Bound<'_, PyAny>>) -> PyResult<()> {
        let offset = offset
            .map(extract_transform)
            .transpose()?
            .unwrap_or_default();
        self.writes.borrow_mut().attachments.push((
            self.id,
            Some(automata_scene::Attachment::new(to, bone, offset)),
        ));
        Ok(())
    }

    /// Stops following a bone, staying where it is (applied after the
    /// callback returns).
    fn detach(&self) {
        self.writes.borrow_mut().attachments.push((self.id, None));
    }

    /// What the entity follows: `(entity name, bone)`, or `None`.
    #[getter]
    fn attached_to(&self) -> Option<(String, String)> {
        self.attached.clone()
    }

    /// The nav agent's start-of-frame state as a dict (`t` target, `spd`
    /// speed, `stop` stop distance, `arr` arrived, `jmp` jumping, `vel`
    /// velocity, `path` the corners still ahead), or `None` without a
    /// `NavAgent`. Behaviour scripts read it through `entity.nav`.
    #[getter]
    fn nav_state<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, pyo3::types::PyDict>>> {
        self.nav_agent
            .as_ref()
            .map(|a| crate::nav::agent_state(py, a))
            .transpose()
    }

    /// Changes the nav agent (applied after the callback returns):
    /// `go` sends it to a point, an entity's name, or (`None`) nowhere;
    /// `speed`, `stop_distance` and `hover` change those. Arguments left out stay
    /// as they are. Behaviour scripts use `entity.nav.go(...)`.
    #[pyo3(signature = (**changes))]
    fn nav_edit(&self, changes: Option<&Bound<'_, pyo3::types::PyDict>>) -> PyResult<()> {
        let mut edit = automata_nav::NavEdit::default();
        if let Some(changes) = changes {
            for (key, value) in changes.iter() {
                match key.extract::<String>()?.as_str() {
                    "go" => edit.target = Some(crate::nav::extract_target(&value)?),
                    "speed" => edit.speed = Some(value.extract()?),
                    "stop_distance" => edit.stop_distance = Some(value.extract()?),
                    "hover" => edit.hover = Some(value.extract()?),
                    other => {
                        return Err(pyo3::exceptions::PyTypeError::new_err(format!(
                            "nav_edit() got an unexpected keyword {other:?}"
                        )))
                    }
                }
            }
        }
        self.writes.borrow_mut().navs.push((self.id, edit));
        Ok(())
    }

    /// The ragdoll's start-of-frame state as a dict (`on` switched on,
    /// `mass`, `stiff` stiffness, `blend` blend-back time, `limp` physics
    /// has it, `w` its weight over the animation, `rest` limp and still,
    /// `hips` where the hips are or `None`), or `None` without a
    /// `Ragdoll`. Behaviour scripts read it through `entity.ragdoll`.
    #[getter]
    fn ragdoll_state<'py>(
        &self,
        py: Python<'py>,
    ) -> PyResult<Option<Bound<'py, pyo3::types::PyDict>>> {
        self.ragdoll
            .as_ref()
            .map(|s| crate::ragdoll::status_dict(py, s))
            .transpose()
    }

    /// The entity's Force Zone as `{"kind", "dir", "str", "fall", "on"}`,
    /// or `None` without one. Behaviour scripts read it through
    /// `entity.zone`.
    #[getter]
    fn zone_state<'py>(
        &self,
        py: Python<'py>,
    ) -> PyResult<Option<Bound<'py, pyo3::types::PyDict>>> {
        self.zone
            .as_ref()
            .map(|z| crate::zones::zone_dict(py, z))
            .transpose()
    }

    /// Changes the Force Zone (applied after the callback returns): `on`
    /// switches it, `strength` and `direction` (2 or 3 numbers) retune it.
    /// Behaviour scripts use `entity.zone.enabled = False` and the like.
    #[pyo3(signature = (**changes))]
    fn zone_edit(&mut self, changes: Option<&Bound<'_, pyo3::types::PyDict>>) -> PyResult<()> {
        let mut edit = automata_physics::ZoneEdit::default();
        if let Some(changes) = changes {
            for (key, value) in changes.iter() {
                match key.extract::<String>()?.as_str() {
                    "on" => edit.enabled = Some(value.extract()?),
                    "strength" => edit.strength = Some(value.extract()?),
                    "direction" => {
                        let d: Vec<f32> = value.extract()?;
                        edit.direction = match d.as_slice() {
                            [x, y] => Some([*x, *y, 0.0]),
                            [x, y, z] => Some([*x, *y, *z]),
                            _ => {
                                return Err(pyo3::exceptions::PyValueError::new_err(
                                    "direction takes 2 or 3 numbers",
                                ))
                            }
                        };
                    }
                    other => {
                        return Err(pyo3::exceptions::PyTypeError::new_err(format!(
                            "zone_edit() got an unexpected keyword {other:?}"
                        )))
                    }
                }
            }
        }
        if let Some(zone) = &mut self.zone {
            edit.apply(zone);
        }
        self.writes.borrow_mut().zones.push((self.id, edit));
        Ok(())
    }

    /// The entity's Character Motor as `{"g" grounded, "v" velocity, "w"
    /// where it's asked to walk, and each setting by name}`, or `None`
    /// without one. Behaviour scripts read it through `entity.motor`.
    #[getter]
    fn motor_state<'py>(
        &self,
        py: Python<'py>,
    ) -> PyResult<Option<Bound<'py, pyo3::types::PyDict>>> {
        self.motor
            .as_ref()
            .map(|m| crate::motor::motor_dict(py, m))
            .transpose()
    }

    /// Asks the Character Motor (applied after the callback returns):
    /// `move` (x, z) walks, `jump=True` jumps, `velocity` (3 numbers) sets
    /// how it moves, and any setting by name (`speed=8.0`) retunes it.
    /// Behaviour scripts use `entity.motor.move(x, z)` and the like.
    #[pyo3(signature = (**changes))]
    fn motor_edit(&mut self, changes: Option<&Bound<'_, pyo3::types::PyDict>>) -> PyResult<()> {
        let edit = crate::motor::motor_edit(changes)?;
        if let Some(motor) = &mut self.motor {
            edit.apply(motor);
        }
        self.writes.borrow_mut().motors.push((self.id, edit));
        Ok(())
    }

    /// The entity's hit volume as `{"name", "shape", "on", "n", "own",
    /// "hits"}` (hits as `[seq, other id, point, direction, volume]`), or
    /// `None` without one. Behaviour scripts read it through
    /// `entity.hit_volume` and get its hits in `on_hit`.
    #[getter]
    fn hit_volume_state<'py>(
        &self,
        py: Python<'py>,
    ) -> PyResult<Option<Bound<'py, pyo3::types::PyDict>>> {
        self.hit_volume
            .as_ref()
            .map(|(v, s, owner)| crate::hit_volumes::hit_volume_dict(py, v, s, *owner))
            .transpose()
    }

    /// Switches the hit volume (applied after the callback returns):
    /// `active` on or off; `restart=True` starts a new activation (on, and
    /// what it hit can be hit again). Behaviour scripts use
    /// `entity.hit_volume.active = True` and `entity.hit_volume.restart()`.
    #[pyo3(signature = (active = None, restart = false))]
    fn hit_volume_edit(&mut self, active: Option<bool>, restart: bool) {
        let edit = automata_physics::HitVolumeEdit { active, restart };
        if let Some((volume, _, _)) = &mut self.hit_volume {
            edit.apply(volume);
        }
        self.writes.borrow_mut().hit_volumes.push((self.id, edit));
    }

    /// The vehicle as `{"t", "s", "b"}` (its inputs), `"speed"`, `"gnd"`
    /// (a wheel on the ground), `"steering"`, `"ctl"` (default controls
    /// on), `"n"` (how many wheels) and `"wheels"` (`{"on", "spin",
    /// "steer", "susp"}` each), or `None` without a `Vehicle`. Behaviour
    /// scripts read it through `entity.vehicle`.
    #[getter]
    fn vehicle_state<'py>(
        &self,
        py: Python<'py>,
    ) -> PyResult<Option<Bound<'py, pyo3::types::PyDict>>> {
        self.vehicle
            .as_ref()
            .map(|(v, s)| crate::vehicles::vehicle_dict(py, v, Some(s)))
            .transpose()
    }

    /// Sets the vehicle's inputs (applied after the callback returns):
    /// `throttle` (-1..1), `steer` (-1..1, positive right), `brake` (0..1),
    /// and `controls` to hand it to the default keys and gamepad or take
    /// it back. Setting an input hands the vehicle to the script.
    /// Behaviour scripts use `entity.vehicle.throttle = 1` and the like.
    #[pyo3(signature = (**changes))]
    fn vehicle_edit(&mut self, changes: Option<&Bound<'_, pyo3::types::PyDict>>) -> PyResult<()> {
        let mut edit = automata_physics::VehicleEdit::default();
        if let Some(changes) = changes {
            for (key, value) in changes.iter() {
                let number = |v: &Bound<'_, PyAny>| -> PyResult<f32> {
                    let x: f32 = v.extract()?;
                    if x.is_finite() {
                        Ok(x)
                    } else {
                        Err(pyo3::exceptions::PyValueError::new_err(
                            "vehicle inputs must be numbers",
                        ))
                    }
                };
                match key.extract::<String>()?.as_str() {
                    "throttle" => edit.throttle = Some(number(&value)?),
                    "steer" => edit.steer = Some(number(&value)?),
                    "brake" => edit.brake = Some(number(&value)?),
                    "controls" => edit.controls = Some(value.extract()?),
                    other => {
                        return Err(pyo3::exceptions::PyTypeError::new_err(format!(
                            "vehicle_edit() got an unexpected keyword {other:?}"
                        )))
                    }
                }
            }
        }
        if let Some((vehicle, _)) = &mut self.vehicle {
            edit.apply(vehicle);
        }
        self.writes.borrow_mut().vehicles.push((self.id, edit));
        Ok(())
    }

    /// Changes the ragdoll (applied after the callback returns): `on`
    /// switches it, `mass` / `stiffness` / `blend_time` retune it, `push`
    /// is `(impulse, bone)` (bone `None`: the whole body) for the next
    /// physics step. Behaviour scripts use `entity.ragdoll.on()` and the
    /// like.
    #[pyo3(signature = (**changes))]
    fn ragdoll_edit(&self, changes: Option<&Bound<'_, pyo3::types::PyDict>>) -> PyResult<()> {
        let mut edit = automata_scene::RagdollEdit::default();
        if let Some(changes) = changes {
            for (key, value) in changes.iter() {
                match key.extract::<String>()?.as_str() {
                    "on" => edit.active = Some(value.extract()?),
                    "mass" => edit.mass = Some(value.extract()?),
                    "stiffness" => edit.stiffness = Some(value.extract()?),
                    "blend_time" => edit.blend_time = Some(value.extract()?),
                    "push" => {
                        let (impulse, bone): ((f32, f32, f32), Option<String>) = value.extract()?;
                        edit.pushes.push(automata_scene::RagdollPush {
                            bone,
                            impulse: glam::Vec3::new(impulse.0, impulse.1, impulse.2),
                        });
                    }
                    other => {
                        return Err(pyo3::exceptions::PyTypeError::new_err(format!(
                            "ragdoll_edit() got an unexpected keyword {other:?}"
                        )))
                    }
                }
            }
        }
        self.writes.borrow_mut().ragdolls.push((self.id, edit));
        Ok(())
    }

    /// Lets the entity fall (or move) through one-way colliders for
    /// `seconds` (applied after the callback returns). Behaviour scripts
    /// use `entity.drop_through()`.
    #[pyo3(signature = (seconds = automata_physics::one_way::DEFAULT_DROP_SECONDS))]
    fn drop_through(&self, seconds: f32) -> PyResult<()> {
        if !seconds.is_finite() || seconds <= 0.0 {
            return Err(pyo3::exceptions::PyValueError::new_err(format!(
                "drop_through takes a number of seconds above 0, got {seconds}"
            )));
        }
        self.writes.borrow_mut().drops.push((self.id, seconds));
        Ok(())
    }

    /// The sprite's start-of-frame state as a dict (`clip` playing or
    /// `None`, `frame`, `done` a one-shot clip ended, `clips` names, `fx` /
    /// `fy` flips, `layer`, `color`, `image`, `size`), or `None` without a
    /// `Sprite`. Behaviour scripts read it through `entity.sprite`.
    #[getter]
    fn sprite_state<'py>(
        &self,
        py: Python<'py>,
    ) -> PyResult<Option<Bound<'py, pyo3::types::PyDict>>> {
        self.sprite
            .as_ref()
            .map(|s| crate::sprite2d::state_dict(py, s))
            .transpose()
    }

    /// Changes the sprite (applied after the callback returns): `play` is
    /// `(clip, restart)`, `stop`, `frame`, `flip_x`, `flip_y`, `color`,
    /// `layer`, `image`, `size`. Behaviour scripts use
    /// `entity.sprite.play("run")` and the like.
    #[pyo3(signature = (**changes))]
    fn sprite_edit(&self, changes: Option<&Bound<'_, pyo3::types::PyDict>>) -> PyResult<()> {
        let edit = crate::sprite2d::edit_from(changes)?;
        self.writes.borrow_mut().sprites.push((self.id, edit));
        Ok(())
    }

    /// Queues the entity (and its children) for despawn after the callback.
    fn despawn(&self) -> PyResult<()> {
        let entity = entity_from_bits(self.id)?;
        self.writes.borrow_mut().despawns.push(entity);
        Ok(())
    }

    fn __repr__(&self) -> String {
        match &self.name {
            Some(name) => format!("EntityView(id={}, name={name:?})", self.id),
            None => format!("EntityView(id={})", self.id),
        }
    }
}

/// Extracts an engine transform from a `Transform` or `TransformRef`.
fn extract_transform(obj: &Bound<'_, PyAny>) -> PyResult<Transform> {
    if let Ok(t) = obj.cast::<PyTransform>() {
        return Ok(t.borrow().inner());
    }
    if let Ok(t) = obj.cast::<TransformRef>() {
        return Ok(t.borrow().current());
    }
    let typename = obj.get_type().name()?.to_string();
    Err(PyTypeError::new_err(format!(
        "expected a Transform or TransformRef, got {typename}"
    )))
}

/// Reconstructs an entity id from its bit representation.
pub(crate) fn entity_from_bits(bits: u64) -> PyResult<EntityId> {
    EntityId::from_bits(bits)
        .ok_or_else(|| PyValueError::new_err(format!("invalid entity id {bits}")))
}

/// A live handle to an entity's local transform.
///
/// Reads see pending writes made earlier in the same frame, falling back to
/// the start-of-frame value; attribute writes
/// (`tref.position = (1, 0, 0)`) compose field-by-field into a pending
/// transform that the engine applies right after the update callback
/// returns.
#[pyclass(name = "TransformRef", unsendable, module = "automata._core")]
#[derive(Debug, Clone)]
pub struct TransformRef {
    id: u64,
    base: Transform,
    writes: WriteQueue,
}

impl TransformRef {
    fn new(id: u64, base: Transform, writes: WriteQueue) -> Self {
        Self { id, base, writes }
    }

    /// The pending transform if a write already targeted this entity this
    /// frame, else the start-of-frame value.
    fn current(&self) -> Transform {
        self.writes
            .borrow()
            .transforms
            .get(&self.id)
            .copied()
            .unwrap_or(self.base)
    }

    /// Updates one field of the pending transform.
    fn update(&mut self, f: impl FnOnce(&mut Transform)) {
        let mut writes = self.writes.borrow_mut();
        let entry = writes.transforms.entry(self.id).or_insert(self.base);
        f(entry);
    }
}

#[pymethods]
impl TransformRef {
    /// The `(x, y, z)` position relative to the parent.
    #[getter]
    fn position(&self) -> (f32, f32, f32) {
        let p = self.current().position;
        (p.x, p.y, p.z)
    }

    #[setter]
    fn set_position(&mut self, position: (f32, f32, f32)) {
        self.update(|t| t.position = glam::Vec3::new(position.0, position.1, position.2));
    }

    /// The rotation as Euler angles `(x, y, z)` in radians.
    #[getter]
    fn rotation_euler(&self) -> (f32, f32, f32) {
        self.current().rotation.to_euler(glam::EulerRot::XYZ)
    }

    #[setter]
    fn set_rotation_euler(&mut self, rotation: (f32, f32, f32)) {
        self.update(|t| {
            t.rotation =
                glam::Quat::from_euler(glam::EulerRot::XYZ, rotation.0, rotation.1, rotation.2);
        });
    }

    /// The `(x, y, z)` scale relative to the parent.
    #[getter]
    fn scale(&self) -> (f32, f32, f32) {
        let s = self.current().scale;
        (s.x, s.y, s.z)
    }

    #[setter]
    fn set_scale(&mut self, scale: (f32, f32, f32)) {
        self.update(|t| t.scale = glam::Vec3::new(scale.0, scale.1, scale.2));
    }

    /// Replaces the whole transform (applied after the callback returns).
    fn set(&mut self, transform: &Bound<'_, PyAny>) -> PyResult<()> {
        let value = extract_transform(transform)?;
        self.update(|t| *t = value);
        Ok(())
    }

    /// A detached [`Transform`] copy of the current value.
    fn copy(&self) -> PyTransform {
        PyTransform::from_inner(self.current())
    }

    fn __repr__(&self) -> String {
        let p = self.current().position;
        format!(
            "TransformRef(id={}, position=({:.3}, {:.3}, {:.3}))",
            self.id, p.x, p.y, p.z
        )
    }
}
