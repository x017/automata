//! GPU device, surface, and frame presentation.

use tracing::{debug, info, warn};

use crate::error::{Error, Result};

/// Owns the GPU device, queue, and window surface.
///
/// `RenderContext` is created once per window and drives frame presentation.
/// Phase 2 renders a plain clear color; Phase 3 adds geometry, materials,
/// and cameras on top of the same device and surface.
///
/// Transient frame-acquisition outcomes (timeout, occlusion, outdated or
/// lost surfaces) are handled internally by skipping or reconfiguring; only
/// validation failures are reported as errors.
#[derive(Debug)]
#[allow(clippy::struct_excessive_bools)] // one flag per adapter capability, each with its getter
pub struct RenderContext {
    /// The instance the surface came from, kept to make a new surface when
    /// the window comes back (Android destroys it in the background).
    instance: Option<wgpu::Instance>,
    /// The adapter (windowed only), to check a surface still works before
    /// configuring it.
    adapter: Option<wgpu::Adapter>,
    surface: Option<wgpu::Surface<'static>>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: Option<wgpu::SurfaceConfiguration>,
    size: (u32, u32),
    /// The target format (surface format, or the offscreen format).
    format: wgpu::TextureFormat,
    /// Set when the last acquired frame was suboptimal. The surface is
    /// reconfigured at the start of the next acquire — never while a
    /// `SurfaceTexture` is still alive, which wgpu rejects.
    needs_reconfigure: bool,
    /// The adapter renders into `Rgba32Float` targets (GPU particles).
    float_targets: bool,
    /// The adapter samples a depth texture attached read-only in the same
    /// pass (soft particles). WebGL2 and GLES can't.
    read_only_depth: bool,
    /// The block families the adapter samples, so compressed textures go to
    /// the GPU as they are: BC on desktop, ETC2 on WebGL2 and Android, often
    /// only one of the two.
    compression: Compressed,
}

/// Which of the block families an adapter can sample.
#[derive(Debug, Clone, Copy, Default)]
struct Compressed {
    /// BC1 and BC3.
    bc: bool,
    /// ETC2 RGB and ETC2 RGBA.
    etc2: bool,
}

impl Compressed {
    /// Whether `format` is one of the families the adapter has.
    fn supports(self, format: crate::BlockFormat) -> bool {
        match format {
            crate::BlockFormat::Bc1 | crate::BlockFormat::Bc3 => self.bc,
            crate::BlockFormat::Etc2Rgb | crate::BlockFormat::Etc2Rgba => self.etc2,
        }
    }

    /// Whether any of them is, which is what "compressed textures work here"
    /// comes down to.
    fn any(self) -> bool {
        self.bc || self.etc2
    }
}

/// Whether `adapter` can render into and read back `Rgba32Float` textures.
fn float_targets(adapter: &wgpu::Adapter) -> bool {
    adapter
        .get_texture_format_features(wgpu::TextureFormat::Rgba32Float)
        .allowed_usages
        .contains(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING)
}

/// What the engine asks a device for: timestamp queries when the adapter has
/// them, which is what per-pass GPU timings need ([`crate::timing`]) — both
/// the queries and writing them from an encoder, which is how a pass's start
/// and end are marked — and the block textures of both families, BC for
/// desktop and ETC2 for WebGL2 and Android. Nothing is required, so a machine
/// without them runs the same frames with one branch fewer a pass.
fn optional_features(adapter: &wgpu::Adapter) -> wgpu::Features {
    adapter.features()
        & (timing_features()
            | wgpu::Features::TEXTURE_COMPRESSION_BC
            | wgpu::Features::TEXTURE_COMPRESSION_ETC2)
}

/// Whether `adapter` samples the blocks of one family, which is what
/// uploading a compressed texture unchanged needs.
fn family(adapter: &wgpu::Adapter, feature: wgpu::Features, format: crate::BlockFormat) -> bool {
    adapter.features().contains(feature)
        && adapter
            .get_texture_format_features(format.wgpu(true))
            .allowed_usages
            .contains(wgpu::TextureUsages::TEXTURE_BINDING)
}

