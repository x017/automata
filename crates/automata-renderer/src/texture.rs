//! Textures: GPU images sampled by sprites and materials.

use std::sync::Arc;

use crate::error::Result;

/// A texture uploaded to the GPU, with its own sampler.
///
/// Cheap to clone: the underlying GPU resources are reference-counted.
#[derive(Debug, Clone)]
pub struct Texture {
    pub(crate) inner: Arc<TextureInner>,
}

/// GPU-resident texture data.
#[derive(Debug)]
pub(crate) struct TextureInner {
    /// The image itself, kept so its pixels can be rewritten
    /// ([`crate::Renderer::update_texture_rgba`]: video frames).
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
    pub size: (u32, u32),
}

impl Texture {
    /// The texture size in pixels.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        self.inner.size
    }

    /// Creates a texture from raw RGBA8 data (4 bytes per pixel).
    ///
    /// # Panics
    ///
    /// Panics if `rgba.len() != width * height * 4`.
    #[must_use]
    pub(crate) fn from_rgba(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        rgba: &[u8],
        filter: wgpu::FilterMode,
    ) -> Self {
        assert_eq!(
            rgba.len(),
            (width * height * 4) as usize,
            "RGBA data length must be width * height * 4"
        );

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * width),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: None,
            mag_filter: filter,
            min_filter: filter,
            ..wgpu::SamplerDescriptor::default()
        });

        Self {
            inner: Arc::new(TextureInner {
                view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
                texture,
                sampler,
                size: (width, height),
            }),
        }
    }

    /// Creates a repeating, mipmapped texture from RGBA8 data: for 3D model
    /// surfaces, which tile their UVs and are seen at every distance. The
    /// mip chain is box-filtered on the CPU.
    ///
    /// # Panics
    ///
    /// Panics if `rgba.len() != width * height * 4`.
    #[must_use]
    pub(crate) fn from_rgba_mipmapped(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        rgba: &[u8],
        pixelated: bool,
    ) -> Self {
        Self::from_rgba_mipmapped_as(
            device,
            queue,
            width,
            height,
            rgba,
            pixelated,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        )
    }

    /// [`Texture::from_rgba_mipmapped`] with an explicit format (e.g.
    /// `Rgba8Unorm` for data textures such as normal maps).
    pub(crate) fn from_rgba_mipmapped_as(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        rgba: &[u8],
        pixelated: bool,
        format: wgpu::TextureFormat,
    ) -> Self {
        assert_eq!(
            rgba.len(),
            (width * height * 4) as usize,
            "RGBA data length must be width * height * 4"
        );
        let levels = 32 - width.max(height).max(1).leading_zeros();
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("model texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut level: Vec<u8> = rgba.to_vec();
        let (mut w, mut h) = (width, height);
        for mip in 0..levels {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: mip,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &level,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * w),
                    rows_per_image: Some(h),
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            if mip + 1 < levels {
                (level, w, h) = crate::compressed::downsample(&level, w, h);
            }
        }
        // Pixelated textures (palette atlases, pixel art) keep hard texel
        // edges up close. Anisotropic filtering requires linear filters
        // everywhere, so it's only on for smooth textures.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("model sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: if pixelated {
                wgpu::FilterMode::Nearest
            } else {
                wgpu::FilterMode::Linear
            },
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: if pixelated || format == wgpu::TextureFormat::Rgba8Unorm {
                1
            } else {
                8
            },
            ..wgpu::SamplerDescriptor::default()
        });
        Self {
            inner: Arc::new(TextureInner {
                view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
                texture,
                sampler,
                size: (width, height),
            }),
        }
    }

    /// Creates a texture from [`crate::BlockFormat`] blocks: each level is
    /// written as the file stores it, nothing decoded.
    ///
    /// `srgb` picks the colour space the *slot* wants (the same blocks serve
    /// either), `repeat` tiles the texture (`false` clamps at the edges, as
    /// sprites do), and `pixelated` keeps hard texel edges up close.
    ///
    /// # Panics
    ///
    /// Panics if `image` has no levels, or a level that isn't the size its
    /// format calls for ([`crate::CompressedImage::is_consistent`]).
    #[must_use]
    pub(crate) fn from_blocks(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &crate::CompressedImage,
        srgb: bool,
        repeat: bool,
        pixelated: bool,
    ) -> Self {
        assert!(
            image.is_consistent(),
            "{} texture levels must match their format",
            image.format.name()
        );
        let format = image.format.wgpu(srgb);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("compressed texture"),
            size: wgpu::Extent3d {
                width: image.width,
                height: image.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: image.level_count(),
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (level, data) in image.levels.iter().enumerate() {
            let mip = level.try_into().unwrap_or(u32::MAX);
            let (width, height) = image.level_size(mip);
            // A compressed copy has to cover whole blocks, so a level smaller
            // than 4x4 (or 6x2) is written as the blocks that hold it: the
            // data is padded out to them and wgpu's physical mip size is too.
            let copy = (width.div_ceil(4) * 4, height.div_ceil(4) * 4);
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: mip,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(image.format.bytes_per_row(width)),
                    rows_per_image: Some(height.div_ceil(4)),
                },
                wgpu::Extent3d {
                    width: copy.0,
                    height: copy.1,
                    depth_or_array_layers: 1,
                },
            );
        }
        let address = if repeat {
            wgpu::AddressMode::Repeat
        } else {
            wgpu::AddressMode::ClampToEdge
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("compressed sampler"),
            address_mode_u: address,
            address_mode_v: address,
            address_mode_w: address,
            mag_filter: if pixelated {
                wgpu::FilterMode::Nearest
            } else {
                wgpu::FilterMode::Linear
            },
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: if pixelated || !srgb { 1 } else { 8 },
            ..wgpu::SamplerDescriptor::default()
        });
        Self {
            inner: Arc::new(TextureInner {
                view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
                texture,
                sampler,
                size: (image.width, image.height),
            }),
        }
    }

    /// Decodes an image file (PNG or JPEG) into a texture.
    ///
    /// # Errors
    ///
    /// Returns [`crate::Error::Image`] if the bytes are not a decodable image.
    pub(crate) fn from_image_bytes(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bytes: &[u8],
    ) -> Result<Self> {
        let image = image::load_from_memory(bytes)?.to_rgba8();
        let (width, height) = image.dimensions();
        Ok(Self::from_rgba(
            device,
            queue,
            width,
            height,
            &image,
            wgpu::FilterMode::Linear,
        ))
    }

    /// A stable identity for batching: textures sharing storage batch
    /// together.
    pub(crate) fn batch_id(&self) -> usize {
        Arc::as_ptr(&self.inner) as usize
    }
}
