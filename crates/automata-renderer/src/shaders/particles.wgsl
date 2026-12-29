// Particles: camera-facing quads, one instance each, drawn after the
// opaque scene and water. Prepended at build time: tonemap.wgsl and
// common.wgsl (camera in group 0, light in group 3).
//
// Each instance is a quad of `size` metres turned to face the camera (and
// spun by `rotation`), or, with a `streak`, stretched along it (sparks).
// Soft particles fade where they meet the scene behind them, read from the
// depth buffer, instead of cutting a hard line through it.

struct ParticleUniform {
    right_soft: vec4<f32>, // xyz: camera right, w: soft fade distance (m; 0 = hard)
    up_lit: vec4<f32>,     // xyz: camera up, w: 1 = lit by the sun and lights
};
@group(1) @binding(0) var<uniform> particles: ParticleUniform;
@group(1) @binding(1) var sprite: texture_2d<f32>;
@group(1) @binding(2) var sprite_sampler: sampler;
@group(1) @binding(3) var scene_depth: texture_2d<f32>; // depth, as unfilterable float (WebGL2)

struct Instance {
    @location(0) position_size: vec4<f32>,   // xyz: centre, w: size (m)
    @location(1) color: vec4<f32>,           // linear RGBA
    @location(2) uv: vec4<f32>,              // sprite rectangle: u0, v0, u1, v1
    @location(3) streak_rotation: vec4<f32>, // xyz: streak (m), w: rotation (rad)
};

struct VertexOutput {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) world: vec3<f32>,
    @location(3) light_in: vec3<f32>,
    // The sunlight it gets when nothing shades it, and its centre (where
    // the fragment stage looks the shade up).
    @location(4) sun_in: vec3<f32>,
    @location(5) @interpolate(flat) center: vec3<f32>,
};

// The light a particle at `p` gets: sky and ground ambient and the point
// lights. Lighting per particle rather than per pixel: a puff has no
// surface to shade.
fn particle_light(p: vec3<f32>) -> vec3<f32> {
    var lit = hemi(vec3<f32>(0.0, 1.0, 0.0)) * light.color_ambient.a;
    let base = cluster_base(p);
    let count = cluster_count(base);
    for (var k = 0u; k < count; k = k + 1u) {
        lit = lit + point_light(cluster_light(base, k), p).radiance * 0.6;
    }
    return lit;
}

// The sun on a particle at `p`, wrapped round it (a puff lit from behind
// still glows a little); shade is looked up per pixel.
fn particle_sun(p: vec3<f32>) -> vec3<f32> {
    let to_cam = normalize(camera.view_pos.xyz - p);
    let facing = 0.5 + 0.5 * dot(to_cam, sun_dir());
    return light.color_ambient.rgb * mix(0.3, 1.0, facing);
}

// Whether the sun reaches `p` (1) or something shades it (0): one
// filtered compare in its shadow cascade, so motes glint in sunbeams and
// smoke darkens in shade.
fn particle_shade(p: vec3<f32>) -> f32 {
    if light.params.x < 0.5 {
        return 1.0;
    }
    let i = i32(cascade_pick(p).x);
    let c = cascade_coords(i, p, sun_dir(), 1.0);
    if c.x < 0.0 {
        return 1.0;
    }
    return textureSampleCompareLevel(shadow_map, shadow_sampler, c.xy, i, c.z);
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32, inst: Instance) -> VertexOutput {
    return particle_quad(index, inst.position_size, inst.color, inst.uv, inst.streak_rotation);
}

