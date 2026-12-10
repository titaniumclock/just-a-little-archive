use bytemuck::{Pod, Zeroable};
use game_blockheads_core::ids::{BackwallId, TileId, TilePos};
use game_blockheads_core::sim::Simulation;
use game_blockheads_core::world::World;
use web_sys::HtmlCanvasElement;
use wgpu::util::DeviceExt;

use crate::atlas::{
    ATLAS_SIZE, AtlasCell, build_procedural_atlas, cell_for_backwall, cell_for_tile_front,
    cell_for_tile_top, portal_level_tint, uv_for_cell,
};
use crate::renderer_entities::{push_entities_layer, push_overlays_layer};
use crate::sky::push_celestial_sky;

pub const MIN_ZOOM: f32 = 0.60;
pub const MAX_ZOOM: f32 = 1.85;

const INITIAL_VERTEX_CAP: usize = 32_768;
const INITIAL_INDEX_CAP: usize = 49_152;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Vertex {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

const _: () = assert!(std::mem::size_of::<Vertex>() == 32);

impl Vertex {
    const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4],
    };
}

#[derive(Clone, Copy)]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
}

impl Viewport {
    pub fn px_to_ndc(self, pt: [f32; 2]) -> [f32; 2] {
        [
            (pt[0] / self.width) * 2.0 - 1.0,
            1.0 - (pt[1] / self.height) * 2.0,
        ]
    }
}

#[derive(Clone, Copy)]
pub struct CameraView {
    pub viewport: Viewport,
    pub camera_x: f32,
    pub camera_y: f32,
    pub tile_px: f32,
}

impl CameraView {
    pub fn world_to_px(&self, world: &World, wx: f32, wy: f32) -> (f32, f32) {
        let rel_x = world.shortest_dx(self.camera_x, wx);
        let sx = self.viewport.width * 0.5 + rel_x * self.tile_px;
        let sy = self.viewport.height * 0.5 + (wy - self.camera_y) * self.tile_px;
        (sx, sy)
    }

    pub fn tile_to_px(&self, rel_x: i32, cam_tx: i32, ty: i32) -> (f32, f32) {
        let wx = (cam_tx + rel_x) as f32;
        let sx = self.viewport.width * 0.5 + (wx - self.camera_x) * self.tile_px;
        let sy = self.viewport.height * 0.5 + (ty as f32 - self.camera_y) * self.tile_px;
        (sx, sy)
    }
}

#[derive(Clone, Copy)]
pub struct ScreenRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy)]
pub struct QuadSpec {
    pub rect: ScreenRect,
    pub uv: [f32; 4],
}

#[derive(Clone, Copy)]
pub struct ParallelogramSpec {
    pub corners: [[f32; 2]; 4],
    pub uv: [f32; 4],
}

#[derive(Clone, Copy)]
pub struct CornerColors {
    pub tl: [f32; 4],
    pub tr: [f32; 4],
    pub br: [f32; 4],
    pub bl: [f32; 4],
}

impl CornerColors {
    pub const fn uniform(color: [f32; 4]) -> Self {
        Self {
            tl: color,
            tr: color,
            br: color,
            bl: color,
        }
    }
}

#[derive(Clone, Copy)]
pub struct RenderFrameParams {
    pub day_brightness: f32,
    pub tick_accum: f32,
    pub reduced_motion: bool,
}

#[derive(Clone, Copy)]
pub struct VisibleBounds {
    pub cam_tx: i32,
    pub half_cols: i32,
    pub min_y: i32,
    pub max_y: i32,
}

pub struct DrawBatch {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    viewport: Viewport,
    white_uv: [f32; 4],
}

impl DrawBatch {
    pub fn new(viewport: Viewport) -> Self {
        Self {
            vertices: Vec::with_capacity(INITIAL_VERTEX_CAP),
            indices: Vec::with_capacity(INITIAL_INDEX_CAP),
            viewport,
            white_uv: uv_for_cell(AtlasCell::SolidWhite).as_array(),
        }
    }

    pub fn begin(&mut self, viewport: Viewport) {
        self.vertices.clear();
        self.indices.clear();
        self.viewport = viewport;
    }

    pub fn vertices(&self) -> &[Vertex] {
        &self.vertices
    }

    pub fn indices(&self) -> &[u32] {
        &self.indices
    }

    pub fn push_quad_lit(&mut self, quad: QuadSpec, colors: CornerColors) {
        let r = quad.rect;
        let corners = [
            [r.x, r.y],
            [r.x + r.w, r.y],
            [r.x + r.w, r.y + r.h],
            [r.x, r.y + r.h],
        ];
        self.push_parallelogram_lit(ParallelogramSpec { corners, uv: quad.uv }, colors);
    }

    pub fn push_quad(&mut self, quad: QuadSpec, color: [f32; 4]) {
        self.push_quad_lit(quad, CornerColors::uniform(color));
    }

    pub fn push_colored_quad(&mut self, rect: ScreenRect, color: [f32; 4]) {
        self.push_quad(QuadSpec { rect, uv: self.white_uv }, color);
    }

    pub fn push_gradient_rect(&mut self, rect: ScreenRect, top: [f32; 4], bottom: [f32; 4]) {
        self.push_quad_lit(
            QuadSpec { rect, uv: self.white_uv },
            CornerColors {
                tl: top,
                tr: top,
                br: bottom,
                bl: bottom,
            },
        );
    }

    pub fn push_trapezoid_grad(&mut self, corners: [[f32; 2]; 4], top: [f32; 4], bottom: [f32; 4]) {
        self.push_parallelogram_lit(
            ParallelogramSpec {
                corners,
                uv: self.white_uv,
            },
            CornerColors {
                tl: top,
                tr: top,
                br: bottom,
                bl: bottom,
            },
        );
    }

    pub fn push_parallelogram_lit(&mut self, shape: ParallelogramSpec, colors: CornerColors) {
        let Ok(base) = u32::try_from(self.vertices.len()) else {
            return;
        };
        let uv = shape.uv;
        let vp = self.viewport;
        self.vertices.extend_from_slice(&[
            Vertex {
                pos: vp.px_to_ndc(shape.corners[0]),
                uv: [uv[0], uv[1]],
                color: colors.tl,
            },
            Vertex {
                pos: vp.px_to_ndc(shape.corners[1]),
                uv: [uv[2], uv[1]],
                color: colors.tr,
            },
            Vertex {
                pos: vp.px_to_ndc(shape.corners[2]),
                uv: [uv[2], uv[3]],
                color: colors.br,
            },
            Vertex {
                pos: vp.px_to_ndc(shape.corners[3]),
                uv: [uv[0], uv[3]],
                color: colors.bl,
            },
        ]);
        self.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

#[derive(Clone, Copy, Default)]
struct CornerSample {
    rgb: [f32; 3],
    ao: f32,
}

struct CornerLightCache {
    samples: Vec<CornerSample>,
    stride_x: usize,
    stride_y: usize,
    origin_x: i32,
    origin_y: i32,
}

impl CornerLightCache {
    fn new() -> Self {
        Self {
            samples: Vec::with_capacity(2048),
            stride_x: 0,
            stride_y: 0,
            origin_x: 0,
            origin_y: 0,
        }
    }

    fn populate(&mut self, world: &World, bounds: VisibleBounds, day_b: f32) {
        let cols = (bounds.half_cols * 2 + 1).max(0) as usize;
        let rows = (bounds.max_y - bounds.min_y + 1).max(0) as usize;
        let stride_x = cols + 1;
        let stride_y = rows + 1;
        self.origin_x = bounds.cam_tx - bounds.half_cols;
        self.origin_y = bounds.min_y;
        self.stride_x = stride_x;
        self.stride_y = stride_y;
        self.samples.clear();
        self.samples.reserve(stride_x * stride_y);

        for vy_off in 0..stride_y {
            let vy = self.origin_y + vy_off as i32;
            for vx_off in 0..stride_x {
                let vx = self.origin_x + vx_off as i32;
                self.samples.push(CornerSample {
                    rgb: world.corner_light_rgb(vx, vy, day_b),
                    ao: world.corner_ao(vx, vy),
                });
            }
        }
    }

    fn sample(&self, vx: i32, vy: i32) -> CornerSample {
        const FALLBACK: CornerSample = CornerSample {
            rgb: [0.2, 0.2, 0.2],
            ao: 1.0,
        };
        let Some(dx_i32) = vx.checked_sub(self.origin_x) else {
            return FALLBACK;
        };
        let Some(dy_i32) = vy.checked_sub(self.origin_y) else {
            return FALLBACK;
        };
        let Ok(dx) = usize::try_from(dx_i32) else {
            return FALLBACK;
        };
        let Ok(dy) = usize::try_from(dy_i32) else {
            return FALLBACK;
        };
        if dx >= self.stride_x || dy >= self.stride_y {
            return FALLBACK;
        }
        let Some(idx) = dy
            .checked_mul(self.stride_x)
            .and_then(|row| row.checked_add(dx))
        else {
            return FALLBACK;
        };
        self.samples.get(idx).copied().unwrap_or(FALLBACK)
    }

    fn tile_corners(&self, tx: i32, ty: i32) -> [CornerSample; 4] {
        [
            self.sample(tx, ty),
            self.sample(tx + 1, ty),
            self.sample(tx + 1, ty + 1),
            self.sample(tx, ty + 1),
        ]
    }
}

pub struct WgpuRenderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    vertex_buffer: wgpu::Buffer,
    vertex_capacity: usize,
    index_buffer: wgpu::Buffer,
    index_capacity: usize,
    batch: DrawBatch,
    light_cache: CornerLightCache,
    backend_name: &'static str,
    reduced_motion: bool,
}

impl WgpuRenderer {
    pub async fn new(canvas: HtmlCanvasElement, width: u32, height: u32) -> Result<Self, String> {
        let instance = wgpu::util::new_instance_with_webgpu_detection(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        })
        .await;

