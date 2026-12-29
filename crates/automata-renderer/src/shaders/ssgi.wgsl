// Screen-space global illumination (the Beautiful preset): the light the
// scene's own surfaces bounce onto each other.
//
// One half-resolution pass marches short cosine-weighted rays from each
// pixel's view position through the depth buffer. A ray that runs into
// geometry takes the colour of the pixel it hit — the light leaving that
// surface toward us — weighted by a cosine and a distance falloff. A
// depth-aware blur smooths the result, and the post resolve adds it to the
// scene (see `post.wgsl`'s `fs_resolve`).
//
// Only what is on screen bounces, which is the well-known limit of
// screen-space GI: a red wall you can see tints its floor, one just off
// screen doesn't. The gather is one bounce, diffuse, and low frequency by
// construction — no temporal accumulation, no probes yet.

struct SsgiUniform {
    view_proj: mat4x4<f32>,
    camera: vec4<f32>,  // xyz: camera position, w: near plane
    forward: vec4<f32>, // xyz: camera forward, w: far plane
    right: vec4<f32>,   // xyz: right * tan(half fov) * aspect, w: gather radius (m)
    up: vec4<f32>,      // xyz: up * tan(half fov), w: hit bias (m)
    size: vec4<f32>,    // xy: full-resolution size (px), zw: blur step (half-res px)
    params: vec4<f32>,  // x: rays (0 = none), y: steps
};

@group(0) @binding(0) var<uniform> u: SsgiUniform;
@group(0) @binding(1) var depth_map: texture_2d<f32>; // depth as unfilterable float (WebGL2)
@group(0) @binding(2) var src: texture_2d<f32>; // the march's colour source; the blur's input

const GI_RAYS: i32 = 6;
const GI_STEPS: i32 = 8;
const BLUR_TAPS: i32 = 3;
// View depth written for the background (the sky): far beyond anything.
const SKY_DEPTH: f32 = 60000.0;
// The golden angle: successive rays around the normal don't line up.
const GOLDEN_ANGLE: f32 = 2.3999632;
// How far past the geometry at a pixel a sample may sit and still count as
// having hit it (m): further behind and the ray simply went past an object,
// which must not light anything.
const ESCAPE: f32 = 0.6;

@vertex
fn vs_fullscreen(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

fn ign(p: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}

// Distance along the camera's forward axis for a depth-buffer value
// (perspective, depth 0 at the near plane and 1 at the far plane).
fn linear_depth(d: f32) -> f32 {
    let n = u.camera.w;
    let f = u.forward.w;
    return n * f / max(f - d * (f - n), 1e-6);
}

fn full_size() -> vec2<i32> {
    return vec2<i32>(u.size.xy);
}

// View depth at a full-resolution pixel (clamped to the screen).
fn depth_at(px: vec2<i32>) -> f32 {
    let d = textureLoad(depth_map, clamp(px, vec2<i32>(0), full_size() - 1), 0).x;
    if d >= 1.0 {
        return SKY_DEPTH;
    }
    return linear_depth(d);
}

// The world position seen at uv (0..1, y down) at view depth `vz`.
fn world_at(uv: vec2<f32>, vz: f32) -> vec3<f32> {
    let ray = u.forward.xyz + u.right.xyz * (uv.x * 2.0 - 1.0) + u.up.xyz * (1.0 - uv.y * 2.0);
    return u.camera.xyz + ray * vz;
}

fn pixel_uv(px: vec2<i32>) -> vec2<f32> {
    return (vec2<f32>(px) + 0.5) / u.size.xy;
}

fn view_depth_of(p: vec3<f32>) -> f32 {
    return dot(p - u.camera.xyz, u.forward.xyz);
}

// Where world point `p` lands: (uv, view depth); z <= 0 behind the camera
// or off screen.
fn project(p: vec3<f32>) -> vec3<f32> {
    let clip = u.view_proj * vec4<f32>(p, 1.0);
    if clip.w <= 1e-4 {
        return vec3<f32>(0.0, 0.0, -1.0);
    }
    let uv = clip.xy / clip.w * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5);
    if any(uv < vec2<f32>(0.0)) || any(uv >= vec2<f32>(1.0)) {
        return vec3<f32>(0.0, 0.0, -1.0);
    }
    return vec3<f32>(uv, clip.w);
}

