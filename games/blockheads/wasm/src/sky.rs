use std::f32::consts::{FRAC_PI_2, TAU};

use game_blockheads_core::ids::Biome;
use game_blockheads_core::sim::Simulation;
use game_blockheads_core::world::World;

use crate::atlas::{AtlasCell, hash_f32, uv_for_cell};
use crate::renderer::{CameraView, DrawBatch, QuadSpec, RenderFrameParams, ScreenRect};

const STAR_COUNT: u32 = 96;
const PARALLAX_SEGMENTS: usize = 48;
const CLOUD_COUNT: u32 = 14;

struct DiurnalState {
    day_t: f32,
    twilight: f32,
    is_dawn: bool,
    sun_alt: f32,
    space_t: f32,
    stratosphere_t: f32,
    star_visibility: f32,
    horizon_y: f32,
    sun_screen_x: f32,
    moon_screen_x: f32,
}

#[derive(Clone, Copy)]
struct BiomeWeights {
    polar_alpine: f32,
    temperate_tropical: f32,
    desert: f32,
    ocean: f32,
}

pub fn push_celestial_sky(
    batch: &mut DrawBatch,
    sim: &Simulation,
    cam: &CameraView,
    params: &RenderFrameParams,
) {
    let world = sim.world();
    let w = cam.viewport.width;
    let h = cam.viewport.height;
    let world_w = world.width() as f32;
    let lat = continuous_latitude(cam.camera_x, world_w);
    let diurnal = compute_diurnal_state(sim, cam);
    let cam_biome = sample_biome_weights(world, cam.camera_x);

    push_sky_gradient(batch, w, h, &diurnal, cam_biome);
    push_rotating_starfield(batch, sim, cam, params, &diurnal, lat);
    push_sun_and_moon(batch, sim, cam, &diurnal, lat);
    push_mountain_parallax(batch, sim, cam, &diurnal);
    push_midground_parallax(batch, sim, cam, &diurnal);
    push_drifting_clouds(batch, sim, cam, params, &diurnal, cam_biome);
}

fn compute_diurnal_state(sim: &Simulation, cam: &CameraView) -> DiurnalState {
    let world = sim.world();
    let w = cam.viewport.width;
    let h = cam.viewport.height;
    let tod = sim.time_of_day();
    let angle = (tod - 0.25) * TAU;
    let sun_e = -angle.cos();
    let sun_alt = angle.sin();
    let day_t = smoothstep(-0.14, 0.30, sun_alt);
    let twilight = (1.0 - ((sun_alt - 0.04).abs() / 0.28).min(1.0)).powf(1.5);
    let is_dawn = tod < 0.5;

    let surf_y = world.surface_base_y as f32;
    let sky_floor = world.sky_island_floor_y as f32;
    let space_y = world.space_altitude_y as f32;
    let stratosphere_t = smoothstep(surf_y, sky_floor, cam.camera_y);
    let space_t = smoothstep(sky_floor, space_y - 4.0, cam.camera_y);
    let star_visibility = (1.0 - day_t)
        .powf(1.35)
        .max(space_t * 0.95)
        .max(stratosphere_t * 0.28)
        .clamp(0.0, 1.0);

    let horizon_y = lerp(h * 0.74, h * 0.96, space_t);
    let sun_screen_x = w * (0.5 + sun_e * 0.42);
    let moon_screen_x = w * (0.5 - sun_e * 0.42);

    DiurnalState {
        day_t,
        twilight,
        is_dawn,
        sun_alt,
        space_t,
        stratosphere_t,
        star_visibility,
        horizon_y,
        sun_screen_x,
        moon_screen_x,
    }
}

