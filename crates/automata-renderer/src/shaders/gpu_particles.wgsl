// GPU particles: one emitter's particles live in two float textures, one
// texel per particle, and this pass moves them all at once. It's a render
// pass rather than a compute shader so it runs everywhere wgpu does,
// WebGL2 and GLES included: a full-screen triangle over the state texture,
// reading last frame's state and writing this frame's into the other pair
// (ping-pong).
//
//   pos_age:  xyz = position, w = age (s)
//   vel_life: xyz = velocity, w = lifetime (s); age >= lifetime is dead
//
// New particles go into the slots after a ring cursor: the oldest ones,
// which are dead when the emitter's capacity covers rate x lifetime.

struct Sim {
    place: mat4x4<f32>,      // the emitter's world transform
    counts: vec4<u32>,       // x: capacity, y: texture width, z: ring cursor, w: new this step
    seeds: vec4<u32>,        // x: index of the first new particle, y: shape, z: world space, w: unused
    shape_size: vec4<f32>,   // xyz: shape size, w: cosine of the cone angle
    ranges: vec4<f32>,       // speed min, max; lifetime min, max
    steady: vec4<f32>,       // xyz: steady acceleration (gravity + wind), w: what drag keeps of velocity
    forces: vec4<f32>,       // turbulence, its frequency, vortex, attract
    center: vec4<f32>,       // xyz: the emitter (particle space), w: dt
    axis: vec4<f32>,         // xyz: its up axis (particle space), w: noise drift time
    speed_curve: array<vec4<f32>, 8>, // 32 samples over life
};

@group(0) @binding(0) var<uniform> sim: Sim;
@group(0) @binding(1) var pos_age_in: texture_2d<f32>;
@group(0) @binding(2) var vel_life_in: texture_2d<f32>;

struct State {
    @location(0) pos_age: vec4<f32>,
    @location(1) vel_life: vec4<f32>,
};

const TAU: f32 = 6.28318530718;

@vertex
fn vs_fullscreen(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

fn mix_bits(x: u32) -> u32 {
    var h = x;
    h = h ^ (h >> 16u);
    h = h * 0x7feb352du;
    h = h ^ (h >> 15u);
    h = h * 0x846ca68bu;
    h = h ^ (h >> 16u);
    return h;
}

// The next random number in [0, 1) from `seed`.
fn next_random(seed: ptr<function, u32>) -> f32 {
    *seed = mix_bits(*seed + 0x9e3779b9u);
    return f32(*seed >> 8u) / 16777216.0;
}

fn lattice(c: vec3<i32>, seed: u32) -> f32 {
    let u = vec3<u32>(c);
    var h = (u.x * 0x8da6b343u) ^ (u.y * 0xd8163841u) ^ (u.z * 0xcb1ab31fu) ^ (seed * 0x9e3779b9u);
    h = h ^ (h >> 13u);
    h = h * 0x5bd1e995u;
    h = h ^ (h >> 15u);
    return f32(h >> 8u) / 16777216.0;
}

// Smooth value noise in -1..1, as the CPU path's.
fn value_noise(p: vec3<f32>, seed: u32) -> f32 {
    let cell = floor(p);
    let f = p - cell;
    let s = f * f * (3.0 - 2.0 * f);
    let c = vec3<i32>(cell);
    let x00 = mix(lattice(c, seed), lattice(c + vec3<i32>(1, 0, 0), seed), s.x);
    let x10 = mix(lattice(c + vec3<i32>(0, 1, 0), seed), lattice(c + vec3<i32>(1, 1, 0), seed), s.x);
    let x01 = mix(lattice(c + vec3<i32>(0, 0, 1), seed), lattice(c + vec3<i32>(1, 0, 1), seed), s.x);
    let x11 = mix(lattice(c + vec3<i32>(0, 1, 1), seed), lattice(c + vec3<i32>(1, 1, 1), seed), s.x);
    return mix(mix(x00, x10, s.y), mix(x01, x11, s.y), s.z) * 2.0 - 1.0;
}

fn noise3(p: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        value_noise(p, 1u),
        value_noise(p + vec3<f32>(31.4, 7.7, 19.1), 2u),
        value_noise(p + vec3<f32>(-11.3, 23.9, 5.3), 3u),
    );
}

// The speed curve at `t` (0..1 of a life), between its 32 samples.
fn speed_at(t: f32) -> f32 {
    let x = clamp(t, 0.0, 1.0) * 31.0;
    let i = u32(floor(x));
    let j = min(i + 1u, 31u);
    let a = sim.speed_curve[i / 4u][i % 4u];
    let b = sim.speed_curve[j / 4u][j % 4u];
    return mix(a, b, x - f32(i));
}

