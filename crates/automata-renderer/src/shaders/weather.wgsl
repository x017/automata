// Weather: rain, snow and dust falling in a box around the camera, and
// lightning bolts. Prepended at build time: tonemap.wgsl and common.wgsl
// (camera in group 0, light in group 3).
//
// Nothing is simulated: each drop's place is worked out here from its
// index (a seed) and the time, on a lattice anchored in the world and
// wrapped into the box, so drops stay put as the camera moves and loop
// forever. Drops under a roof (the weather's top-down depth map, through
// `sky_open`) aren't drawn. On Low, rain is streaks across the screen
// instead.

struct Precip {
    box: vec4<f32>,        // xyz: the box's centre, w: half its size (m)
    amounts: vec4<f32>,    // x: rain, y: snow, z: dust, w: time (s)
    wind: vec4<f32>,       // xyz: the wind's velocity (m/s), w: rain as screen streaks
    counts: vec4<f32>,     // drops of rain, snow and dust, bolt segments
    dust_color: vec4<f32>, // rgb: dust's colour (linear), a: bolt seed
    strike: vec4<f32>,     // xyz: the bolt's foot (world), w: its brightness
    cam_right: vec4<f32>,  // xyz: camera right
    cam_up: vec4<f32>,     // xyz: camera up, w: the bolt's height (m)
};
@group(1) @binding(0) var<uniform> precip: Precip;

const KIND_STREAK: u32 = 0u;
const KIND_FLAKE: u32 = 1u;
const KIND_BOLT: u32 = 2u;
const KIND_SCREEN: u32 = 3u;

struct VertexOutput {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,     // x: across (-1..1), y: along (0 head .. 1 tail)
    @location(1) color: vec4<f32>,  // linear RGB, coverage
    @location(2) world: vec3<f32>,
    @location(3) @interpolate(flat) kind: u32,
};

// Three hashes of drop `i` in layer `salt`.
fn drop_seed(i: u32, salt: f32) -> vec3<f32> {
    let f = f32(i);
    return vec3<f32>(
        wx_hash(vec3<f32>(f, salt, 3.1)),
        wx_hash(vec3<f32>(f, salt + 5.3, 0.9)),
        wx_hash(vec3<f32>(f, salt + 2.2, 7.7)),
    );
}

// `p` wrapped into the box (a lattice of boxes anchored in the world).
fn wrap_box(p: vec3<f32>) -> vec3<f32> {
    let size = precip.box.w * 2.0;
    return precip.box.xyz + (fract((p - precip.box.xyz) / size + 0.5) - 0.5) * size;
}

// How much a drop at `p` shows: faded in front of the lens and toward the
// box's edge (where it wraps round).
fn box_fade(p: vec3<f32>) -> f32 {
    let d = length(p - camera.view_pos.xyz);
    return (1.0 - smoothstep(precip.box.w * 0.6, precip.box.w, d)) * smoothstep(0.25, 1.0, d);
}

// The light falling on weather at `p`: the sky's and some sun.
fn weather_light() -> vec3<f32> {
    return hemi(vec3<f32>(0.0, 1.0, 0.0)) * light.color_ambient.a + light.color_ambient.rgb * 0.3;
}

fn hidden() -> VertexOutput {
    var out: VertexOutput;
    out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    out.uv = vec2<f32>(0.0);
    out.color = vec4<f32>(0.0);
    out.world = vec3<f32>(0.0);
    out.kind = KIND_STREAK;
    return out;
}

// A quad from `head` to `tail`, `width` metres across, facing the camera.
fn streak(head: vec3<f32>, tail: vec3<f32>, width: f32, c: vec2<f32>) -> vec3<f32> {
    let along = tail - head;
    let to_eye = camera.view_pos.xyz - head;
    var side = cross(along, to_eye);
    if dot(side, side) < 1e-10 {
        side = precip.cam_right.xyz;
    }
    return mix(head, tail, c.y) + normalize(side) * width * c.x;
}

