use std::mem;
use std::sync::Arc;

use winit::window::Window;

use crate::scene::{DrawQuad, GlassQuad, Scene, ScenePass};
use crate::text::GlyphAtlas;

const OFFSCREEN_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct GlobalsUniform {
    viewport: [f32; 2],
    srgb_output: f32,
    _pad: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct BlurUniform {
    texel_size: [f32; 2],
    offset: f32,
    srgb_encode: f32,
}

const INSTANCE_ATTRS: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
    0 => Float32x4,
    1 => Float32x4,
    2 => Float32x4,
    3 => Float32x4,
    4 => Float32x4,
    5 => Float32x4,
];

fn instance_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: mem::size_of::<DrawQuad>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &INSTANCE_ATTRS,
    }
}

const GLASS_ATTRS: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![
    0 => Float32x4,
    1 => Float32x4,
    2 => Float32x4,
    3 => Float32x4,
    4 => Float32x4,
    5 => Float32x4,
    6 => Float32x4,
];

fn glass_instance_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: mem::size_of::<GlassQuad>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &GLASS_ATTRS,
    }
}

struct OffscreenTarget {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    width: u32,
    height: u32,
}

impl OffscreenTarget {
    fn new(device: &wgpu::Device, label: &str, width: u32, height: u32) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: OFFSCREEN_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            texture,
            view,
            width: w,
            height: h,
        }
    }
}

/// Cached Dual Kawase multi-pass backdrop blur pyramid + linear offscreen scene targets.
struct GlassTargets {
    scene: OffscreenTarget,
    sharp_snapshot: OffscreenTarget,
    half: OffscreenTarget,
    quarter: OffscreenTarget,
    eighth: OffscreenTarget,
}

impl GlassTargets {
    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        Self {
            scene: OffscreenTarget::new(device, "offscreen scene", w, h),
            sharp_snapshot: OffscreenTarget::new(device, "sharp backdrop snapshot", w, h),
            half: OffscreenTarget::new(device, "kawase 1/2", (w / 2).max(1), (h / 2).max(1)),
            quarter: OffscreenTarget::new(device, "kawase 1/4", (w / 4).max(1), (h / 4).max(1)),
            eighth: OffscreenTarget::new(device, "kawase 1/8", (w / 8).max(1), (h / 8).max(1)),
        }
    }
}

pub struct GpuContext {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    size: winit::dpi::PhysicalSize<u32>,
    is_srgb: bool,

    // Standard UI pipeline (surface target & linear offscreen target).
    pipeline_surface: wgpu::RenderPipeline,
    pipeline_offscreen: wgpu::RenderPipeline,
    ui_bind_group_layout: wgpu::BindGroupLayout,
    ui_bind_group: wgpu::BindGroup,

    // Dual Kawase Blur & Blit pipelines.
    blur_bind_group_layout: wgpu::BindGroupLayout,
    downsample_pipeline: wgpu::RenderPipeline,
    upsample_pipeline: wgpu::RenderPipeline,
    blit_pipeline: wgpu::RenderPipeline,
    linear_sampler: wgpu::Sampler,

    // Physical Liquid Glass / Fluent Acrylic composite pipeline.
    glass_bind_group_layout: wgpu::BindGroupLayout,
    glass_pipeline: wgpu::RenderPipeline,

    globals_buffer: wgpu::Buffer,
    globals_offscreen_buffer: wgpu::Buffer,
    atlas_texture: wgpu::Texture,
    atlas_sampler: wgpu::Sampler,
    atlas_version: u64,
    atlas_size: (u32, u32),

    instance_buffer: wgpu::Buffer,
    instance_capacity: usize,

    glass_buffer: wgpu::Buffer,
    glass_capacity: usize,

    // Lazily allocated only when a frame actually contains glass panels.
    glass_targets: Option<GlassTargets>,
}

/// Prefer the desktop-compositor integrated GPU (LowPower) for 2D UI apps so Windows
/// hybrid/Optimus systems do not sleep a discrete GPU into D3cold on idle and drop
/// the swapchain. Fall back to HighPerformance, then optionally software rasterizer.
async fn request_best_adapter(
    instance: &wgpu::Instance,
    surface: &wgpu::Surface<'static>,
    allow_software: bool,
) -> Option<wgpu::Adapter> {
    if let Some(a) = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: Some(surface),
            force_fallback_adapter: false,
        })
        .await
    {
        return Some(a);
    }
    if let Some(a) = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(surface),
            force_fallback_adapter: false,
        })
        .await
    {
        return Some(a);
    }
    if allow_software {
        return instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: Some(surface),
                force_fallback_adapter: true,
            })
            .await;
    }
    None
}