fn push_sky_gradient(
    batch: &mut DrawBatch,
    w: f32,
    h: f32,
    d: &DiurnalState,
    biome: BiomeWeights,
) {
    let noon = [
        [0.24_f32, 0.52, 0.86],
        [0.42, 0.69, 0.93],
        [0.66, 0.83, 0.96],
        [0.82, 0.91, 0.98],
    ];
    let midnight = [
        [0.03_f32, 0.05, 0.11],
        [0.05, 0.08, 0.17],
        [0.08, 0.12, 0.23],
        [0.12, 0.16, 0.28],
    ];
    let space = [
        [0.015_f32, 0.020, 0.055],
        [0.022, 0.032, 0.082],
        [0.030, 0.044, 0.108],
        [0.040, 0.058, 0.135],
    ];

    let space_blend = (d.space_t * 0.96).max(d.stratosphere_t * 0.34);
    let biome_shift = [
        biome.desert * 0.05 - biome.polar_alpine * 0.02 - biome.ocean * 0.01,
        biome.desert * 0.02 + biome.polar_alpine * 0.01 + biome.ocean * 0.02,
        -biome.desert * 0.04 + biome.polar_alpine * 0.04 + biome.ocean * 0.03,
    ];

    let mut stops = [[0.0_f32; 4]; 4];
    for i in 0..4 {
        let mut rgb = lerp_rgb(midnight[i], noon[i], d.day_t);
        if d.twilight > 0.001 {
            let weight = match i {
                0 => 0.18,
                1 => 0.45,
                2 => 0.82,
                _ => 1.0,
            } * d.twilight;
            let tint = if d.is_dawn {
                if i <= 1 {
                    [0.18, 0.06, 0.14]
                } else {
                    [0.36, 0.16, -0.10]
                }
            } else if i <= 1 {
                [0.14, 0.04, 0.16]
            } else {
                [0.40, 0.12, -0.16]
            };
            rgb[0] += tint[0] * weight;
            rgb[1] += tint[1] * weight;
            rgb[2] += tint[2] * weight;
        }
        if i >= 2 {
            let b_scale = if i == 2 { 0.5 } else { 1.0 };
            rgb[0] += biome_shift[0] * b_scale;
            rgb[1] += biome_shift[1] * b_scale;
            rgb[2] += biome_shift[2] * b_scale;
        }
        rgb = lerp_rgb(rgb, space[i], space_blend);
        stops[i] = [
            rgb[0].clamp(0.0, 1.0),
            rgb[1].clamp(0.0, 1.0),
            rgb[2].clamp(0.0, 1.0),
            1.0,
        ];
    }

    let ys = [0.0, h * 0.36, h * 0.68, h];
    for band in 0..3 {
        batch.push_gradient_rect(
            ScreenRect {
                x: 0.0,
                y: ys[band],
                w,
                h: ys[band + 1] - ys[band],
            },
            stops[band],
            stops[band + 1],
        );
    }
}

fn push_rotating_starfield(
    batch: &mut DrawBatch,
    sim: &Simulation,
    cam: &CameraView,
    params: &RenderFrameParams,
    d: &DiurnalState,
    lat: f32,
) {
    if d.star_visibility <= 0.01 {
        return;
    }
    let w = cam.viewport.width;
    let h = cam.viewport.height;
    let phi = lat * FRAC_PI_2;
    let sin_phi = phi.sin();
    let cos_phi = phi.cos();
    let polar_blend = sin_phi * sin_phi;
    let theta_sid = (sim.time_of_day() + sim.counters().days_survived as f32 * 0.015) * TAU;
    let seed = sim.world().seed;
    let spark_uv = uv_for_cell(AtlasCell::SkyStarSpark).as_array();
    let white_uv = uv_for_cell(AtlasCell::SolidWhite).as_array();

    for i in 0..STAR_COUNT {
        let ra = hash_f32(i, 1, seed) * TAU;
        let dec = (2.0 * hash_f32(i, 2, seed) - 1.0).clamp(-1.0, 1.0).asin();
        let sin_dec = dec.sin();
        let cos_dec = dec.cos();
        let hour = theta_sid - ra;
        let sin_h = hour.sin();
        let cos_h = hour.cos();

        let east = -cos_dec * sin_h;
        let north = sin_dec * cos_phi - cos_dec * cos_h * sin_phi;
        let zenith = sin_dec * sin_phi + cos_dec * cos_h * cos_phi;

        let hor_fade = smoothstep(-0.02, 0.14, zenith);
        if hor_fade <= 0.001 {
            continue;
        }

        let nx = east;
        let ny = lerp(zenith, 0.52 + 0.44 * north, polar_blend);
        let sx = w * 0.5 + nx * (w * 0.48);
        let sy = d.horizon_y - ny * (d.horizon_y - h * 0.04);
        if sx < -8.0 || sx > w + 8.0 || sy < -8.0 || sy > d.horizon_y + 4.0 {
            continue;
        }

        let twinkle = if params.reduced_motion {
            0.88
        } else {
            let speed = 1.4 + hash_f32(i, 3, seed) * 2.2;
            let phase = hash_f32(i, 4, seed) * TAU;
            0.68 + 0.32 * (params.tick_accum * speed + phase).sin()
        };

        let size = 1.6 + hash_f32(i, 5, seed) * 2.4;
        let spec_roll = i % 4;
        let rgb = match spec_roll {
            0 | 1 => [0.95_f32, 0.97, 1.00],
            2 => [0.78, 0.88, 1.00],
            _ => [1.00, 0.92, 0.76],
        };
        let alpha = (d.star_visibility * hor_fade * twinkle).clamp(0.0, 1.0);
        let (uv, draw_sz) = if size >= 3.0 {
            (spark_uv, size * 1.9)
        } else {
            (white_uv, size)
        };
        batch.push_quad(
            QuadSpec {
                rect: ScreenRect {
                    x: sx - draw_sz * 0.5,
                    y: sy - draw_sz * 0.5,
                    w: draw_sz,
                    h: draw_sz,
                },
                uv,
            },
            [rgb[0], rgb[1], rgb[2], alpha],
        );
    }
}

