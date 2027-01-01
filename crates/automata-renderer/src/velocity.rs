//! Motion vectors (shader: `shaders/velocity.wgsl`).
//!
//! The temporal resolve ([`crate::taa`]) works out where a pixel's surface was
//! last frame. Through the depth buffer alone that is only exact while
//! nothing in the scene moves: the camera it can undo, an object's own motion
//! it cannot see. A walking character's history then samples whatever was
//! behind it, and the image smears.
//!
//! So each frame draws the moving meshes once more, into a small two-channel
//! target: at every pixel the surface it covers writes the difference between
//! where its vertex is on screen now and where it was last frame. That is a
//! pixel's velocity in UV, a couple of lines of arithmetic per vertex, and
//! the resolve walks back by it instead of guessing.
//!
//! Drawing against the depth the scene pass left means only the visible
//! surface writes (hidden geometry fails the test), and everything the pass
//! does not cover — sky, water, particles, skinned meshes — keeps the cleared
//! zero, which the resolve reads as "reproject through depth as before".
//!
//! The matrices arrive in the instance stream (`crate::batch::Instance`):
//! `DrawList::mesh_moving` gives a mesh its model matrix now and last frame,
//! and `DrawList::track_motion` keeps the previous one for the caller.

use wgpu::util::DeviceExt;

use crate::pipeline::HDR_DEPTH_FORMAT;

/// Format of the motion-vector target: xy, the surface's UV offset since the
/// last frame. Signed and smooth, so halves are plenty.
pub(crate) const VELOCITY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;

/// WGSL source of the motion-vector pass.
pub(crate) const VELOCITY_SHADER: &str = include_str!("shaders/velocity.wgsl");

/// The pass's uniform (`Motion` in velocity.wgsl).
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct MotionUniform {
    /// This frame's view-projection with the jitter: where to rasterise.
    drawn: [[f32; 4]; 4],
    /// This frame's, without it: where a vertex is now.
    now: [[f32; 4]; 4],
    /// Last frame's, without it: where a vertex was.
    before: [[f32; 4]; 4],
}

/// The motion-vector pass: one pipeline over the frame's instanced meshes.
pub(crate) struct Velocity {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

impl Velocity {
    /// Builds the pipeline. It draws into [`VELOCITY_FORMAT`], tests against
    /// the scene's depth without writing it, and reads the model matrices
    /// from the same instance buffer as the scene pass
    /// ([`crate::batch::motion_layout`]).
    #[must_use]
    pub fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("velocity"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("velocity"),
            source: wgpu::ShaderSource::Wgsl(VELOCITY_SHADER.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("velocity"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("velocity"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_motion"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[
                    Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<crate::mesh::Vertex>()
                            as wgpu::BufferAddress,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        // Only the position: where a vertex lands is all a
                        // vector is made of.
                        attributes: &wgpu::vertex_attr_array![0 => Float32x3],
                    }),
                    Some(crate::batch::motion_layout()),
                ],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                // Both sides: a back face is as much a moving surface as a
                // front one, and the depth test settles which is in view.
                cull_mode: None,
                ..wgpu::PrimitiveState::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: HDR_DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_motion"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: VELOCITY_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { layout, pipeline }
    }

    /// The pipeline, for the renderer's pass.
    #[must_use]
    pub fn pipeline(&self) -> &wgpu::RenderPipeline {
        &self.pipeline
    }

    /// The pipeline layout of a frame: where the meshes were drawn, this
    /// frame and last, which turns a vertex into the pixel it moved by.
    ///
    /// `drawn_view_proj` is the jittered projection the scene was drawn with,
    /// which the pass rasterises with so its depth test meets the scene's
    /// depth. The vector itself is measured between `view_proj` and
    /// `prev_view_proj`, both without the jitter: with it, every still mesh
    /// would move by the difference of two frames' nudges, and the resolved
    /// picture would shake with them.
    #[must_use]
    pub fn bind(
        &self,
        device: &wgpu::Device,
        drawn_view_proj: glam::Mat4,
        view_proj: glam::Mat4,
        prev_view_proj: glam::Mat4,
    ) -> wgpu::BindGroup {
        let uniform = MotionUniform {
            drawn: drawn_view_proj.to_cols_array_2d(),
            now: view_proj.to_cols_array_2d(),
            before: prev_view_proj.to_cols_array_2d(),
        };
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("velocity"),
            contents: bytemuck::bytes_of(&uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("velocity"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_uniform_matches_the_shader() {
        // Three matrices, nothing padded in between.
        assert_eq!(std::mem::size_of::<MotionUniform>(), 3 * 64);
    }

    #[test]
    fn the_motion_layout_reads_the_instances_the_scene_pass_reads() {
        // Both layouts describe one buffer: same stride, and every attribute
        // the scene pass reads sits where it does (the previous model matrix
        // fills the space the fade leaves).
        let scene = crate::batch::instance_layout();
        let motion = crate::batch::motion_layout();
        assert_eq!(scene.array_stride, motion.array_stride);
        assert_eq!(scene.array_stride, crate::batch::INSTANCE_SIZE);
        let locations: Vec<u32> = motion
            .attributes
            .iter()
            .map(|attribute| attribute.shader_location)
            .collect();
        assert_eq!(locations, vec![5, 6, 7, 8, 10, 11, 12, 13]);
        for attribute in scene.attributes {
            let same = motion
                .attributes
                .iter()
                .find(|other| other.shader_location == attribute.shader_location);
            if attribute.shader_location == 9 {
                // The fade, which no motion vector needs, sits after both
                // matrices: eight columns in.
                assert!(same.is_none());
                assert_eq!(attribute.offset, 8 * 16);
            } else {
                assert_eq!(same.map(|other| other.offset), Some(attribute.offset));
            }
        }
    }

    #[test]
    fn the_target_holds_a_signed_offset() {
        // Velocity is a difference of UVs: it goes both ways, so it needs a
        // signed (float) format, and two channels are all it needs.
        assert_eq!(VELOCITY_FORMAT, wgpu::TextureFormat::Rg16Float);
    }
}
