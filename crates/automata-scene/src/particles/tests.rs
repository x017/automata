use super::*;
use std::collections::HashSet;

fn run(world: &mut SceneWorld, seconds: f32) {
    let dt = 1.0 / 60.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    for _ in 0..(seconds / dt).round() as usize {
        simulate_particles(world, dt);
    }
}

fn state(world: &SceneWorld, entity: hecs::Entity) -> ParticleState {
    ParticleState::clone(&world.get::<&ParticleState>(entity).unwrap())
}

fn place(world: &mut SceneWorld, emitter: ParticleEmitter, at: Vec3) -> hecs::Entity {
    let t = Transform::from_position(at);
    world.spawn((t, GlobalTransform(t.to_matrix()), emitter))
}

#[test]
fn emitters_make_particles_at_their_rate_up_to_the_cap() {
    let mut world = SceneWorld::new();
    let e = place(
        &mut world,
        ParticleEmitter {
            rate: 30.0,
            lifetime: [10.0, 10.0],
            ..ParticleEmitter::default()
        },
        Vec3::ZERO,
    );
    run(&mut world, 1.0);
    let n = state(&world, e).len();
    assert!((28..=31).contains(&n), "{n}");
    world.get::<&mut ParticleEmitter>(e).unwrap().max_particles = 40;
    run(&mut world, 2.0);
    assert_eq!(state(&world, e).len(), 40);
    // Stopped: no new ones; the old ones live out their lives.
    world.get::<&mut ParticleEmitter>(e).unwrap().emitting = false;
    run(&mut world, 1.0);
    assert_eq!(state(&world, e).len(), 40);
}

#[test]
fn particles_die_at_the_end_of_their_lifetime() {
    let mut world = SceneWorld::new();
    let e = place(
        &mut world,
        ParticleEmitter {
            rate: 0.0,
            burst: 50,
            lifetime: [0.5, 1.0],
            ..ParticleEmitter::default()
        },
        Vec3::ZERO,
    );
    run(&mut world, 0.1);
    assert_eq!(state(&world, e).len(), 50, "the burst comes at once");
    run(&mut world, 0.6);
    let left = state(&world, e).len();
    assert!(left > 0 && left < 50, "{left}");
    run(&mut world, 0.5);
    assert!(state(&world, e).is_empty());
}

#[test]
fn gravity_drags_and_cones_shape_the_flight() {
    let mut world = SceneWorld::new();
    let up = ParticleEmitter {
        rate: 0.0,
        burst: 200,
        shape: EmitterShape::Point,
        cone_angle: 10.0,
        speed: [5.0, 5.0],
        lifetime: [10.0, 10.0],
        ..ParticleEmitter::default()
    };
    let rising = place(&mut world, up.clone(), Vec3::ZERO);
    let falling = place(
        &mut world,
        ParticleEmitter {
            gravity: 9.81,
            ..up.clone()
        },
        Vec3::new(100.0, 0.0, 0.0),
    );
    let slowed = place(
        &mut world,
        ParticleEmitter { drag: 3.0, ..up },
        Vec3::new(200.0, 0.0, 0.0),
    );
    run(&mut world, 1.0);
    for p in state(&world, rising).positions() {
        // Straight up within 10° of +Y, 5 m away.
        assert!((p.length() - 5.0).abs() < 0.2, "{p}");
        assert!(p.y / p.length() > 10f32.to_radians().cos() - 0.01, "{p}");
    }
    let mean_y = |e| {
        let s = state(&world, e);
        #[allow(clippy::cast_precision_loss)]
        let n = s.len() as f32;
        s.positions().map(|p| p.y).sum::<f32>() / n
    };
    let (y_rise, y_fall, y_slow) = (mean_y(rising), mean_y(falling), mean_y(slowed));
    // Falling: about 5 - g/2 after a second.
    assert!(
        (y_fall - (y_rise - 4.9)).abs() < 0.2,
        "{y_fall} vs {y_rise}"
    );
    assert!(y_slow < y_rise - 1.5, "drag slows them: {y_slow}");
}

#[test]
fn shapes_place_particles_inside_them_and_spheres_fly_outward() {
    let mut world = SceneWorld::new();
    let still = ParticleEmitter {
        rate: 0.0,
        burst: 300,
        speed: [0.0, 0.0],
        lifetime: [10.0, 10.0],
        ..ParticleEmitter::default()
    };
    let boxed = place(
        &mut world,
        ParticleEmitter {
            shape: EmitterShape::Box,
            shape_size: [2.0, 0.5, 1.0],
            ..still.clone()
        },
        Vec3::new(10.0, 0.0, 0.0),
    );
    let ball = place(
        &mut world,
        ParticleEmitter {
            shape: EmitterShape::Sphere,
            shape_size: [1.5, 0.0, 0.0],
            speed: [1.0, 1.0],
            ..still.clone()
        },
        Vec3::ZERO,
    );
    let disc = place(
        &mut world,
        ParticleEmitter {
            shape: EmitterShape::Cone,
            shape_size: [0.5, 0.0, 0.0],
            ..still
        },
        Vec3::new(-10.0, 0.0, 0.0),
    );
    simulate_particles(&mut world, 0.0);
    let mut spread = Vec3::ZERO;
    for p in state(&world, boxed).positions() {
        let d = (p - Vec3::new(10.0, 0.0, 0.0)).abs();
        assert!(d.x <= 2.0 && d.y <= 0.5 && d.z <= 1.0, "{d}");
        spread = spread.max(d);
    }
    assert!(
        spread.x > 1.8 && spread.y > 0.4 && spread.z > 0.9,
        "{spread}"
    );
    for p in state(&world, disc).positions() {
        let d = p - Vec3::new(-10.0, 0.0, 0.0);
        assert!(d.y.abs() < 1e-5 && d.length() <= 0.5 + 1e-5, "{d}");
    }
    let before: Vec<Vec3> = state(&world, ball).positions().collect();
    assert!(before.iter().all(|p| p.length() <= 1.5 + 1e-4));
    run(&mut world, 0.5);
    let after: Vec<Vec3> = state(&world, ball).positions().collect();
    for (a, b) in before.iter().zip(&after) {
        assert!(b.length() > a.length() + 0.4, "outward: {a} -> {b}");
    }
}