// One corner (`index`, of a triangle strip) of a particle's quad.
fn particle_quad(
    index: u32,
    position_size: vec4<f32>,
    color: vec4<f32>,
    uv: vec4<f32>,
    streak_rotation: vec4<f32>,
) -> VertexOutput {
    // Triangle strip: (0,0), (1,0), (0,1), (1,1).
    let t = vec2<f32>(f32(index & 1u), f32(index >> 1u));
    let corner = t * 2.0 - 1.0;
    let half = position_size.w * 0.5;
    var right = particles.right_soft.xyz;
    var up = particles.up_lit.xyz;
    var center = position_size.xyz;
    var extent = vec2<f32>(half, half);
    let streak = streak_rotation.xyz;
    let length_ = length(streak);
    var streaked = false;
    if length_ > 1e-4 {
        let axis = streak / length_;
        let side = cross(axis, camera.view_pos.xyz - center);
        if dot(side, side) > 1e-8 {
            // Along the streak, trailing behind the particle.
            up = axis;
            right = normalize(side);
            center = center - streak * 0.5;
            extent = vec2<f32>(half, half + length_ * 0.5);
            streaked = true;
        }
    }
    if !streaked {
        let c = cos(streak_rotation.w);
        let s = sin(streak_rotation.w);
        let r = right * c + up * s;
        up = up * c - right * s;
        right = r;
    }
    let world = center + right * (corner.x * extent.x) + up * (corner.y * extent.y);
    var out: VertexOutput;
    out.clip = camera.view_proj * vec4<f32>(world, 1.0);
    // Texture v runs down: the quad's top is v0.
    out.uv = vec2<f32>(mix(uv.x, uv.z, t.x), mix(uv.w, uv.y, t.y));
    out.color = color;
    out.world = world;
    out.light_in = vec3<f32>(1.0);
    out.sun_in = vec3<f32>(0.0);
    out.center = position_size.xyz;
    if particles.up_lit.w > 0.5 {
        out.light_in = particle_light(position_size.xyz);
        out.sun_in = particle_sun(position_size.xyz);
    }
    return out;
}

// ---- GPU-simulated particles ------------------------------------------
// The same quads, but each instance reads its particle from the state
// textures the simulation pass (gpu_particles.wgsl) wrote, and works out
// its size, colour and sprite from the emitter's tables here.

struct GpuLook {
    to_world: mat4x4<f32>,   // particle space -> world (identity for world-space emitters)
    sizes: vec4<f32>,        // size at birth, at death; stretch; size spread
    grid: vec4<f32>,         // sprite sheet columns, rows; first cell; cells to pick from
    frames: vec4<f32>,       // fps; mode (0 random cell, 1 at fps, 2 over life); spin; texture width
    draw: vec4<f32>,         // x: slot stride (thinning to the frame budget)
    size_curve: array<vec4<f32>, 8>, // 32 samples over life
    colors: array<vec4<f32>, 32>,    // colour (alpha with fades) over life
};
@group(1) @binding(4) var<uniform> look: GpuLook;
@group(1) @binding(5) var state_pos_age: texture_2d<f32>;
@group(1) @binding(6) var state_vel_life: texture_2d<f32>;

fn slot_random(slot: u32, salt: u32) -> f32 {
    var h = slot * 0x9e3779b9u + salt * 0x85ebca6bu;
    h = h ^ (h >> 16u);
    h = h * 0x7feb352du;
    h = h ^ (h >> 15u);
    h = h * 0x846ca68bu;
    h = h ^ (h >> 16u);
    return f32(h >> 8u) / 16777216.0;
}

fn size_blend(t: f32) -> f32 {
    let x = clamp(t, 0.0, 1.0) * 31.0;
    let i = u32(floor(x));
    let j = min(i + 1u, 31u);
    return mix(look.size_curve[i / 4u][i % 4u], look.size_curve[j / 4u][j % 4u], x - f32(i));
}

fn color_at(t: f32) -> vec4<f32> {
    let x = clamp(t, 0.0, 1.0) * 31.0;
    let i = u32(floor(x));
    let j = min(i + 1u, 31u);
    return mix(look.colors[i], look.colors[j], x - f32(i));
}