impl GpuContext {
    pub async fn new(window: Arc<Window>, atlas: &GlyphAtlas) -> Self {
        Self::new_with_options(window, atlas, false).await
    }

    pub async fn new_with_options(
        window: Arc<Window>,
        atlas: &GlyphAtlas,
        transparent: bool,
    ) -> Self {
        let size = window.inner_size();

        // On Windows, prefer native Direct3D 12 (DXGI) over Vulkan so 2D UI apps avoid
        // third-party Vulkan implicit hook layers (e.g. OBS/overlay hooks) and Intel/
        // virtual-display Vulkan WSI black-screen glitches after lock or monitor sleep.
        // Still respect WGPU_BACKEND if explicitly set, and fall back to Backends::PRIMARY.
        let env_backends = wgpu::util::backend_bits_from_env();
        let preferred_backends = env_backends.unwrap_or_else(|| {
            #[cfg(target_os = "windows")]
            {
                wgpu::Backends::DX12
            }
            #[cfg(not(target_os = "windows"))]
            {
                wgpu::Backends::PRIMARY
            }
        });

        let (surface, adapter) = {
            let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
                backends: preferred_backends,
                ..Default::default()
            });
            let can_fallback_to_primary =
                env_backends.is_none() && preferred_backends != wgpu::Backends::PRIMARY;
            let mut chosen: Option<(wgpu::Surface<'static>, wgpu::Adapter)> = None;
            if let Ok(surface) = instance.create_surface(window.clone()) {
                if let Some(adapter) =
                    request_best_adapter(&instance, &surface, !can_fallback_to_primary).await
                {
                    chosen = Some((surface, adapter));
                }
            }
            if let Some(pair) = chosen {
                pair
            } else {
                let fallback_instance = wgpu::Instance::default();
                let fallback_surface = fallback_instance
                    .create_surface(window)
                    .expect("failed to create surface");
                let fallback_adapter =
                    request_best_adapter(&fallback_instance, &fallback_surface, true)
                        .await
                        .expect("failed to find GPU or software fallback adapter");
                (fallback_surface, fallback_adapter)
            }
        };

        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("wanxiang device"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::default(),
                },
                None,
            )
            .await
            .expect("failed to create device");

        let surface_caps = surface.get_capabilities(&adapter);
        let surface_format = surface_caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(surface_caps.formats[0]);
        let is_srgb = surface_format.is_srgb();

        let alpha_mode = if transparent {
            [
                wgpu::CompositeAlphaMode::PreMultiplied,
                wgpu::CompositeAlphaMode::PostMultiplied,
                wgpu::CompositeAlphaMode::Inherit,
            ]
            .into_iter()
            .find(|m| surface_caps.alpha_modes.contains(m))
            .unwrap_or(surface_caps.alpha_modes[0])
        } else {
            surface_caps.alpha_modes[0]
        };

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: surface_format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        let globals_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ui globals uniform"),
            size: mem::size_of::<GlobalsUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals_offscreen_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ui offscreen globals uniform"),
            size: mem::size_of::<GlobalsUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let atlas_sampler = create_linear_sampler(&device, "glyph atlas sampler");
        let linear_sampler = create_linear_sampler(&device, "backdrop linear sampler");

        let (atlas_texture, atlas_view) = create_atlas_texture(&device, atlas.width(), atlas.height());

        let ui_bind_group_layout = create_ui_bind_group_layout(&device);
        let ui_bind_group = create_ui_bind_group(
            &device,
            &ui_bind_group_layout,
            &globals_buffer,
            &atlas_view,
            &atlas_sampler,
        );

        let ui_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ui unified shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/ui.wgsl").into()),
        });
        let pipeline_surface =
            create_ui_pipeline(&device, &ui_bind_group_layout, &ui_shader, config.format);
        let pipeline_offscreen =
            create_ui_pipeline(&device, &ui_bind_group_layout, &ui_shader, OFFSCREEN_FORMAT);

        // Dual Kawase Blur & Blit pipelines
        let blur_bind_group_layout = create_blur_bind_group_layout(&device);
        let blur_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("dual kawase blur shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/blur.wgsl").into()),
        });
        let downsample_pipeline = create_fullscreen_pipeline(
            &device,
            &blur_bind_group_layout,
            &blur_shader,
            "fs_downsample",
            OFFSCREEN_FORMAT,
        );
        let upsample_pipeline = create_fullscreen_pipeline(
            &device,
            &blur_bind_group_layout,
            &blur_shader,
            "fs_upsample",
            OFFSCREEN_FORMAT,
        );
        let blit_pipeline = create_fullscreen_pipeline(
            &device,
            &blur_bind_group_layout,
            &blur_shader,
            "fs_blit",
            config.format,
        );

        // Liquid Glass / Fluent Acrylic composite pipeline
        let glass_bind_group_layout = create_glass_bind_group_layout(&device);
        let glass_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("liquid glass shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/glass.wgsl").into()),
        });
        let glass_pipeline = create_glass_pipeline(
            &device,
            &glass_bind_group_layout,
            &glass_shader,
            OFFSCREEN_FORMAT,
        );

        let initial_capacity = 512;
        let instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ui instance buffer"),
            size: (initial_capacity * mem::size_of::<DrawQuad>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let glass_capacity = 32;
        let glass_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("glass instance buffer"),
            size: (glass_capacity * mem::size_of::<GlassQuad>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            surface,
            device,
            queue,
            config,
            size,
            is_srgb,
            pipeline_surface,
            pipeline_offscreen,
            ui_bind_group_layout,
            ui_bind_group,
            blur_bind_group_layout,
            downsample_pipeline,
            upsample_pipeline,
            blit_pipeline,
            linear_sampler,
            glass_bind_group_layout,
            glass_pipeline,
            globals_buffer,
            globals_offscreen_buffer,
            atlas_texture,
            atlas_sampler,
            atlas_version: 0,
            atlas_size: (atlas.width(), atlas.height()),
            instance_buffer,
            instance_capacity: initial_capacity,
            glass_buffer,
            glass_capacity,
            glass_targets: None,
        }
    }

    pub fn size(&self) -> winit::dpi::PhysicalSize<u32> {
        self.size
    }

    pub fn resize(&mut self, new_size: winit::dpi::PhysicalSize<u32>) {
        if new_size.width > 0 && new_size.height > 0 {
            self.size = new_size;
            self.config.width = new_size.width;
            self.config.height = new_size.height;
            self.surface.configure(&self.device, &self.config);
            // Rebuild offscreen blur targets lazily on next glass frame.
            self.glass_targets = None;
        }
    }

    /// Re-configure the DXGI/Vulkan/Metal swapchain at the current non-zero size
    /// (e.g. after monitor sleep, lock screen, virtual display switch, or DWM discard).
    pub fn reconfigure(&mut self) {
        if self.size.width > 0 && self.size.height > 0 {
            self.surface.configure(&self.device, &self.config);
            self.glass_targets = None;
        }
    }

    fn sync_atlas(&mut self, atlas: &mut GlyphAtlas) {
        let dims = (atlas.width(), atlas.height());
        let needs_recreate = dims != self.atlas_size || atlas.version() != self.atlas_version;

        if needs_recreate {
            if dims != self.atlas_size {
                let (tex, view) = create_atlas_texture(&self.device, dims.0, dims.1);
                self.ui_bind_group = create_ui_bind_group(
                    &self.device,
                    &self.ui_bind_group_layout,
                    &self.globals_buffer,
                    &view,
                    &self.atlas_sampler,
                );
                self.atlas_texture = tex;
                self.atlas_size = dims;
            }
            self.atlas_version = atlas.version();
        }

        if atlas.is_dirty() || needs_recreate {
            self.queue.write_texture(
                wgpu::ImageCopyTexture {
                    texture: &self.atlas_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                atlas.pixels(),
                wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(atlas.width() * 4),
                    rows_per_image: Some(atlas.height()),
                },
                wgpu::Extent3d {
                    width: atlas.width(),
                    height: atlas.height(),
                    depth_or_array_layers: 1,
                },
            );
            atlas.clear_dirty();
        }
    }

    fn run_blur_step(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::RenderPipeline,
        src: &OffscreenTarget,
        dst_view: &wgpu::TextureView,
        offset: f32,
        srgb_encode: bool,
    ) {
        let uniform = BlurUniform {
            texel_size: [1.0 / src.width as f32, 1.0 / src.height as f32],
            offset,
            srgb_encode: if srgb_encode { 1.0 } else { 0.0 },
        };
        let ubuf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("blur step uniform"),
            size: mem::size_of::<BlurUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(&ubuf, 0, bytemuck::bytes_of(&uniform));

        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("blur step bind group"),
            layout: &self.blur_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&src.view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                },
            ],
        });

        let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blur/blit pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dst_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            occlusion_query_set: None,
            timestamp_writes: None,
        });
        rp.set_pipeline(pipeline);
        rp.set_bind_group(0, &bg, &[]);
        rp.draw(0..3, 0..1);
    }

    pub fn render(
        &mut self,
        scene: &Scene,
        atlas: &mut GlyphAtlas,
    ) -> Result<(), wgpu::SurfaceError> {
        if self.size.width == 0 || self.size.height == 0 {
            return Ok(());
        }

        self.sync_atlas(atlas);

        let use_glass_pipeline = !scene.glass_quads.is_empty();

        // Always render in linear when targeting Rgba16Float offscreen, or match swapchain sRGB.
        let globals_surface = GlobalsUniform {
            viewport: [self.size.width as f32, self.size.height as f32],
            srgb_output: if use_glass_pipeline || self.is_srgb {
                1.0
            } else {
                0.0
            },
            _pad: 0.0,
        };
        self.queue.write_buffer(
            &self.globals_buffer,
            0,
            bytemuck::bytes_of(&globals_surface),
        );

        let globals_offscreen = GlobalsUniform {
            viewport: [self.size.width as f32, self.size.height as f32],
            srgb_output: 1.0,
            _pad: 0.0,
        };
        self.queue.write_buffer(
            &self.globals_offscreen_buffer,
            0,
            bytemuck::bytes_of(&globals_offscreen),
        );

        if scene.quads.len() > self.instance_capacity {
            self.instance_capacity = scene.quads.len().next_power_of_two();
            self.instance_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ui instance buffer"),
                size: (self.instance_capacity * mem::size_of::<DrawQuad>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if !scene.quads.is_empty() {
            self.queue.write_buffer(
                &self.instance_buffer,
                0,
                bytemuck::cast_slice(&scene.quads),
            );
        }

        if scene.glass_quads.len() > self.glass_capacity {
            self.glass_capacity = scene.glass_quads.len().next_power_of_two();
            self.glass_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("glass instance buffer"),
                size: (self.glass_capacity * mem::size_of::<GlassQuad>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if !scene.glass_quads.is_empty() {
            self.queue.write_buffer(
                &self.glass_buffer,
                0,
                bytemuck::cast_slice(&scene.glass_quads),
            );
        }

        // Acquire the swapchain texture with synchronous 1-shot recovery on
        // suboptimal/lost/outdated surfaces (prevents presenting an unrendered black
        // swapchain after Windows screen lock, display sleep, minimize, or DWM reset).
        let output = match self.surface.get_current_texture() {
            Ok(tex) if !tex.suboptimal => tex,
            Ok(tex) => {
                drop(tex);
                self.reconfigure();
                self.surface.get_current_texture()?
            }
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.reconfigure();
                self.surface.get_current_texture()?
            }
            Err(err) => return Err(err),
        };
        let surface_view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("ui render encoder"),
            });

        let c = scene.clear_color;
        let to_linear = |ch: f32| -> f64 {
            let v = if ch <= 0.04045 {
                ch / 12.92
            } else {
                ((ch + 0.055) / 1.055).powf(2.4)
            };
            v as f64
        };
        let clear_color = if use_glass_pipeline || self.is_srgb {
            wgpu::Color {
                r: to_linear(c.r),
                g: to_linear(c.g),
                b: to_linear(c.b),
                a: c.a as f64,
            }
        } else {
            wgpu::Color {
                r: c.r as f64,
                g: c.g as f64,
                b: c.b as f64,
                a: c.a as f64,
            }
        };

        // Fast single-pass path when no backdrop-blurred glass panels are visible.
        if !use_glass_pipeline {
            {
                let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("ui direct render pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &surface_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(clear_color),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    occlusion_query_set: None,
                    timestamp_writes: None,
                });

                render_pass.set_pipeline(&self.pipeline_surface);
                render_pass.set_bind_group(0, &self.ui_bind_group, &[]);
                if !scene.quads.is_empty() {
                    render_pass.set_vertex_buffer(0, self.instance_buffer.slice(..));
                    render_pass.draw(0..6, 0..scene.quads.len() as u32);
                }
            }

            self.queue.submit(Some(encoder.finish()));
            output.present();
            return Ok(());
        }

        // Multi-pass Dual Kawase Backdrop Blur + Physical Liquid Glass path.
        if self.glass_targets.is_none() {
            self.glass_targets = Some(GlassTargets::new(
                &self.device,
                self.size.width,
                self.size.height,
            ));
        }
        let targets = self.glass_targets.as_ref().unwrap();

        let mut cleared = false;

        for &pass in &scene.passes {
            match pass {
                ScenePass::Quads { start, end } => {
                    if start >= end {
                        continue;
                    }
                    let load = if !cleared {
                        cleared = true;
                        wgpu::LoadOp::Clear(clear_color)
                    } else {
                        wgpu::LoadOp::Load
                    };
                    let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("ui offscreen quad batch"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &targets.scene.view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        occlusion_query_set: None,
                        timestamp_writes: None,
                    });
                    rp.set_pipeline(&self.pipeline_offscreen);
                    rp.set_bind_group(0, &self.ui_bind_group, &[]);
                    rp.set_vertex_buffer(0, self.instance_buffer.slice(..));
                    rp.draw(0..6, start as u32..end as u32);
                }
                ScenePass::Glass { start, end } => {
                    if start >= end {
                        continue;
                    }
                    // Ensure scene target is cleared even if glass is the first primitive.
                    if !cleared {
                        cleared = true;
                        let _rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("ui offscreen clear"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &targets.scene.view,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Clear(clear_color),
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: None,
                            occlusion_query_set: None,
                            timestamp_writes: None,
                        });
                    }

                    // 1. Snapshot current sharp offscreen scene (cannot sample + render to same texture).
                    encoder.copy_texture_to_texture(
                        wgpu::ImageCopyTexture {
                            texture: &targets.scene.texture,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        wgpu::ImageCopyTexture {
                            texture: &targets.sharp_snapshot.texture,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        wgpu::Extent3d {
                            width: targets.scene.width,
                            height: targets.scene.height,
                            depth_or_array_layers: 1,
                        },
                    );

                    // 2. Dual Kawase pyramid: downsample 1 -> 1/2 -> 1/4 -> 1/8, upsample -> 1/4 -> 1/2.
                    self.run_blur_step(
                        &mut encoder,
                        &self.downsample_pipeline,
                        &targets.sharp_snapshot,
                        &targets.half.view,
                        1.5,
                        false,
                    );
                    self.run_blur_step(
                        &mut encoder,
                        &self.downsample_pipeline,
                        &targets.half,
                        &targets.quarter.view,
                        2.0,
                        false,
                    );
                    self.run_blur_step(
                        &mut encoder,
                        &self.downsample_pipeline,
                        &targets.quarter,
                        &targets.eighth.view,
                        2.5,
                        false,
                    );
                    self.run_blur_step(
                        &mut encoder,
                        &self.upsample_pipeline,
                        &targets.eighth,
                        &targets.quarter.view,
                        2.0,
                        false,
                    );
                    self.run_blur_step(
                        &mut encoder,
                        &self.upsample_pipeline,
                        &targets.quarter,
                        &targets.half.view,
                        1.5,
                        false,
                    );

                    // 3. Composite glass quad(s) onto offscreen scene sampling sharp_snapshot + half-res blur.
                    let glass_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("glass composite bind group"),
                        layout: &self.glass_bind_group_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: self.globals_offscreen_buffer.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(
                                    &targets.sharp_snapshot.view,
                                ),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: wgpu::BindingResource::TextureView(&targets.half.view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 3,
                                resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                            },
                        ],
                    });

                    let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("liquid glass composite pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &targets.scene.view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        occlusion_query_set: None,
                        timestamp_writes: None,
                    });
                    rp.set_pipeline(&self.glass_pipeline);
                    rp.set_bind_group(0, &glass_bg, &[]);
                    rp.set_vertex_buffer(0, self.glass_buffer.slice(..));
                    rp.draw(0..6, start as u32..end as u32);
                }
            }
        }

        // Final blit linear offscreen scene onto swapchain surface.
        self.run_blur_step(
            &mut encoder,
            &self.blit_pipeline,
            &targets.scene,
            &surface_view,
            0.0,
            !self.is_srgb,
        );

        self.queue.submit(Some(encoder.finish()));
        output.present();
        Ok(())
    }
}