fn push_sun_and_moon(
    batch: &mut DrawBatch,
    sim: &Simulation,
    cam: &CameraView,
    d: &DiurnalState,
    lat: f32,
) {
    let tile_px = cam.tile_px;
    let axial = World::season_axial_tilt(sim.counters().days_survived, sim.time_of_day());
    let tilt_shift = (lat * axial * 0.12).clamp(-0.12, 0.12);
    let arc_scale = 0.72 - lat.abs() * 0.14;
    let glow_uv = uv_for_cell(AtlasCell::SkyRadialGlow).as_array();

    if d.sun_alt > -0.18 {
        let sun_x = d.sun_screen_x;
        let sun_y = d.horizon_y - (d.sun_alt * arc_scale + tilt_shift) * (d.horizon_y * 0.86);
        let sun_fade = smoothstep(-0.18, 0.04, d.sun_alt);
        let low = smoothstep(0.32, 0.0, d.sun_alt);
        let outer_rgb = lerp_rgb([1.0, 0.90, 0.56], [1.0, 0.62, 0.30], low);
        let inner_rgb = lerp_rgb([1.0, 0.95, 0.72], [1.0, 0.76, 0.44], low);

        let outer_sz = tile_px * 4.2;
        batch.push_quad(
            QuadSpec {
                rect: ScreenRect {
                    x: sun_x - outer_sz * 0.5,
                    y: sun_y - outer_sz * 0.5,
                    w: outer_sz,
                    h: outer_sz,
                },
                uv: glow_uv,
            },
            [outer_rgb[0], outer_rgb[1], outer_rgb[2], 0.26 * sun_fade],
        );

        let inner_sz = tile_px * 2.1;
        batch.push_quad(
            QuadSpec {
                rect: ScreenRect {
                    x: sun_x - inner_sz * 0.5,
                    y: sun_y - inner_sz * 0.5,
                    w: inner_sz,
                    h: inner_sz,
                },
                uv: glow_uv,
            },
            [inner_rgb[0], inner_rgb[1], inner_rgb[2], 0.45 * sun_fade],
        );

        let disc_sz = tile_px * 1.08;
        batch.push_quad(
            QuadSpec {
                rect: ScreenRect {
                    x: sun_x - disc_sz * 0.5,
                    y: sun_y - disc_sz * 0.5,
                    w: disc_sz,
                    h: disc_sz,
                },
                uv: uv_for_cell(AtlasCell::SkySunDisc).as_array(),
            },
            [1.0, 0.96, 0.86, sun_fade],
        );
    }

    let moon_alt = -d.sun_alt;
    if moon_alt > -0.18 {
        let moon_x = d.moon_screen_x;
        let moon_y = d.horizon_y - (moon_alt * arc_scale - tilt_shift) * (d.horizon_y * 0.86);
        let moon_fade = smoothstep(-0.18, 0.04, moon_alt);

        let halo_sz = tile_px * 2.5;
        batch.push_quad(
            QuadSpec {
                rect: ScreenRect {
                    x: moon_x - halo_sz * 0.5,
                    y: moon_y - halo_sz * 0.5,
                    w: halo_sz,
                    h: halo_sz,
                },
                uv: glow_uv,
            },
            [0.64, 0.78, 1.0, 0.22 * moon_fade],
        );

        let disc_sz = tile_px * 0.88;
        batch.push_quad(
            QuadSpec {
                rect: ScreenRect {
                    x: moon_x - disc_sz * 0.5,
                    y: moon_y - disc_sz * 0.5,
                    w: disc_sz,
                    h: disc_sz,
                },
                uv: uv_for_cell(AtlasCell::SkyMoonDisc).as_array(),
            },
            [0.93, 0.96, 1.0, 0.94 * moon_fade],
        );
    }
}