        let surface = create_canvas_surface(&instance, canvas)?;

        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|e| format!("no compatible WebGPU/WebGL2 adapter: {e:?}"))?;

        let backend_name = match adapter.get_info().backend {
            wgpu::Backend::BrowserWebGpu => "WebGPU",
            wgpu::Backend::Gl => "WebGL2",
            _ => "wgpu",
        };

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("blockheads-wgpu-device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                    .using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
            })
            .await
            .map_err(|e| format!("failed to request wgpu device: {e:?}"))?;

        let max_dim = device.limits().max_texture_dimension_2d.max(1);
        let w = width.clamp(1, max_dim);
        let h = height.clamp(1, max_dim);

        let caps = surface.get_capabilities(&adapter);
        let Some(default_fmt) = caps.formats.first().copied() else {
            return Err("surface reported zero supported texture formats".to_owned());
        };
        let Some(alpha_mode) = caps.alpha_modes.first().copied() else {
            return Err("surface reported zero supported alpha modes".to_owned());
        };
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or(default_fmt);

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: w,
            height: h,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
            color_space: wgpu::SurfaceColorSpace::Srgb,
        };
        surface.configure(&device, &config);

        let atlas_bytes = build_procedural_atlas();
        let tex_size = wgpu::Extent3d {
            width: ATLAS_SIZE as u32,
            height: ATLAS_SIZE as u32,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("blockheads-atlas-512"),
            size: tex_size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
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
            &atlas_bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some((ATLAS_SIZE * 4) as u32),
                rows_per_image: Some(ATLAS_SIZE as u32),
            },
            tex_size,
        );

        let tex_view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("blockheads-nearest-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blockheads-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("blockheads-bg"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&tex_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("blockheads-wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("blockheads-pipeline-layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("blockheads-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(Vertex::LAYOUT)],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("blockheads-vbuf"),
            contents: bytemuck::cast_slice(&vec![Vertex::zeroed(); INITIAL_VERTEX_CAP]),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("blockheads-ibuf"),
            contents: bytemuck::cast_slice(&vec![0_u32; INITIAL_INDEX_CAP]),
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        });

        let viewport = Viewport {
            width: w as f32,
            height: h as f32,
        };
        Ok(Self {
            surface,
            device,
            queue,
            config,
            pipeline,
            bind_group,
            vertex_buffer,
            vertex_capacity: INITIAL_VERTEX_CAP,
            index_buffer,
            index_capacity: INITIAL_INDEX_CAP,
            batch: DrawBatch::new(viewport),
            light_cache: CornerLightCache::new(),
            backend_name,
            reduced_motion: false,
        })
    }

    pub fn backend_name(&self) -> &'static str {
        self.backend_name
    }

    pub fn set_reduced_motion(&mut self, enabled: bool) {
        self.reduced_motion = enabled;
    }

    pub fn reduced_motion(&self) -> bool {
        self.reduced_motion
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let max_dim = self.device.limits().max_texture_dimension_2d.max(1);
        let w = width.clamp(1, max_dim);
        let h = height.clamp(1, max_dim);
        if self.config.width != w || self.config.height != h {
            self.config.width = w;
            self.config.height = h;
            self.surface.configure(&self.device, &self.config);
        }
    }

    pub fn tile_pixel_size(&self, zoom: f32) -> f32 {
        let base = (self.config.height as f32 / 14.5).clamp(24.0, 56.0);
        base * zoom.clamp(MIN_ZOOM, MAX_ZOOM)
    }

    pub fn screen_to_world(&self, sim: &Simulation, norm_x: f32, norm_y: f32) -> (i32, i32) {
        let tile_px = self.tile_pixel_size(sim.zoom);
        let w = self.config.width as f32;
        let h = self.config.height as f32;
        let px = norm_x * w;
        let py = norm_y * h;
        let wx = sim.camera_x + (px - w * 0.5) / tile_px;
        let wy = sim.camera_y + (py - h * 0.5) / tile_px;
        (wx.floor() as i32, wy.floor() as i32)
    }

    pub fn render(&mut self, sim: &Simulation) {
        let viewport = Viewport {
            width: self.config.width as f32,
            height: self.config.height as f32,
        };
        let cam = CameraView {
            viewport,
            camera_x: sim.camera_x,
            camera_y: sim.camera_y,
            tile_px: self.tile_pixel_size(sim.zoom),
        };
        let params = RenderFrameParams {
            day_brightness: sim.day_brightness(),
            tick_accum: sim.tick_accum(),
            reduced_motion: self.reduced_motion,
        };

        let half_cols = (viewport.width / cam.tile_px * 0.5).ceil() as i32 + 2;
        let half_rows = (viewport.height / cam.tile_px * 0.5).ceil() as i32 + 2;
        let cam_tx = sim.camera_x.floor() as i32;
        let cam_ty = sim.camera_y.floor() as i32;
        let bounds = VisibleBounds {
            cam_tx,
            half_cols,
            min_y: (cam_ty - half_rows).max(0),
            max_y: (cam_ty + half_rows).min(sim.world().height() as i32 - 1),
        };

        self.batch.begin(viewport);
        self.light_cache
            .populate(sim.world(), bounds, params.day_brightness);

        // Layer 1: Celestial sky dome, rotating stars, sun/moon, clouds & parallax.
        push_celestial_sky(&mut self.batch, sim, &cam, &params);
        // Layer 2: Recessed darkened backwalls.
        push_backwalls_layer(&mut self.batch, sim, &cam, bounds, &self.light_cache);
        // Layer 3: Receding 2.5D bevels (3a), opaque solid fronts (3b), translucent Ice fronts (3c).
        push_solid_blocks_layer(
            &mut self.batch,
            sim,
            &cam,
            bounds,
            &self.light_cache,
            &params,
        );
        // Layer 4: Foreground non-solid props, windows, doors, crops, stations, wires & shafts.
        push_props_and_overlays_layer(
            &mut self.batch,
            sim,
            &cam,
            bounds,
            &self.light_cache,
            &params,
        );
        // Layer 5: Translucent shimmering water front faces & wave crests over submerged props.
        push_water_layer(
            &mut self.batch,
            sim,
            &cam,
            bounds,
            &self.light_cache,
            &params,
        );
        // Layer 6: Creatures, vehicles (with coupled cars), and articulated Blockheads.
        push_entities_layer(&mut self.batch, sim, &cam, bounds, &params);
        // Layer 7: Action queue markers, mining cracks, progress bars, dropped loot, particles.
        push_overlays_layer(&mut self.batch, sim, &cam, bounds, &params);

        self.upload_and_present();
    }

    fn upload_and_present(&mut self) {
        let vert_count = self.batch.vertices().len();
        let idx_count = self.batch.indices().len();

        if vert_count > self.vertex_capacity {
            let new_cap = vert_count.next_power_of_two().max(self.vertex_capacity * 2);
            self.vertex_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("blockheads-vbuf-grown"),
                size: (new_cap * std::mem::size_of::<Vertex>()) as wgpu::BufferAddress,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.vertex_capacity = new_cap;
        }
        if idx_count > self.index_capacity {
            let new_cap = idx_count.next_power_of_two().max(self.index_capacity * 2);
            self.index_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("blockheads-ibuf-grown"),
                size: (new_cap * std::mem::size_of::<u32>()) as wgpu::BufferAddress,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.index_capacity = new_cap;
        }

        if idx_count > 0 {
            self.queue.write_buffer(
                &self.vertex_buffer,
                0,
                bytemuck::cast_slice(self.batch.vertices()),
            );
            self.queue.write_buffer(
                &self.index_buffer,
                0,
                bytemuck::cast_slice(self.batch.indices()),
            );
        }

        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(tex)
            | wgpu::CurrentSurfaceTexture::Suboptimal(tex) => tex,
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
            _ => return,
        };

        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("blockheads-encoder"),
            });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("blockheads-render-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.06,
                            g: 0.09,
                            b: 0.14,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });

            if idx_count > 0 {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
                pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..(idx_count as u32), 0, 0..1);
            }
        }

        self.queue.submit(std::iter::once(encoder.finish()));
        self.queue.present(frame);
    }
}

