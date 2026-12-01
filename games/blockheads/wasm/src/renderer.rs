use std::f32::consts::TAU;

use bytemuck::{Pod, Zeroable};
use game_blockheads_core::sim::Simulation;
use game_blockheads_core::types::{CreatureKind, QueuedAction, TileId, WORLD_H};
use game_blockheads_core::world::shortest_dx;
use web_sys::HtmlCanvasElement;
use wgpu::util::DeviceExt;

use crate::atlas::{
    ATLAS_SIZE, build_procedural_atlas, cell_for_backwall, cell_for_tile_front, cell_for_tile_top,
    uv_for_cell,
};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    pos: [f32; 2],
    uv: [f32; 2],
    color: [f32; 4],
}

impl Vertex {
    const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4],
    };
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
    vertices: Vec<Vertex>,
    backend_name: &'static str,
}

impl WgpuRenderer {
    pub async fn new(canvas: HtmlCanvasElement, width: u32, height: u32) -> Result<Self, String> {
        let w = width.max(1);
        let h = height.max(1);

        let instance = wgpu::util::new_instance_with_webgpu_detection(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        })
        .await;

        let surface = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
            .map_err(|e| format!("failed to create wgpu surface: {e:?}"))?;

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

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or(caps.formats[0]);

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: w,
            height: h,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
            color_space: wgpu::SurfaceColorSpace::Srgb,
        };
        surface.configure(&device, &config);

        // Upload procedural pixel-art atlas texture.
        let atlas_bytes = build_procedural_atlas();
        let tex_size = wgpu::Extent3d {
            width: ATLAS_SIZE as u32,
            height: ATLAS_SIZE as u32,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("blockheads-atlas"),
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

        let initial_cap = 32_768;
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("blockheads-vbuf"),
            contents: bytemuck::cast_slice(&vec![Vertex::zeroed(); initial_cap]),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });

        Ok(Self {
            surface,
            device,
            queue,
            config,
            pipeline,
            bind_group,
            vertex_buffer,
            vertex_capacity: initial_cap,
            vertices: Vec::with_capacity(initial_cap),
            backend_name,
        })
    }

    pub fn backend_name(&self) -> &'static str {
        self.backend_name
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if self.config.width != w || self.config.height != h {
            self.config.width = w;
            self.config.height = h;
            self.surface.configure(&self.device, &self.config);
        }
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

    fn tile_pixel_size(&self, zoom: f32) -> f32 {
        let base = (self.config.height as f32 / 14.5).clamp(24.0, 56.0);
        base * zoom.clamp(0.65, 1.85)
    }

    pub fn render(&mut self, sim: &Simulation) {
        self.vertices.clear();
        let w = self.config.width as f32;
        let h = self.config.height as f32;
        let tile_px = self.tile_pixel_size(sim.zoom);
        let day_b = sim.day_brightness();

        // 1. Sky gradient + Stars + Sun/Moon
        self.push_sky(sim, w, h, day_b);

        // Compute visible tile bounds
        let half_cols = (w / tile_px * 0.5).ceil() as i32 + 2;
        let half_rows = (h / tile_px * 0.5).ceil() as i32 + 2;
        let cam_tx = sim.camera_x.floor() as i32;
        let cam_ty = sim.camera_y.floor() as i32;
        let min_y = (cam_ty - half_rows).max(0);
        let max_y = (cam_ty + half_rows).min(WORLD_H as i32 - 1);

        // 2.5D Oblique Extrusion vector (classic top-right depth bevel!)
        let bev_x = tile_px * 0.19;
        let bev_y = -tile_px * 0.19;

        // 2. Recessed Backwalls (cave stone/dirt & player wood shelter walls)
        for ty in min_y..=max_y {
            for rel_x in -half_cols..=half_cols {
                let tx = cam_tx + rel_x;
                let tile = sim.world.tile_at(tx, ty);
                if tile.is_opaque() {
                    continue;
                }
                let bw = sim.world.backwall_at(tx, ty);
                let Some(cell) = cell_for_backwall(bw) else {
                    continue;
                };
                let (sx, sy) = world_to_px(tx as f32, ty as f32, sim, w, h, tile_px);
                let light = sim.world.light_rgb_at(tx, ty, day_b);
                let color = [light[0] * 0.54, light[1] * 0.54, light[2] * 0.56, 1.0];
                self.push_tex_quad(sx, sy, tile_px + 0.5, tile_px + 0.5, uv_for_cell(cell), color, w, h);
            }
        }

        // 3. 2.5D Oblique Extruded Solid Blocks (back-to-front: top -> bottom, left -> right)
        for ty in min_y..=max_y {
            for rel_x in -half_cols..=half_cols {
                let tx = cam_tx + rel_x;
                let tile = sim.world.tile_at(tx, ty);
                if tile == TileId::Air {
                    continue;
                }
                let (sx, sy) = world_to_px(tx as f32, ty as f32, sim, w, h, tile_px);
                let light = sim.world.light_rgb_at(tx, ty, day_b);

                if tile.is_solid() {
                    // Top depth bevel when air/non-solid sits above
                    if !sim.world.tile_at(tx, ty - 1).is_solid() {
                        let top_uv = uv_for_cell(cell_for_tile_top(tile));
                        let top_col = [
                            (light[0] * 1.15).min(1.0),
                            (light[1] * 1.15).min(1.0),
                            (light[2] * 1.15).min(1.0),
                            1.0,
                        ];
                        self.push_parallelogram(
                            [sx, sy],
                            [sx + tile_px, sy],
                            [sx + tile_px + bev_x, sy + bev_y],
                            [sx + bev_x, sy + bev_y],
                            top_uv,
                            top_col,
                            w,
                            h,
                        );
                    }

                    // Right-side depth bevel when air/non-solid sits to the right
                    if !sim.world.tile_at(tx + 1, ty).is_solid() {
                        let side_uv = uv_for_cell(cell_for_tile_front(tile));
                        let side_col = [light[0] * 0.72, light[1] * 0.72, light[2] * 0.76, 1.0];
                        self.push_parallelogram(
                            [sx + tile_px, sy],
                            [sx + tile_px + bev_x, sy + bev_y],
                            [sx + tile_px + bev_x, sy + tile_px + bev_y],
                            [sx + tile_px, sy + tile_px],
                            side_uv,
                            side_col,
                            w,
                            h,
                        );
                    }

                    // Front face
                    let front_uv = uv_for_cell(cell_for_tile_front(tile));
                    self.push_tex_quad(
                        sx,
                        sy,
                        tile_px + 0.4,
                        tile_px + 0.4,
                        front_uv,
                        [light[0], light[1], light[2], 1.0],
                        w,
                        h,
                    );
                } else {
                    // Non-solid props (trees, portal, stations, torches, ladders)
                    let cell = cell_for_tile_front(tile);
                    let mut col = [light[0], light[1], light[2], 1.0];
                    if matches!(tile, TileId::Portal | TileId::Torch | TileId::Campfire | TileId::Furnace) {
                        let flicker = 0.92 + 0.08 * (sim.tick_accum * 9.0 + tx as f32).sin();
                        col = [flicker, flicker, flicker, 1.0];
                    }
                    self.push_tex_quad(sx, sy, tile_px, tile_px, uv_for_cell(cell), col, w, h);

                    // Soft radial glow halo around Portal, Campfire, Torch
                    if matches!(tile, TileId::Portal | TileId::Campfire | TileId::Torch) {
                        let glow_col = if tile == TileId::Portal {
                            [0.48, 0.78, 1.0, 0.22]
                        } else {
                            [1.0, 0.68, 0.24, 0.18]
                        };
                        let r = tile_px * 1.35;
                        self.push_solid_quad(
                            sx + tile_px * 0.5 - r * 0.5,
                            sy + tile_px * 0.5 - r * 0.5,
                            r,
                            r,
                            glow_col,
                            w,
                            h,
                        );
                    }
                }
            }
        }

        // 4. Creatures (Dodos, Scorpions, Cave Trolls)
        for c in &sim.creatures {
            let rel_x = shortest_dx(sim.camera_x, c.x);
            if rel_x.abs() > half_cols as f32 + 1.0 {
                continue;
            }
            let sx = w * 0.5 + rel_x * tile_px;
            let sy = h * 0.5 + (c.y - sim.camera_y) * tile_px;
            let light = sim.world.light_rgb_at(c.x.floor() as i32, c.y.floor() as i32, day_b);
            self.push_creature(c.kind, sx, sy, tile_px, c.facing, c.hurt_flash > 0.0, sim.tick_accum, light, w, h);
        }

        // 5. The Blockhead character
        self.push_player(sim, w, h, tile_px, day_b);

        // 6. Action Queue outlines & Mining Progress Bar
        for (idx, action) in sim.action_queue.iter().enumerate() {
            let (tx, ty) = match *action {
                QueuedAction::Move { tx, ty }
                | QueuedAction::Mine { tx, ty }
                | QueuedAction::Place { tx, ty, .. }
                | QueuedAction::UseStation { tx, ty, .. } => (tx, ty),
                QueuedAction::Attack { creature_id } => {
                    if let Some(c) = sim.creatures.iter().find(|c| c.id == creature_id) {
                        (c.x.floor() as i32, c.y.floor() as i32)
                    } else {
                        continue;
                    }
                }
            };
            let rel_x = shortest_dx(sim.camera_x, tx as f32);
            if rel_x.abs() > half_cols as f32 + 2.0 {
                continue;
            }
            let sx = w * 0.5 + rel_x * tile_px;
            let sy = h * 0.5 + (ty as f32 - sim.camera_y) * tile_px;
            let border = if idx == 0 {
                [0.98, 0.82, 0.24, 0.95]
            } else {
                [0.95, 0.92, 0.72, 0.55]
            };
            let t = (tile_px * 0.09).max(2.0);
            self.push_solid_quad(sx, sy, tile_px, t, border, w, h);
            self.push_solid_quad(sx, sy + tile_px - t, tile_px, t, border, w, h);
            self.push_solid_quad(sx, sy, t, tile_px, border, w, h);
            self.push_solid_quad(sx + tile_px - t, sy, t, tile_px, border, w, h);

            if idx == 0 && sim.work_progress > 0.01 {
                let prog = sim.work_progress.clamp(0.0, 1.0);
                self.push_solid_quad(sx + 2.0, sy + tile_px - 7.0, tile_px - 4.0, 5.0, [0.08, 0.09, 0.12, 0.85], w, h);
                self.push_solid_quad(sx + 3.0, sy + tile_px - 6.0, (tile_px - 6.0) * prog, 3.0, [0.98, 0.78, 0.22, 1.0], w, h);
            }
        }

        // 7. Particles
        for p in &sim.particles {
            let rel_x = shortest_dx(sim.camera_x, p.x);
            if rel_x.abs() > half_cols as f32 + 1.0 {
                continue;
            }
            let sx = w * 0.5 + rel_x * tile_px;
            let sy = h * 0.5 + (p.y - sim.camera_y) * tile_px;
            let sz = p.size * tile_px;
            let alpha = (p.life / p.max_life).clamp(0.0, 1.0);
            self.push_solid_quad(
                sx - sz * 0.5,
                sy - sz * 0.5,
                sz,
                sz,
                [p.color[0], p.color[1], p.color[2], alpha],
                w,
                h,
            );
        }

        // Grow GPU vertex buffer if needed
        if self.vertices.len() > self.vertex_capacity {
            let new_cap = (self.vertices.len().next_power_of_two()).max(self.vertex_capacity * 2);
            self.vertex_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("blockheads-vbuf-grown"),
                size: (new_cap * std::mem::size_of::<Vertex>()) as wgpu::BufferAddress,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.vertex_capacity = new_cap;
        }

        if !self.vertices.is_empty() {
            self.queue
                .write_buffer(&self.vertex_buffer, 0, bytemuck::cast_slice(&self.vertices));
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
                            r: 0.08,
                            g: 0.11,
                            b: 0.16,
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

            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
            pass.draw(0..(self.vertices.len() as u32), 0..1);
        }

        self.queue.submit(std::iter::once(encoder.finish()));
        self.queue.present(frame);
    }

    fn push_sky(&mut self, sim: &Simulation, w: f32, h: f32, day_b: f32) {
        // Interpolate zenith & horizon sky colors smoothly across midnight/dawn/noon/dusk.
        let dusk_peak = (1.0 - ((day_b - 0.35).abs() * 3.0).min(1.0)).max(0.0);
        let top = [
            lerp(0.05, 0.30, day_b) + dusk_peak * 0.12,
            lerp(0.07, 0.56, day_b) + dusk_peak * 0.04,
            lerp(0.14, 0.88, day_b) - dusk_peak * 0.10,
            1.0,
        ];
        let bot = [
            lerp(0.09, 0.64, day_b) + dusk_peak * 0.28,
            lerp(0.11, 0.80, day_b) + dusk_peak * 0.10,
            lerp(0.20, 0.94, day_b) - dusk_peak * 0.18,
            1.0,
        ];
        let white_uv = uv_for_cell(0);
        let u0 = white_uv[0];
        let v0 = white_uv[1];
        let tl = Vertex { pos: [-1.0, 1.0], uv: [u0, v0], color: top };
        let tr = Vertex { pos: [1.0, 1.0], uv: [u0, v0], color: top };
        let br = Vertex { pos: [1.0, -1.0], uv: [u0, v0], color: bot };
        let bl = Vertex { pos: [-1.0, -1.0], uv: [u0, v0], color: bot };
        self.vertices.extend_from_slice(&[tl, tr, br, tl, br, bl]);

        // Stars at night (hashed scatter across upper sky)
        if day_b < 0.45 {
            let alpha = ((0.45 - day_b) / 0.45).clamp(0.0, 1.0);
            for i in 0_u32..32 {
                let hx = i.wrapping_mul(2_654_435_761) ^ 0x5A17_93E1;
                let hy = i.wrapping_mul(2_246_822_519) ^ 0x1F3B_7C29;
                let sx = ((hx & 0xFFFF) as f32 / 65535.0) * w;
                let sy = ((hy & 0xFFFF) as f32 / 65535.0) * (h * 0.52);
                let tw = 0.6 + 0.4 * (sim.tick_accum * 2.4 + i as f32).sin();
                self.push_solid_quad(sx, sy, 2.5, 2.5, [0.95, 0.96, 1.0, alpha * tw], w, h);
            }
        }

        // Orbiting Sun & Moon
        let angle = (sim.time_of_day - 0.25) * TAU;
        let sun_x = w * (0.5 - angle.cos() * 0.40);
        let sun_y = h * (0.42 - angle.sin() * 0.34);
        if angle.sin() > -0.15 {
            self.push_solid_quad(sun_x - 16.0, sun_y - 16.0, 32.0, 32.0, [1.0, 0.88, 0.42, 0.26], w, h);
            self.push_solid_quad(sun_x - 10.0, sun_y - 10.0, 20.0, 20.0, [1.0, 0.94, 0.62, 1.0], w, h);
        } else {
            let moon_x = w * (0.5 + angle.cos() * 0.40);
            let moon_y = h * (0.42 + angle.sin() * 0.34);
            self.push_solid_quad(moon_x - 9.0, moon_y - 9.0, 18.0, 18.0, [0.88, 0.92, 1.0, 0.92], w, h);
        }
    }

    fn push_player(&mut self, sim: &Simulation, w: f32, h: f32, tile_px: f32, day_b: f32) {
        let rel_x = shortest_dx(sim.camera_x, sim.player.x);
        let cx = w * 0.5 + rel_x * tile_px;
        let fy = h * 0.5 + (sim.player.y - sim.camera_y) * tile_px;
        let light = sim
            .world
            .light_rgb_at(sim.player.x.floor() as i32, sim.player.y.floor() as i32, day_b);
        let l = |r: f32, g: f32, b: f32| [r * light[0], g * light[1], b * light[2], 1.0];

        if sim.player.sleeping {
            // Tucked sleeping silhouette + floating Zzz
            self.push_solid_quad(cx - tile_px * 0.55, fy - tile_px * 0.42, tile_px * 1.1, tile_px * 0.34, l(0.76, 0.24, 0.28), w, h);
            self.push_solid_quad(cx - tile_px * 0.60, fy - tile_px * 0.52, tile_px * 0.36, tile_px * 0.36, l(0.95, 0.78, 0.62), w, h);
            let bob = (sim.tick_accum * 2.5).sin() * tile_px * 0.14;
            self.push_solid_quad(cx + tile_px * 0.15, fy - tile_px * 1.0 + bob, tile_px * 0.22, tile_px * 0.22, [0.95, 0.97, 1.0, 0.85], w, h);
            return;
        }

        let stride = if sim.player.vx.abs() > 0.2 {
            sim.player.anim_phase.sin() * tile_px * 0.16
        } else {
            0.0
        };
        let tunic = if sim.player.has_fur_coat {
            l(0.46, 0.32, 0.22)
        } else {
            l(0.24, 0.48, 0.78)
        };
        let pants = l(0.28, 0.32, 0.40);
        let skin = l(0.95, 0.77, 0.60);
        let hair = l(0.32, 0.20, 0.12);

        // Legs
        let leg_w = tile_px * 0.22;
        let leg_h = tile_px * 0.48;
        self.push_solid_quad(cx - leg_w - 1.0 + stride * 0.6, fy - leg_h, leg_w, leg_h, pants, w, h);
        self.push_solid_quad(cx + 1.0 - stride * 0.6, fy - leg_h, leg_w, leg_h, pants, w, h);

        // Torso (chunky classic Blockhead tunic)
        let body_w = tile_px * 0.54;
        let body_h = tile_px * 0.58;
        let body_y = fy - leg_h - body_h + 1.0;
        self.push_solid_quad(cx - body_w * 0.5, body_y, body_w, body_h, tunic, w, h);

        // Classic big square Blockhead head
        let head_sz = tile_px * 0.56;
        let head_y = body_y - head_sz + 1.0;
        self.push_solid_quad(cx - head_sz * 0.5, head_y, head_sz, head_sz, skin, w, h);
        self.push_solid_quad(cx - head_sz * 0.5, head_y, head_sz, head_sz * 0.28, hair, w, h);

        // Eyes facing movement/work direction
        let eye_x = cx + sim.player.facing * head_sz * 0.16;
        let eye_sz = (tile_px * 0.09).max(2.0);
        self.push_solid_quad(eye_x - eye_sz * 0.5, head_y + head_sz * 0.42, eye_sz, eye_sz, [0.12, 0.12, 0.15, 1.0], w, h);

        // Swinging arm & tool
        let swing = sim.player.swing_phase.sin() * tile_px * 0.24;
        let arm_x = cx + sim.player.facing * body_w * 0.42;
        let arm_y = body_y + body_h * 0.15 - swing.abs() * 0.4;
        self.push_solid_quad(arm_x - tile_px * 0.1, arm_y, tile_px * 0.2, tile_px * 0.42, skin, w, h);
        if sim.work_progress > 0.01 {
            let tip_x = arm_x + sim.player.facing * (tile_px * 0.26 + swing * 0.5);
            let tip_y = arm_y - tile_px * 0.06 + swing * 0.4;
            self.push_solid_quad(tip_x - tile_px * 0.08, tip_y, tile_px * 0.24, tile_px * 0.12, l(0.76, 0.80, 0.86), w, h);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push_creature(
        &mut self,
        kind: CreatureKind,
        cx: f32,
        ty_top: f32,
        tile_px: f32,
        facing: f32,
        hurt: bool,
        time: f32,
        light: [f32; 3],
        w: f32,
        h: f32,
    ) {
        let fy = ty_top + tile_px;
        let tint = |r: f32, g: f32, b: f32| {
            if hurt {
                [1.0, 0.35, 0.35, 1.0]
            } else {
                [r * light[0], g * light[1], b * light[2], 1.0]
            }
        };
        let bob = (time * 4.0 + cx * 0.05).sin().abs() * tile_px * 0.06;

        match kind {
            CreatureKind::Dodo => {
                // Plump classic Blockheads Dodo bird
                let bw = tile_px * 0.68;
                let bh = tile_px * 0.46;
                self.push_solid_quad(cx - bw * 0.5, fy - bh - tile_px * 0.20 - bob, bw, bh, tint(0.46, 0.54, 0.62), w, h);
                self.push_solid_quad(cx + facing * bw * 0.36 - tile_px * 0.14, fy - bh - tile_px * 0.44 - bob, tile_px * 0.30, tile_px * 0.30, tint(0.56, 0.64, 0.72), w, h);
                self.push_solid_quad(cx + facing * bw * 0.62 - tile_px * 0.06, fy - bh - tile_px * 0.32 - bob, tile_px * 0.20, tile_px * 0.12, tint(0.92, 0.74, 0.26), w, h);
                self.push_solid_quad(cx - tile_px * 0.14, fy - tile_px * 0.22, tile_px * 0.08, tile_px * 0.22, tint(0.86, 0.64, 0.22), w, h);
                self.push_solid_quad(cx + tile_px * 0.08, fy - tile_px * 0.22, tile_px * 0.08, tile_px * 0.22, tint(0.86, 0.64, 0.22), w, h);
            }
            CreatureKind::Scorpion => {
                let bw = tile_px * 0.74;
                let bh = tile_px * 0.28;
                self.push_solid_quad(cx - bw * 0.5, fy - bh - tile_px * 0.08, bw, bh, tint(0.68, 0.44, 0.18), w, h);
                self.push_solid_quad(cx - facing * bw * 0.46, fy - bh - tile_px * 0.42, tile_px * 0.16, tile_px * 0.40, tint(0.54, 0.32, 0.14), w, h);
                self.push_solid_quad(cx - facing * bw * 0.32, fy - bh - tile_px * 0.48, tile_px * 0.18, tile_px * 0.14, tint(0.92, 0.24, 0.22), w, h);
            }
            CreatureKind::CaveTroll => {
                // Big mossy subterranean Cave Troll with glowing amber eyes
                let bw = tile_px * 0.86;
                let bh = tile_px * 1.15;
                self.push_solid_quad(cx - bw * 0.5, fy - bh - bob, bw, bh, tint(0.28, 0.42, 0.38), w, h);
                self.push_solid_quad(cx - bw * 0.38, fy - bh - tile_px * 0.36 - bob, bw * 0.76, tile_px * 0.44, tint(0.34, 0.50, 0.44), w, h);
                self.push_solid_quad(cx + facing * tile_px * 0.12, fy - bh - tile_px * 0.22 - bob, tile_px * 0.14, tile_px * 0.12, [1.0, 0.78, 0.20, 1.0], w, h);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push_solid_quad(&mut self, x: f32, y: f32, qw: f32, qh: f32, color: [f32; 4], w: f32, h: f32) {
        self.push_tex_quad(x, y, qw, qh, uv_for_cell(0), color, w, h);
    }

    #[allow(clippy::too_many_arguments)]
    fn push_tex_quad(&mut self, x: f32, y: f32, qw: f32, qh: f32, uv: [f32; 4], color: [f32; 4], w: f32, h: f32) {
        let p0 = px_to_ndc(x, y, w, h);
        let p1 = px_to_ndc(x + qw, y, w, h);
        let p2 = px_to_ndc(x + qw, y + qh, w, h);
        let p3 = px_to_ndc(x, y + qh, w, h);
        let v0 = Vertex { pos: p0, uv: [uv[0], uv[1]], color };
        let v1 = Vertex { pos: p1, uv: [uv[2], uv[1]], color };
        let v2 = Vertex { pos: p2, uv: [uv[2], uv[3]], color };
        let v3 = Vertex { pos: p3, uv: [uv[0], uv[3]], color };
        self.vertices.extend_from_slice(&[v0, v1, v2, v0, v2, v3]);
    }

    #[allow(clippy::too_many_arguments)]
    fn push_parallelogram(
        &mut self,
        a: [f32; 2],
        b: [f32; 2],
        c: [f32; 2],
        d: [f32; 2],
        uv: [f32; 4],
        color: [f32; 4],
        w: f32,
        h: f32,
    ) {
        let v0 = Vertex { pos: px_to_ndc(a[0], a[1], w, h), uv: [uv[0], uv[1]], color };
        let v1 = Vertex { pos: px_to_ndc(b[0], b[1], w, h), uv: [uv[2], uv[1]], color };
        let v2 = Vertex { pos: px_to_ndc(c[0], c[1], w, h), uv: [uv[2], uv[3]], color };
        let v3 = Vertex { pos: px_to_ndc(d[0], d[1], w, h), uv: [uv[0], uv[3]], color };
        self.vertices.extend_from_slice(&[v0, v1, v2, v0, v2, v3]);
    }
}

fn world_to_px(wx: f32, wy: f32, sim: &Simulation, w: f32, h: f32, tile_px: f32) -> (f32, f32) {
    let rel_x = shortest_dx(sim.camera_x, wx);
    let sx = w * 0.5 + rel_x * tile_px;
    let sy = h * 0.5 + (wy - sim.camera_y) * tile_px;
    (sx, sy)
}

fn px_to_ndc(x: f32, y: f32, w: f32, h: f32) -> [f32; 2] {
    [(x / w) * 2.0 - 1.0, 1.0 - (y / h) * 2.0]
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
