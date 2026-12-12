//! An emitter's live particles and how they move: forces, collisions,
//! trails, and the bursts its sub-emitters set off.

use glam::{Mat4, Quat, Vec3};

use super::{
    curves, EmitterShape, ParticleCollision, ParticleEmitter, SubEmitter, SubEmitterEvent,
};

/// Points kept in each particle's trail.
pub(super) const TRAIL_POINTS: usize = 12;
/// How hard a full gale (`Environment.wind` 1) pushes particles with
/// `wind` 1, m/s².
pub(super) const WIND_ACCEL: f32 = 6.0;
/// Bounces slower than this (m/s) on ground that faces up end in a rest.
const REST_SPEED: f32 = 0.3;
/// How far off a surface a particle that hit it is put back (m).
const SURFACE_GAP: f32 = 0.002;
/// The most sub-emitter bursts playing at once per emitter.
pub(super) const MAX_BURSTS: usize = 64;
/// The most new sub-emitter bursts per emitter per step.
const MAX_NEW_BURSTS: usize = 16;

/// One live particle.
#[derive(Debug, Clone)]
pub(super) struct Particle {
    /// World space for world-space emitters, the entity's otherwise.
    pub(super) position: Vec3,
    pub(super) velocity: Vec3,
    pub(super) age: f32,
    pub(super) life: f32,
    /// Its size relative to the emitter's.
    pub(super) scale: f32,
    pub(super) rotation: f32,
    spin: f32,
    /// A random number: which sprite variant or frame it shows, and the
    /// axis a mesh tumbles about.
    pub(super) frame: u32,
    /// Resting where it hit (a Stick collision, or a bounce that ran out).
    pub(super) stuck: bool,
    /// Where it's been, newest first (trails only).
    pub(super) trail: Vec<Vec3>,
    /// Seconds since the last trail point.
    trail_clock: f32,
}

impl Particle {
    /// A particle `age` seconds into a life of `life`, showing `frame`
    /// (for tests of how particles look).
    #[cfg(test)]
    pub(super) fn aged(age: f32, life: f32, frame: u32) -> Self {
        Self {
            position: Vec3::ZERO,
            velocity: Vec3::ZERO,
            age,
            life,
            scale: 1.0,
            rotation: 0.0,
            spin: 0.0,
            frame,
            stuck: false,
            trail: Vec::new(),
            trail_clock: 0.0,
        }
    }
}

/// Something that happened to a particle, for the sub-emitters.
#[derive(Debug, Clone, Copy)]
pub(super) struct Event {
    on: SubEmitterEvent,
    /// World space.
    position: Vec3,
    /// The particle's flight (birth, death) or the surface's normal
    /// (collision), world space.
    direction: Vec3,
}

/// What the world around an emitter offers it this step.
#[derive(Clone, Copy, Default)]
pub(crate) struct Surroundings<'a> {
    /// The Environment's wind: its direction, as long as its strength
    /// (0..1).
    pub(crate) wind: Vec3,
    /// Casts a ray through the scene's colliders from the first point to
    /// the second (world space), giving where it hit and the surface's
    /// normal there.
    pub(crate) rays: Option<super::ParticleRays<'a>>,
}

/// A sub-emitter's burst, playing where it was set off.
#[derive(Debug, Clone)]
pub(super) struct Burst {
    /// Which of the emitter's sub-emitters.
    pub(super) sub: usize,
    /// Where it plays (world space), turned as it was fired.
    pub(super) place: Mat4,
    pub(super) state: ParticleState,
}

/// The effects an emitter's sub-emitters name, read once per change to
/// the list.
#[derive(Debug, Clone, Default)]
pub(super) struct Resolved {
    /// The list they were read for.
    pub(super) list: Vec<SubEmitter>,
    /// Each one's effect as a burst (`None` when it didn't resolve).
    pub(super) effects: Vec<Option<ParticleEmitter>>,
}

impl Resolved {
    /// Reads the effects again if `list` changed.
    pub(super) fn refresh(&mut self, list: &[SubEmitter]) {
        if self.list == list {
            return;
        }
        self.list = list.to_vec();
        self.effects = list
            .iter()
            .map(|sub| match ParticleEmitter::effect(&sub.effect) {
                Ok(effect) => {
                    let mut burst = effect.as_burst(Some(sub.count));
                    // One level deep: a burst doesn't set off more.
                    burst.sub_emitters.clear();
                    burst.follow_camera = false;
                    Some(burst)
                }
                Err(e) => {
                    tracing::warn!("sub-emitter: {e}");
                    None
                }
            })
            .collect();
    }

