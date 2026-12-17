//! Firing projectiles from prefab files (L1c): the
//! [`ShotSpawner`] a game's runtime uses for
//! `ctx.projectiles.fire`, reading each prefab once.
//!
//! The physics worlds move the shots and report what they strike (see
//! [`automata_physics::projectile`]); this makes them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use automata_physics::{FireRequest, ShotSpawner};
use automata_scene::{Entity, SceneWorld};

use crate::SceneFile;

/// Prefab files read so far, by path (as requests name them).
#[derive(Debug, Default)]
pub struct PrefabCache {
    files: HashMap<String, SceneFile>,
}

impl PrefabCache {
    /// An empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Forgets what was read (prefab files changed on disk).
    pub fn clear(&mut self) {
        self.files.clear();
    }

    /// `prefab` (a path relative to `root`, or absolute), read once.
    ///
    /// # Errors
    ///
    /// A missing, unreadable or empty file.
    pub fn get(&mut self, root: &Path, prefab: &str) -> Result<&SceneFile, String> {
        if !self.files.contains_key(prefab) {
            let file = crate::net::load_prefab(root, prefab)?;
            self.files.insert(prefab.to_string(), file);
        }
        Ok(&self.files[prefab])
    }
}

/// Fires `requests` into `world`: parked shots reused, new ones made from
/// the prefab files (paths relative to `root`). Returns each shot's
/// entity, or why it couldn't be fired.
pub fn fire_from_prefabs(
    world: &mut SceneWorld,
    root: &Path,
    cache: &mut PrefabCache,
    requests: &[FireRequest],
) -> Vec<Result<Entity, String>> {
    let mut host = PrefabShots {
        world,
        root: root.to_path_buf(),
        cache,
    };
    automata_physics::fire_projectiles_with(&mut host, requests)
}

/// Spawns shots from prefab files.
struct PrefabShots<'a> {
    world: &'a mut SceneWorld,
    root: PathBuf,
    cache: &'a mut PrefabCache,
}

impl ShotSpawner for PrefabShots<'_> {
    fn world(&mut self) -> &mut SceneWorld {
        self.world
    }

    fn spawn_shot(&mut self, request: &FireRequest) -> Result<Entity, String> {
        let file = self.cache.get(&self.root, &request.prefab)?;
        let mut first = None;
        for data in &file.entities {
            let e = crate::scene_file::spawn_entity(self.world, data);
            first.get_or_insert(e);
        }
        first.ok_or_else(|| format!("{} has no entities", request.prefab))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use automata_physics::{live_projectiles, Projectile};
    use glam::Vec3;

    #[test]
    fn prefabs_are_read_once_and_parked_shots_reused() {
        let dir = std::env::temp_dir().join(format!("automata-shots-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let prefab = SceneFile {
            version: 1,
            entities: vec![crate::scene_file::EntityData {
                name: Some("Bolt".into()),
                projectile: Some(Projectile::bullet(50.0)),
                ..Default::default()
            }],
        };
        std::fs::write(dir.join("bolt.prefab"), prefab.to_ron().unwrap()).unwrap();
        std::fs::write(
            dir.join("rock.prefab"),
            "(version: 1, entities: [(name: Some(\"Rock\"))])",
        )
        .unwrap();
        let mut world = SceneWorld::new();
        let mut cache = PrefabCache::new();
        let request = |prefab: &str| FireRequest {
            prefab: prefab.into(),
            position: Vec3::new(1.0, 2.0, 3.0),
            direction: Some(Vec3::Y),
            ..FireRequest::default()
        };
        let shots = fire_from_prefabs(
            &mut world,
            &dir,
            &mut cache,
            &[request("bolt.prefab"), request("bolt.prefab")],
        );
        let first = shots[0].clone().unwrap();
        assert_eq!(live_projectiles(&world, Some("bolt.prefab")), 2);
        let f = *world
            .get::<&automata_physics::ProjectileFlight>(first)
            .unwrap();
        assert_eq!(f.velocity, Vec3::new(0.0, 50.0, 0.0));
        automata_physics::clear_projectiles(&mut world, None);
        // The file goes away: the cached copy and the parked shots do.
        std::fs::remove_file(dir.join("bolt.prefab")).unwrap();
        let again = fire_from_prefabs(&mut world, &dir, &mut cache, &[request("bolt.prefab")]);
        assert!(again[0].is_ok());
        let wrong = fire_from_prefabs(
            &mut world,
            &dir,
            &mut cache,
            &[request("rock.prefab"), request("gone.prefab")],
        );
        assert!(wrong[0].as_ref().unwrap_err().contains("no Projectile"));
        assert!(wrong[1].is_err());
        assert_eq!(
            world.query::<&automata_scene::Name>().iter().count(),
            2,
            "the rock went"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