#[test]
fn world_space_particles_stay_behind_and_local_ones_follow() {
    let mut world = SceneWorld::new();
    let still = ParticleEmitter {
        rate: 0.0,
        burst: 10,
        shape: EmitterShape::Point,
        speed: [0.0, 0.0],
        lifetime: [10.0, 10.0],
        ..ParticleEmitter::default()
    };
    let trail = place(&mut world, still.clone(), Vec3::ZERO);
    let carried = place(
        &mut world,
        ParticleEmitter {
            world_space: false,
            ..still
        },
        Vec3::ZERO,
    );
    simulate_particles(&mut world, 0.0);
    let moved = GlobalTransform(Mat4::from_translation(Vec3::new(5.0, 0.0, 0.0)));
    for e in [trail, carried] {
        *world.get::<&mut GlobalTransform>(e).unwrap() = moved;
    }
    let mut draw = automata_renderer::DrawList::new();
    record_particles(&world, &mut draw, &HashSet::default());
    let xs: Vec<f32> = draw
        .particle_batches()
        .iter()
        .map(|b| b.instances[0].position[0])
        .collect();
    assert_eq!(xs.len(), 2);
    assert!(xs.contains(&0.0) && xs.contains(&5.0), "{xs:?}");
}

#[test]
fn particles_grow_change_colour_and_fade_over_their_life() {
    let mut world = SceneWorld::new();
    let emitter = ParticleEmitter {
        rate: 0.0,
        burst: 1,
        lifetime: [1.0, 1.0],
        speed: [0.0, 0.0],
        size: [1.0, 3.0],
        size_spread: 0.0,
        color: [1.0, 0.0, 0.0, 1.0],
        color_end: [0.0, 0.0, 1.0, 1.0],
        fade_in: 0.2,
        fade_out: 0.2,
        stretch: 0.5,
        ..ParticleEmitter::default()
    };
    place(&mut world, emitter, Vec3::ZERO);
    let look = |world: &SceneWorld| {
        let mut draw = automata_renderer::DrawList::new();
        record_particles(world, &mut draw, &HashSet::default());
        draw.particle_batches()[0].instances[0]
    };
    simulate_particles(&mut world, 0.0);
    let born = look(&world);
    assert!((born.size - 1.0).abs() < 1e-5);
    assert!(born.color[3].abs() < 1e-5, "fades in from nothing");
    run(&mut world, 0.5);
    let mid = look(&world);
    assert!((mid.size - 2.0).abs() < 0.05, "{}", mid.size);
    assert!((mid.color[0] - 0.5).abs() < 0.05 && (mid.color[2] - 0.5).abs() < 0.05);
    assert!((mid.color[3] - 1.0).abs() < 1e-5, "fully visible mid-life");
    run(&mut world, 0.42);
    let old = look(&world);
    assert!(old.color[3] < 0.5, "fading out: {}", old.color[3]);
}

#[test]
fn previews_replay_finished_bursts_instead_of_despawning() {
    let mut world = SceneWorld::new();
    let e = world.spawn((
        ParticleEmitter::preset("sparks").unwrap(),
        GlobalTransform(Mat4::IDENTITY),
    ));
    let mut bursts = 0;
    let mut was_empty = true;
    for _ in 0..(4 * 60) {
        preview_particles(&mut world, 1.0 / 60.0);
        let n = world.get::<&ParticleState>(e).map_or(0, |s| s.len());
        if n > 0 && was_empty {
            bursts += 1;
        }
        was_empty = n == 0;
    }
    assert!(world.contains(e), "the preview keeps the entity");
    assert!(bursts >= 2, "sparks replay: {bursts} bursts in 4 s");
}

#[test]
fn one_shot_bursts_clean_up_after_themselves() {
    let mut world = SceneWorld::new();
    let sparks = ParticleEmitter::preset("sparks").unwrap();
    let e = spawn_burst(
        &mut world,
        sparks,
        Vec3::new(1.0, 2.0, 3.0),
        Some(Vec3::X),
        Some(12),
    );
    simulate_particles(&mut world, 1.0 / 60.0);
    let s = state(&world, e);
    assert_eq!(s.len(), 12);
    // They fly off along +X (the wall's normal), not up.
    run(&mut world, 0.1);
    let mean_x: f32 = state(&world, e).positions().map(|p| p.x - 1.0).sum::<f32>() / 12.0;
    assert!(mean_x > 0.2, "{mean_x}");
    run(&mut world, 1.0);
    assert!(!world.contains(e), "gone once the sparks die");
}

#[test]
fn bursts_add_to_an_emitter_and_need_one() {
    let mut world = SceneWorld::new();
    let e = place(
        &mut world,
        ParticleEmitter {
            rate: 0.0,
            lifetime: [5.0, 5.0],
            ..ParticleEmitter::default()
        },
        Vec3::ZERO,
    );
    assert!(burst(&mut world, e, 7));
    simulate_particles(&mut world, 0.01);
    assert_eq!(state(&world, e).len(), 7);
    assert!(burst(&mut world, e, 3));
    simulate_particles(&mut world, 0.01);
    assert_eq!(state(&world, e).len(), 10);
    let plain = world.spawn((Transform::IDENTITY,));
    assert!(!burst(&mut world, plain, 3));
    // Removing the emitter drops its particles.
    world.remove_one::<ParticleEmitter>(e).unwrap();
    simulate_particles(&mut world, 0.01);
    assert!(world.get::<&ParticleState>(e).is_err());
}

#[test]
fn presets_exist_by_name_and_are_recognised() {
    for name in PRESETS {
        let preset = ParticleEmitter::preset(name).unwrap();
        assert_eq!(preset.preset_name(), Some(name));
        assert_eq!(
            ParticleEmitter::preset(&name.to_uppercase()),
            Some(preset.clone())
        );
        let mut tweaked = preset;
        tweaked.rate += 1.0;
        assert_eq!(tweaked.preset_name(), None);
    }
    assert!(ParticleEmitter::preset("lava").is_none());
    assert_eq!(ParticleEmitter::default().preset_name(), None);
    let fire = ParticleEmitter::preset("fire").unwrap();
    assert_eq!(fire.blend, ParticleBlend::Additive);
    assert!(ParticleEmitter::preset("smoke").unwrap().lit);
}

#[test]
fn motes_fill_the_air_around_the_camera() {
    let motes = ParticleEmitter::preset("motes").unwrap();
    assert!(motes.follow_camera && motes.lit);
    assert_eq!(motes.wrap_box(), [10.0, 5.0, 10.0]);
    let mut world = SceneWorld::new();
    let e = world.spawn((Transform::IDENTITY, motes));
    crate::propagate_transforms(&mut world);
    simulate_particles(&mut world, 0.05);
    let mut draw = automata_renderer::DrawList::new();
    record_particles(&world, &mut draw, &HashSet::default());
    let batch = &draw.particle_batches()[0];
    assert_eq!(batch.wrap, Some([10.0, 5.0, 10.0]));
    assert!(
        batch.instances.len() >= 260,
        "the burst fills the box at once"
    );
    // Off, they're drawn where they are.
    world.get::<&mut ParticleEmitter>(e).unwrap().follow_camera = false;
    let mut draw = automata_renderer::DrawList::new();
    record_particles(&world, &mut draw, &HashSet::default());
    assert_eq!(draw.particle_batches()[0].wrap, None);
    let mut plain = ParticleEmitter::default();
    plain
        .set_field("follow_camera", &FieldValue::Bool(true))
        .unwrap();
    assert!(plain.follow_camera);
}