fn finish(world: vec3<f32>, c: vec2<f32>, color: vec4<f32>, kind: u32) -> VertexOutput {
    var out: VertexOutput;
    out.clip = camera.view_proj * vec4<f32>(world, 1.0);
    out.uv = c;
    out.color = color;
    out.world = world;
    out.kind = kind;
    return out;
}

fn rain_drop(i: u32, c: vec2<f32>) -> VertexOutput {
    let h = drop_seed(i, 1.7);
    let t = precip.amounts.w;
    if precip.wind.w > 0.5 {
        // Low: a streak down the screen, slanted by the wind.
        let x = h.x * 2.2 - 1.1;
        let y = 1.3 - fract(h.y + t * (1.4 + h.z)) * 2.6;
        let len = 0.08 + 0.1 * h.z;
        let slant = dot(precip.wind.xyz, precip.cam_right.xyz) * 0.012;
        let px = 2.0 / max(light.screen.x, 1.0);
        var out: VertexOutput;
        out.clip = vec4<f32>(x + c.x * px * 1.2 - slant * c.y * len * 4.0, y + c.y * len, 1e-4, 1.0);
        out.uv = c;
        out.color = vec4<f32>(weather_light() * 1.2, 0.18 * (0.4 + 0.6 * precip.amounts.x));
        out.world = camera.view_pos.xyz;
        out.kind = KIND_SCREEN;
        return out;
    }
    let vel = vec3<f32>(0.0, -(8.0 + 2.5 * h.x), 0.0) + precip.wind.xyz;
    let p = wrap_box(h * precip.box.w * 2.0 + vel * t);
    let fade = box_fade(p);
    if fade <= 0.0 || sky_open(p) < 0.5 {
        return hidden();
    }
    let len = 0.3 + 0.25 * h.y;
    let tail = p - normalize(vel) * len;
    let width = 0.006 + 0.0012 * length(p - camera.view_pos.xyz);
    let alpha = 0.3 * fade * (0.5 + 0.5 * precip.amounts.x);
    return finish(streak(p, tail, width, c), c, vec4<f32>(weather_light() * 1.4, alpha), KIND_STREAK);
}

fn snow_flake(i: u32, c: vec2<f32>) -> VertexOutput {
    let h = drop_seed(i, 11.3);
    let t = precip.amounts.w;
    let vel = vec3<f32>(0.0, -(0.7 + 0.6 * h.x), 0.0) + precip.wind.xyz * 0.8;
    let flutter = vec3<f32>(sin(t * 1.3 + h.y * 6.28), 0.0, cos(t * 1.1 + h.z * 6.28)) * 0.3;
    let p = wrap_box(h * precip.box.w * 2.0 + vel * t) + flutter;
    let fade = box_fade(p);
    if fade <= 0.0 || sky_open(p) < 0.5 {
        return hidden();
    }
    let size = 0.018 + 0.022 * h.z;
    let world = p + precip.cam_right.xyz * c.x * size + precip.cam_up.xyz * (c.y * 2.0 - 1.0) * size;
    let alpha = 0.9 * fade;
    return finish(world, c, vec4<f32>(weather_light() * 1.6, alpha), KIND_FLAKE);
}

fn dust_mote(i: u32, c: vec2<f32>) -> VertexOutput {
    let h = drop_seed(i, 23.9);
    let t = precip.amounts.w;
    let wind = precip.wind.xyz;
    let vel = wind * (1.4 + 0.6 * h.x) + vec3<f32>(0.0, sin(t * 0.7 + h.y * 6.28) * 0.4 - 0.15, 0.0);
    let p = wrap_box(h * precip.box.w * 2.0 + vel * t);
    let fade = box_fade(p);
    if fade <= 0.0 {
        return hidden();
    }
    var dir = vel;
    if dot(dir, dir) < 1e-4 {
        dir = vec3<f32>(0.0, -1.0, 0.0);
    }
    let tail = p - normalize(dir) * (0.05 + 0.12 * h.z);
    let width = 0.008 + 0.001 * length(p - camera.view_pos.xyz);
    let alpha = 0.45 * fade * (0.4 + 0.6 * precip.amounts.z);
    return finish(
        streak(p, tail, width, c),
        c,
        vec4<f32>(precip.dust_color.rgb * weather_light() * 1.5, alpha),
        KIND_STREAK,
    );
}