fn push_mountain_parallax(
    batch: &mut DrawBatch,
    sim: &Simulation,
    cam: &CameraView,
    d: &DiurnalState,
) {
    let alpha = (1.0 - d.space_t * 1.15).clamp(0.0, 1.0);
    if alpha <= 0.01 {
        return;
    }
    let world = sim.world();
    let world_w = world.width() as f32;
    let w = cam.viewport.width;
    let h = cam.viewport.height;
    let seed = world.seed;
    let p_a = 0.12_f32;
    let base_y = h * 0.56 + (world.surface_base_y as f32 - cam.camera_y) * cam.tile_px * 0.22;
    let max_peak = h * 0.26;
    let step_x = w / PARALLAX_SEGMENTS as f32;

    let sample = |seg: usize| -> (f32, f32, f32, BiomeWeights) {
        let sx = seg as f32 * step_x;
        let rel_tiles = (sx - w * 0.5) / cam.tile_px;
        let x_sample = (cam.camera_x + rel_tiles / p_a).rem_euclid(world_w);
        let theta = TAU * x_sample / world_w;
        let bw = sample_biome_weights(world, x_sample);

        let p1 = hash_f32(11, 1, seed) * TAU;
        let p2 = hash_f32(12, 2, seed) * TAU;
        let p3 = hash_f32(13, 3, seed) * TAU;
        let ridged = 1.0 - (5.0 * theta + p1).sin().abs();
        let harmonics = 0.45 * ridged
            + 0.25 * (3.0 * theta + p2).sin().mul_add(0.5, 0.5)
            + 0.18 * (7.0 * theta + p3).sin().mul_add(0.5, 0.5)
            + 0.08 * (13.0 * theta + p1 * 1.7).sin().mul_add(0.5, 0.5)
            + 0.04 * (23.0 * theta + p2 * 2.1).sin().mul_add(0.5, 0.5);

        let desert_mesa = harmonics.min(0.62) * 0.55;
        let height_scale = bw.polar_alpine * 1.15 * harmonics
            + bw.temperate_tropical * 0.88 * harmonics
            + bw.desert * desert_mesa
            + bw.ocean * 0.22 * harmonics;
        let snow_frac = bw.polar_alpine * 0.48 + bw.temperate_tropical * 0.28;
        let peak_h = max_peak * height_scale;
        (sx, base_y - peak_h, snow_frac, bw)
    };

    let mut prev = sample(0);
    for seg in 1..=PARALLAX_SEGMENTS {
        let cur = sample(seg);
        let bw = avg_biome(prev.3, cur.3);
        let day_body = mix_biome_color(
            bw,
            [0.34, 0.44, 0.58],
            [0.36, 0.48, 0.62],
            [0.62, 0.46, 0.42],
            [0.42, 0.58, 0.72],
        );
        let night_body = mix_biome_color(
            bw,
            [0.08, 0.12, 0.22],
            [0.07, 0.11, 0.19],
            [0.14, 0.11, 0.16],
            [0.07, 0.12, 0.21],
        );
        let mut body = lerp_rgb(night_body, day_body, d.day_t);
        if d.twilight > 0.01 {
            body = lerp_rgb(body, [0.58, 0.34, 0.38], d.twilight * 0.36);
        }
        let top_col = [body[0], body[1], body[2], alpha];
        let bot_col = [body[0] * 0.76, body[1] * 0.78, body[2] * 0.84, alpha];
        batch.push_trapezoid_grad(
            [[prev.0, prev.1], [cur.0, cur.1], [cur.0, h], [prev.0, h]],
            top_col,
            bot_col,
        );

        let snow_frac = (prev.2 + cur.2) * 0.5;
        if snow_frac > 0.05 {
            let cap_y0 = prev.1 + (base_y - prev.1).max(0.0) * snow_frac;
            let cap_y1 = cur.1 + (base_y - cur.1).max(0.0) * snow_frac;
            let mut snow = lerp_rgb([0.38, 0.46, 0.62], [0.94, 0.96, 1.00], d.day_t);
            if d.twilight > 0.01 {
                snow = lerp_rgb(snow, [1.0, 0.76, 0.68], d.twilight * 0.45);
            }
            batch.push_trapezoid_grad(
                [[prev.0, prev.1], [cur.0, cur.1], [cur.0, cap_y1], [prev.0, cap_y0]],
                [snow[0], snow[1], snow[2], alpha * 0.92],
                [body[0], body[1], body[2], alpha * 0.18],
            );
        }

        prev = cur;
    }
}

