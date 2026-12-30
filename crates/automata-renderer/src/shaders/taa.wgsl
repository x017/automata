// Temporal anti-aliasing: this frame, resolved against the last one.
//
// The camera renders each frame through a projection nudged by a fraction of
// a pixel (see `taa::jitter`), so a scene's edges land on slightly different
// samples every frame. This pass walks each pixel back through the camera it
// had last frame (out of the depth buffer and the previous view-projection),
// looks up what that point showed then, and keeps a share of it. Edges settle
// instead of staircase-ing, for the cost of one full-screen pass.
//
// Where a pixel's surface was comes from the frame's motion vectors
// (`velocity.wgsl`) when it has any — every opaque instanced mesh, moving or
// not — and from the depth buffer otherwise: the sky, water, particles and
// skinned meshes, whose history is then only as good as the camera's own
// motion. Anything else is caught by the neighbourhood clamp and by the depth
// test — a pixel whose history is much further or nearer was something else,
// and starts again from this frame.

struct TaaUniform {
    view_proj: mat4x4<f32>,      // this frame's jittered view-projection
    prev_view_proj: mat4x4<f32>, // the frame before it
    inv_view_proj: mat4x4<f32>,  // this frame's, inverted: depth -> world
    size: vec4<f32>,             // xy: pixels, zw: 1 / pixels (texel)
    params: vec4<f32>,           // x: history weight, y: 1 = history is valid,
                                 // z: near plane, w: far plane
};

@group(0) @binding(0) var<uniform> u: TaaUniform;
@group(0) @binding(1) var color: texture_2d<f32>;     // this frame, HDR
@group(0) @binding(2) var depth_map: texture_2d<f32>; // depth, unfilterable (WebGL2)
@group(0) @binding(3) var history: texture_2d<f32>;   // last frame: rgb resolved, a relative depth
@group(0) @binding(4) var samp: sampler;              // linear, clamp to edge
@group(0) @binding(5) var motion: texture_2d<f32>;    // this frame's motion vectors, unfilterable

/// How far what the history showed may be from what is here now, as a share
/// of the distance itself, before the history counts as another surface.
const THICKNESS: f32 = 0.05;

@vertex
fn vs_fullscreen(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

/// The distance along the camera's forward axis for a depth-buffer value,
/// as a share of the far plane — what the history's alpha carries. The share
/// rather than the raw value because a 16-bit float cannot hold a perspective
/// depth close to 1.0 finely enough to tell two distant surfaces apart.
fn relative_depth(d: f32) -> f32 {
    let near_plane = u.params.z;
    let far_plane = max(u.params.w, 1e-6);
    let view = near_plane * far_plane / max(far_plane - d * (far_plane - near_plane), 1e-6);
    return clamp(view / far_plane, 0.0, 1.0);
}

fn load_color(coord: vec2<i32>) -> vec3<f32> {
    let last = vec2<i32>(i32(u.size.x) - 1, i32(u.size.y) - 1);
    return textureLoad(color, clamp(coord, vec2<i32>(0), last), 0).rgb;
}

@fragment
fn fs_resolve(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(position.xy);
    let uv = position.xy * u.size.zw;
    let current = load_color(pixel);
    let depth = textureLoad(depth_map, pixel, 0).r;
    let here = relative_depth(depth);

    // The sky, or the first frame after a resize or a camera cut: this frame
    // is the answer, and its depth seeds the next one.
    if (u.params.y < 0.5 || depth >= 1.0) {
        return vec4<f32>(current, here);
    }

    // Where this pixel's surface was on screen last frame: the motion vector
    // the velocity pass wrote for it, or — where that pass covered nothing —
    // the same point in the world seen through last frame's camera.
    var prev_uv = uv - textureLoad(motion, pixel, 0).xy;
    if (all(prev_uv == uv)) {
        let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
        let world = u.inv_view_proj * vec4<f32>(ndc, depth, 1.0);
        let prev_clip = u.prev_view_proj * vec4<f32>(world.xyz / world.w, 1.0);
        if (prev_clip.w <= 0.0) {
            return vec4<f32>(current, here);
        }
        prev_uv = vec2<f32>(
            prev_clip.x / prev_clip.w * 0.5 + 0.5,
            0.5 - prev_clip.y / prev_clip.w * 0.5,
        );
    }
    if (prev_uv.x < 0.0 || prev_uv.x > 1.0 || prev_uv.y < 0.0 || prev_uv.y > 1.0) {
        return vec4<f32>(current, here);
    }

    // This pixel's neighbourhood this frame. History outside it came from
    // something else — an object moved, a light changed — and would ghost.
    var lo = current;
    var hi = current;
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            let c = load_color(pixel + vec2<i32>(x, y));
            lo = min(lo, c);
            hi = max(hi, c);
        }
    }

    let previous = textureSampleLevel(history, samp, prev_uv, 0.0);
    // A point that was behind something else then is not this surface now.
    if (abs(previous.a - here) > THICKNESS * max(here, 0.01)) {
        return vec4<f32>(current, here);
    }

    let resolved = mix(current, clamp(previous.rgb, lo, hi), u.params.x);
    return vec4<f32>(resolved, here);
}