#[cfg(target_arch = "wasm32")]
fn create_canvas_surface(
    instance: &wgpu::Instance,
    canvas: HtmlCanvasElement,
) -> Result<wgpu::Surface<'static>, String> {
    instance
        .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
        .map_err(|e| format!("failed to create wgpu surface: {e:?}"))
}

#[cfg(not(target_arch = "wasm32"))]
fn create_canvas_surface(
    instance: &wgpu::Instance,
    canvas: HtmlCanvasElement,
) -> Result<wgpu::Surface<'static>, String> {
    let _ = (instance, canvas);
    Err("HTML canvas surface is only supported on wasm32".to_owned())
}

fn shade_corner(sample: CornerSample, gain: [f32; 3], ao_strength: f32, alpha: f32) -> [f32; 4] {
    let ao = 1.0 - (1.0 - sample.ao) * ao_strength;
    [
        (sample.rgb[0] * gain[0] * ao).clamp(0.0, 1.08),
        (sample.rgb[1] * gain[1] * ao).clamp(0.0, 1.08),
        (sample.rgb[2] * gain[2] * ao).clamp(0.0, 1.08),
        alpha,
    ]
}

fn shade_quad_corners(
    corners: [CornerSample; 4],
    gain: [f32; 3],
    ao_strength: f32,
    alpha: f32,
) -> CornerColors {
    CornerColors {
        tl: shade_corner(corners[0], gain, ao_strength, alpha),
        tr: shade_corner(corners[1], gain, ao_strength, alpha),
        br: shade_corner(corners[2], gain, ao_strength, alpha),
        bl: shade_corner(corners[3], gain, ao_strength, alpha),
    }
}

fn apply_emissive_floor(mut colors: CornerColors, floor_rgb: [f32; 3]) -> CornerColors {
    let raise = |c: &mut [f32; 4]| {
        c[0] = c[0].max(floor_rgb[0]);
        c[1] = c[1].max(floor_rgb[1]);
        c[2] = c[2].max(floor_rgb[2]);
    };
    raise(&mut colors.tl);
    raise(&mut colors.tr);
    raise(&mut colors.br);
    raise(&mut colors.bl);
    colors
}

fn push_backwalls_layer(
    batch: &mut DrawBatch,
    sim: &Simulation,
    cam: &CameraView,
    bounds: VisibleBounds,
    cache: &CornerLightCache,
) {
    let world = sim.world();
    let tile_px = cam.tile_px;
    for ty in bounds.min_y..=bounds.max_y {
        for rel_x in -bounds.half_cols..=bounds.half_cols {
            let tx = bounds.cam_tx + rel_x;
            if world.tile_at(tx, ty).is_opaque() {
                continue;
            }
            let bw = world.backwall_at(tx, ty);
            let Some(cell) = cell_for_backwall(bw) else {
                continue;
            };
            let (sx, sy) = cam.tile_to_px(rel_x, bounds.cam_tx, ty);
            let corners = cache.tile_corners(tx, ty);
            let (colors, pad) = if bw == BackwallId::GlassWall {
                (
                    shade_quad_corners(corners, [0.84, 0.88, 0.94], 0.50, 0.44),
                    0.0,
                )
            } else {
                (
                    shade_quad_corners(corners, [0.54, 0.54, 0.56], 1.0, 1.0),
                    0.5,
                )
            };
            batch.push_quad_lit(
                QuadSpec {
                    rect: ScreenRect {
                        x: sx,
                        y: sy,
                        w: tile_px + pad,
                        h: tile_px + pad,
                    },
                    uv: uv_for_cell(cell).as_array(),
                },
                colors,
            );
        }
    }
}

fn is_open_water_surface(world: &World, tx: i32, ty: i32) -> bool {
    world.fluid_level_at(tx, ty - 1) == 0 && !world.tile_at(tx, ty - 1).is_solid()
}