#[test]
fn fields_set_by_name_clamp_and_reject_nonsense() {
    let mut e = ParticleEmitter::default();
    e.set_field("rate", &FieldValue::Number(-5.0)).unwrap();
    assert!(e.rate.abs() < f32::EPSILON, "no negative rates");
    e.set_field("size", &FieldValue::Number(0.5)).unwrap();
    assert_eq!(e.size, [0.5, 0.5]);
    e.set_field("color", &FieldValue::Numbers(vec![1.0, 0.5, 0.0]))
        .unwrap();
    assert_eq!(e.color, [1.0, 0.5, 0.0, 1.0]);
    e.set_field("blend", &FieldValue::Text("additive".into()))
        .unwrap();
    assert_eq!(e.blend, ParticleBlend::Additive);
    e.set_field("sprite", &FieldValue::Text("PUFF".into()))
        .unwrap();
    assert_eq!(e.sprite, ParticleSprite::Puff);
    e.set_field("burst", &FieldValue::Number(12.4)).unwrap();
    assert_eq!(e.burst, 12);
    e.set_field("lit", &FieldValue::Bool(true)).unwrap();
    assert!(e.lit);
    assert!(e
        .set_field("shape", &FieldValue::Text("donut".into()))
        .is_err());
    assert!(e
        .set_field("rate", &FieldValue::Text("fast".into()))
        .is_err());
    assert!(e.set_field("colour", &FieldValue::Number(1.0)).is_err());
    assert!(e
        .set_field("color", &FieldValue::Numbers(vec![1.0]))
        .is_err());
    assert_eq!(ParticleEmitter::FIELDS.len(), 55);
    // Every field a script can set is one the scene file holds (the
    // Particles 2.0 ones once they're set: see the test below).
    let saved = ParticleEmitter::default().to_ron();
    for name in &ParticleEmitter::FIELDS[..29] {
        assert!(saved.contains(&format!("{name}:")), "{name} is saved");
    }
    for name in ParticleEmitter::FIELDS {
        let probe = [
            FieldValue::Number(1.0),
            FieldValue::Numbers(vec![1.0; 4]),
            FieldValue::Text("point".into()),
            FieldValue::Text("alpha".into()),
            FieldValue::Text("dot".into()),
            FieldValue::Numbers(vec![1.0; 3]),
            FieldValue::Numbers(vec![1.0; 2]),
            FieldValue::Text("bounce".into()),
            FieldValue::Text("gpu".into()),
            FieldValue::List(vec![FieldValue::Numbers(vec![0.0, 1.0, 1.0, 1.0, 1.0])]),
            FieldValue::List(vec![FieldValue::Map(vec![(
                "effect".into(),
                FieldValue::Text("smoke".into()),
            )])]),
        ];
        assert!(
            probe
                .iter()
                .any(|v| ParticleEmitter::default().set_field(name, v).is_ok()),
            "{name} is settable"
        );
    }
}

#[test]
fn sprite_sheets_play_over_each_particles_life() {
    use super::state::Particle;
    let e = ParticleEmitter {
        sheet: [2, 2],
        ..ParticleEmitter::default()
    };
    let at = |t: f32| draw::uv(&e, true, &Particle::aged(t, 1.0, 0));
    assert_eq!(at(0.0), [0.0, 0.0, 0.5, 0.5]);
    assert_eq!(at(0.3), [0.5, 0.0, 1.0, 0.5]);
    assert_eq!(at(0.6), [0.0, 0.5, 0.5, 1.0]);
    assert_eq!(at(1.0), [0.5, 0.5, 1.0, 1.0]);
    // Without a texture, the built-in sprite (any variant).
    assert_eq!(
        draw::uv(&e, false, &Particle::aged(0.5, 1.0, 3)),
        ParticleSprite::Dot.uv(0)
    );
    // At a frame rate they loop, from a random frame when asked.
    let fps = ParticleEmitter {
        sheet_fps: 4.0,
        ..e.clone()
    };
    let cell = |age: f32, frame: u32| draw::uv(&fps, true, &Particle::aged(age, 10.0, frame));
    assert_eq!(cell(0.0, 0), at(0.0));
    assert_eq!(cell(0.26, 0), at(0.3));
    assert_eq!(
        cell(1.0, 0),
        at(0.0),
        "4 frames at 4 per second loop each second"
    );
    assert_eq!(cell(0.0, 2), at(0.0), "no random start unless asked");
    let random = ParticleEmitter {
        sheet_random: true,
        ..fps
    };
    assert_eq!(
        draw::uv(&random, true, &Particle::aged(0.0, 10.0, 2)),
        at(0.6)
    );
    // Random without a rate: one frame for life (variants).
    let variants = ParticleEmitter {
        sheet_random: true,
        ..e.clone()
    };
    assert_eq!(
        draw::uv(&variants, true, &Particle::aged(0.9, 1.0, 1)),
        at(0.3)
    );
}

// ---- K1a: curves, forces, collisions, sub-emitters, trails, meshes, lights ----

/// A state holding `particles` (for tests of how they draw).
fn holding(particles: Vec<super::state::Particle>) -> ParticleState {
    let mut s = ParticleState::default();
    s.particles = particles;
    s
}

#[test]
fn curves_and_gradients_shape_particles_over_their_life() {
    use super::state::Particle;
    let e = ParticleEmitter {
        size: [0.0, 2.0],
        size_spread: 0.0,
        size_curve: vec![[0.0, 0.0], [0.5, 1.0], [1.0, 0.0]],
        gradient: vec![(0.0, [1.0, 0.0, 0.0, 1.0]), (1.0, [0.0, 0.0, 1.0, 1.0])],
        opacity_curve: vec![[0.0, 1.0], [1.0, 0.0]],
        fade_in: 0.0,
        fade_out: 0.0,
        ..ParticleEmitter::default()
    };
    let at = |t: f32| {
        let s = holding(vec![Particle::aged(t, 1.0, 0)]);
        draw::batch(&e, &s, Mat4::IDENTITY, None).instances[0]
    };
    let mid = at(0.5);
    assert!(
        (mid.size - 2.0).abs() < 1e-5,
        "grows to size[1] halfway: {}",
        mid.size
    );
    assert!(at(0.9).size < 0.5, "then shrinks back");
    assert!((mid.color[0] - 0.5).abs() < 1e-5 && (mid.color[2] - 0.5).abs() < 1e-5);
    assert!(
        (mid.color[3] - 0.5).abs() < 1e-5,
        "the opacity curve fades it"
    );
    // Without a gradient, color to color_end as before.
    let plain = ParticleEmitter {
        gradient: Vec::new(),
        ..e.clone()
    };
    let s = holding(vec![Particle::aged(0.5, 1.0, 0)]);
    let c = draw::batch(&plain, &s, Mat4::IDENTITY, None).instances[0].color;
    assert!((c[0] - 1.0).abs() < 1e-5, "{c:?}");
}

