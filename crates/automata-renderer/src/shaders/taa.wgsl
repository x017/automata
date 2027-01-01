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
// test — a pixel whose history is much further or nearer than anything
// around it was something else, and starts again from this frame.
//
// Edges are what the jitter moves, so they must keep their history too: a
// pixel on a silhouette is sky one frame and surface the next. The motion
// vector, the reprojection and the depth test therefore look at the pixel's
// 3x3 neighbourhood (its nearest surface, and the range of depths in it),
// not at the pixel alone — judged one pixel at a time, every edge pixel would
// throw its history away and show the raw jittered frame, and the picture's
// outlines would shake by up to half a pixel every frame. For the same
// reason the motion vectors are measured between the un-jittered cameras.

struct TaaUniform {
    view_proj: mat4x4<f32>,      // this frame's view-projection, without the jitter
    prev_view_proj: mat4x4<f32>, // the frame before it (also without)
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

fn load_depth(coord: vec2<i32>) -> f32 {
    let last = vec2<i32>(i32(u.size.x) - 1, i32(u.size.y) - 1);
    return textureLoad(depth_map, clamp(coord, vec2<i32>(0), last), 0).r;
}

@fragment
fn fs_resolve(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(position.xy);
    let uv = position.xy * u.size.zw;
    let current = load_color(pixel);
    let here = relative_depth(load_depth(pixel));

    // The first frame after a resize or a camera cut: this frame is the
    // answer, and its depth seeds the next one.
    if (u.params.y < 0.5) {
        return vec4<f32>(current, here);
    }

    // This pixel's neighbourhood this frame: its colours (history outside
    // them came from something else — an object moved, a light changed —
    // and would ghost), its nearest depth and its range of depths.
    var lo = current;
    var hi = current;
    var nearest = 1.0;
    var nearest_at = pixel;
    var near_rel = 1.0;
    var far_rel = 0.0;
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            let offset = pixel + vec2<i32>(x, y);
            let c = load_color(offset);
            lo = min(lo, c);
            hi = max(hi, c);
            let d = load_depth(offset);
            if (d < nearest) {
                nearest = d;
                nearest_at = offset;
            }
            let r = relative_depth(d);
            near_rel = min(near_rel, r);
            far_rel = max(far_rel, r);
        }
    }

    // Where this pixel's surface was on screen last frame, taken from the
    // nearest surface around it so an edge moves with the thing that has the
    // edge: the motion vector the velocity pass wrote there, or — where that
    // pass covered nothing — the same point in the world seen through last
    // frame's camera. The sky (depth 1) reprojects as the far plane: it turns
    // with the camera.
    let last = vec2<i32>(i32(u.size.x) - 1, i32(u.size.y) - 1);
    var prev_uv = uv - textureLoad(motion, clamp(nearest_at, vec2<i32>(0), last), 0).xy;
    if (all(prev_uv == uv)) {
        let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
        let world = u.inv_view_proj * vec4<f32>(ndc, nearest, 1.0);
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

    let previous = textureSampleLevel(history, samp, prev_uv, 0.0);
    // A point that was nearer or further than anything around this pixel
    // now was something else then (a surface that has moved away).
    let slack = THICKNESS * max(near_rel, 0.01);
    if (previous.a < near_rel - slack || previous.a > far_rel + slack) {
        return vec4<f32>(current, here);
    }

    let resolved = mix(current, clamp(previous.rgb, lo, hi), u.params.x);
    return vec4<f32>(resolved, here);
}