/// The block families `adapter` samples: BC1/BC3 and ETC2 RGB/RGBA, each on
/// its own — a device with one and not the other reads the variant it can.
fn compression(adapter: &wgpu::Adapter) -> Compressed {
    Compressed {
        bc: family(
            adapter,
            wgpu::Features::TEXTURE_COMPRESSION_BC,
            crate::BlockFormat::Bc1,
        ),
        etc2: family(
            adapter,
            wgpu::Features::TEXTURE_COMPRESSION_ETC2,
            crate::BlockFormat::Etc2Rgb,
        ),
    }
}

/// The features per-pass GPU timings need, together.
pub(crate) fn timing_features() -> wgpu::Features {
    wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS
}

/// Whether `adapter` can sample a depth texture while it's attached
/// read-only (wgpu's `READ_ONLY_DEPTH_STENCIL`). Without it, wgpu counts
/// the attachment as written, and sampling it in the pass is a validation
/// error.
fn read_only_depth(adapter: &wgpu::Adapter) -> bool {
    adapter
        .get_downlevel_capabilities()
        .flags
        .contains(wgpu::DownlevelFlags::READ_ONLY_DEPTH_STENCIL)
}

impl RenderContext {
    /// Creates a render context for a window surface.
    ///
    /// `surface_target` is anything wgpu can render to — in practice an
    /// `Arc<winit::window::Window>`, which keeps the surface alive
    /// independently of the caller. `size` is the surface's initial physical
    /// size in pixels. `vsync` selects between [`wgpu::PresentMode::AutoVsync`]
    /// and [`wgpu::PresentMode::AutoNoVsync`].
    ///
    /// This is an `async` function because GPU device discovery is
    /// asynchronous; the engine blocks on it during startup.
    ///
    /// # Errors
    ///
    /// - [`Error::CreateSurface`] — the surface could not be created.
    /// - [`Error::RequestAdapter`] — no suitable GPU adapter was found.
    /// - [`Error::RequestDevice`] — the adapter rejected the device request.
    /// - [`Error::IncompatibleSurface`] — the adapter cannot present to the
    ///   surface.
    pub async fn new(
        surface_target: impl Into<wgpu::SurfaceTarget<'static>>,
        size: (u32, u32),
        vsync: bool,
    ) -> Result<Self> {
        // `WGPU_BACKEND` (e.g. `gl`) can pick the API: handy on Android
        // emulators, whose Vulkan is often incomplete.
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let surface = instance.create_surface(surface_target.into())?;

        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: Some(&surface),
                apply_limit_buckets: false,
            })
            .await?;
        info!(
            adapter = adapter.get_info().name.as_str(),
            backend = ?adapter.get_info().backend,
            "GPU adapter selected"
        );

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("automata-device"),
                required_features: optional_features(&adapter),
                required_limits: window_limits(&adapter),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                memory_hints: wgpu::MemoryHints::default(),
                trace: wgpu::Trace::Off,
            })
            .await?;

        let (width, height) = (size.0.max(1), size.1.max(1));
        let mut config = surface
            .get_default_config(&adapter, width, height)
            .ok_or(Error::IncompatibleSurface)?;
        // Prefer an RGBA surface when the platform offers one: CPU-composited
        // UIs (Oberon, Oberon Studio) upload RGBA pixels, so this skips a
        // per-frame channel swap of the whole window.
        let caps = surface.get_capabilities(&adapter);
        for format in [
            wgpu::TextureFormat::Rgba8UnormSrgb,
            wgpu::TextureFormat::Rgba8Unorm,
        ] {
            if caps.formats.contains(&format) {
                config.format = format;
                break;
            }
        }
        config.present_mode = if vsync {
            wgpu::PresentMode::AutoVsync
        } else {
            wgpu::PresentMode::AutoNoVsync
        };
        // Allow CPU-composited UIs (Oberon) to upload a finished frame to the
        // swapchain with `Queue::write_texture` in addition to normal rendering,
        // where the surface allows it (WebGL's doesn't).
        if surface
            .get_capabilities(&adapter)
            .usages
            .contains(wgpu::TextureUsages::COPY_DST)
        {
            config.usage |= wgpu::TextureUsages::COPY_DST;
        }
        surface.configure(&device, &config);
        info!(
            format = ?config.format,
            present_mode = ?config.present_mode,
            width,
            height,
            "surface configured"
        );

        Ok(Self {
            float_targets: float_targets(&adapter),
            read_only_depth: read_only_depth(&adapter),
            compression: compression(&adapter),
            format: config.format,
            instance: Some(instance),
            adapter: Some(adapter),
            surface: Some(surface),
            device,
            queue,
            config: Some(config),
            size: (width, height),
            needs_reconfigure: false,
        })
    }

    /// Creates a render context without a window surface.
    ///
    /// Used by tests and headless tooling; frames are rendered into a
    /// texture supplied by the caller via offscreen rendering.
    ///
    /// # Errors
    ///
    /// Returns an error if no suitable GPU adapter or device is available.
    pub async fn new_offscreen(size: (u32, u32)) -> Result<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::None,
                force_fallback_adapter: true, // accept software adapters (llvmpipe/lavapipe)
                compatible_surface: None,
                apply_limit_buckets: false,
            })
            .await?;
        info!(
            adapter = adapter.get_info().name.as_str(),
            backend = ?adapter.get_info().backend,
            "offscreen GPU adapter selected"
        );
        let float_targets = float_targets(&adapter);
        let read_only_depth = read_only_depth(&adapter);
        let compression = compression(&adapter);
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("automata-offscreen"),
                required_features: optional_features(&adapter),
                required_limits: wgpu::Limits::default(),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                memory_hints: wgpu::MemoryHints::default(),
                trace: wgpu::Trace::Off,
            })
            .await?;

        let (width, height) = (size.0.max(1), size.1.max(1));
        Ok(Self {
            instance: None,
            adapter: None,
            surface: None,
            device,
            queue,
            config: None,
            size: (width, height),
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            needs_reconfigure: false,
            float_targets,
            read_only_depth,
            compression,
        })
    }

    /// Whether the adapter can render into `Rgba32Float` textures (and
    /// read them back), which GPU particles need.
    #[must_use]
    pub fn supports_float_targets(&self) -> bool {
        self.float_targets
    }

    /// Whether a pass can sample the depth texture it has attached
    /// read-only, which soft particles need. False on WebGL2 and GLES,
    /// where particles are drawn hard instead.
    #[must_use]
    pub fn supports_read_only_depth(&self) -> bool {
        self.read_only_depth
    }

    /// Whether the adapter samples compressed blocks of either family (BC1/BC3
    /// or ETC2), so a texture can be uploaded as the file stores it.
    #[must_use]
    pub fn supports_texture_compression(&self) -> bool {
        self.compression.any()
    }

    /// Whether the adapter samples `format`'s blocks: what decides between a
    /// project's BC and ETC2 variants.
    #[must_use]
    pub fn supports_block_format(&self, format: crate::BlockFormat) -> bool {
        self.compression.supports(format)
    }

    /// The GPU device.
    #[must_use]
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// The GPU command queue.
    #[must_use]
    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// The surface's current size in physical pixels.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The target texture format (the surface format when windowed).
    #[must_use]
    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// Acquires the next frame's surface texture.
    ///
    /// Transient acquisition outcomes are handled internally; `Ok(None)`
    /// means this frame should be skipped (occluded/outdated surface, or
    /// the context is surfaceless).
    ///
    /// # Errors
    ///
    /// Returns [`Error::SurfaceValidation`] on a validation failure.
    pub(crate) fn acquire_frame(&mut self) -> Result<Option<wgpu::SurfaceTexture>> {
        if self.surface.is_none() {
            return Ok(None);
        }
        // A previous frame was suboptimal: reconfigure now, while no surface
        // texture is outstanding (the previous one was presented or dropped).
        if self.needs_reconfigure {
            self.needs_reconfigure = false;
            self.reconfigure();
        }
        let Some(surface) = &self.surface else {
            return Ok(None);
        };
        let texture = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) => t,
            wgpu::CurrentSurfaceTexture::Suboptimal(t) => {
                // Still presentable: use it this frame and reconfigure before
                // the next acquire. Reconfiguring here, while `t` is alive, is
                // a wgpu validation error (and panics in a destructor).
                debug!("surface suboptimal; reconfiguring next frame");
                self.needs_reconfigure = true;
                t
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(None);
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.reconfigure();
                return Ok(None);
            }
            wgpu::CurrentSurfaceTexture::Validation => return Err(Error::SurfaceValidation),
        };
        Ok(Some(texture))
    }

    /// Presents an acquired frame's surface texture. A surface the OS
    /// abandoned since the acquire (Android re-creating the activity) is
    /// dropped instead of failing, as in [`reconfigure`](Self::reconfigure).
    pub(crate) fn present(&mut self, texture: wgpu::SurfaceTexture) {
        let queue = &self.queue;
        if let ((), Some(error)) = crate::shader::catching(&self.device, || queue.present(texture))
        {
            warn!(%error, "presenting failed: the window's surface is gone; skipping frames until there's a new one");
            self.surface = None;
        }
    }

    /// Switches between [`wgpu::PresentMode::AutoVsync`] and
    /// [`wgpu::PresentMode::AutoNoVsync`]; applied at the next acquire (no
    /// surface texture may be outstanding while reconfiguring).
    pub(crate) fn set_vsync(&mut self, vsync: bool) {
        if let Some(config) = &mut self.config {
            let mode = if vsync {
                wgpu::PresentMode::AutoVsync
            } else {
                wgpu::PresentMode::AutoNoVsync
            };
            if config.present_mode != mode {
                config.present_mode = mode;
                self.needs_reconfigure = true;
            }
        }
    }

    /// Whether presenting waits for the display (always true offscreen).
    pub(crate) fn vsync(&self) -> bool {
        self.config
            .as_ref()
            .is_none_or(|c| c.present_mode != wgpu::PresentMode::AutoNoVsync)
    }

    /// Reconfigures the surface (helper for acquire/resize paths).
    ///
    /// A surface the OS has destroyed (Android, when the activity goes
    /// away) can't be configured; wgpu treats trying as a fatal error. Such
    /// a surface is dropped instead, and frames are skipped until the
    /// window gives a new one ([`resume`](Self::resume)).
    fn reconfigure(&mut self) {
        let (Some(surface), Some(config)) = (&self.surface, &self.config) else {
            return;
        };
        if self.surface_usable(surface) {
            // It can still go between the check and the configure (Android
            // abandons it as the activity is re-created): catch that too.
            let device = &self.device;
            if let ((), Some(error)) =
                crate::shader::catching(device, || surface.configure(device, config))
            {
                warn!(%error, "the window's surface is gone: skipping frames until there's a new one");
                self.surface = None;
            }
        } else {
            warn!("the window's surface is gone: skipping frames until there's a new one");
            self.surface = None;
        }
    }

    /// Whether `surface` can still be configured: a destroyed one reports
    /// no support and no formats.
    fn surface_usable(&self, surface: &wgpu::Surface<'_>) -> bool {
        self.adapter.as_ref().is_none_or(|adapter| {
            adapter.is_surface_supported(surface)
                && !surface.get_capabilities(adapter).formats.is_empty()
        })
    }

    /// Drops the window surface, as when the app goes to the background
    /// and the OS takes the window away. Frames are skipped until
    /// [`resume`](Self::resume); the device and every GPU resource stay.
    pub fn suspend(&mut self) {
        if self.surface.take().is_some() {
            info!("surface released");
        }
    }

    /// Whether there's a surface to present to.
    #[must_use]
    pub fn has_surface(&self) -> bool {
        self.surface.is_some()
    }

    /// Makes a new surface for a window that came back (or a new window),
    /// with the same device, format and present mode.
    ///
    /// # Errors
    ///
    /// [`Error::CreateSurface`] when the surface can't be made, and
    /// [`Error::IncompatibleSurface`] for an offscreen context.
    pub fn resume(
        &mut self,
        surface_target: impl Into<wgpu::SurfaceTarget<'static>>,
        size: (u32, u32),
    ) -> Result<()> {
        let (Some(instance), Some(config)) = (&self.instance, &mut self.config) else {
            return Err(Error::IncompatibleSurface);
        };
        let surface = instance.create_surface(surface_target.into())?;
        let (width, height) = (size.0.max(1), size.1.max(1));
        config.width = width;
        config.height = height;
        let config = config.clone();
        if !self.surface_usable(&surface) {
            warn!("the window's new surface can't be drawn to yet: skipping frames");
            return Ok(());
        }
        let device = &self.device;
        if let ((), Some(error)) =
            crate::shader::catching(device, || surface.configure(device, &config))
        {
            warn!(%error, "the window's new surface can't be drawn to yet: skipping frames");
            return Ok(());
        }
        self.config = Some(config);
        self.surface = Some(surface);
        self.size = (width, height);
        self.needs_reconfigure = false;
        info!(width, height, "surface recreated");
        Ok(())
    }

    /// Resizes the surface to match the window.
    ///
    /// Zero-sized windows (e.g. minimized) are ignored: a swapchain cannot
    /// have zero extent, and frames are skipped while minimized anyway.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 || (width, height) == self.size {
            return;
        }
        self.size = (width, height);
        if let Some(config) = &mut self.config {
            config.width = width;
            config.height = height;
        }
        self.reconfigure();
        debug!(width, height, "surface resized");
    }

    /// Acquires the next frame, clears it to `color`, and presents it.
    ///
    /// # Errors
    ///
    /// Returns [`Error::SurfaceValidation`] if frame acquisition raised a
    /// validation error. Transient outcomes (timeout, occlusion, outdated or
    /// lost surfaces) are handled internally and never reported.
    pub fn render_clear(&mut self, color: wgpu::Color) -> Result<()> {
        let Some(frame) = self.acquire_frame()? else {
            return Ok(());
        };

        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("automata-clear"),
            });
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("automata-clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..wgpu::RenderPassDescriptor::default()
            });
        }
        self.queue.submit([encoder.finish()]);
        self.queue.present(frame);
        Ok(())
    }
}