fn create_linear_sampler(device: &wgpu::Device, label: &str) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some(label),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::FilterMode::Nearest,
        ..Default::default()
    })
}

fn create_atlas_texture(
    device: &wgpu::Device,
    width: u32,
    height: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("glyph atlas texture"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

fn create_ui_bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("ui bind group layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    multisampled: false,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    })
}

fn create_ui_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    globals_buffer: &wgpu::Buffer,
    atlas_view: &wgpu::TextureView,
    atlas_sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ui bind group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: globals_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(atlas_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(atlas_sampler),
            },
        ],
    })
}

fn create_ui_pipeline(
    device: &wgpu::Device,
    bgl: &wgpu::BindGroupLayout,
    shader: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("ui pipeline layout"),
        bind_group_layouts: &[bgl],
        push_constant_ranges: &[],
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("ui unified pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: "vs_main",
            buffers: &[instance_layout()],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: "fs_main",
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
    })
}

fn create_blur_bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("blur bind group layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    multisampled: false,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    })
}

fn create_fullscreen_pipeline(
    device: &wgpu::Device,
    bgl: &wgpu::BindGroupLayout,
    shader: &wgpu::ShaderModule,
    fs_entry: &str,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("fullscreen pipeline layout"),
        bind_group_layouts: &[bgl],
        push_constant_ranges: &[],
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(fs_entry),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: "vs_fullscreen",
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: fs_entry,
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
    })
}