#[test]
fn a_speed_curve_holds_particles_then_lets_them_go() {
    let mut world = SceneWorld::new();
    let e = place(
        &mut world,
        ParticleEmitter {
            rate: 0.0,
            burst: 20,
            lifetime: [2.0, 2.0],
            shape: EmitterShape::Point,
            speed: [2.0, 2.0],
            speed_curve: vec![[0.0, 0.0], [0.5, 0.0], [0.5, 1.0]],
            ..ParticleEmitter::default()
        },
        Vec3::ZERO,
    );
    run(&mut world, 0.8);
    assert!(
        state(&world, e).positions().all(|p| p.length() < 1e-4),
        "held still"
    );
    run(&mut world, 0.6);
    assert!(
        state(&world, e).positions().all(|p| p.length() > 0.5),
        "then away"
    );
}

fn spread(world: &SceneWorld, e: hecs::Entity) -> f32 {
    let s = state(world, e);
    let n = s.len().max(1) as f32;
    let mean = s.positions().sum::<Vec3>() / n;
    s.positions().map(|p| (p - mean).length()).sum::<f32>() / n
}

#[test]
#[allow(clippy::many_single_char_names)]
fn wind_turbulence_vortex_and_attraction_push_particles() {
    let still = ParticleEmitter {
        rate: 0.0,
        burst: 60,
        lifetime: [5.0, 5.0],
        shape: EmitterShape::Point,
        speed: [0.0, 0.0],
        ..ParticleEmitter::default()
    };
    // Wind: along the Environment's, as hard as `wind` says.
    let mut world = SceneWorld::new();
    world.spawn((automata_renderer::Environment {
        wind: 1.0,
        wind_direction: 90.0, // toward +Z
        ..automata_renderer::Environment::default()
    },));
    let blown = place(
        &mut world,
        ParticleEmitter {
            wind: 1.0,
            ..still.clone()
        },
        Vec3::ZERO,
    );
    let calm = place(&mut world, still.clone(), Vec3::new(5.0, 0.0, 0.0));
    run(&mut world, 1.0);
    let z = state(&world, blown).positions().map(|p| p.z).sum::<f32>() / 60.0;
    assert!(
        (2.5..3.5).contains(&z),
        "6 m/s² for a second: ~3 m, got {z}"
    );
    assert!(state(&world, calm).positions().all(|p| p.z.abs() < 1e-5));

    // Turbulence scatters what starts together.
    let mut world = SceneWorld::new();
    let swirly = ParticleEmitter {
        shape: EmitterShape::Box,
        shape_size: [0.5, 0.5, 0.5],
        turbulence: 8.0,
        turbulence_scale: 0.3,
        ..still.clone()
    };
    let calm = ParticleEmitter {
        turbulence: 0.0,
        ..swirly.clone()
    };
    let a = place(&mut world, swirly, Vec3::ZERO);
    let b = place(&mut world, calm, Vec3::new(50.0, 0.0, 0.0));
    run(&mut world, 1.0);
    assert!(
        spread(&world, a) > spread(&world, b) + 0.5,
        "{} {}",
        spread(&world, a),
        spread(&world, b)
    );

    // A vortex turns them around the emitter's up axis; attraction pulls
    // them in.
    let mut world = SceneWorld::new();
    let ring = ParticleEmitter {
        shape: EmitterShape::Cone,
        shape_size: [1.0, 0.0, 1.0],
        cone_angle: 0.0,
        drag: 1.0,
        ..still.clone()
    };
    let spun = place(
        &mut world,
        ParticleEmitter {
            vortex: 3.0,
            ..ring.clone()
        },
        Vec3::ZERO,
    );
    let pulled = place(
        &mut world,
        ParticleEmitter {
            attract: 4.0,
            ..ring
        },
        Vec3::new(10.0, 0.0, 0.0),
    );
    run(&mut world, 0.5);
    let s = state(&world, spun);
    // Angular momentum about +Y: positive (counter-clockwise seen from above).
    let turning: f32 = s
        .positions()
        .zip(s.velocities())
        .map(|(p, v)| p.cross(v).y)
        .sum();
    assert!(turning > 1.0, "{turning}");
    let r = |w: &SceneWorld, e, c: Vec3| {
        state(w, e)
            .positions()
            .map(|p| (p - c).length())
            .sum::<f32>()
            / 60.0
    };
    assert!(
        r(&world, pulled, Vec3::new(10.0, 0.0, 0.0)) < 0.8,
        "pulled in from ~0.67 m"
    );
    assert!(
        r(&world, spun, Vec3::ZERO) > 0.6,
        "a vortex alone doesn't pull in"
    );
}

fn faller(collision: ParticleCollision) -> ParticleEmitter {
    ParticleEmitter {
        rate: 0.0,
        burst: 30,
        lifetime: [4.0, 4.0],
        shape: EmitterShape::Point,
        cone_angle: 30.0,
        speed: [1.0, 2.0],
        gravity: 9.81,
        collision,
        floor: Some(0.0),
        ..ParticleEmitter::default()
    }
}

#[test]
fn particles_bounce_die_or_stick_on_the_floor() {
    let mut world = SceneWorld::new();
    let bounce = place(
        &mut world,
        faller(ParticleCollision::Bounce),
        Vec3::new(0.0, 1.0, 0.0),
    );
    let die = place(
        &mut world,
        faller(ParticleCollision::Die),
        Vec3::new(10.0, 1.0, 0.0),
    );
    let stick = place(
        &mut world,
        faller(ParticleCollision::Stick),
        Vec3::new(20.0, 1.0, 0.0),
    );
    let through = place(
        &mut world,
        faller(ParticleCollision::None),
        Vec3::new(30.0, 1.0, 0.0),
    );
    run(&mut world, 2.3);
    let s = state(&world, bounce);
    assert_eq!(s.len(), 30);
    assert!(s.positions().all(|p| p.y >= 0.0), "never below the floor");
    assert_eq!(
        s.resting(),
        30,
        "they bounce lower and lower and come to rest"
    );
    assert_eq!(state(&world, die).len(), 0, "they die where they land");
    let s = state(&world, stick);
    assert_eq!((s.len(), s.resting()), (30, 30));
    assert!(
        s.positions().all(|p| p.y.abs() < 0.01),
        "stuck on the floor"
    );
    assert!(
        state(&world, through).positions().all(|p| p.y < -5.0),
        "no collision: they fall through"
    );
}