/// What GPU the renderer would use, for diagnostics (`oberon doctor`):
/// the adapter's name, backend and whether it's a software rasterizer.
/// A real GPU is preferred; software adapters (llvmpipe, lavapipe, WARP)
/// are reported too.
///
/// # Errors
///
/// When no adapter at all is available.
pub async fn probe_gpu() -> std::result::Result<GpuSummary, String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let options = |fallback: bool| wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: fallback,
        compatible_surface: None,
        apply_limit_buckets: false,
    };
    let adapter = match instance.request_adapter(&options(false)).await {
        Ok(adapter) => adapter,
        Err(_) => instance
            .request_adapter(&options(true))
            .await
            .map_err(|e| e.to_string())?,
    };
    let info = adapter.get_info();
    Ok(GpuSummary {
        name: info.name,
        backend: format!("{:?}", info.backend),
        software: info.device_type == wgpu::DeviceType::Cpu,
    })
}

/// See [`probe_gpu`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuSummary {
    /// The adapter's name (`NVIDIA GeForce RTX 3060`, `llvmpipe …`).
    pub name: String,
    /// The graphics API in use ("Vulkan", "Dx12", "Metal", "Gl").
    pub backend: String,
    /// Whether it renders on the CPU (slow, but works).
    pub software: bool,
}