fn create_glass_bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("glass bind group layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    multisampled: false,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    multisampled: false,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    })
}

fn create_glass_pipeline(
    device: &wgpu::Device,
    bgl: &wgpu::BindGroupLayout,
    shader: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("glass pipeline layout"),
        bind_group_layouts: &[bgl],
        push_constant_ranges: &[],
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("liquid glass pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: "vs_main",
            buffers: &[glass_instance_layout()],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: "fs_main",
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
    })
}

/// Render a [`Scene`] completely headlessly on the local GPU (supporting both the
/// single-pass SDF UI pipeline and the multi-pass Dual Kawase + Liquid Glass pipeline)
/// and return straight-alpha `RGBA8` pixels (`width * height * 4`).
pub fn render_scene_to_rgba(
    scene: &Scene,
    atlas: &GlyphAtlas,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, String> {
    let w = width.max(1);
    let h = height.max(1);
    let instance = wgpu::Instance::default();
    let adapter = match pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
    })) {
        Some(a) => a,
        None => pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: true,
        }))
        .ok_or_else(|| "no GPU or fallback adapter available".to_string())?,
    };

    let (device, queue) = pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            label: Some("wanxiang headless render device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
        },
        None,
    ))
    .map_err(|e| format!("failed to create headless device: {e}"))?;

    let target_format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let output_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("headless render target"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: target_format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let output_view = output_tex.create_view(&wgpu::TextureViewDescriptor::default());

    let use_glass = !scene.glass_quads.is_empty();

    let globals = GlobalsUniform {
        viewport: [w as f32, h as f32],
        srgb_output: 1.0,
        _pad: 0.0,
    };
    let globals_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("headless globals"),
        size: mem::size_of::<GlobalsUniform>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&globals_buf, 0, bytemuck::bytes_of(&globals));

    let (atlas_tex, atlas_view) = create_atlas_texture(&device, atlas.width(), atlas.height());
    queue.write_texture(
        wgpu::ImageCopyTexture {
            texture: &atlas_tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        atlas.pixels(),
        wgpu::ImageDataLayout {
            offset: 0,
            bytes_per_row: Some(atlas.width() * 4),
            rows_per_image: Some(atlas.height()),
        },
        wgpu::Extent3d {
            width: atlas.width(),
            height: atlas.height(),
            depth_or_array_layers: 1,
        },
    );

    let sampler = create_linear_sampler(&device, "headless sampler");
    let ui_bgl = create_ui_bind_group_layout(&device);
    let ui_bg = create_ui_bind_group(&device, &ui_bgl, &globals_buf, &atlas_view, &sampler);
    let ui_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("headless ui shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("shaders/ui.wgsl").into()),
    });

    let quad_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("headless quads"),
        size: (scene.quads.len().max(1) * mem::size_of::<DrawQuad>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    if !scene.quads.is_empty() {
        queue.write_buffer(&quad_buf, 0, bytemuck::cast_slice(&scene.quads));
    }

    let c = scene.clear_color;
    let to_linear = |ch: f32| -> f64 {
        let v = if ch <= 0.04045 {
            ch / 12.92
        } else {
            ((ch + 0.055) / 1.055).powf(2.4)
        };
        v as f64
    };
    let clear_color = wgpu::Color {
        r: to_linear(c.r) * (c.a as f64),
        g: to_linear(c.g) * (c.a as f64),
        b: to_linear(c.b) * (c.a as f64),
        a: c.a as f64,
    };

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("headless render encoder"),
    });

    if !use_glass {
        let ui_pipe = create_ui_pipeline(&device, &ui_bgl, &ui_shader, target_format);
        let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("headless ui pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &output_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear_color),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            occlusion_query_set: None,
            timestamp_writes: None,
        });
        rp.set_pipeline(&ui_pipe);
        rp.set_bind_group(0, &ui_bg, &[]);
        if !scene.quads.is_empty() {
            rp.set_vertex_buffer(0, quad_buf.slice(..));
            rp.draw(0..6, 0..scene.quads.len() as u32);
        }
    } else {
        let ui_offscreen = create_ui_pipeline(&device, &ui_bgl, &ui_shader, OFFSCREEN_FORMAT);
        let blur_bgl = create_blur_bind_group_layout(&device);
        let blur_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("headless blur shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/blur.wgsl").into()),
        });
        let ds_pipe = create_fullscreen_pipeline(
            &device,
            &blur_bgl,
            &blur_shader,
            "fs_downsample",
            OFFSCREEN_FORMAT,
        );
        let us_pipe = create_fullscreen_pipeline(
            &device,
            &blur_bgl,
            &blur_shader,
            "fs_upsample",
            OFFSCREEN_FORMAT,
        );
        let blit_pipe = create_fullscreen_pipeline(
            &device,
            &blur_bgl,
            &blur_shader,
            "fs_blit",
            target_format,
        );
        let glass_bgl = create_glass_bind_group_layout(&device);
        let glass_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("headless glass shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/glass.wgsl").into()),
        });
        let glass_pipe = create_glass_pipeline(&device, &glass_bgl, &glass_shader, OFFSCREEN_FORMAT);
        let glass_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("headless glass quads"),
            size: (scene.glass_quads.len().max(1) * mem::size_of::<GlassQuad>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&glass_buf, 0, bytemuck::cast_slice(&scene.glass_quads));

        let targets = GlassTargets::new(&device, w, h);
        let run_step = |encoder: &mut wgpu::CommandEncoder,
                        pipe: &wgpu::RenderPipeline,
                        src: &OffscreenTarget,
                        dst: &wgpu::TextureView,
                        offset: f32| {
            let uniform = BlurUniform {
                texel_size: [1.0 / src.width as f32, 1.0 / src.height as f32],
                offset,
                srgb_encode: 0.0,
            };
            let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("headless blur uniform"),
                size: mem::size_of::<BlurUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&ubuf, 0, bytemuck::bytes_of(&uniform));
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("headless blur bg"),
                layout: &blur_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: ubuf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&src.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                ],
            });
            let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("headless blur pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: dst,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            rp.set_pipeline(pipe);
            rp.set_bind_group(0, &bg, &[]);
            rp.draw(0..3, 0..1);
        };

        let mut cleared = false;
        for &pass in &scene.passes {
            match pass {
                ScenePass::Quads { start, end } if start < end => {
                    let load = if !cleared {
                        cleared = true;
                        wgpu::LoadOp::Clear(clear_color)
                    } else {
                        wgpu::LoadOp::Load
                    };
                    let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("headless offscreen quads"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &targets.scene.view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        occlusion_query_set: None,
                        timestamp_writes: None,
                    });
                    rp.set_pipeline(&ui_offscreen);
                    rp.set_bind_group(0, &ui_bg, &[]);
                    rp.set_vertex_buffer(0, quad_buf.slice(..));
                    rp.draw(0..6, start as u32..end as u32);
                }
                ScenePass::Glass { start, end } if start < end => {
                    if !cleared {
                        cleared = true;
                        let _rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("headless offscreen clear"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &targets.scene.view,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Clear(clear_color),
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: None,
                            occlusion_query_set: None,
                            timestamp_writes: None,
                        });
                    }
                    encoder.copy_texture_to_texture(
                        wgpu::ImageCopyTexture {
                            texture: &targets.scene.texture,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        wgpu::ImageCopyTexture {
                            texture: &targets.sharp_snapshot.texture,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        wgpu::Extent3d {
                            width: targets.scene.width,
                            height: targets.scene.height,
                            depth_or_array_layers: 1,
                        },
                    );
                    run_step(&mut encoder, &ds_pipe, &targets.sharp_snapshot, &targets.half.view, 1.5);
                    run_step(&mut encoder, &ds_pipe, &targets.half, &targets.quarter.view, 1.5);
                    run_step(&mut encoder, &ds_pipe, &targets.quarter, &targets.eighth.view, 1.5);
                    run_step(&mut encoder, &us_pipe, &targets.eighth, &targets.quarter.view, 1.5);
                    run_step(&mut encoder, &us_pipe, &targets.quarter, &targets.half.view, 1.5);

                    let glass_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("headless glass bg"),
                        layout: &glass_bgl,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: globals_buf.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(
                                    &targets.sharp_snapshot.view,
                                ),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: wgpu::BindingResource::TextureView(&targets.half.view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 3,
                                resource: wgpu::BindingResource::Sampler(&sampler),
                            },
                        ],
                    });
                    let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("headless glass pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &targets.scene.view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        occlusion_query_set: None,
                        timestamp_writes: None,
                    });
                    rp.set_pipeline(&glass_pipe);
                    rp.set_bind_group(0, &glass_bg, &[]);
                    rp.set_vertex_buffer(0, glass_buf.slice(..));
                    rp.draw(0..6, start as u32..end as u32);
                }
                _ => {}
            }
        }
        run_step(&mut encoder, &blit_pipe, &targets.scene, &output_view, 0.0);
    }

    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let unpadded_bpr = w * 4;
    let padded_bpr = ((unpadded_bpr + align - 1) / align) * align;
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("headless readback"),
        size: (padded_bpr * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        wgpu::ImageCopyTexture {
            texture: &output_tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::ImageCopyBuffer {
            buffer: &readback,
            layout: wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(padded_bpr),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(encoder.finish()));

    let slice = readback.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    device.poll(wgpu::Maintain::Wait);
    rx.recv()
        .map_err(|_| "map_async channel closed".to_string())?
        .map_err(|e| format!("map_async failed: {e}"))?;

    let data = slice.get_mapped_range();
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for row in 0..h as usize {
        let start = row * padded_bpr as usize;
        let row_bytes = &data[start..start + unpadded_bpr as usize];
        for px in row_bytes.chunks_exact(4) {
            let a = px[3];
            if a == 0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
            } else if a == 255 {
                out.extend_from_slice(px);
            } else {
                // Unpremultiply so PNG viewers display smooth transparent edges accurately.
                let inv = 255.0 / (a as f32);
                out.push(((px[0] as f32 * inv).round().min(255.0)) as u8);
                out.push(((px[1] as f32 * inv).round().min(255.0)) as u8);
                out.push(((px[2] as f32 * inv).round().min(255.0)) as u8);
                out.push(a);
            }
        }
    }
    drop(data);
    readback.unmap();
    Ok(out)
}