#[test]
fn particles_hit_the_colliders_rays_find() {
    // A wall at x = 1 facing -X.
    let wall = |from: Vec3, to: Vec3| -> Option<(Vec3, Vec3)> {
        (from.x < 1.0 && to.x >= 1.0).then(|| {
            let s = (1.0 - from.x) / (to.x - from.x);
            (from + (to - from) * s, Vec3::NEG_X)
        })
    };
    let mut world = SceneWorld::new();
    let e = place(
        &mut world,
        ParticleEmitter {
            rate: 0.0,
            burst: 10,
            lifetime: [3.0, 3.0],
            shape: EmitterShape::Point,
            cone_angle: 0.0,
            speed: [4.0, 4.0],
            collision: ParticleCollision::Bounce,
            bounce: 0.5,
            ..ParticleEmitter::default()
        },
        Vec3::ZERO,
    );
    // Fire them along +X.
    world.get::<&mut Transform>(e).unwrap().rotation =
        Quat::from_rotation_z(-std::f32::consts::FRAC_PI_2);
    let t = *world.get::<&Transform>(e).unwrap();
    world.get::<&mut GlobalTransform>(e).unwrap().0 = t.to_matrix();
    for _ in 0..60 {
        simulate_particles_with(&mut world, 1.0 / 60.0, &wall);
    }
    let s = state(&world, e);
    assert!(
        s.positions().all(|p| p.x < 1.0),
        "they stay on this side of the wall"
    );
    assert!(
        s.velocities().all(|v| v.x < -1.5),
        "and come back at half speed"
    );
    // Without the rays (simulate_particles), the wall isn't there.
    run(&mut world, 1.0);
    assert!(state(&world, e).positions().all(|p| p.x < 1.0));
}

#[test]
fn sub_emitters_fire_where_particles_die_and_hit() {
    let mut world = SceneWorld::new();
    let rockets = place(
        &mut world,
        ParticleEmitter {
            one_shot: true,
            rate: 0.0, // just the one rocket of its burst
            ..ParticleEmitter::preset("fireworks").unwrap()
        },
        Vec3::ZERO,
    );
    run(&mut world, 1.0);
    let s = state(&world, rockets);
    assert_eq!((s.len(), s.bursts()), (1, 0), "a rocket climbing");
    run(&mut world, 0.8);
    let s = state(&world, rockets);
    assert_eq!(s.bursts(), 1, "it burst");
    assert!(s.total() > 50, "into a starburst: {}", s.total());
    let high = s.burst_positions().map(|p| p.y).sum::<f32>() / s.burst_positions().count() as f32;
    assert!(high > 5.0, "up where the rocket died: {high}");
    // The starburst's own sub-emitters (none) wouldn't fire: one level.
    assert_eq!(s.resolved.effect(0).unwrap().sub_emitters.len(), 0);
    // A one-shot emitter waits for its bursts before it goes.
    run(&mut world, 1.0);
    assert!(world.contains(rockets), "the starburst is still playing");
    run(&mut world, 2.0);
    assert!(!world.contains(rockets), "then it's gone");

    // Collision bursts face away from the surface; chance 0 never fires.
    let mut world = SceneWorld::new();
    let rain = place(
        &mut world,
        ParticleEmitter {
            sub_emitters: vec![
                SubEmitter {
                    on: SubEmitterEvent::Collision,
                    effect: "splash".into(),
                    count: 4,
                    ..SubEmitter::default()
                },
                SubEmitter {
                    on: SubEmitterEvent::Death,
                    effect: "smoke".into(),
                    chance: 0.0,
                    ..SubEmitter::default()
                },
            ],
            ..faller(ParticleCollision::Die)
        },
        Vec3::new(0.0, 1.0, 0.0),
    );
    run(&mut world, 1.0);
    let s = state(&world, rain);
    assert_eq!(s.len(), 0);
    assert!(
        s.bursts() >= 16,
        "a splash per drop (16 a step at most): {}",
        s.bursts()
    );
    assert!(s.bursts.iter().all(|b| b.sub == 0), "no smoke at chance 0");
    let up = s.bursts[0].place.transform_vector3(Vec3::Y);
    assert!(up.y > 0.99, "splashes go up off the floor: {up}");
    assert!(s.bursts.iter().all(|b| b.state.len() <= 4));

    // Births fire too, and a missing effect is skipped.
    let mut world = SceneWorld::new();
    let puffs = place(
        &mut world,
        ParticleEmitter {
            rate: 0.0,
            burst: 3,
            sub_emitters: vec![
                SubEmitter {
                    on: SubEmitterEvent::Birth,
                    effect: "sparks".into(),
                    ..SubEmitter::default()
                },
                SubEmitter {
                    on: SubEmitterEvent::Birth,
                    effect: "no such effect".into(),
                    ..SubEmitter::default()
                },
            ],
            ..ParticleEmitter::default()
        },
        Vec3::ZERO,
    );
    run(&mut world, 0.05);
    assert_eq!(state(&world, puffs).bursts(), 3);
}

#[test]
fn sub_emitters_never_run_away() {
    let mut world = SceneWorld::new();
    let e = place(
        &mut world,
        ParticleEmitter {
            rate: 2_000.0,
            max_particles: 5_000,
            lifetime: [5.0, 5.0],
            sub_emitters: vec![SubEmitter {
                on: SubEmitterEvent::Birth,
                effect: "sparks".into(),
                ..SubEmitter::default()
            }],
            ..ParticleEmitter::default()
        },
        Vec3::ZERO,
    );
    run(&mut world, 0.5);
    assert_eq!(state(&world, e).bursts(), state::MAX_BURSTS);
}

#[test]
fn trails_follow_particles_and_ribbons_join_them() {
    let mut world = SceneWorld::new();
    let trailed = ParticleEmitter {
        rate: 0.0,
        burst: 5,
        lifetime: [3.0, 3.0],
        shape: EmitterShape::Point,
        speed: [3.0, 3.0],
        trail: 0.5,
        ..ParticleEmitter::default()
    };
    let e = place(&mut world, trailed.clone(), Vec3::ZERO);
    run(&mut world, 1.0);
    let s = state(&world, e);
    assert!(s
        .particles
        .iter()
        .all(|p| p.trail.len() == state::TRAIL_POINTS));
    let batch = draw::batch(&trailed, &s, Mat4::IDENTITY, None);
    assert_eq!(batch.instances.len(), 5 * (1 + state::TRAIL_POINTS));
    // Each segment starts where the last ended, narrowing and fading.
    let seg = &batch.instances[1..=state::TRAIL_POINTS];
    for pair in seg.windows(2) {
        let end = Vec3::from(pair[0].position) - Vec3::from(pair[0].streak);
        assert!(end.distance(Vec3::from(pair[1].position)) < 1e-4);
        assert!(pair[1].size < pair[0].size && pair[1].color[3] < pair[0].color[3]);
    }
    // The trail spans about `trail` seconds of travel (3 m/s for 0.5 s).
    let tail: f32 = seg.iter().map(|i| Vec3::from(i.streak).length()).sum();
    assert!((1.3..1.65).contains(&tail), "{tail}");

    let ribbon = ParticleEmitter {
        ribbon: true,
        trail: 0.0,
        rate: 20.0,
        burst: 0,
        ..trailed
    };
    let mut world = SceneWorld::new();
    let r = place(&mut world, ribbon.clone(), Vec3::ZERO);
    run(&mut world, 0.5);
    let s = state(&world, r);
    let batch = draw::batch(&ribbon, &s, Mat4::IDENTITY, None);
    assert_eq!(
        batch.instances.len(),
        s.len() - 1,
        "one segment between each pair"
    );
}