fn push_solid_blocks_layer(
    batch: &mut DrawBatch,
    sim: &Simulation,
    cam: &CameraView,
    bounds: VisibleBounds,
    cache: &CornerLightCache,
    params: &RenderFrameParams,
) {
    let world = sim.world();
    let tile_px = cam.tile_px;
    let bev_x = tile_px * 0.19;
    let bev_y = -tile_px * 0.19;

    // Subpass 3a: All receding 2.5D top & right bevels (opaque solids, Ice, and Water surface)
    // strictly bottom-to-top, left-to-right, before all front faces and Layer 4 props.
    for ty in (bounds.min_y..=bounds.max_y).rev() {
        for rel_x in -bounds.half_cols..=bounds.half_cols {
            let tx = bounds.cam_tx + rel_x;
            let tile = world.tile_at(tx, ty);
            let level = world.fluid_level_at(tx, ty);
            let (sx, sy) = cam.tile_to_px(rel_x, bounds.cam_tx, ty);
            let corners = cache.tile_corners(tx, ty);

            if tile.is_opaque() {
                if !world.tile_at(tx, ty - 1).is_opaque() {
                    let top_uv = uv_for_cell(cell_for_tile_top(tile)).as_array();
                    let front_tl = shade_corner(corners[0], [1.14, 1.14, 1.12], 0.85, 1.0);
                    let front_tr = shade_corner(corners[1], [1.14, 1.14, 1.12], 0.85, 1.0);
                    let mut back_tr = shade_corner(corners[1], [1.20, 1.20, 1.18], 0.55, 1.0);
                    let mut back_tl = shade_corner(corners[0], [1.20, 1.20, 1.18], 0.55, 1.0);
                    if world.tile_at(tx - 1, ty - 1).is_opaque() {
                        back_tl[0] *= 0.86;
                        back_tl[1] *= 0.86;
                        back_tl[2] *= 0.86;
                    }
                    if world.tile_at(tx + 1, ty - 1).is_opaque() {
                        back_tr[0] *= 0.86;
                        back_tr[1] *= 0.86;
                        back_tr[2] *= 0.86;
                    }
                    batch.push_parallelogram_lit(
                        ParallelogramSpec {
                            corners: [
                                [sx, sy],
                                [sx + tile_px, sy],
                                [sx + tile_px + bev_x, sy + bev_y],
                                [sx + bev_x, sy + bev_y],
                            ],
                            uv: top_uv,
                        },
                        CornerColors {
                            tl: front_tl,
                            tr: front_tr,
                            br: back_tr,
                            bl: back_tl,
                        },
                    );
                }

                if !world.tile_at(tx + 1, ty).is_opaque() {
                    let side_uv =
                        uv_for_cell(cell_for_tile_front(tile, false, false, false, false))
                            .as_array();
                    let f_tr = shade_corner(corners[1], [0.74, 0.74, 0.78], 0.90, 1.0);
                    let b_tr = shade_corner(corners[1], [0.60, 0.60, 0.65], 1.00, 1.0);
                    let b_br = shade_corner(corners[2], [0.60, 0.60, 0.65], 1.00, 1.0);
                    let f_br = shade_corner(corners[2], [0.74, 0.74, 0.78], 0.90, 1.0);
                    batch.push_parallelogram_lit(
                        ParallelogramSpec {
                            corners: [
                                [sx + tile_px, sy],
                                [sx + tile_px + bev_x, sy + bev_y],
                                [sx + tile_px + bev_x, sy + tile_px + bev_y],
                                [sx + tile_px, sy + tile_px],
                            ],
                            uv: side_uv,
                        },
                        CornerColors {
                            tl: f_tr,
                            tr: b_tr,
                            br: b_br,
                            bl: f_br,
                        },
                    );
                }
            } else if tile == TileId::Ice {
                let above = world.tile_at(tx, ty - 1);
                if !above.is_opaque() && above != TileId::Ice {
                    let c_tl = shade_corner(corners[0], [1.08, 1.12, 1.16], 0.40, 0.74);
                    let c_tr = shade_corner(corners[1], [1.08, 1.12, 1.16], 0.40, 0.74);
                    batch.push_parallelogram_lit(
                        ParallelogramSpec {
                            corners: [
                                [sx, sy],
                                [sx + tile_px, sy],
                                [sx + tile_px + bev_x, sy + bev_y],
                                [sx + bev_x, sy + bev_y],
                            ],
                            uv: uv_for_cell(AtlasCell::IceTop).as_array(),
                        },
                        CornerColors {
                            tl: c_tl,
                            tr: c_tr,
                            br: c_tr,
                            bl: c_tl,
                        },
                    );
                }
                let right = world.tile_at(tx + 1, ty);
                if !right.is_opaque() && right != TileId::Ice {
                    let c_tr = shade_corner(corners[1], [0.80, 0.88, 0.96], 0.50, 0.72);
                    let c_br = shade_corner(corners[2], [0.80, 0.88, 0.96], 0.50, 0.72);
                    batch.push_parallelogram_lit(
                        ParallelogramSpec {
                            corners: [
                                [sx + tile_px, sy],
                                [sx + tile_px + bev_x, sy + bev_y],
                                [sx + tile_px + bev_x, sy + tile_px + bev_y],
                                [sx + tile_px, sy + tile_px],
                            ],
                            uv: uv_for_cell(AtlasCell::Ice).as_array(),
                        },
                        CornerColors {
                            tl: c_tr,
                            tr: c_tr,
                            br: c_br,
                            bl: c_br,
                        },
                    );
                }
            } else if level > 0 && is_open_water_surface(world, tx, ty) {
                let frac = (level as f32 / 8.0).clamp(0.125, 1.0);
                let fill_h = tile_px * frac;
                let y_top = sy + tile_px - fill_h;
                let top_col = shade_corner(corners[0], [1.05, 1.10, 1.15], 0.35, 0.56);
                let top_col_r = shade_corner(corners[1], [1.05, 1.10, 1.15], 0.35, 0.56);
                batch.push_parallelogram_lit(
                    ParallelogramSpec {
                        corners: [
                            [sx, y_top],
                            [sx + tile_px, y_top],
                            [sx + tile_px + bev_x, y_top + bev_y],
                            [sx + bev_x, y_top + bev_y],
                        ],
                        uv: uv_for_cell(AtlasCell::WaterSurface).as_array(),
                    },
                    CornerColors {
                        tl: top_col,
                        tr: top_col_r,
                        br: top_col_r,
                        bl: top_col,
                    },
                );
            }
        }
    }

    // Subpass 3b: All opaque solid front faces strictly after bevels.
    for ty in bounds.min_y..=bounds.max_y {
        for rel_x in -bounds.half_cols..=bounds.half_cols {
            let tx = bounds.cam_tx + rel_x;
            let tile = world.tile_at(tx, ty);
            if !tile.is_opaque() {
                continue;
            }
            let (sx, sy) = cam.tile_to_px(rel_x, bounds.cam_tx, ty);
            let corners = cache.tile_corners(tx, ty);
            let mut colors = shade_quad_corners(corners, [1.0, 1.0, 1.0], 1.0, 1.0);
            if tile.light_emission() > 0 {
                let tile_rgb = world.light_rgb_at(tx, ty, params.day_brightness);
                colors = apply_emissive_floor(
                    colors,
                    [tile_rgb[0] * 0.78, tile_rgb[1] * 0.78, tile_rgb[2] * 0.78],
                );
            }
            let front_uv =
                uv_for_cell(cell_for_tile_front(tile, false, false, false, false)).as_array();
            batch.push_quad_lit(
                QuadSpec {
                    rect: ScreenRect {
                        x: sx,
                        y: sy,
                        w: tile_px + 0.4,
                        h: tile_px + 0.4,
                    },
                    uv: front_uv,
                },
                colors,
            );
        }
    }

    // Subpass 3c: Translucent solid Ice front faces strictly after opaque solids and before Layer 4.
    for ty in bounds.min_y..=bounds.max_y {
        for rel_x in -bounds.half_cols..=bounds.half_cols {
            let tx = bounds.cam_tx + rel_x;
            if world.tile_at(tx, ty) != TileId::Ice {
                continue;
            }
            let (sx, sy) = cam.tile_to_px(rel_x, bounds.cam_tx, ty);
            let corners = cache.tile_corners(tx, ty);
            let colors = shade_quad_corners(corners, [0.96, 1.00, 1.04], 0.45, 0.80);
            batch.push_quad_lit(
                QuadSpec {
                    rect: ScreenRect {
                        x: sx,
                        y: sy,
                        w: tile_px,
                        h: tile_px,
                    },
                    uv: uv_for_cell(AtlasCell::Ice).as_array(),
                },
                colors,
            );
        }
    }
}