    /// Sub-emitter `i`'s effect, if it resolved.
    pub(super) fn effect(&self, i: usize) -> Option<&ParticleEmitter> {
        self.effects.get(i).and_then(Option::as_ref)
    }
}

/// The keys GPU emitters are known by in the renderer: one per emitter
/// per run, unique across every world in the process.
static NEXT_GPU_KEY: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// What the CPU keeps of an emitter simulated on the GPU: how many
/// particles it's made, and when each step's lot will all be gone.
#[derive(Debug, Clone)]
pub(super) struct GpuClock {
    /// The renderer's name for it.
    pub(super) key: u64,
    /// Particles made since it started.
    pub(super) spawned: u64,
    /// Seconds it's run (only grows; the renderer steps by the change).
    pub(super) time: f32,
    /// Each step's births: when the last of them dies (emitter age), and
    /// how many there were.
    births: std::collections::VecDeque<(f32, u32)>,
}

impl GpuClock {
    fn new() -> Self {
        Self {
            key: NEXT_GPU_KEY.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            spawned: 0,
            time: 0.0,
            births: std::collections::VecDeque::new(),
        }
    }

    /// About how many of its particles are alive (at most `capacity`).
    pub(super) fn alive(&self, capacity: u32) -> u32 {
        let made: u64 = self.births.iter().map(|&(_, n)| u64::from(n)).sum();
        #[allow(clippy::cast_possible_truncation)] // capped
        let made = made.min(u64::from(capacity)) as u32;
        made
    }
}

/// An emitter's live particles (runtime only, not saved). Added beside each
/// [`ParticleEmitter`] by [`super::simulate_particles`].
#[derive(Debug, Clone, Default)]
pub struct ParticleState {
    pub(super) particles: Vec<Particle>,
    /// Fractional particles owed by `rate` so far.
    carry: f32,
    /// Seconds since it started.
    pub(super) age: f32,
    started: bool,
    /// Particles to make next step on top of the rate.
    pub(super) pending: u32,
    pub(super) rng: u64,
    /// This step's events, for the sub-emitters.
    events: Vec<Event>,
    /// Sub-emitter bursts playing.
    pub(super) bursts: Vec<Burst>,
    /// The sub-emitters' effects.
    pub(super) resolved: Resolved,
    /// How much of its rate distance takes away (0 = none, 1 = all).
    pub(super) lod_skip: f32,
    /// Too far from the camera to draw (past its `cull_distance`).
    pub(super) culled: bool,
    /// The box around its particles after the last step (their space).
    pub(super) bounds: Option<(Vec3, Vec3)>,
    /// Set while it's simulated on the GPU.
    pub(super) gpu: Option<GpuClock>,
}

impl ParticleState {
    /// A state whose random numbers start from `seed`.
    pub(super) fn seeded(seed: u64) -> Self {
        Self {
            rng: seed | 1,
            ..Self::default()
        }
    }

    /// How many particles are alive (not counting sub-emitter bursts). For
    /// an emitter simulated on the GPU, about how many.
    #[must_use]
    pub fn len(&self) -> usize {
        self.particles.len() + self.gpu.as_ref().map_or(0, |g| g.alive(u32::MAX) as usize)
    }

    /// Whether none are.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// How many particles are alive, sub-emitter bursts included.
    #[must_use]
    pub fn total(&self) -> usize {
        self.len() + self.bursts.iter().map(|b| b.state.total()).sum::<usize>()
    }

    /// Whether its particles are simulated on the GPU (their positions
    /// aren't known here: [`Self::positions`] is empty).
    #[must_use]
    pub fn on_gpu(&self) -> bool {
        self.gpu.is_some()
    }

    /// Whether it's past its `cull_distance` from the camera: making
    /// nothing, drawing nothing.
    #[must_use]
    pub fn culled(&self) -> bool {
        self.culled
    }