/// The device limits a windowed renderer asks for: wgpu's defaults when
/// the adapter has them, else everything the adapter offers (phones and
/// OpenGL ES fall short of the defaults somewhere).
fn window_limits(adapter: &wgpu::Adapter) -> wgpu::Limits {
    let supported = adapter.limits();
    if wgpu::Limits::default().check_limits(&supported) {
        wgpu::Limits::default()
    } else {
        warn!("GPU below wgpu's default limits; using what it supports");
        supported
    }
}

#[cfg(test)]
mod tests {
    use super::optional_features;

    /// Device creation works wherever a GPU or software adapter (e.g.
    /// llvmpipe on CI) exists; the test skips gracefully otherwise, since
    /// sandboxes and some CI machines have no graphics driver at all.
    #[test]
    fn device_creation_where_supported() {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let options = wgpu::RequestAdapterOptions::<'_, '_> {
            power_preference: wgpu::PowerPreference::None,
            force_fallback_adapter: true, // accept software adapters too
            compatible_surface: None,
            apply_limit_buckets: false,
        };
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&options)) else {
            eprintln!("no GPU adapter available; skipping device test");
            return;
        };

        let result = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("automata-test"),
            required_features: optional_features(&adapter),
            required_limits: wgpu::Limits::default(),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::default(),
            trace: wgpu::Trace::Off,
        }));

        let (_device, _queue) = result.expect("device creation failed on an available adapter");
        eprintln!("created device on adapter: {}", adapter.get_info().name);
    }
}