fn dead() -> State {
    var out: State;
    out.pos_age = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    out.vel_life = vec4<f32>(0.0);
    return out;
}

// A new particle: the `k`th of this step's, born that long before its end.
fn spawn(k: u32) -> State {
    var seed = mix_bits(sim.seeds.x + k);
    let size = max(sim.shape_size.xyz, vec3<f32>(0.0));
    var local = vec3<f32>(0.0);
    var dir = vec3<f32>(0.0, 1.0, 0.0);
    var outward = false;
    let shape = sim.seeds.y;
    if shape == 1u {
        // Sphere: anywhere inside, flying outward.
        let z = next_random(&seed) * 2.0 - 1.0;
        let a = next_random(&seed) * TAU;
        let r = sqrt(max(1.0 - z * z, 0.0));
        dir = vec3<f32>(cos(a) * r, z, sin(a) * r);
        local = dir * size.x * pow(next_random(&seed), 1.0 / 3.0);
        outward = true;
    } else if shape == 2u {
        local = (vec3<f32>(next_random(&seed), next_random(&seed), next_random(&seed)) * 2.0 - 1.0) * size;
    } else if shape == 3u {
        // Cone: a disc at the base.
        let a = next_random(&seed) * TAU;
        let r = size.x * sqrt(next_random(&seed));
        local = vec3<f32>(cos(a) * r, 0.0, sin(a) * r);
    }
    if !outward {
        let y = 1.0 - next_random(&seed) * (1.0 - sim.shape_size.w);
        let a = next_random(&seed) * TAU;
        let r = sqrt(max(1.0 - y * y, 0.0));
        dir = vec3<f32>(cos(a) * r, y, sin(a) * r);
    }
    let speed = mix(sim.ranges.x, sim.ranges.y, next_random(&seed));
    let life = max(mix(sim.ranges.z, sim.ranges.w, next_random(&seed)), 0.01);
    var position = local;
    var velocity = dir * speed;
    if sim.seeds.z == 1u {
        position = (sim.place * vec4<f32>(local, 1.0)).xyz;
        let turned = (sim.place * vec4<f32>(dir, 0.0)).xyz;
        if dot(turned, turned) > 1e-12 {
            velocity = normalize(turned) * speed;
        } else {
            velocity = vec3<f32>(0.0);
        }
    }
    // Spread the step's births over it, so a slow frame doesn't pulse.
    let n = max(sim.counts.w, 1u);
    let age = sim.center.w * (1.0 - (f32(k) + 0.5) / f32(n));
    var out: State;
    out.pos_age = vec4<f32>(position + velocity * age, age);
    out.vel_life = vec4<f32>(velocity, life);
    return out;
}

@fragment
fn fs_update(@builtin(position) frag: vec4<f32>) -> State {
    let texel = vec2<i32>(frag.xy);
    let i = u32(texel.y) * sim.counts.y + u32(texel.x);
    let capacity = sim.counts.x;
    if i >= capacity {
        return dead();
    }
    let k = (i + capacity - sim.counts.z) % capacity;
    if k < sim.counts.w {
        return spawn(k);
    }
    var pa = textureLoad(pos_age_in, texel, 0);
    let vl = textureLoad(vel_life_in, texel, 0);
    let dt = sim.center.w;
    pa.w = pa.w + dt;
    if pa.w >= vl.w {
        return dead();
    }
    let t = pa.w / vl.w;
    var accel = sim.steady.xyz;
    if sim.forces.x > 0.0 {
        let drift = vec3<f32>(0.31, 0.17, -0.23) * sim.axis.w;
        accel = accel + noise3(pa.xyz * sim.forces.y + drift) * sim.forces.x;
    }
    if sim.forces.z != 0.0 || sim.forces.w != 0.0 {
        let r = pa.xyz - sim.center.xyz;
        let radial = r - sim.axis.xyz * dot(r, sim.axis.xyz);
        var toward = vec3<f32>(0.0);
        if dot(r, r) > 1e-12 {
            toward = normalize(r);
        }
        accel = accel + cross(sim.axis.xyz, radial) * sim.forces.z - toward * sim.forces.w;
    }
    let velocity = (vl.xyz + accel * dt) * sim.steady.w;
    var out: State;
    out.pos_age = vec4<f32>(pa.xyz + velocity * speed_at(t) * dt, pa.w);
    out.vel_life = vec4<f32>(velocity, vl.w);
    return out;
}