fn push_props_and_overlays_layer(
    batch: &mut DrawBatch,
    sim: &Simulation,
    cam: &CameraView,
    bounds: VisibleBounds,
    cache: &CornerLightCache,
    params: &RenderFrameParams,
) {
    let world = sim.world();
    let power_grid = sim.power_grid();
    let tile_px = cam.tile_px;
    let glow_uv = uv_for_cell(AtlasCell::SkyRadialGlow).as_array();

    for ty in bounds.min_y..=bounds.max_y {
        for rel_x in -bounds.half_cols..=bounds.half_cols {
            let tx = bounds.cam_tx + rel_x;
            let tile = world.tile_at(tx, ty);
            let norm = TilePos::new(world.wrap_x(tx) as i32, ty);
            let (sx, sy) = cam.tile_to_px(rel_x, bounds.cam_tx, ty);
            let has_wire = world.has_wire_at(tx, ty);
            let wire_powered = world.wire_powered_at(tx, ty);
            let concealed_shaft = world.is_concealed_elevator_shaft_at(tx, ty);

            if tile != TileId::Air
                && tile != TileId::Water
                && tile != TileId::Ice
                && !tile.is_opaque()
            {
                let open = world.door_states.get(&norm).is_some_and(|d| d.open);
                let active_gen = match tile {
                    TileId::SolarPanel => params.day_brightness > 0.25 && world.sky_light_at(tx, ty) >= 8,
                    TileId::SteamGenerator => {
                        power_grid.steam_generators.get(&norm).is_some_and(|g| g.is_running)
                    }
                    TileId::Flywheel => {
                        power_grid.flywheels.get(&norm).is_some_and(|f| f.charge > 1.0)
                    }
                    _ => false,
                };
                let powered = if tile == TileId::ElevatorShaft {
                    world.elevator_powered_at(tx, ty)
                } else {
                    wire_powered || world.elevator_powered_at(tx, ty)
                };

                let cell = cell_for_tile_front(tile, open, powered, active_gen, false);
                let corners = cache.tile_corners(tx, ty);
                let mut colors = shade_quad_corners(corners, [1.0, 1.0, 1.0], 0.50, 1.0);

                let station_state = world.stations.get(&norm);
                let station_burning = station_state.is_some_and(|st| {
                    st.active_job.is_some()
                        || (st.kind.requires_fuel() && st.fuel_units > 0.05)
                });
                let is_emissive = tile.light_emission() > 0 || station_burning;
                if is_emissive {
                    let flicker = if params.reduced_motion {
                        1.0
                    } else {
                        0.94 + 0.06 * (params.tick_accum * 8.5 + tx as f32 * 1.7 + ty as f32).sin()
                    };
                    colors = apply_emissive_floor(colors, [0.92 * flicker, 0.92 * flicker, 0.92 * flicker]);
                }

                // Scale growing crops smoothly from tile bottom according to PlantState.stage.
                let mut rect = ScreenRect {
                    x: sx,
                    y: sy,
                    w: tile_px,
                    h: tile_px,
                };
                if matches!(
                    tile,
                    TileId::FlaxCrop
                        | TileId::CarrotCrop
                        | TileId::CoffeePlant
                        | TileId::AppleSapling
                        | TileId::PineSapling
                        | TileId::PalmSapling
                ) && let Some(plant) = world.plants.get(&norm)
                {
                    let scale = match plant.stage {
                        0 => 0.55,
                        1 => 0.72,
                        2 => 0.88,
                        _ => 1.0,
                    };
                    let h = tile_px * scale;
                    let w = tile_px * (0.76 + 0.24 * scale);
                    rect = ScreenRect {
                        x: sx + (tile_px - w) * 0.5,
                        y: sy + (tile_px - h),
                        w,
                        h,
                    };
                }

                batch.push_quad_lit(
                    QuadSpec {
                        rect,
                        uv: uv_for_cell(cell).as_array(),
                    },
                    colors,
                );

                // Portal & TradePortal upgrade-level gem sigil + upgraded bench pip.
                if matches!(tile, TileId::Portal | TileId::TradePortal) {
                    let level = world.station_level_at(norm);
                    let tint = portal_level_tint(level);
                    batch.push_quad(
                        QuadSpec {
                            rect: ScreenRect {
                                x: sx,
                                y: sy - tile_px * 0.14,
                                w: tile_px,
                                h: tile_px,
                            },
                            uv: uv_for_cell(AtlasCell::PortalLevelAura).as_array(),
                        },
                        [tint[0], tint[1], tint[2], 0.94],
                    );
                } else if let Some(st) = station_state {
                    if st.level > 1 {
                        let tint = portal_level_tint(st.level);
                        let pip = (tile_px * 0.16).max(3.5);
                        batch.push_colored_quad(
                            ScreenRect {
                                x: sx + tile_px * 0.08,
                                y: sy + tile_px * 0.08,
                                w: pip,
                                h: pip,
                            },
                            [tint[0], tint[1], tint[2], 0.95],
                        );
                    }
                    if st.kind.requires_electricity() {
                        let badge = if wire_powered {
                            AtlasCell::ElectricActiveBadge
                        } else {
                            AtlasCell::ElectricUnpoweredBadge
                        };
                        let pulse = if wire_powered && !params.reduced_motion {
                            0.85 + 0.15 * (params.tick_accum * 5.0 + tx as f32).sin()
                        } else {
                            0.95
                        };
                        batch.push_quad(
                            QuadSpec {
                                rect: ScreenRect {
                                    x: sx,
                                    y: sy,
                                    w: tile_px,
                                    h: tile_px,
                                },
                                uv: uv_for_cell(badge).as_array(),
                            },
                            [1.0, 1.0, 1.0, pulse],
                        );
                    }
                }

                // Soft Gaussian glow halos on light emitters.
                if matches!(
                    tile,
                    TileId::Portal
                        | TileId::TradePortal
                        | TileId::Torch
                        | TileId::IceTorch
                        | TileId::Lantern
                        | TileId::OilLantern
                        | TileId::Campfire
                        | TileId::PortalChest
                ) || station_burning
                {
                    let pulse = if params.reduced_motion {
                        1.0
                    } else {
                        0.93 + 0.07 * (params.tick_accum * 7.0 + tx as f32).sin()
                    };
                    let glow_col = if tile.is_cool_light() || matches!(tile, TileId::Portal | TileId::PortalChest) {
                        [0.52, 0.84, 1.0, 0.24 * pulse]
                    } else if tile == TileId::TradePortal {
                        [0.44, 0.96, 0.68, 0.24 * pulse]
                    } else {
                        [1.0, 0.72, 0.28, 0.22 * pulse]
                    };
                    let radius = tile_px * 1.65;
                    batch.push_quad(
                        QuadSpec {
                            rect: ScreenRect {
                                x: sx + tile_px * 0.5 - radius * 0.5,
                                y: sy + tile_px * 0.5 - radius * 0.5,
                                w: radius,
                                h: radius,
                            },
                            uv: glow_uv,
                        },
                        glow_col,
                    );
                }
            }

            // Embedded copper wire overlay on solid/station/air tiles (independent of TileId).
            if has_wire && tile != TileId::CopperWire {
                push_wire_overlay(
                    batch,
                    world,
                    TilePos::new(tx, ty),
                    ScreenRect {
                        x: sx,
                        y: sy,
                        w: tile_px,
                        h: tile_px,
                    },
                    wire_powered,
                );
            }

            // Concealed elevator shaft overlay inside solid blocks.
            if concealed_shaft {
                let shaft_col = if world.elevator_powered_at(tx, ty) {
                    [0.34, 0.94, 0.84, 0.52]
                } else {
                    [0.46, 0.52, 0.62, 0.44]
                };
                let strip_w = (tile_px * 0.08).max(2.0);
                batch.push_colored_quad(
                    ScreenRect {
                        x: sx + tile_px * 0.22,
                        y: sy,
                        w: strip_w,
                        h: tile_px,
                    },
                    shaft_col,
                );
                batch.push_colored_quad(
                    ScreenRect {
                        x: sx + tile_px * 0.78 - strip_w,
                        y: sy,
                        w: strip_w,
                        h: tile_px,
                    },
                    shaft_col,
                );
            }
        }
    }
}

fn push_wire_overlay(
    batch: &mut DrawBatch,
    world: &World,
    pos: TilePos,
    rect: ScreenRect,
    powered: bool,
) {
    let tx = pos.x;
    let ty = pos.y;
    let sx = rect.x;
    let sy = rect.y;
    let tile_px = rect.w;
    let col = if powered {
        [0.98, 0.72, 0.28, 0.82]
    } else {
        [0.72, 0.40, 0.20, 0.66]
    };
    let thick = (tile_px * 0.11).max(2.0);
    let mid_x = sx + tile_px * 0.5 - thick * 0.5;
    let mid_y = sy + tile_px * 0.5 - thick * 0.5;
    let connects = |nx: i32, ny: i32| {
        world.has_wire_at(nx, ny) || world.tile_at(nx, ny).is_electrical_device()
    };

    batch.push_colored_quad(
        ScreenRect {
            x: mid_x,
            y: mid_y,
            w: thick,
            h: thick,
        },
        col,
    );
    if connects(tx - 1, ty) {
        batch.push_colored_quad(
            ScreenRect {
                x: sx,
                y: mid_y,
                w: tile_px * 0.5,
                h: thick,
            },
            col,
        );
    }
    if connects(tx + 1, ty) {
        batch.push_colored_quad(
            ScreenRect {
                x: sx + tile_px * 0.5,
                y: mid_y,
                w: tile_px * 0.5,
                h: thick,
            },
            col,
        );
    }
    if connects(tx, ty - 1) {
        batch.push_colored_quad(
            ScreenRect {
                x: mid_x,
                y: sy,
                w: thick,
                h: tile_px * 0.5,
            },
            col,
        );
    }
    if connects(tx, ty + 1) {
        batch.push_colored_quad(
            ScreenRect {
                x: mid_x,
                y: sy + tile_px * 0.5,
                w: thick,
                h: tile_px * 0.5,
            },
            col,
        );
    }
}

