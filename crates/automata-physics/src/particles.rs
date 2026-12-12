//! Particles that hit colliders: the scene's emitters, stepped with this
//! world's ray cast.

use automata_scene::SceneWorld;
use glam::Vec3;

use crate::{PhysicsWorld3D, RayFilter};

/// Runs every particle emitter in `world` for `dt` seconds (see
/// [`automata_scene::simulate_particles`]); particles whose emitters
/// collide hit `physics`' colliders (sensors aside) as well as their floor.
pub fn simulate_particles(world: &mut SceneWorld, physics: &PhysicsWorld3D, dt: f32) {
    let filter = RayFilter::no_sensors();
    let rays = |from: Vec3, to: Vec3| {
        let along = to - from;
        let length = along.length();
        if length <= f32::EPSILON || !length.is_finite() {
            return None;
        }
        physics
            .cast_ray(from, along / length, length, &filter)
            .map(|hit| (hit.point, hit.normal))
    };
    automata_scene::simulate_particles_with(world, dt, &rays);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Collider3D, RigidBody};
    use automata_scene::{
        GlobalTransform, ParticleCollision, ParticleEmitter, ParticleState, Transform,
    };

    #[test]
    fn particles_stick_to_colliders() {
        let mut world = SceneWorld::new();
        // A wide slab whose top is at y = 1, well above the emitter's floor.
        world.spawn((
            Transform::from_position(Vec3::new(0.0, 0.5, 0.0)),
            RigidBody::fixed(),
            Collider3D::cuboid(40.0, 1.0, 40.0),
        ));
        let at = Transform::from_position(Vec3::new(0.0, 4.0, 0.0));
        let rain = world.spawn((
            at,
            GlobalTransform(at.to_matrix()),
            ParticleEmitter {
                rate: 40.0,
                lifetime: [3.0, 3.0],
                speed: [0.0, 0.0],
                cone_angle: 0.0,
                gravity: 9.81,
                collision: ParticleCollision::Stick,
                floor: None,
                ..ParticleEmitter::default()
            },
        ));
        let mut physics = PhysicsWorld3D::new();
        physics.sync_from_scene(&mut world);
        physics.step(&mut world, 1.0 / 60.0);
        for _ in 0..90 {
            simulate_particles(&mut world, &physics, 1.0 / 60.0);
        }
        let state = world.get::<&ParticleState>(rain).unwrap();
        let lowest = state.positions().map(|p| p.y).fold(f32::MAX, f32::min);
        assert!(state.positions().count() > 10);
        assert!(lowest > 0.9, "stuck on the slab, not through it: {lowest}");
        // Without the colliders they fall on through.
        drop(state);
        let mut bare = SceneWorld::new();
        let rain = bare.spawn((
            at,
            GlobalTransform(at.to_matrix()),
            ParticleEmitter::clone(&world.get::<&ParticleEmitter>(rain).unwrap()),
        ));
        for _ in 0..90 {
            automata_scene::simulate_particles(&mut bare, 1.0 / 60.0);
        }
        let state = bare.get::<&ParticleState>(rain).unwrap();
        assert!(state.positions().any(|p| p.y < 0.0));
    }
}