#[test]
fn particles_light_their_surroundings() {
    use super::state::Particle;
    let e = ParticleEmitter {
        lights: 3,
        light_intensity: 0.5,
        light_range: 4.0,
        color: [4.0, 2.0, 1.0, 1.0],
        color_end: [4.0, 2.0, 1.0, 1.0],
        fade_in: 0.0,
        fade_out: 0.0,
        ..ParticleEmitter::default()
    };
    let s = holding(
        (0..10)
            .map(|i| Particle::aged(0.1 * i as f32, 2.0, 0))
            .collect(),
    );
    let lights = draw::lights(&e, &s, Mat4::IDENTITY);
    assert_eq!(lights.len(), 3);
    assert_eq!(lights[0].intensity, [2.0, 1.0, 0.5]);
    assert!(lights
        .iter()
        .all(|l| (l.range - 4.0).abs() < 1e-6 && !l.shadows));
    let one = holding(vec![Particle::aged(0.0, 1.0, 0)]);
    assert_eq!(
        draw::lights(&e, &one, Mat4::IDENTITY).len(),
        1,
        "no more than particles"
    );
    let dark = ParticleEmitter { lights: 0, ..e };
    assert_eq!(draw::lights(&dark, &s, Mat4::IDENTITY).len(), 0);
}

#[test]
fn mesh_particles_tumble_and_shrink_as_they_fade() {
    use super::state::Particle;
    let e = ParticleEmitter {
        mesh: "cube".into(),
        size: [0.5, 0.5],
        size_spread: 0.0,
        fade_in: 0.0,
        fade_out: 0.5,
        ..ParticleEmitter::default()
    };
    let s = holding(vec![
        Particle::aged(0.1, 1.0, 1),
        Particle::aged(0.75, 1.0, 2),
        Particle::aged(1.0, 1.0, 3),
    ]);
    let models = draw::mesh_models(&e, &s, Mat4::IDENTITY);
    assert_eq!(models.len(), 2, "the faded-out one isn't drawn");
    let (scale, _, _) = models[0].to_scale_rotation_translation();
    assert!((scale.x - 0.5).abs() < 1e-4);
    let (scale, _, _) = models[1].to_scale_rotation_translation();
    assert!(
        (scale.x - 0.25).abs() < 1e-4,
        "half faded, half size: {scale}"
    );
}