fn push_water_layer(
    batch: &mut DrawBatch,
    sim: &Simulation,
    cam: &CameraView,
    bounds: VisibleBounds,
    cache: &CornerLightCache,
    params: &RenderFrameParams,
) {
    let world = sim.world();
    let tile_px = cam.tile_px;
    let wave_uv = uv_for_cell(AtlasCell::WaterWaveCrest).as_array();

    for ty in (bounds.min_y..=bounds.max_y).rev() {
        for rel_x in -bounds.half_cols..=bounds.half_cols {
            let tx = bounds.cam_tx + rel_x;
            let tile = world.tile_at(tx, ty);
            let level = world.fluid_level_at(tx, ty);
            if level == 0 || tile == TileId::Ice {
                continue;
            }
            let (sx, sy) = cam.tile_to_px(rel_x, bounds.cam_tx, ty);
            let corners = cache.tile_corners(tx, ty);
            let frac = (level as f32 / 8.0).clamp(0.125, 1.0);
            let fill_h = tile_px * frac;
            let y_top = sy + tile_px - fill_h;
            let is_surface = is_open_water_surface(world, tx, ty);
            let alpha = 0.62 + 0.16 * frac;
            let water_cell = cell_for_tile_front(TileId::Water, false, false, false, is_surface);
            let colors = shade_quad_corners(corners, [0.92, 0.98, 1.04], 0.45, alpha);

            batch.push_quad_lit(
                QuadSpec {
                    rect: ScreenRect {
                        x: sx,
                        y: y_top,
                        w: tile_px,
                        h: fill_h,
                    },
                    uv: uv_for_cell(water_cell).as_array(),
                },
                colors,
            );

            if is_surface {
                let phase_px = if params.reduced_motion {
                    0.0
                } else {
                    ((params.tick_accum * 2.2 + tx as f32 * 0.7).sin()) * tile_px * 0.05
                };
                batch.push_quad(
                    QuadSpec {
                        rect: ScreenRect {
                            x: sx,
                            y: y_top + phase_px,
                            w: tile_px,
                            h: tile_px * 0.35,
                        },
                        uv: wave_uv,
                    },
                    [0.92, 0.98, 1.0, 0.62],
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use game_blockheads_core::rules::CustomRules;

    use super::*;

    #[test]
    fn draw_batch_maintains_four_verts_six_indices_invariant() {
        let vp = Viewport {
            width: 800.0,
            height: 600.0,
        };
        assert_eq!(vp.px_to_ndc([0.0, 0.0]), [-1.0, 1.0]);
        assert_eq!(vp.px_to_ndc([800.0, 600.0]), [1.0, -1.0]);
        assert_eq!(vp.px_to_ndc([400.0, 300.0]), [0.0, 0.0]);

        let mut batch = DrawBatch::new(vp);
        batch.push_colored_quad(
            ScreenRect {
                x: 10.0,
                y: 20.0,
                w: 30.0,
                h: 40.0,
            },
            [1.0, 1.0, 1.0, 1.0],
        );
        batch.push_gradient_rect(
            ScreenRect {
                x: 0.0,
                y: 0.0,
                w: 100.0,
                h: 100.0,
            },
            [0.2, 0.3, 0.4, 1.0],
            [0.5, 0.6, 0.7, 1.0],
        );

        assert_eq!(batch.vertices().len(), 8);
        assert_eq!(batch.indices(), &[0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]);
    }

    #[test]
    fn corner_light_cache_matches_world_queries_across_wrap_seam() {
        let sim = Simulation::new(1337, CustomRules::standard());
        let world = sim.world();
        let bounds = VisibleBounds {
            cam_tx: 0,
            half_cols: 4,
            min_y: world.surface_base_y - 2,
            max_y: world.surface_base_y + 2,
        };
        let mut cache = CornerLightCache::new();
        cache.populate(world, bounds, 0.8);

        for ty in bounds.min_y..=bounds.max_y {
            for rel_x in -bounds.half_cols..=bounds.half_cols {
                let tx = bounds.cam_tx + rel_x;
                let corners = cache.tile_corners(tx, ty);
                assert_eq!(corners[0].rgb, world.corner_light_rgb(tx, ty, 0.8));
                assert_eq!(corners[0].ao, world.corner_ao(tx, ty));
                assert_eq!(corners[2].rgb, world.corner_light_rgb(tx + 1, ty + 1, 0.8));
                assert_eq!(corners[2].ao, world.corner_ao(tx + 1, ty + 1));
            }
        }
    }

    #[test]
    fn corner_light_cache_oob_sample_returns_fallback_without_panic_or_aliasing() {
        let sim = Simulation::new(42, CustomRules::standard());
        let world = sim.world();
        let bounds = VisibleBounds {
            cam_tx: 10,
            half_cols: 3,
            min_y: world.surface_base_y - 2,
            max_y: world.surface_base_y + 2,
        };
        let mut cache = CornerLightCache::new();
        cache.populate(world, bounds, 0.9);

        let fallback_rgb = [0.2_f32, 0.2, 0.2];
        let oob_coords = [
            (cache.origin_x - 1, cache.origin_y + 1),
            (cache.origin_x + cache.stride_x as i32, cache.origin_y),
            (cache.origin_x, cache.origin_y - 1),
            (cache.origin_x, cache.origin_y + cache.stride_y as i32),
            (i32::MIN, i32::MAX),
            (i32::MAX, i32::MIN),
        ];
        for (vx, vy) in oob_coords {
            let s = cache.sample(vx, vy);
            assert_eq!(
                s.rgb, fallback_rgb,
                "expected fallback rgb for OOB corner ({vx}, {vy})"
            );
            assert_eq!(s.ao, 1.0);
        }
    }

    #[test]
    fn receding_bevels_and_ice_precede_shoreline_fronts_and_layer4_props_while_water_covers_kelp() {
        let mut sim = Simulation::new(77, CustomRules::standard());
        let x = 20_i32;
        let y = sim.world().surface_base_y - 3;

        {
            let world = sim.world_mut();
            for ty in (y - 2)..=(y + 3) {
                for tx in (x - 1)..=(x + 4) {
                    world.edit_tile(tx, ty, TileId::Air);
                    world.set_wire_at(tx, ty, false);
                    world.set_elevator_shaft_at(tx, ty, false);
                }
            }
            // Ice with embedded CopperWire, Torch above, Stone shoreline at (x+1, y)
            world.edit_tile(x, y + 1, TileId::Ice);
            world.set_wire_at(x, y + 1, true);
            world.edit_tile(x, y, TileId::Torch);
            world.edit_tile(x + 1, y, TileId::Stone);
            // Water surface at (x+2, y+1) with WoodPlatform above and Sand shoreline at (x+3, y)
            world.edit_tile(x + 2, y + 1, TileId::Water);
            world.edit_tile(x + 2, y, TileId::WoodPlatform);
            world.edit_tile(x + 3, y, TileId::Sand);
            // Submerged Kelp with fluid level 8 at (x+2, y+2)
            world.edit_tile(x + 2, y + 2, TileId::Water);
            world.edit_tile(x + 2, y + 2, TileId::Kelp);
            assert_eq!(world.fluid_level_at(x + 2, y + 1), 8);
            assert_eq!(world.fluid_level_at(x + 2, y + 2), 8);
        }

        let vp = Viewport {
            width: 800.0,
            height: 600.0,
        };
        let tile_px = 40.0_f32;
        let cam = CameraView {
            viewport: vp,
            camera_x: (x + 2) as f32,
            camera_y: (y + 1) as f32,
            tile_px,
        };
        let bounds = VisibleBounds {
            cam_tx: x + 2,
            half_cols: 3,
            min_y: y - 1,
            max_y: y + 3,
        };
        let params = RenderFrameParams {
            day_brightness: 1.0,
            tick_accum: 0.0,
            reduced_motion: true,
        };

        let mut cache = CornerLightCache::new();
        cache.populate(sim.world(), bounds, params.day_brightness);
        let mut batch = DrawBatch::new(vp);
        push_backwalls_layer(&mut batch, &sim, &cam, bounds, &cache);
        push_solid_blocks_layer(&mut batch, &sim, &cam, bounds, &cache, &params);
        push_props_and_overlays_layer(&mut batch, &sim, &cam, bounds, &cache, &params);
        push_water_layer(&mut batch, &sim, &cam, bounds, &cache, &params);

        let to_px = |ndc: [f32; 2]| -> [f32; 2] {
            [
                (ndc[0] + 1.0) * 0.5 * vp.width,
                (1.0 - ndc[1]) * 0.5 * vp.height,
            ]
        };
        let tile_px_pos = |tx: i32, ty: i32| -> (f32, f32) {
            cam.tile_to_px(tx - bounds.cam_tx, bounds.cam_tx, ty)
        };
        let uv_of = |cell: AtlasCell| uv_for_cell(cell).as_array();
        let near = |a: f32, b: f32| (a - b).abs() < 0.75;

        let (sx_x, sy_y1) = tile_px_pos(x, y + 1);
        let (sx_x1, sy_y) = tile_px_pos(x + 1, y);
        let (sx_x2, _) = tile_px_pos(x + 2, y + 1);
        let (sx_x3, _) = tile_px_pos(x + 3, y);
        let (_, sy_y2) = tile_px_pos(x + 2, y + 2);
        let bev_x = tile_px * 0.19;
        let bev_y = -tile_px * 0.19;

        let mut ice_top_bevel = None;
        let mut ice_right_bevel = None;
        let mut water_surface_bevel = None;
        let mut stone_top_bevel = None;
        let mut sand_top_bevel = None;
        let mut stone_front = None;
        let mut sand_front = None;
        let mut ice_front = None;
        let mut torch_prop = None;
        let mut platform_prop = None;
        let mut embedded_wire = None;
        let mut kelp_prop = None;
        let mut water_surface_front = None;
        let mut water_kelp_front = None;

        for (q_idx, q) in batch.vertices().as_chunks::<4>().0.iter().enumerate() {
            let v_off = q_idx * 4;
            let uv = [q[0].uv[0], q[0].uv[1], q[2].uv[0], q[2].uv[1]];
            let p0 = to_px(q[0].pos);
            let p1 = to_px(q[1].pos);
            let p2 = to_px(q[2].pos);

            if uv == uv_of(AtlasCell::IceTop) && near(p0[0], sx_x) && near(p0[1], sy_y1) {
                ice_top_bevel = Some(v_off);
            } else if uv == uv_of(AtlasCell::Ice)
                && near(p0[0], sx_x + tile_px)
                && near(p1[0], sx_x + tile_px + bev_x)
                && near(p0[1], sy_y1)
            {
                ice_right_bevel = Some(v_off);
            } else if uv == uv_of(AtlasCell::Ice)
                && near(p0[0], sx_x)
                && near(p0[1], sy_y1)
                && near(p2[0], sx_x + tile_px)
                && near(p2[1], sy_y1 + tile_px)
            {
                ice_front = Some(v_off);
            } else if uv == uv_of(AtlasCell::WaterSurface)
                && near(p0[0], sx_x2)
                && near(p0[1], sy_y1)
                && near(p2[0], sx_x2 + tile_px + bev_x)
                && near(p2[1], sy_y1 + bev_y)
            {
                water_surface_bevel = Some(v_off);
            } else if uv == uv_of(AtlasCell::WaterSurface)
                && near(p0[0], sx_x2)
                && near(p0[1], sy_y1)
                && near(p2[0], sx_x2 + tile_px)
                && near(p2[1], sy_y1 + tile_px)
            {
                // Also verifies M5: exact tile_px width/height with zero +0.4px overlap inflation.
                assert!((p2[0] - p0[0] - tile_px).abs() < 1e-3);
                assert!((p2[1] - p0[1] - tile_px).abs() < 1e-3);
                water_surface_front = Some(v_off);
            } else if uv == uv_of(AtlasCell::Water)
                && near(p0[0], sx_x2)
                && near(p0[1], sy_y2)
            {
                assert!((p2[0] - p0[0] - tile_px).abs() < 1e-3);
                assert!((p2[1] - p0[1] - tile_px).abs() < 1e-3);
                water_kelp_front = Some(v_off);
            } else if uv == uv_of(AtlasCell::StoneTop) && near(p0[0], sx_x1) && near(p0[1], sy_y) {
                stone_top_bevel = Some(v_off);
            } else if uv == uv_of(AtlasCell::SandTop) && near(p0[0], sx_x3) && near(p0[1], sy_y) {
                sand_top_bevel = Some(v_off);
            } else if uv == uv_of(AtlasCell::Stone)
                && near(p0[0], sx_x1)
                && near(p0[1], sy_y)
            {
                stone_front = Some(v_off);
            } else if uv == uv_of(AtlasCell::Sand)
                && near(p0[0], sx_x3)
                && near(p0[1], sy_y)
            {
                sand_front = Some(v_off);
            } else if uv == uv_of(AtlasCell::Torch) && near(p0[0], sx_x) && near(p0[1], sy_y) {
                torch_prop = Some(v_off);
            } else if uv == uv_of(AtlasCell::WoodPlatform)
                && near(p0[0], sx_x2)
                && near(p0[1], sy_y)
            {
                platform_prop = Some(v_off);
            } else if uv == uv_of(AtlasCell::Kelp) && near(p0[0], sx_x2) && near(p0[1], sy_y2) {
                kelp_prop = Some(v_off);
            } else if uv == uv_of(AtlasCell::SolidWhite)
                && p0[0] >= sx_x
                && p2[0] <= sx_x + tile_px
                && p0[1] >= sy_y1
                && p2[1] <= sy_y1 + tile_px
                && (q[0].color[0] - 0.72).abs() < 0.05
            {
                embedded_wire = Some(v_off);
            }
        }

        let bevels = [
            ice_top_bevel.expect("IceTop bevel emitted"),
            ice_right_bevel.expect("Ice right bevel emitted"),
            water_surface_bevel.expect("WaterSurface bevel emitted"),
            stone_top_bevel.expect("Stone top bevel emitted"),
            sand_top_bevel.expect("Sand top bevel emitted"),
        ];
        let stone_f = stone_front.expect("Stone front emitted");
        let sand_f = sand_front.expect("Sand front emitted");
        let ice_f = ice_front.expect("Ice front emitted");
        let torch_v = torch_prop.expect("Torch prop emitted");
        let platform_v = platform_prop.expect("WoodPlatform prop emitted");
        let wire_v = embedded_wire.expect("Embedded CopperWire emitted");
        let kelp_v = kelp_prop.expect("Submerged Kelp emitted");
        let water_surf_f = water_surface_front.expect("Water surface front emitted");
        let water_kelp_f = water_kelp_front.expect("Water kelp front emitted");

        let max_bevel = bevels.into_iter().max().unwrap_or(0);
        let min_opaque_front = stone_f.min(sand_f);
        let max_opaque_front = stone_f.max(sand_f);
        let min_layer4 = torch_v.min(platform_v).min(wire_v).min(kelp_v);

        assert!(
            max_bevel < min_opaque_front,
            "all receding bevels ({max_bevel}) must precede opaque shoreline fronts ({min_opaque_front})"
        );
        assert!(
            max_opaque_front < ice_f,
            "opaque fronts ({max_opaque_front}) must precede translucent Ice front ({ice_f})"
        );
        assert!(
            ice_f < min_layer4,
            "Ice front ({ice_f}) must precede all Layer 4 props & embedded overlays ({min_layer4})"
        );
        assert!(
            kelp_v < water_kelp_f && platform_v < water_surf_f,
            "Layer 5 water front faces must follow Layer 4 submerged Kelp and props"
        );
    }

    #[test]
    fn water_under_solid_ice_or_glass_suppresses_surface_bevel_foam_and_wave_crest() {
        let mut sim = Simulation::new(91, CustomRules::standard());
        let tx = 30_i32;
        let ty = sim.world().surface_base_y - 3;

        let bounds = VisibleBounds {
            cam_tx: tx + 1,
            half_cols: 3,
            min_y: ty - 1,
            max_y: ty + 2,
        };

        {
            let world = sim.world_mut();
            for clear_y in (bounds.min_y - 1)..=(bounds.max_y + 1) {
                for clear_x in (bounds.cam_tx - bounds.half_cols - 1)
                    ..=(bounds.cam_tx + bounds.half_cols + 1)
                {
                    world.edit_tile(clear_x, clear_y, TileId::Air);
                    world.set_wire_at(clear_x, clear_y, false);
                    world.set_elevator_shaft_at(clear_x, clear_y, false);
                }
            }
            world.edit_tile(tx, ty, TileId::Ice);
            world.edit_tile(tx, ty + 1, TileId::Water);
            world.edit_tile(tx + 1, ty, TileId::GlassWindow);
            world.edit_tile(tx + 1, ty + 1, TileId::Water);
            world.edit_tile(tx + 2, ty, TileId::WoodPlatform);
            world.edit_tile(tx + 2, ty + 1, TileId::Water);

            assert_eq!(world.fluid_level_at(tx, ty), 0);
            assert_eq!(world.fluid_level_at(tx + 1, ty), 0);
            assert_eq!(world.fluid_level_at(tx + 2, ty), 0);
            assert_eq!(world.fluid_level_at(tx, ty + 1), 8);
            assert_eq!(world.fluid_level_at(tx + 1, ty + 1), 8);
            assert_eq!(world.fluid_level_at(tx + 2, ty + 1), 8);
        }

        let vp = Viewport {
            width: 800.0,
            height: 600.0,
        };
        let tile_px = 40.0_f32;
        let cam = CameraView {
            viewport: vp,
            camera_x: (tx + 1) as f32,
            camera_y: (ty + 1) as f32,
            tile_px,
        };
        let params = RenderFrameParams {
            day_brightness: 1.0,
            tick_accum: 0.75,
            reduced_motion: false,
        };

        let mut cache = CornerLightCache::new();
        cache.populate(sim.world(), bounds, params.day_brightness);
        let mut batch = DrawBatch::new(vp);
        push_backwalls_layer(&mut batch, &sim, &cam, bounds, &cache);
        push_solid_blocks_layer(&mut batch, &sim, &cam, bounds, &cache, &params);
        push_props_and_overlays_layer(&mut batch, &sim, &cam, bounds, &cache, &params);
        push_water_layer(&mut batch, &sim, &cam, bounds, &cache, &params);

        let to_px = |ndc: [f32; 2]| -> [f32; 2] {
            [
                (ndc[0] + 1.0) * 0.5 * vp.width,
                (1.0 - ndc[1]) * 0.5 * vp.height,
            ]
        };
        let tile_px_pos = |col: i32, row: i32| -> (f32, f32) {
            cam.tile_to_px(col - bounds.cam_tx, bounds.cam_tx, row)
        };
        let uv_of = |cell: AtlasCell| uv_for_cell(cell).as_array();
        let near = |a: f32, b: f32| (a - b).abs() < 0.75;

        let (sx_ice, sy_water) = tile_px_pos(tx, ty + 1);
        let (sx_glass, _) = tile_px_pos(tx + 1, ty + 1);
        let (sx_bridge, sy_bridge) = tile_px_pos(tx + 2, ty);
        let bev_x = tile_px * 0.19;
        let bev_y = -tile_px * 0.19;

        let mut ice_water_surface_bevels = 0_usize;
        let mut ice_water_surface_fronts = 0_usize;
        let mut ice_wave_crests = 0_usize;
        let mut ice_water_fronts = 0_usize;

        let mut glass_water_surface_bevels = 0_usize;
        let mut glass_water_surface_fronts = 0_usize;
        let mut glass_wave_crests = 0_usize;
        let mut glass_water_fronts = 0_usize;

        let mut bridge_bevel_v = Vec::new();
        let mut bridge_surface_front_v = Vec::new();
        let mut bridge_wave_crest_v = Vec::new();
        let mut bridge_water_fronts = 0_usize;
        let mut bridge_platform_v = None;

        for (q_idx, q) in batch.vertices().as_chunks::<4>().0.iter().enumerate() {
            let v_off = q_idx * 4;
            let uv = [q[0].uv[0], q[0].uv[1], q[2].uv[0], q[2].uv[1]];
            let p0 = to_px(q[0].pos);
            let p2 = to_px(q[2].pos);

            if uv == uv_of(AtlasCell::WoodPlatform)
                && near(p0[0], sx_bridge)
                && near(p0[1], sy_bridge)
            {
                bridge_platform_v = Some(v_off);
            } else if uv == uv_of(AtlasCell::WaterSurface) {
                let is_bevel = near(p2[1], sy_water + bev_y) && near(p2[0] - p0[0], tile_px + bev_x);
                let is_front = near(p0[1], sy_water)
                    && near(p2[0] - p0[0], tile_px)
                    && near(p2[1] - p0[1], tile_px);
                if near(p0[0], sx_ice) {
                    if is_bevel {
                        ice_water_surface_bevels += 1;
                    } else if is_front {
                        ice_water_surface_fronts += 1;
                    }
                } else if near(p0[0], sx_glass) {
                    if is_bevel {
                        glass_water_surface_bevels += 1;
                    } else if is_front {
                        glass_water_surface_fronts += 1;
                    }
                } else if near(p0[0], sx_bridge) {
                    if is_bevel {
                        bridge_bevel_v.push(v_off);
                    } else if is_front {
                        bridge_surface_front_v.push(v_off);
                    }
                }
            } else if uv == uv_of(AtlasCell::WaterWaveCrest) {
                if near(p0[0], sx_ice) {
                    ice_wave_crests += 1;
                } else if near(p0[0], sx_glass) {
                    glass_wave_crests += 1;
                } else if near(p0[0], sx_bridge) {
                    bridge_wave_crest_v.push(v_off);
                }
            } else if uv == uv_of(AtlasCell::Water)
                && near(p0[1], sy_water)
                && near(p2[0] - p0[0], tile_px)
                && near(p2[1] - p0[1], tile_px)
            {
                if near(p0[0], sx_ice) {
                    ice_water_fronts += 1;
                } else if near(p0[0], sx_glass) {
                    glass_water_fronts += 1;
                } else if near(p0[0], sx_bridge) {
                    bridge_water_fronts += 1;
                }
            }
        }

        assert_eq!(ice_water_surface_bevels, 0, "no surface bevel under Ice");
        assert_eq!(ice_water_surface_fronts, 0, "no foam surface front under Ice");
        assert_eq!(ice_wave_crests, 0, "no wave crest under Ice");
        assert_eq!(ice_water_fronts, 1, "one deep Water front quad under Ice");

        assert_eq!(glass_water_surface_bevels, 0, "no surface bevel under GlassWindow");
        assert_eq!(
            glass_water_surface_fronts, 0,
            "no foam surface front under GlassWindow"
        );
        assert_eq!(glass_wave_crests, 0, "no wave crest under GlassWindow");
        assert_eq!(
            glass_water_fronts, 1,
            "one deep Water front quad under GlassWindow"
        );

        assert_eq!(bridge_water_fronts, 0, "open surface under WoodPlatform uses WaterSurface");
        assert_eq!(bridge_bevel_v.len(), 1, "one WaterSurface bevel under WoodPlatform");
        assert_eq!(
            bridge_surface_front_v.len(),
            1,
            "one WaterSurface front quad under WoodPlatform"
        );
        assert_eq!(bridge_wave_crest_v.len(), 1, "one WaterWaveCrest under WoodPlatform");
        let platform_v = bridge_platform_v.expect("WoodPlatform prop emitted");
        assert!(
            bridge_bevel_v[0] < platform_v,
            "WaterSurface receding bevel ({}) must precede Layer 4 WoodPlatform ({platform_v})",
            bridge_bevel_v[0]
        );
        assert!(
            platform_v < bridge_surface_front_v[0],
            "Layer 4 WoodPlatform ({platform_v}) must precede Layer 5 WaterSurface front ({})",
            bridge_surface_front_v[0]
        );
        assert!(
            bridge_surface_front_v[0] < bridge_wave_crest_v[0],
            "WaterSurface front ({}) must precede WaterWaveCrest ({})",
            bridge_surface_front_v[0],
            bridge_wave_crest_v[0]
        );
    }
}