fn push_midground_parallax(
    batch: &mut DrawBatch,
    sim: &Simulation,
    cam: &CameraView,
    d: &DiurnalState,
) {
    let alpha = (1.0 - d.space_t * 1.25).clamp(0.0, 1.0);
    if alpha <= 0.01 {
        return;
    }
    let world = sim.world();
    let world_w = world.width() as f32;
    let w = cam.viewport.width;
    let h = cam.viewport.height;
    let seed = world.seed;
    let p_b = 0.28_f32;
    let base_y = h * 0.68 + (world.sea_level() as f32 - cam.camera_y) * cam.tile_px * 0.42;
    let hill_amp = h * 0.14;
    let step_x = w / PARALLAX_SEGMENTS as f32;

    let sample = |seg: usize| -> (f32, f32, BiomeWeights) {
        let sx = seg as f32 * step_x;
        let rel_tiles = (sx - w * 0.5) / cam.tile_px;
        let x_sample = (cam.camera_x + rel_tiles / p_b).rem_euclid(world_w);
        let theta = TAU * x_sample / world_w;
        let bw = sample_biome_weights(world, x_sample);

        let p1 = hash_f32(21, 1, seed) * TAU;
        let p2 = hash_f32(22, 2, seed) * TAU;
        let rolling = 0.52 * (6.0 * theta + p1).sin().mul_add(0.5, 0.5)
            + 0.30 * (11.0 * theta + p2).sin().mul_add(0.5, 0.5)
            + 0.18 * (19.0 * theta + p1 * 1.4).sin().mul_add(0.5, 0.5);
        let dune = 0.62 * (8.0 * theta + p2).sin().mul_add(0.5, 0.5)
            + 0.38 * (16.0 * theta + p1).sin().mul_add(0.5, 0.5);

        let height_factor = bw.temperate_tropical * rolling * 0.92
            + bw.polar_alpine * rolling * 0.85
            + bw.desert * dune * 0.68
            + bw.ocean * 0.04;
        (sx, base_y - hill_amp * height_factor, bw)
    };

    let mut prev = sample(0);
    for seg in 1..=PARALLAX_SEGMENTS {
        let cur = sample(seg);
        let bw = avg_biome(prev.2, cur.2);
        let day_top = mix_biome_color(
            bw,
            [0.64, 0.76, 0.88],
            [0.24, 0.48, 0.34],
            [0.82, 0.66, 0.40],
            [0.22, 0.52, 0.74],
        );
        let night_top = mix_biome_color(
            bw,
            [0.14, 0.20, 0.32],
            [0.06, 0.13, 0.14],
            [0.20, 0.15, 0.14],
            [0.06, 0.14, 0.24],
        );
        let mut top = lerp_rgb(night_top, day_top, d.day_t);
        if d.twilight > 0.01 {
            top = lerp_rgb(top, [0.56, 0.32, 0.30], d.twilight * 0.30);
        }
        let bot = [top[0] * 0.70, top[1] * 0.74, top[2] * 0.80];

        batch.push_trapezoid_grad(
            [[prev.0, prev.1], [cur.0, cur.1], [cur.0, h], [prev.0, h]],
            [top[0], top[1], top[2], alpha],
            [bot[0], bot[1], bot[2], alpha],
        );

        // Specular sun/moon shimmer along distant ocean horizon
        if bw.ocean > 0.35 {
            let mid_x = (prev.0 + cur.0) * 0.5;
            let (glint_x, glint_rgb, glint_vis) = if d.sun_alt > -0.06 {
                (d.sun_screen_x, [1.0, 0.90, 0.64], smoothstep(-0.06, 0.20, d.sun_alt))
            } else {
                (d.moon_screen_x, [0.80, 0.90, 1.0], smoothstep(-0.06, 0.20, -d.sun_alt))
            };
            let dist = ((mid_x - glint_x).abs() / (w * 0.14)).clamp(0.0, 1.0);
            let shimmer = (1.0 - dist * dist) * bw.ocean * glint_vis * alpha * 0.36;
            if shimmer > 0.01 {
                let top_y = (prev.1 + cur.1) * 0.5;
                batch.push_colored_quad(
                    ScreenRect {
                        x: prev.0,
                        y: top_y,
                        w: cur.0 - prev.0 + 0.5,
                        h: (h - top_y).min(cam.tile_px * 1.4),
                    },
                    [glint_rgb[0], glint_rgb[1], glint_rgb[2], shimmer],
                );
            }
        }

        prev = cur;
    }
}