// The surface normal at `px`, from neighbouring depths, taking the nearer
// neighbour on each axis so silhouettes don't bend it (as in ssao.wgsl).
fn normal_at(px: vec2<i32>, p: vec3<f32>, vz: f32) -> vec3<f32> {
    // Neighbours against the sky would throw the normal off; pull them back
    // to something near the surface's own depth.
    let near = vz * 2.0;
    let l = min(depth_at(px - vec2<i32>(1, 0)), near);
    let r = min(depth_at(px + vec2<i32>(1, 0)), near);
    let t = min(depth_at(px - vec2<i32>(0, 1)), near);
    let b = min(depth_at(px + vec2<i32>(0, 1)), near);
    var dx: vec3<f32>;
    if abs(r - vz) < abs(l - vz) {
        dx = world_at(pixel_uv(px + vec2<i32>(1, 0)), r) - p;
    } else {
        dx = p - world_at(pixel_uv(px - vec2<i32>(1, 0)), l);
    }
    var dy: vec3<f32>;
    if abs(b - vz) < abs(t - vz) {
        dy = world_at(pixel_uv(px + vec2<i32>(0, 1)), b) - p;
    } else {
        dy = p - world_at(pixel_uv(px - vec2<i32>(0, 1)), t);
    }
    let n = cross(dy, dx);
    if dot(n, n) < 1e-12 {
        return u.forward.xyz;
    }
    // Facing the camera: a depth-derived normal can come out either way.
    let facing = select(-normalize(n), normalize(n), dot(n, u.forward.xyz) < 0.0);
    return facing;
}

// The colour of the scene at a full-resolution pixel.
fn scene_at(px: vec2<i32>) -> vec3<f32> {
    return textureLoad(src, clamp(px, vec2<i32>(0), full_size() - 1), 0).rgb;
}

@fragment
fn fs_march(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(frag.xy) * 2;
    let vz = depth_at(px);
    if vz >= SKY_DEPTH {
        // The sky neither receives nor bounces anything here.
        return vec4<f32>(0.0, 0.0, 0.0, SKY_DEPTH);
    }
    let p = world_at(pixel_uv(px), vz);
    let n = normal_at(px, p, vz);
    let radius = u.right.w;
    let bias = u.up.w;
    // A basis around the normal, and a per-pixel rotation so neighbouring
    // pixels take different rays (the blur turns that into a smooth field).
    // An axis well away from the normal (Y, or X for floors and ceilings).
    let helper = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.9);
    let tangent = normalize(cross(helper, n));
    let bitangent = cross(n, tangent);
    let rotation = ign(frag.xy) * GOLDEN_ANGLE;
    var sum = vec3<f32>(0.0);
    for (var ray = 0; ray < GI_RAYS; ray = ray + 1) {
        let angle = rotation + f32(ray) * GOLDEN_ANGLE;
        // Two parts sideways for one part up: a wide, cosine-leaning cone.
        let dir = normalize(tangent * cos(angle) + bitangent * sin(angle) + n * 1.2);
        let towards = max(dot(n, dir), 0.0);
        for (var k = 0; k < GI_STEPS; k = k + 1) {
            // Steps get longer with distance, and none is closer than a few
            // biases, so a sample can't count as a hit on the surface it
            // started from.
            let t = (f32(k) + 2.0) / f32(GI_STEPS);
            let travel = radius * t * t;
            let q = p + dir * travel + n * bias * 2.0;
            let c = project(q);
            if c.z <= 0.0 {
                break;
            }
            let px_hit = vec2<i32>(c.xy * u.size.xy);
            let hit = depth_at(px_hit);
            let gap = c.z - hit;
            if gap < -bias {
                // Still in front of everything drawn there: keep marching.
                continue;
            }
            if gap > ESCAPE {
                // Well behind what is drawn there: the ray went past an
                // object rather than into it, and lights nothing.
                break;
            }
            // The ray ran into a surface: its colour is what it throws back
            // at us, thinned by the distance and the angle it left at.
            let falloff = 1.0 / (1.0 + travel * travel * 0.25);
            sum = sum + scene_at(px_hit) * towards * falloff;
            break;
        }
    }
    // Out of the rays fired, not out of the ones that hit: a small bright
    // patch lights the neighbourhood less than a large one covering the
    // whole hemisphere does, and a miss adds nothing.
    return vec4<f32>(sum * (1.0 / f32(GI_RAYS)), vz);
}

@fragment
fn fs_blur(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(frag.xy);
    let axis = vec2<i32>(u.size.zw);
    let centre = textureLoad(src, px, 0);
    var sum = centre.rgb;
    var weight = 1.0;
    for (var i = 1; i <= BLUR_TAPS; i = i + 1) {
        for (var side = -1; side <= 1; side = side + 2) {
            let at = clamp(px + axis * i * side, vec2<i32>(0), full_size() / 2 - 1);
            let tap = textureLoad(src, at, 0);
            // Only what is at a similar depth: a silhouette keeps its edge.
            let w = 1.0 / (1.0 + abs(tap.a - centre.a) * 4.0);
            sum = sum + tap.rgb * w;
            weight = weight + w;
        }
    }
    return vec4<f32>(sum / weight, centre.a);
}
