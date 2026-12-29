// Occlusion culling: the scene's depth as a max-depth pyramid (see
// occlusion.rs). Two entries share the layout and the uniform:
//
//   fs_depth  the scene's depth, raw in [0, 1], to metres — the farthest of
//             each 2x2 block, into the pyramid's first (half-size) level;
//   fs_down   one level's farthest of each 2x2 block into the next.
//
// A texel ends up holding how *far* the scene is at that spot, so a
// bounding sphere whose nearest point is farther away than every texel its
// screen footprint covers is behind everything drawn there.
//
// Read with textureLoad only: the depth attachment can't go through a
// sampler on WebGL2, and neither can a float texture that isn't filterable.

struct OcclusionUniform {
    // xy: the source's size in texels (the 2x2 reads clamp at odd sizes),
    // zw: the camera's near and far planes (the depth pass reads those).
    params: vec4<f32>,
};

/// The fullscreen triangle every pass here draws.
@vertex
fn vs_fullscreen(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

@group(0) @binding(0) var<uniform> occlusion: OcclusionUniform;
// Raw depth [0, 1] on the first pass; view depth in metres after.
@group(0) @binding(1) var src: texture_2d<f32>;

// The view depth a raw depth stands for, in metres. The projection is the
// engine's (DirectX-style): z is 0 at the near plane, 1 at the far one.
fn metres(z: f32) -> f32 {
    let near = occlusion.params.z;
    let far = occlusion.params.w;
    let spread = far - z * (far - near);
    let depth = (near * far) / max(spread, 1e-6);
    // Only a texel that recorded a surface may hide anything: a depth of 0
    // is not the near plane but a buffer nothing wrote to (a fresh texture
    // reads that way), and 1 is the sky. Both become the far plane — the
    // most generous answer there is, which hides nothing behind them.
    let surface = z > 0.0 && z < 1.0;
    return select(far, depth, surface);
}

// The farthest of the four texels this 2x2 block covers. Farthest, not
// nearest: the test must not think something is in front when it isn't.
fn farthest(px: vec2<i32>) -> f32 {
    let last = vec2<i32>(occlusion.params.xy) - vec2<i32>(1, 1);
    let lo = clamp(px * 2, vec2<i32>(0), last);
    let hi = clamp(px * 2 + vec2<i32>(1, 1), vec2<i32>(0), last);
    let a = textureLoad(src, lo, 0).r;
    let b = textureLoad(src, vec2<i32>(hi.x, lo.y), 0).r;
    let c = textureLoad(src, vec2<i32>(lo.x, hi.y), 0).r;
    let d = textureLoad(src, hi, 0).r;
    return max(max(a, b), max(c, d));
}

@fragment
fn fs_depth(@builtin(position) frag: vec4<f32>) -> @location(0) f32 {
    // Max of the raw depths first: raw depth grows with distance, so it
    // picks the same texel as metres would.
    return metres(farthest(vec2<i32>(frag.xy)));
}

@fragment
fn fs_down(@builtin(position) frag: vec4<f32>) -> @location(0) f32 {
    return farthest(vec2<i32>(frag.xy));
}