@vertex
fn vs_gpu(@builtin(vertex_index) index: u32, @builtin(instance_index) instance: u32) -> VertexOutput {
    let slot = instance * u32(look.draw.x);
    let width = u32(look.frames.w);
    let texel = vec2<i32>(i32(slot % width), i32(slot / width));
    let pa = textureLoad(state_pos_age, texel, 0);
    let vl = textureLoad(state_vel_life, texel, 0);
    if pa.w >= vl.w {
        // Dead: off screen, so the quad is clipped away.
        var gone: VertexOutput;
        gone.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return gone;
    }
    let t = pa.w / vl.w;
    // What a slot draws as stays with it: its size, spin and sprite cell.
    let scale = 1.0 - clamp(look.sizes.w, 0.0, 1.0) * slot_random(slot, 1u);
    let rotation = slot_random(slot, 2u) * 6.28318530718
        + (slot_random(slot, 3u) * 2.0 - 1.0) * look.frames.z * pa.w;
    let size = max(mix(look.sizes.x, look.sizes.y, size_blend(t)) * scale, 0.0);
    let position = (look.to_world * vec4<f32>(pa.xyz, 1.0)).xyz;
    let velocity = (look.to_world * vec4<f32>(vl.xyz, 0.0)).xyz;
    let count = max(u32(look.grid.w), 1u);
    let start = u32(slot_random(slot, 4u) * 4096.0) % count;
    var cell = start;
    if look.frames.y > 1.5 {
        cell = min(u32(t * f32(count)), count - 1u);
    } else if look.frames.y > 0.5 {
        cell = (u32(max(pa.w, 0.0) * look.frames.x) + start) % count;
    }
    let cols = max(u32(look.grid.x), 1u);
    let rows = max(u32(look.grid.y), 1u);
    let at = u32(look.grid.z) + cell;
    let cw = 1.0 / f32(cols);
    let ch = 1.0 / f32(rows);
    let u = f32(at % cols) * cw;
    let v = f32((at / cols) % rows) * ch;
    return particle_quad(
        index,
        vec4<f32>(position, size),
        color_at(t),
        vec4<f32>(u, v, u + cw, v + ch),
        vec4<f32>(velocity * look.sizes.z, rotation),
    );
}

// Depth buffer value -> view depth (m).
fn view_depth(d: f32) -> f32 {
    let near = light.screen.z;
    let far = light.screen.w;
    return near * far / (far - d * (far - near));
}

// How much fog covers `world` (0 none, 1 all).
fn fog_amount(world: vec3<f32>, frag: vec2<f32>) -> f32 {
    if eye_under_water(frag) {
        return 1.0 - water_transmission(water_path(world)).g;
    }
    return fog_cover(world);
}

// The particle's colour and coverage, before fog and tone mapping.
fn particle_color(in: VertexOutput) -> vec4<f32> {
    let tex = textureSample(sprite, sprite_sampler, in.uv);
    var c = in.color * tex;
    var light_in = in.light_in;
    if particles.up_lit.w > 0.5 {
        light_in = light_in + in.sun_in * particle_shade(in.center);
    }
    c = vec4<f32>(c.rgb * light_in, c.a);
    let mine = dot(in.world - camera.view_pos.xyz, light.camera_forward.xyz);
    // Fade out right in front of the lens instead of filling the screen.
    c.a = c.a * clamp((mine - 0.15) * 2.5, 0.0, 1.0);
    let soft = particles.right_soft.w;
    if soft > 0.0 {
        let depth = textureLoad(scene_depth, vec2<i32>(in.clip.xy), 0).x;
        if depth < 1.0 {
            c.a = c.a * clamp((view_depth(depth) - mine) / soft, 0.0, 1.0);
        }
    }
    return c;
}

// Forward path (tone mapped here), alpha blended: smoke, dust.
@fragment
fn fs_ldr_alpha(in: VertexOutput) -> @location(0) vec4<f32> {
    let c = particle_color(in);
    return vec4<f32>(finish_forward(apply_fog(c.rgb, in.world, in.clip.xy)), c.a);
}

// Forward path, added on top: fire, sparks, magic. Fog hides them rather
// than tinting them.
@fragment
fn fs_ldr_add(in: VertexOutput) -> @location(0) vec4<f32> {
    let c = particle_color(in);
    return vec4<f32>(finish_forward(c.rgb) * c.a * (1.0 - fog_amount(in.world, in.clip.xy)), c.a);
}

// Beautiful (HDR, tone mapped after bloom), alpha blended.
@fragment
fn fs_hdr_alpha(in: VertexOutput) -> @location(0) vec4<f32> {
    let c = particle_color(in);
    return vec4<f32>(apply_fog_scatter(c.rgb, in.world, in.clip.xy), c.a);
}

// Beautiful, added: bright particles bloom.
@fragment
fn fs_hdr_add(in: VertexOutput) -> @location(0) vec4<f32> {
    let c = particle_color(in);
    return vec4<f32>(c.rgb * c.a * (1.0 - fog_amount(in.world, in.clip.xy)), min(c.a, 1.0));
}
