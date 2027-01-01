// Motion vectors: where each pixel's surface was on screen last frame.
//
// Drawn after the opaque scene, against the depth it wrote: only the surface
// the camera actually sees writes a vector (the depth test throws away what
// is hidden). Each vertex goes through the object's model matrix now and the
// one it had last frame, under the camera now and the one it had last frame;
// the difference of the two screen positions is the pixel's velocity, in UV.
// Both cameras are taken without the temporal jitter: a still mesh under a
// still camera has no velocity, though each frame is drawn a nudge apart.
//
// The temporal resolve walks a pixel back by it (`taa.wgsl`). A pixel this
// pass never covered (sky, water, particles, skinned meshes) keeps the
// cleared zero, and the resolve falls back to reprojecting through depth.

struct Motion {
    drawn_view_proj: mat4x4<f32>, // this frame's jittered view-projection: what the scene was drawn with
    view_proj: mat4x4<f32>,       // this frame's, without the jitter
    prev_view_proj: mat4x4<f32>,  // the frame before it (also without)
};

@group(0) @binding(0) var<uniform> motion: Motion;

struct VertexInput {
    @location(0) position: vec3<f32>,
};

// One copy of a mesh (`batch.rs`): model matrix columns now (5-8) and last
// frame (10-13).
struct InstanceInput {
    @location(5) m0: vec4<f32>,
    @location(6) m1: vec4<f32>,
    @location(7) m2: vec4<f32>,
    @location(8) m3: vec4<f32>,
    @location(10) p0: vec4<f32>,
    @location(11) p1: vec4<f32>,
    @location(12) p2: vec4<f32>,
    @location(13) p3: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    // This frame's normalised device coordinates (xy) ...
    @location(0) now: vec2<f32>,
    // ... and last frame's, before the perspective divide: xy and w.
    @location(1) before: vec3<f32>,
};

@vertex
fn vs_motion(in: VertexInput, inst: InstanceInput) -> VertexOutput {
    var out: VertexOutput;
    let m = mat4x4<f32>(inst.m0, inst.m1, inst.m2, inst.m3);
    let p = mat4x4<f32>(inst.p0, inst.p1, inst.p2, inst.p3);
    let position = vec4<f32>(in.position, 1.0);
    let world = m * position;
    // Rasterised where the scene drew it, so the depth test agrees; measured
    // between the plain cameras, so the jitter adds nothing to the vector.
    let clip = motion.view_proj * world;
    let previous = motion.prev_view_proj * (p * position);
    out.clip_position = motion.drawn_view_proj * world;
    out.now = clip.xy / max(clip.w, 1e-6);
    out.before = vec3<f32>(previous.xy, previous.w);
    return out;
}

@fragment
fn fs_motion(in: VertexOutput) -> @location(0) vec2<f32> {
    // A point that was behind the camera last frame has no previous pixel:
    // no vector, so the resolve reprojects it through depth instead.
    if in.before.z <= 0.0 {
        return vec2<f32>(0.0);
    }
    let before = in.before.xy / in.before.z;
    // UV here minus UV there: +x is right, +y is down on screen.
    return vec2<f32>((in.now.x - before.x) * 0.5, (before.y - in.now.y) * 0.5);
}