fn push_drifting_clouds(
    batch: &mut DrawBatch,
    sim: &Simulation,
    cam: &CameraView,
    params: &RenderFrameParams,
    d: &DiurnalState,
    cam_biome: BiomeWeights,
) {
    let space_fade = (1.0 - d.space_t * 1.15).clamp(0.0, 1.0);
    if space_fade <= 0.01 {
        return;
    }
    let world = sim.world();
    let world_w = world.width() as f32;
    let w = cam.viewport.width;
    let h = cam.viewport.height;
    let seed = world.seed;
    let puff_a = uv_for_cell(AtlasCell::SkyCloudPuffA).as_array();
    let puff_b = uv_for_cell(AtlasCell::SkyCloudPuffB).as_array();

    let mut tint = lerp_rgb([0.28, 0.34, 0.48], [0.98, 0.97, 0.95], d.day_t);
    if d.twilight > 0.01 {
        tint = lerp_rgb(tint, [1.0, 0.68, 0.54], d.twilight * 0.55);
    }
    let desert_thin = lerp(1.0, 0.45, cam_biome.desert);

    for i in 0..CLOUD_COUNT {
        let jitter = hash_f32(i, 31, seed) * 0.72;
        let base_x = (i as f32 + jitter) * (world_w / CLOUD_COUNT as f32);
        let speed = 0.18 + hash_f32(i, 32, seed) * 0.24;
        let drift = if params.reduced_motion {
            0.0
        } else {
            params.tick_accum * speed
        };
        let wx = (base_x + drift).rem_euclid(world_w);
        let dx = world.shortest_dx(cam.camera_x, wx) * 0.40;
        let sx = w * 0.5 + dx * cam.tile_px;
        if sx < -cam.tile_px * 6.0 || sx > w + cam.tile_px * 6.0 {
            continue;
        }
        let cloud_band_t = hash_f32(i, 33, seed);
        let base_sy = h * lerp(0.10, 0.30, cloud_band_t);
        let sy = base_sy + (world.surface_base_y as f32 - cam.camera_y) * cam.tile_px * 0.28;
        if sy < -cam.tile_px * 4.0 || sy > h + cam.tile_px * 2.0 {
            continue;
        }

        let scale = 1.6 + hash_f32(i, 34, seed) * 1.4;
        let cw = cam.tile_px * 2.5 * scale;
        let ch = cam.tile_px * 1.25 * scale;
        let alpha = (0.76 * space_fade * desert_thin).clamp(0.0, 0.85);

        batch.push_quad(
            QuadSpec {
                rect: ScreenRect {
                    x: sx - cw * 0.5,
                    y: sy - ch * 0.5,
                    w: cw,
                    h: ch,
                },
                uv: puff_a,
            },
            [tint[0], tint[1], tint[2], alpha],
        );
        batch.push_quad(
            QuadSpec {
                rect: ScreenRect {
                    x: sx - cw * 0.15,
                    y: sy - ch * 0.24,
                    w: cw * 0.92,
                    h: ch * 0.76,
                },
                uv: puff_b,
            },
            [tint[0], tint[1], tint[2], alpha * 0.72],
        );
    }
}

fn continuous_latitude(camera_x: f32, world_width: f32) -> f32 {
    let u = camera_x.rem_euclid(world_width) / world_width;
    if u <= 0.5 {
        1.0 - 4.0 * u
    } else {
        -1.0 + 4.0 * (u - 0.5)
    }
}

fn sample_biome_weights(world: &World, x_sample: f32) -> BiomeWeights {
    let center = x_sample.floor() as i32;
    let mut acc = BiomeWeights {
        polar_alpine: 0.0,
        temperate_tropical: 0.0,
        desert: 0.0,
        ocean: 0.0,
    };
    let offsets = [-6_i32, -4, -2, 0, 2, 4, 6];
    let inv = 1.0 / offsets.len() as f32;
    for dx in offsets {
        match world.biome_at(center + dx) {
            Biome::Polar | Biome::Alpine => acc.polar_alpine += inv,
            Biome::Temperate | Biome::Tropical | Biome::SkyIsland | Biome::Space => {
                acc.temperate_tropical += inv
            }
            Biome::Desert => acc.desert += inv,
            Biome::Ocean => acc.ocean += inv,
        }
    }
    acc
}