#[test]
fn new_fields_set_by_name() {
    let mut e = ParticleEmitter::default();
    let n = |v: f32| FieldValue::Number(v);
    let pair = |t: f32, v: f32| FieldValue::Numbers(vec![t, v]);
    e.set_field(
        "size_curve",
        &FieldValue::List(vec![pair(1.0, 0.0), pair(-1.0, 1.0)]),
    )
    .unwrap();
    assert_eq!(
        e.size_curve,
        vec![[0.0, 1.0], [1.0, 0.0]],
        "clamped and sorted"
    );
    e.set_field("size_curve", &FieldValue::Numbers(vec![]))
        .unwrap();
    assert_eq!(e.size_curve.len(), 0);
    assert!(e
        .set_field("speed_curve", &FieldValue::List(vec![n(1.0)]))
        .is_err());
    // Gradients: (t, (r, g, b, a)) or (t, r, g, b[, a]).
    e.set_field(
        "gradient",
        &FieldValue::List(vec![
            FieldValue::List(vec![n(1.0), FieldValue::Numbers(vec![0.0, 0.0, 1.0])]),
            FieldValue::Numbers(vec![0.0, 1.0, 0.0, 0.0, 0.5]),
        ]),
    )
    .unwrap();
    assert_eq!(
        e.gradient,
        vec![(0.0, [1.0, 0.0, 0.0, 0.5]), (1.0, [0.0, 0.0, 1.0, 1.0])]
    );
    e.set_field("collision", &FieldValue::Text("STICK".into()))
        .unwrap();
    assert_eq!(e.collision, ParticleCollision::Stick);
    assert!(e
        .set_field("collision", &FieldValue::Text("explode".into()))
        .is_err());
    e.set_field("floor", &n(-2.0)).unwrap();
    assert_eq!(e.floor, Some(-2.0));
    e.set_field("floor", &FieldValue::Text(String::new()))
        .unwrap();
    assert_eq!(e.floor, None);
    e.set_field("lights", &n(99.0)).unwrap();
    assert_eq!(e.lights, MAX_EMITTER_LIGHTS);
    e.set_field("mesh", &FieldValue::Text(" models/rock.glb ".into()))
        .unwrap();
    assert_eq!(e.mesh, "models/rock.glb");
    let sub = |pairs: Vec<(&str, FieldValue)>| {
        FieldValue::Map(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    };
    e.set_field(
        "sub_emitters",
        &FieldValue::List(vec![sub(vec![
            ("on", FieldValue::Text("collision".into())),
            ("effect", FieldValue::Text("splash".into())),
            ("count", n(6.0)),
            ("chance", n(2.0)),
        ])]),
    )
    .unwrap();
    assert_eq!(
        e.sub_emitters,
        vec![SubEmitter {
            on: SubEmitterEvent::Collision,
            effect: "splash".into(),
            count: 6,
            chance: 1.0,
            align: false,
        }]
    );
    let err = e
        .set_field(
            "sub_emitters",
            &FieldValue::List(vec![sub(vec![
                ("effect", FieldValue::Text("x".into())),
                ("when", n(1.0)),
            ])]),
        )
        .unwrap_err();
    assert!(err.contains("no \"when\""), "{err}");
    let err = e
        .set_field(
            "sub_emitters",
            &FieldValue::List(vec![sub(vec![("on", FieldValue::Text("death".into()))])]),
        )
        .unwrap_err();
    assert!(err.contains("needs an effect"), "{err}");
    let nine = FieldValue::List(vec![
        sub(vec![("effect", FieldValue::Text("smoke".into()))]);
        9
    ]);
    assert!(e.set_field("sub_emitters", &nine).is_err());
}

#[test]
fn every_preset_round_trips_through_an_effect_file() {
    for name in PRESETS {
        let e = ParticleEmitter::preset(name).unwrap();
        assert_eq!(
            ParticleEmitter::from_ron(&e.to_ron()).as_ref(),
            Ok(&e),
            "{name}"
        );
        assert_eq!(e.preset_name(), Some(name));
        for sub in &e.sub_emitters {
            assert!(
                ParticleEmitter::effect(&sub.effect).is_ok(),
                "{name}: {}",
                sub.effect
            );
        }
        assert_eq!(curve_problem(&e.size_curve), None);
        assert_eq!(gradient_problem(&e.gradient), None);
    }
    // Old scene files (no new fields) still load, with them off.
    let old = ParticleEmitter::from_ron("(rate: 5.0, sprite: Puff)").unwrap();
    assert_eq!(
        (old.collision, old.trail, old.lights),
        (ParticleCollision::None, 0.0, 0)
    );
}

#[test]
fn every_field_reads_back_as_it_was_set() {
    let mut custom = ParticleEmitter::preset("fireworks").unwrap();
    custom.floor = Some(-2.0);
    custom.gradient = vec![(0.0, [1.0, 0.5, 0.0, 1.0]), (1.0, [0.2, 0.2, 0.2, 0.0])];
    custom.opacity_curve = vec![[0.0, 0.0], [0.3, 1.0], [1.0, 0.0]];
    custom.speed_curve = vec![[0.0, 1.0], [1.0, 0.1]];
    custom.mesh = "sphere".into();
    let mut all: Vec<ParticleEmitter> = PRESETS
        .iter()
        .map(|n| ParticleEmitter::preset(n).unwrap())
        .collect();
    all.push(custom);
    all.push(ParticleEmitter::default());
    for e in all {
        let mut copy = ParticleEmitter {
            max_particles: 1,
            ..ParticleEmitter::default()
        };
        for name in ParticleEmitter::FIELDS {
            let value = e.field(name).unwrap_or_else(|| panic!("no {name}"));
            copy.set_field(name, &value)
                .unwrap_or_else(|err| panic!("{name}: {err}"));
        }
        assert_eq!(copy, e);
    }
    assert_eq!(ParticleEmitter::default().field("nope"), None);
    assert_eq!(
        ParticleEmitter::default().field("collision"),
        Some(FieldValue::Text("none".into()))
    );
}

#[test]
fn files_leave_out_particles_2_fields_at_their_defaults() {
    let plain = ParticleEmitter::preset("fire").unwrap();
    let text = plain.to_ron();
    for name in &ParticleEmitter::FIELDS[29..] {
        assert!(!text.contains(&format!("{name}:")), "{name} in {text}");
    }
    assert!(text.contains("rate:"), "the original fields stay");
    // Every field that differs is saved, and reads back.
    let changed = ParticleEmitter {
        size_curve: vec![[0.0, 0.0], [1.0, 1.0]],
        gradient: vec![(0.0, [1.0, 0.0, 0.0, 1.0])],
        opacity_curve: vec![[0.5, 0.5]],
        speed_curve: vec![[0.0, 2.0]],
        sheet_fps: 12.0,
        sheet_random: true,
        wind: 0.5,
        turbulence: 1.0,
        turbulence_scale: 2.0,
        vortex: -1.0,
        attract: 3.0,
        collision: ParticleCollision::Stick,
        bounce: 0.9,
        friction: 0.0,
        floor: Some(1.0),
        sub_emitters: vec![SubEmitter {
            effect: "smoke".into(),
            ..SubEmitter::default()
        }],
        trail: 0.3,
        trail_width: 0.5,
        ribbon: true,
        mesh: "sphere".into(),
        lights: 2,
        light_intensity: 4.0,
        light_range: 7.0,
        simulation: ParticleSimulation::Gpu,
        lod_distance: 20.0,
        cull_distance: 90.0,
        ..ParticleEmitter::default()
    };
    let text = changed.to_ron();
    for name in &ParticleEmitter::FIELDS[29..] {
        assert!(
            text.contains(&format!("{name}:")),
            "{name} is saved once set"
        );
    }
    assert_eq!(
        ParticleEmitter::from_ron(&changed.to_ron()).unwrap(),
        changed
    );
}

// ---- K1b: GPU simulation, culling, distance LOD ----

#[test]
fn big_plain_emitters_ask_for_the_gpu_and_the_rest_stay_on_the_cpu() {
    let waterfall = ParticleEmitter::preset("waterfall").unwrap();
    assert!(waterfall.max_particles >= GPU_AUTO_PARTICLES);
    assert!(waterfall.wants_gpu());
    // Small ones stay on the CPU unless asked.
    let spell = ParticleEmitter::preset("spell").unwrap();
    assert!(spell.can_simulate_on_gpu() && !spell.wants_gpu());
    let asked = ParticleEmitter {
        simulation: ParticleSimulation::Gpu,
        ..spell
    };
    assert!(asked.wants_gpu());
    // What needs the CPU keeps it there, whatever's asked.
    for needs_cpu in [
        ParticleEmitter {
            trail: 0.2,
            ..waterfall.clone()
        },
        ParticleEmitter {
            collision: ParticleCollision::Bounce,
            ..waterfall.clone()
        },
        ParticleEmitter {
            lights: 1,
            ..waterfall.clone()
        },
        ParticleEmitter {
            mesh: "cube".into(),
            ..waterfall.clone()
        },
        ParticleEmitter {
            follow_camera: true,
            ..waterfall.clone()
        },
        ParticleEmitter::preset("fireworks").unwrap(),
    ] {
        assert!(!ParticleEmitter {
            simulation: ParticleSimulation::Gpu,
            ..needs_cpu
        }
        .wants_gpu());
    }
    assert!(!ParticleEmitter {
        simulation: ParticleSimulation::Cpu,
        ..waterfall
    }
    .wants_gpu());
    // Every preset but the waterfall stays on the CPU by default.
    let on_gpu: Vec<&str> = PRESETS
        .into_iter()
        .filter(|p| ParticleEmitter::preset(p).unwrap().wants_gpu())
        .collect();
    assert_eq!(on_gpu, ["Waterfall"]);
}

#[test]
fn gpu_emitters_keep_a_clock_and_hand_the_renderer_a_steady_record() {
    let mut world = SceneWorld::new();
    let e = place(
        &mut world,
        ParticleEmitter::preset("waterfall").unwrap(),
        Vec3::new(0.0, 5.0, 0.0),
    );
    world.insert_one(e, GpuParticles).unwrap();
    run(&mut world, 1.0);
    let s = state(&world, e);
    assert!(s.on_gpu());
    assert_eq!(s.positions().count(), 0, "the GPU holds them");
    let clock = s.gpu.as_ref().unwrap();
    assert!(
        (2_300..=2_500).contains(&clock.spawned),
        "{}",
        clock.spawned
    );
    assert!((0.99..1.01).contains(&clock.time));
    assert_eq!(s.len() as u64, clock.spawned, "none has died yet");

    let mut draw = automata_renderer::DrawList::new();
    crate::record_draw_list(&world, &mut draw);
    assert!(draw.particle_batches().is_empty());
    let first = draw.gpu_particle_emitters()[0].clone();
    assert_eq!(first.capacity, 6_000);
    assert_eq!(first.spawned, clock.spawned);
    assert_eq!(first.place.w_axis.truncate(), Vec3::new(0.0, 5.0, 0.0));
    assert!((first.acceleration.y + 9.8).abs() < 1e-5);
    // Its key holds from frame to frame; its counters only grow.
    run(&mut world, 1.0);
    let mut draw = automata_renderer::DrawList::new();
    crate::record_draw_list(&world, &mut draw);
    let second = &draw.gpu_particle_emitters()[0];
    assert_eq!(second.key, first.key);
    assert!(second.time > first.time && second.spawned > first.spawned);
    // About rate x lifetime alive once it's running steadily.
    assert!((3_000..=6_000).contains(&second.alive), "{}", second.alive);

    // Back on the CPU (the marker goes): particles again.
    world.remove_one::<GpuParticles>(e).unwrap();
    run(&mut world, 0.2);
    let s = state(&world, e);
    assert!(!s.on_gpu() && s.positions().count() > 100);
}

#[test]
fn gpu_one_shots_finish_when_their_last_particle_would_be_gone() {
    let mut world = SceneWorld::new();
    let e = place(
        &mut world,
        ParticleEmitter {
            simulation: ParticleSimulation::Gpu,
            one_shot: true,
            rate: 0.0,
            burst: 300,
            lifetime: [0.3, 0.5],
            ..ParticleEmitter::default()
        },
        Vec3::ZERO,
    );
    world.insert_one(e, GpuParticles).unwrap();
    run(&mut world, 0.2);
    assert_eq!(state(&world, e).len(), 300);
    run(&mut world, 0.5);
    assert!(!world.contains(e), "despawned once they're all gone");
}

#[test]
fn distance_thins_far_emitters_and_culls_the_farthest() {
    let mut world = SceneWorld::new();
    world.spawn((automata_renderer::Camera3D::new(Vec3::ZERO, Vec3::NEG_Z),));
    let emitter = ParticleEmitter {
        rate: 200.0,
        max_particles: 2_000,
        lifetime: [5.0, 5.0],
        lod_distance: 10.0,
        cull_distance: 60.0,
        ..ParticleEmitter::default()
    };
    let near = place(&mut world, emitter.clone(), Vec3::new(0.0, 0.0, -5.0));
    let far = place(&mut world, emitter.clone(), Vec3::new(0.0, 0.0, -40.0));
    let gone = place(&mut world, emitter.clone(), Vec3::new(0.0, 0.0, -80.0));
    run(&mut world, 1.0);
    let (n, f, g) = (
        state(&world, near).len(),
        state(&world, far).len(),
        state(&world, gone).len(),
    );
    assert!((190..=210).contains(&n), "{n}");
    // A quarter of the rate at four times the distance.
    assert!((40..=60).contains(&f), "{f}");
    assert_eq!(g, 0);
    assert!((state(&world, far).lod() - 0.25).abs() < 1e-5);
    assert!(state(&world, gone).culled());
    let mut draw = automata_renderer::DrawList::new();
    crate::record_draw_list(&world, &mut draw);
    assert_eq!(
        draw.particle_batches().len(),
        2,
        "the culled one draws nothing"
    );

    // Editors' previews show everything.
    let mut preview = SceneWorld::new();
    preview.spawn((automata_renderer::Camera3D::new(Vec3::ZERO, Vec3::NEG_Z),));
    let far = place(&mut preview, emitter, Vec3::new(0.0, 0.0, -80.0));
    for _ in 0..60 {
        preview_particles(&mut preview, 1.0 / 60.0);
    }
    assert!(state(&preview, far).len() > 150);
}

#[test]
fn batches_carry_a_sphere_round_every_particle() {
    let mut world = SceneWorld::new();
    for (i, name) in ["fire", "smoke", "magic", "swirl", "spell"]
        .iter()
        .enumerate()
    {
        #[allow(clippy::cast_precision_loss)]
        let at = Vec3::new(i as f32 * 4.0, 1.0, -3.0);
        place(&mut world, ParticleEmitter::preset(name).unwrap(), at);
    }
    run(&mut world, 1.5);
    let mut draw = automata_renderer::DrawList::new();
    crate::record_draw_list(&world, &mut draw);
    assert_eq!(draw.particle_batches().len(), 5);
    for batch in draw.particle_batches() {
        let (center, radius) = batch.bounds.expect("bounds");
        for p in &batch.instances {
            let d = Vec3::from(p.position).distance(center);
            assert!(d <= radius + 1e-3, "{d} > {radius}");
        }
    }
}

#[test]
fn an_emitters_reach_holds_its_particles() {
    for name in PRESETS {
        let e = ParticleEmitter::preset(name).unwrap();
        if e.follow_camera || e.collision != ParticleCollision::None {
            continue;
        }
        let mut world = SceneWorld::new();
        let at = Vec3::new(3.0, 2.0, 1.0);
        let entity = place(&mut world, e.clone(), at);
        let mut farthest = 0.0_f32;
        for _ in 0..180 {
            simulate_particles(&mut world, 1.0 / 60.0);
            if let Ok(s) = world.get::<&ParticleState>(entity) {
                for p in s.positions() {
                    let p = if e.world_space { p } else { p + at };
                    farthest = farthest.max(p.distance(at));
                }
            }
        }
        assert!(farthest <= e.reach(), "{name}: {farthest} > {}", e.reach());
    }
}

#[test]
fn gpu_tables_match_how_cpu_particles_look() {
    let e = ParticleEmitter::preset("spell").unwrap();
    let (size, speed, colors) = super::draw::gpu_tables_for_test(&e);
    assert!((size[0] - 0.0).abs() < 1e-6 && (size[31] - 1.0).abs() < 1e-6);
    assert!(speed.iter().all(|&s| (s - 1.0).abs() < 1e-6));
    // The gradient's first key, faded in from nothing, and its last.
    assert_eq!(colors[0][3], 0.0);
    assert!((colors[31][0] - 2.0).abs() < 1e-5);
    assert_eq!(colors[31][3], 0.0);
    let mid = colors[16];
    assert!(mid[2] > 2.0 && mid[3] > 0.5, "{mid:?}");
}