// Point `k` of the bolt: up from its foot, zig-zagging.
fn bolt_point(k: f32, n: f32) -> vec3<f32> {
    let seed = precip.dust_color.a;
    let up = k / n;
    let jitter = vec3<f32>(
        wx_hash(vec3<f32>(k, seed, 1.0)) - 0.5,
        0.0,
        wx_hash(vec3<f32>(k, seed, 2.0)) - 0.5,
    ) * 16.0 * min(k, 1.0);
    return precip.strike.xyz + vec3<f32>(0.0, up * precip.cam_up.w, 0.0) + jitter;
}

fn bolt_segment(k: u32, c: vec2<f32>) -> VertexOutput {
    let n = precip.counts.w;
    let a = bolt_point(f32(k), n);
    let b = bolt_point(f32(k + 1u), n);
    let world = streak(a, b, 0.9, c);
    return finish(world, c, vec4<f32>(vec3<f32>(0.75, 0.8, 1.0) * 14.0 * precip.strike.w, 1.0), KIND_BOLT);
}

@vertex
fn vs_main(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VertexOutput {
    // Two triangles: x across (-1, 1), y along (0, 1).
    let c = vec2<f32>(
        select(-1.0, 1.0, v == 1u || v == 4u || v == 5u),
        select(0.0, 1.0, v == 2u || v == 3u || v == 5u),
    );
    let rain = u32(precip.counts.x);
    let snow = u32(precip.counts.y);
    let dust = u32(precip.counts.z);
    if i < rain {
        return rain_drop(i, c);
    }
    if i < rain + snow {
        return snow_flake(i - rain, c);
    }
    if i < rain + snow + dust {
        return dust_mote(i - rain - snow, c);
    }
    return bolt_segment(i - rain - snow - dust, c);
}

// The coverage of the drop's shape at `uv`.
fn weather_color(in: VertexOutput) -> vec4<f32> {
    var c = in.color;
    if in.kind == KIND_FLAKE {
        let r = length(vec2<f32>(in.uv.x, in.uv.y * 2.0 - 1.0));
        c.a = c.a * (1.0 - smoothstep(0.3, 1.0, r));
    } else if in.kind == KIND_BOLT {
        let core = exp(-in.uv.x * in.uv.x * 6.0);
        c = vec4<f32>(c.rgb * (0.4 + core), core);
        c.a = c.a * (1.0 - fog_cover(in.world) * 0.85);
    } else {
        c.a = c.a * (1.0 - abs(in.uv.x)) * (1.0 - 0.75 * in.uv.y);
    }
    return c;
}

// Forward path (tone mapped here).
@fragment
fn fs_ldr(in: VertexOutput) -> @location(0) vec4<f32> {
    let c = weather_color(in);
    if in.kind == KIND_SCREEN || in.kind == KIND_BOLT {
        return vec4<f32>(finish_forward(c.rgb), c.a);
    }
    return vec4<f32>(finish_forward(apply_fog(c.rgb, in.world, in.clip.xy)), c.a);
}

// Beautiful (HDR, tone mapped after bloom: bolts bloom).
@fragment
fn fs_hdr(in: VertexOutput) -> @location(0) vec4<f32> {
    let c = weather_color(in);
    if in.kind == KIND_SCREEN || in.kind == KIND_BOLT {
        return c;
    }
    return vec4<f32>(apply_fog_scatter(c.rgb, in.world, in.clip.xy), c.a);
}