fn avg_biome(a: BiomeWeights, b: BiomeWeights) -> BiomeWeights {
    BiomeWeights {
        polar_alpine: (a.polar_alpine + b.polar_alpine) * 0.5,
        temperate_tropical: (a.temperate_tropical + b.temperate_tropical) * 0.5,
        desert: (a.desert + b.desert) * 0.5,
        ocean: (a.ocean + b.ocean) * 0.5,
    }
}

fn mix_biome_color(
    bw: BiomeWeights,
    polar: [f32; 3],
    temperate: [f32; 3],
    desert: [f32; 3],
    ocean: [f32; 3],
) -> [f32; 3] {
    [
        polar[0] * bw.polar_alpine
            + temperate[0] * bw.temperate_tropical
            + desert[0] * bw.desert
            + ocean[0] * bw.ocean,
        polar[1] * bw.polar_alpine
            + temperate[1] * bw.temperate_tropical
            + desert[1] * bw.desert
            + ocean[1] * bw.ocean,
        polar[2] * bw.polar_alpine
            + temperate[2] * bw.temperate_tropical
            + desert[2] * bw.desert
            + ocean[2] * bw.ocean,
    ]
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let k = t.clamp(0.0, 1.0);
    [
        lerp(a[0], b[0], k),
        lerp(a[1], b[1], k),
        lerp(a[2], b[2], k),
    ]
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() < 1e-6 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use game_blockheads_core::rules::CustomRules;

    use super::*;
    use crate::renderer::Viewport;

    #[test]
    fn continuous_latitude_matches_world_meridian_and_wraps_cleanly() {
        let w = 384.0_f32;
        assert!((continuous_latitude(0.0, w) - 1.0).abs() < 1e-5);
        assert!((continuous_latitude(w, w) - 1.0).abs() < 1e-5);
        assert!((continuous_latitude(w * 0.125, w) - 0.5).abs() < 1e-5);
        assert!(continuous_latitude(w * 0.25, w).abs() < 1e-5);
        assert!((continuous_latitude(w * 0.5, w) + 1.0).abs() < 1e-5);
        assert!(continuous_latitude(w * 0.75, w).abs() < 1e-5);
    }

    #[test]
    fn reduced_motion_freezes_sky_vertex_output_across_tick_accum() {
        let mut sim = Simulation::new(42, CustomRules::standard());
        sim.set_time_of_day(0.05);
        let vp = Viewport {
            width: 1280.0,
            height: 720.0,
        };
        let cam = CameraView {
            viewport: vp,
            camera_x: sim.camera_x,
            camera_y: sim.camera_y,
            tile_px: 48.0,
        };

        let mut b1 = DrawBatch::new(vp);
        push_celestial_sky(
            &mut b1,
            &sim,
            &cam,
            &RenderFrameParams {
                day_brightness: sim.day_brightness(),
                tick_accum: 1.0,
                reduced_motion: true,
            },
        );

        let mut b2 = DrawBatch::new(vp);
        push_celestial_sky(
            &mut b2,
            &sim,
            &cam,
            &RenderFrameParams {
                day_brightness: sim.day_brightness(),
                tick_accum: 99.0,
                reduced_motion: true,
            },
        );

        assert_eq!(b1.vertices().len(), b2.vertices().len());
        assert_eq!(b1.indices(), b2.indices());
        for (v1, v2) in b1.vertices().iter().zip(b2.vertices().iter()) {
            assert_eq!(v1.pos, v2.pos);
            assert_eq!(v1.uv, v2.uv);
            assert_eq!(v1.color, v2.color);
        }
    }

    #[test]
    fn drifting_clouds_are_visible_at_surface_across_all_world_sizes() {
        use game_blockheads_core::rules::WorldSize;

        let puff_a_uv = uv_for_cell(AtlasCell::SkyCloudPuffA).as_array();
        let puff_b_uv = uv_for_cell(AtlasCell::SkyCloudPuffB).as_array();
        let sizes = [
            WorldSize::Quarter,
            WorldSize::Half,
            WorldSize::Standard,
            WorldSize::Large,
        ];
        let viewports = [
            Viewport {
                width: 808.0,
                height: 505.0,
            },
            Viewport {
                width: 1280.0,
                height: 720.0,
            },
        ];

        for size in sizes {
            let mut rules = CustomRules::standard();
            rules.world_size = size;
            let mut sim = Simulation::new(42, rules);
            sim.set_time_of_day(0.35);

            for vp in viewports {
                let tile_px = (vp.height / 14.5).clamp(24.0, 56.0);
                let cam = CameraView {
                    viewport: vp,
                    camera_x: sim.camera_x,
                    camera_y: sim.camera_y,
                    tile_px,
                };
                let mut batch = DrawBatch::new(vp);
                push_celestial_sky(
                    &mut batch,
                    &sim,
                    &cam,
                    &RenderFrameParams {
                        day_brightness: sim.day_brightness(),
                        tick_accum: 0.0,
                        reduced_motion: false,
                    },
                );

                let mut cloud_quads = 0_usize;
                let mut upper_sky_quads = 0_usize;
                for quad in batch.vertices().as_chunks::<4>().0 {
                    let uv = [quad[0].uv[0], quad[0].uv[1], quad[2].uv[0], quad[2].uv[1]];
                    if uv != puff_a_uv && uv != puff_b_uv {
                        continue;
                    }
                    cloud_quads += 1;
                    let y_min = quad
                        .iter()
                        .map(|v| (1.0 - v.pos[1]) * 0.5 * vp.height)
                        .fold(f32::INFINITY, f32::min);
                    let y_max = quad
                        .iter()
                        .map(|v| (1.0 - v.pos[1]) * 0.5 * vp.height)
                        .fold(f32::NEG_INFINITY, f32::max);
                    assert!(
                        y_min > -tile_px && y_max < vp.height * 0.60,
                        "cloud quad out of expected upper-sky band for {size:?} at {}x{}: [{y_min}, {y_max}]",
                        vp.width,
                        vp.height
                    );
                    let center_y = (y_min + y_max) * 0.5;
                    if center_y > 0.0 && center_y < vp.height * 0.55 {
                        upper_sky_quads += 1;
                    }
                }
                assert!(
                    cloud_quads >= 4 && upper_sky_quads >= 4,
                    "expected multiple visible surface cloud quads for {size:?} at {}x{}, got total={cloud_quads} upper={upper_sky_quads}",
                    vp.width,
                    vp.height
                );
            }

            // Ascending to Sky Islands scrolls clouds downward; deep underground culls them.
            let vp = viewports[1];
            let tile_px = (vp.height / 14.5).clamp(24.0, 56.0);
            let mut sky_batch = DrawBatch::new(vp);
            push_celestial_sky(
                &mut sky_batch,
                &sim,
                &CameraView {
                    viewport: vp,
                    camera_x: sim.camera_x,
                    camera_y: sim.world().sky_island_floor_y as f32,
                    tile_px,
                },
                &RenderFrameParams {
                    day_brightness: sim.day_brightness(),
                    tick_accum: 0.0,
                    reduced_motion: false,
                },
            );
            let sky_island_centers: Vec<f32> = sky_batch
                .vertices()
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|q| {
                    let uv = [q[0].uv[0], q[0].uv[1], q[2].uv[0], q[2].uv[1]];
                    uv == puff_a_uv || uv == puff_b_uv
                })
                .map(|q| {
                    let y0 = (1.0 - q[0].pos[1]) * 0.5 * vp.height;
                    let y2 = (1.0 - q[2].pos[1]) * 0.5 * vp.height;
                    (y0 + y2) * 0.5
                })
                .collect();
            assert!(
                !sky_island_centers.is_empty()
                    && sky_island_centers.iter().all(|&cy| cy > vp.height * 0.30),
                "expected clouds scrolled lower when viewing Sky Islands for {size:?}"
            );

            let mut deep_batch = DrawBatch::new(vp);
            push_celestial_sky(
                &mut deep_batch,
                &sim,
                &CameraView {
                    viewport: vp,
                    camera_x: sim.camera_x,
                    camera_y: (sim.world().surface_base_y + 45) as f32,
                    tile_px,
                },
                &RenderFrameParams {
                    day_brightness: sim.day_brightness(),
                    tick_accum: 0.0,
                    reduced_motion: false,
                },
            );
            let deep_clouds = deep_batch
                .vertices()
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|q| {
                    let uv = [q[0].uv[0], q[0].uv[1], q[2].uv[0], q[2].uv[1]];
                    uv == puff_a_uv || uv == puff_b_uv
                })
                .count();
            assert_eq!(
                deep_clouds, 0,
                "expected clouds culled deep underground for {size:?}"
            );
        }
    }
}