    /// The share of its rate distance has left it (1 = all, see
    /// `lod_distance`).
    #[must_use]
    pub fn lod(&self) -> f32 {
        1.0 - self.lod_skip
    }

    /// The box around its live particles after the last step (world space
    /// for world-space emitters, the entity's otherwise); `None` with none
    /// or on the GPU.
    #[must_use]
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        self.bounds
    }

    /// How many sub-emitter bursts are playing.
    #[must_use]
    pub fn bursts(&self) -> usize {
        self.bursts.len()
    }

    /// Makes `count` extra particles on the next step.
    pub fn burst(&mut self, count: u32) {
        self.pending = self.pending.saturating_add(count);
    }

    /// Seconds since the emitter started.
    #[must_use]
    pub fn age(&self) -> f32 {
        self.age
    }

    /// The live particles' positions (world space for world-space
    /// emitters, the entity's otherwise).
    pub fn positions(&self) -> impl Iterator<Item = Vec3> + '_ {
        self.particles.iter().map(|p| p.position)
    }

    /// The live particles' positions (as [`Self::positions`]) with how far
    /// through its life each is (0..1).
    pub fn points(&self) -> impl Iterator<Item = (Vec3, f32)> + '_ {
        self.particles
            .iter()
            .map(|p| (p.position, (p.age / p.life.max(1e-6)).clamp(0.0, 1.0)))
    }

    /// The live particles' velocities, as [`Self::positions`].
    pub fn velocities(&self) -> impl Iterator<Item = Vec3> + '_ {
        self.particles.iter().map(|p| p.velocity)
    }

    /// How many particles are resting where they hit something.
    #[must_use]
    pub fn resting(&self) -> usize {
        self.particles.iter().filter(|p| p.stuck).count()
    }

    /// The positions of every sub-emitter burst's particles (world space).
    pub fn burst_positions(&self) -> impl Iterator<Item = Vec3> + '_ {
        self.bursts.iter().flat_map(|b| {
            // Local-space effects keep their particles in the burst's frame.
            let local = self.resolved.effect(b.sub).is_some_and(|e| !e.world_space);
            let place = b.place;
            b.state.particles.iter().map(move |p| {
                if local {
                    place.transform_point3(p.position)
                } else {
                    p.position
                }
            })
        })
    }

    /// A random number in [0, 1).
    pub(super) fn random(&mut self) -> f32 {
        // xorshift64*
        let mut x = self.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng = x;
        #[allow(clippy::cast_precision_loss)] // 24 bits
        let v = (x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 40) as f32;
        v / 16_777_216.0
    }

    fn between(&mut self, range: [f32; 2]) -> f32 {
        range[0] + (range[1] - range[0]) * self.random()
    }

    /// Whether the emitter has finished: it's stopped making particles,
    /// the last is gone, and so are its sub-emitters' bursts.
    pub(super) fn finished(&self, emitter: &ParticleEmitter) -> bool {
        let stopped = !emitter.emitting
            || emitter.rate <= 0.0
            || (emitter.duration > 0.0 && self.age >= emitter.duration);
        self.started
            && stopped
            && self.pending == 0
            && self.particles.is_empty()
            && self.bursts.is_empty()
            && self.gpu.as_ref().is_none_or(|g| g.births.is_empty())
    }

    /// Makes one particle: position and velocity in the particles' space.
    fn spawn(&mut self, emitter: &ParticleEmitter, place: Mat4, births: bool) {
        let size = Vec3::from(emitter.shape_size).max(Vec3::ZERO);
        let (local, outward) = match emitter.shape {
            EmitterShape::Point => (Vec3::ZERO, None),
            EmitterShape::Sphere => {
                let dir = self.unit_vector();
                let r = size.x * self.random().cbrt();
                (dir * r, Some(dir))
            }
            EmitterShape::Box => (
                Vec3::new(
                    (self.random() * 2.0 - 1.0) * size.x,
                    (self.random() * 2.0 - 1.0) * size.y,
                    (self.random() * 2.0 - 1.0) * size.z,
                ),
                None,
            ),
            EmitterShape::Cone => {
                let angle = self.random() * std::f32::consts::TAU;
                let r = size.x * self.random().sqrt();
                (Vec3::new(angle.cos() * r, 0.0, angle.sin() * r), None)
            }
        };
        let dir = outward.unwrap_or_else(|| self.in_cone(emitter.cone_angle));
        let speed = self.between(emitter.speed);
        let life = self.between(emitter.lifetime).max(0.01);
        let scale = 1.0 - emitter.size_spread.clamp(0.0, 1.0) * self.random();
        let spin = (self.random() * 2.0 - 1.0) * emitter.spin;
        let rotation = self.random() * std::f32::consts::TAU;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..4096
        let frame = (self.random() * 4096.0) as u32;
        let (position, velocity) = if emitter.world_space {
            (
                place.transform_point3(local),
                place.transform_vector3(dir).normalize_or_zero() * speed,
            )
        } else {
            (local, dir * speed)
        };
        if births {
            let to_world = if emitter.world_space {
                Mat4::IDENTITY
            } else {
                place
            };
            self.events.push(Event {
                on: SubEmitterEvent::Birth,
                position: to_world.transform_point3(position),
                direction: to_world.transform_vector3(velocity),
            });
        }
        self.particles.push(Particle {
            position,
            velocity,
            age: 0.0,
            life,
            scale,
            rotation,
            spin,
            frame,
            stuck: false,
            trail: Vec::new(),
            trail_clock: 0.0,
        });
    }

    /// A random direction, evenly over the sphere.
    fn unit_vector(&mut self) -> Vec3 {
        let z = self.random() * 2.0 - 1.0;
        let angle = self.random() * std::f32::consts::TAU;
        let r = (1.0 - z * z).max(0.0).sqrt();
        Vec3::new(angle.cos() * r, z, angle.sin() * r)
    }

    /// A random direction within `degrees` of +Y, evenly over that cap.
    fn in_cone(&mut self, degrees: f32) -> Vec3 {
        let cos_max = degrees.clamp(0.0, 180.0).to_radians().cos();
        let y = 1.0 - self.random() * (1.0 - cos_max);
        let angle = self.random() * std::f32::consts::TAU;
        let r = (1.0 - y * y).max(0.0).sqrt();
        Vec3::new(angle.cos() * r, y, angle.sin() * r)
    }

    /// Advances by `dt` seconds: ages, pushes and moves the particles
    /// (hitting what's in their way), makes new ones at `place` (the
    /// entity's world transform), and plays the sub-emitters (`subs`
    /// false for a burst, which sets off no more).
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // counts
    #[allow(clippy::too_many_lines)] // one pass over the particles
    pub(super) fn step(
        &mut self,
        emitter: &ParticleEmitter,
        place: Mat4,
        dt: f32,
        around: &Surroundings<'_>,
        subs: bool,
    ) {
        let dt = dt.max(0.0);
        let e = emitter;
        // Particles live in world space, or in their entity's: forces
        // and collisions are worked out in theirs.
        let (to_world, to_local) = if e.world_space {
            (Mat4::IDENTITY, Mat4::IDENTITY)
        } else {
            (place, place.inverse())
        };
        let down = to_local.transform_vector3(Vec3::NEG_Y).normalize_or_zero();
        let mut steady = down * e.gravity;
        if e.wind != 0.0 {
            steady += to_local.transform_vector3(around.wind) * (WIND_ACCEL * e.wind);
        }
        let center = to_local.transform_point3(place.transform_point3(Vec3::ZERO));
        let axis = to_local
            .transform_vector3(place.transform_vector3(Vec3::Y))
            .normalize_or(Vec3::Y);
        let keep = 1.0 / (1.0 + e.drag.max(0.0) * dt);
        let wants = |on: SubEmitterEvent| subs && e.sub_emitters.iter().any(|s| s.on == on);
        let (on_death, on_hit) = (
            wants(SubEmitterEvent::Death),
            wants(SubEmitterEvent::Collision),
        );
        // Particles that follow the camera are drawn wrapped around it, far
        // from where they are, so they never collide.
        let collide = e.collision != ParticleCollision::None && !e.follow_camera;
        let swirl = e.vortex != 0.0 || e.attract != 0.0;
        let frequency = 1.0 / e.turbulence_scale.max(0.01);
        let drift = Vec3::new(0.31, 0.17, -0.23) * self.age;
        #[allow(clippy::cast_precision_loss)] // a small count
        let trail_every = e.trail / TRAIL_POINTS as f32;
        let hit = |from: Vec3, to: Vec3| -> Option<(Vec3, Vec3)> {
            let (a, b) = (
                to_world.transform_point3(from),
                to_world.transform_point3(to),
            );
            let mut best: Option<(Vec3, Vec3)> = None;
            if let Some(y) = e.floor {
                if a.y >= y && b.y < y {
                    let s = (a.y - y) / (a.y - b.y);
                    best = Some((a + (b - a) * s, Vec3::Y));
                }
            }
            if let Some(rays) = around.rays {
                if a.distance_squared(b) > 1e-12 {
                    if let Some((point, normal)) = rays(a, b) {
                        if best
                            .is_none_or(|(p, _)| a.distance_squared(point) < a.distance_squared(p))
                        {
                            best = Some((point, normal));
                        }
                    }
                }
            }
            best.map(|(point, normal)| {
                (
                    to_local.transform_point3(point),
                    to_local.transform_vector3(normal).normalize_or(Vec3::Y),
                )
            })
        };
        let mut events = std::mem::take(&mut self.events);
        events.clear();
        let death = |p: &Particle| Event {
            on: SubEmitterEvent::Death,
            position: to_world.transform_point3(p.position),
            direction: to_world.transform_vector3(p.velocity),
        };
        self.particles.retain_mut(|p| {
            p.age += dt;
            if p.age >= p.life {
                if on_death {
                    events.push(death(p));
                }
                return false;
            }
            if p.stuck {
                // A resting particle's trail catches up with it.
                if !p.trail.is_empty() {
                    p.trail_clock += dt;
                    if p.trail_clock >= trail_every {
                        p.trail_clock = 0.0;
                        p.trail.pop();
                    }
                }
                return true;
            }
            let t = p.age / p.life;
            let mut accel = steady;
            if e.turbulence > 0.0 {
                accel += curves::noise3(p.position * frequency + drift) * e.turbulence;
            }
            if swirl {
                let r = p.position - center;
                let radial = r - axis * r.dot(axis);
                accel += axis.cross(radial) * e.vortex - r.normalize_or_zero() * e.attract;
            }
            p.velocity = (p.velocity + accel * dt) * keep;
            let speed = curves::sample(&e.speed_curve, t, 1.0);
            let before = p.position;
            let next = p.position + p.velocity * speed * dt;
            match collide.then(|| hit(p.position, next)).flatten() {
                None => p.position = next,
                Some((point, normal)) => {
                    if on_hit {
                        events.push(Event {
                            on: SubEmitterEvent::Collision,
                            position: to_world.transform_point3(point),
                            direction: to_world.transform_vector3(normal),
                        });
                    }
                    match e.collision {
                        ParticleCollision::Die => {
                            p.position = point;
                            if on_death {
                                events.push(death(p));
                            }
                            return false;
                        }
                        ParticleCollision::Stick => {
                            p.position = point + normal * SURFACE_GAP;
                            p.velocity = Vec3::ZERO;
                            p.stuck = true;
                        }
                        ParticleCollision::Bounce | ParticleCollision::None => {
                            let mut v = p.velocity;
                            let into = v.dot(normal);
                            if into < 0.0 {
                                v -= normal * into * (1.0 + e.bounce.clamp(0.0, 1.0));
                            }
                            let along = normal * v.dot(normal);
                            v = along + (v - along) * (1.0 - e.friction.clamp(0.0, 1.0));
                            p.position = point + normal * SURFACE_GAP;
                            p.velocity = v;
                            if v.length() < REST_SPEED && normal.dot(-down) > 0.5 {
                                p.velocity = Vec3::ZERO;
                                p.stuck = true;
                            }
                        }
                    }
                }
            }
            p.rotation += p.spin * dt;
            if e.trail > 0.0 {
                p.trail_clock += dt;
                if p.trail.is_empty() || p.trail_clock >= trail_every {
                    // Keep the remainder, so points sit `trail_every` apart
                    // on average whatever the frame rate.
                    p.trail_clock = (p.trail_clock - trail_every).clamp(0.0, trail_every);
                    // Where it was: the newest stretch always has length.
                    p.trail.insert(0, before);
                    p.trail.truncate(TRAIL_POINTS);
                }
            } else if !p.trail.is_empty() {
                p.trail.clear();
            }
            true
        });
        self.events = events;

        let mut count = std::mem::take(&mut self.pending);
        if self.started {
            self.age += dt;
        } else {
            self.started = true;
            count += e.burst;
        }
        let running = e.duration <= 0.0 || self.age < e.duration;
        if e.emitting && running && e.rate > 0.0 {
            self.carry += e.rate * dt * (1.0 - self.lod_skip.clamp(0.0, 1.0));
            let whole = self.carry.floor();
            self.carry -= whole;
            count = count.saturating_add(whole as u32);
        }
        let room = (e.max_particles as usize).saturating_sub(self.particles.len());
        let births = wants(SubEmitterEvent::Birth);
        for _ in 0..(count as usize).min(room) {
            self.spawn(e, place, births);
        }
        if subs {
            self.play_bursts(e, dt, around);
        }
        self.bounds = self.particles.first().map(|first| {
            self.particles
                .iter()
                .fold((first.position, first.position), |(lo, hi), p| {
                    (lo.min(p.position), hi.max(p.position))
                })
        });
    }

    /// Advances an emitter simulated on the GPU by `dt` seconds: only its
    /// clock and how many particles it makes (the renderer moves them).
    pub(super) fn step_gpu(&mut self, e: &ParticleEmitter, dt: f32) {
        let dt = dt.max(0.0);
        if !self.particles.is_empty() || !self.bursts.is_empty() {
            self.particles.clear();
            self.bursts.clear();
        }
        self.bounds = None;
        let clock = self.gpu.get_or_insert_with(GpuClock::new);
        let mut count = std::mem::take(&mut self.pending);
        if self.started {
            self.age += dt;
        } else {
            self.started = true;
            count = count.saturating_add(e.burst);
        }
        clock.time += dt;
        let running = e.duration <= 0.0 || self.age < e.duration;
        if e.emitting && running && e.rate > 0.0 {
            self.carry += e.rate * dt * (1.0 - self.lod_skip.clamp(0.0, 1.0));
            let whole = self.carry.floor();
            self.carry -= whole;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a count
            let whole = whole as u32;
            count = count.saturating_add(whole);
        }
        let count = count.min(e.max_particles);
        let age = self.age;
        while clock.births.front().is_some_and(|&(gone, _)| gone <= age) {
            clock.births.pop_front();
        }
        if count > 0 {
            clock.spawned += u64::from(count);
            clock
                .births
                .push_back((age + e.lifetime[1].max(e.lifetime[0]), count));
        }
    }

    /// Back to the CPU: forgets the GPU's particles.
    pub(super) fn leave_gpu(&mut self) {
        self.gpu = None;
    }

    /// Plays the sub-emitters' bursts, drops finished ones, and starts new
    /// ones for this step's events.
    fn play_bursts(&mut self, emitter: &ParticleEmitter, dt: f32, around: &Surroundings<'_>) {
        let resolved = &self.resolved;
        self.bursts.retain_mut(|b| {
            let Some(effect) = resolved.effect(b.sub) else {
                return false;
            };
            b.state.step(effect, b.place, dt, around, false);
            !b.state.finished(effect)
        });
        let events = std::mem::take(&mut self.events);
        let mut started = 0;
        'events: for event in &events {
            for (i, sub) in emitter.sub_emitters.iter().enumerate() {
                if sub.on != event.on || self.resolved.effect(i).is_none() {
                    continue;
                }
                if self.bursts.len() >= MAX_BURSTS || started >= MAX_NEW_BURSTS {
                    break 'events;
                }
                if sub.chance < 1.0 && self.random() >= sub.chance {
                    continue;
                }
                let aligned = event.on == SubEmitterEvent::Collision || sub.align;
                let rotation = aligned
                    .then(|| event.direction.try_normalize())
                    .flatten()
                    .map_or(Quat::IDENTITY, |d| Quat::from_rotation_arc(Vec3::Y, d));
                let seed = (u64::from(self.random().to_bits()) << 32) ^ self.rng;
                self.bursts.push(Burst {
                    sub: i,
                    place: Mat4::from_rotation_translation(rotation, event.position),
                    state: Self::seeded(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15)),
                });
                started += 1;
            }
        }
        self.events = events;
        self.events.clear();
    }
}