/// Zero-dependency standard RGBA8 PNG encoder (stored zlib stream).
pub fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc: u32 = 0xFFFF_FFFF;
        for &b in bytes {
            crc ^= b as u32;
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }
    fn write_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(tag);
        out.extend_from_slice(data);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }

    let mut raw = Vec::with_capacity((height as usize) * (1 + (width as usize) * 4));
    let stride = (width as usize) * 4;
    for y in 0..height as usize {
        raw.push(0); // filter type 0 (None)
        raw.extend_from_slice(&rgba[y * stride..(y + 1) * stride]);
    }

    // Wrap raw scanlines in valid zlib stream using uncompressed DEFLATE blocks.
    let mut zlib = Vec::with_capacity(raw.len() + (raw.len() / 65535 + 1) * 5 + 6);
    zlib.push(0x78);
    zlib.push(0x01);
    let mut s1: u32 = 1;
    let mut s2: u32 = 0;
    for &b in &raw {
        s1 = (s1 + b as u32) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    let mut pos = 0usize;
    while pos < raw.len() {
        let chunk_len = (raw.len() - pos).min(65535);
        let is_final = pos + chunk_len >= raw.len();
        zlib.push(if is_final { 1 } else { 0 });
        let len16 = chunk_len as u16;
        zlib.extend_from_slice(&len16.to_le_bytes());
        zlib.extend_from_slice(&(!len16).to_le_bytes());
        zlib.extend_from_slice(&raw[pos..pos + chunk_len]);
        pos += chunk_len;
    }
    let adler = (s2 << 16) | s1;
    zlib.extend_from_slice(&adler.to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(6); // RGBA
    ihdr.push(0); // deflate
    ihdr.push(0); // filter
    ihdr.push(0); // non-interlaced
    write_chunk(&mut png, b"IHDR", &ihdr);
    write_chunk(&mut png, b"IDAT", &zlib);
    write_chunk(&mut png, b"IEND", &[]);
    png
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_gpu_shaders_and_liquid_glass_pipelines_validate() {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: false,
        }));
        let Some(adapter) = adapter else {
            return;
        };
        let Ok((device, _queue)) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("shader validation device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
            },
            None,
        )) else {
            return;
        };

        // 1. Validate ui.wgsl (surface & linear offscreen)
        let ui_bgl = create_ui_bind_group_layout(&device);
        let ui_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ui shader test"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/ui.wgsl").into()),
        });
        let _ui_p1 =
            create_ui_pipeline(&device, &ui_bgl, &ui_shader, wgpu::TextureFormat::Bgra8UnormSrgb);
        let _ui_p2 = create_ui_pipeline(&device, &ui_bgl, &ui_shader, OFFSCREEN_FORMAT);

        // 2. Validate blur.wgsl (Dual Kawase downsample, upsample, and final blit)
        let blur_bgl = create_blur_bind_group_layout(&device);
        let blur_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("blur shader test"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/blur.wgsl").into()),
        });
        let _ds = create_fullscreen_pipeline(
            &device,
            &blur_bgl,
            &blur_shader,
            "fs_downsample",
            OFFSCREEN_FORMAT,
        );
        let _us = create_fullscreen_pipeline(
            &device,
            &blur_bgl,
            &blur_shader,
            "fs_upsample",
            OFFSCREEN_FORMAT,
        );
        let _blit = create_fullscreen_pipeline(
            &device,
            &blur_bgl,
            &blur_shader,
            "fs_blit",
            wgpu::TextureFormat::Bgra8UnormSrgb,
        );

        // 3. Validate glass.wgsl (Liquid Glass optical refraction + Fluent Acrylic noise)
        let glass_bgl = create_glass_bind_group_layout(&device);
        let glass_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("glass shader test"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/glass.wgsl").into()),
        });
        let _glass_p = create_glass_pipeline(&device, &glass_bgl, &glass_shader, OFFSCREEN_FORMAT);

        // 4. Validate offscreen Rgba16Float blur pyramid allocation
        let _targets = GlassTargets::new(&device, 640, 480);
    }
}
