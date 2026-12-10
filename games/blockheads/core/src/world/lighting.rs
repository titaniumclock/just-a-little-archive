use std::collections::VecDeque;

use crate::ids::{BackwallId, TileId};
use crate::world::World;

pub const MAX_LIGHT: u8 = 15;
pub const LIGHT_RADIUS: i32 = 15;
pub const SOLID_LIGHT_COST: u8 = 3;
pub const AIR_BLOCK_LIGHT_COST: u8 = 1;
pub const AIR_SKY_LIGHT_COST: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirtyRect {
    pub cx: i32,
    pub cy: i32,
    pub half_w: i32,
    pub half_h: i32,
}

impl World {
    pub fn mark_light_dirty(&mut self, tx: i32, ty: i32) {
        self.dirty_light_rects.push(DirtyRect {
            cx: self.wrap_x(tx) as i32,
            cy: ty.clamp(0, self.height as i32 - 1),
            half_w: 1,
            half_h: 1,
        });
    }

    pub fn flush_dirty_lighting(&mut self) {
        if self.dirty_light_rects.is_empty() {
            return;
        }
        let rects = std::mem::take(&mut self.dirty_light_rects);
        if rects.len() > 24 {
            self.recompute_lighting_full();
            return;
        }
        for rect in rects {
            self.recompute_light_region(rect.cx, rect.cy, rect.half_w.max(rect.half_h));
        }
    }

    pub fn recompute_lighting_full(&mut self) {
        self.dirty_light_rects.clear();
        self.sky_light.fill(0);
        self.warm_light.fill(0);
        self.cool_light.fill(0);
        self.block_light.fill(0);

        let w = self.width;
        let h = self.height;

        let mut sky_queue = VecDeque::new();
        let mut warm_queue = VecDeque::new();
        let mut cool_queue = VecDeque::new();

        for x in 0..w {
            let mut beam = MAX_LIGHT;
            for y in 0..h {
                let idx = y * w + x;
                let tile = TileId::from_u8(self.tiles[idx]);
                let bw = BackwallId::from_u8(self.backwalls[idx]);

                let emit = tile.light_emission();
                if emit > 0 {
                    if tile.is_cool_light() {
                        self.cool_light[idx] = emit;
                        cool_queue.push_back((x, y, emit));
                    } else {
                        self.warm_light[idx] = emit;
                        warm_queue.push_back((x, y, emit));
                    }
                }

                if beam == 0 {
                    continue;
                }

                if tile.is_opaque() {
                    self.sky_light[idx] = beam;
                    sky_queue.push_back((x, y, beam));
                    beam = 0;
                    continue;
                }

                let cell_beam = vertical_beam_step(tile, bw, beam);
                self.sky_light[idx] = cell_beam;
                sky_queue.push_back((x, y, cell_beam));
                beam = cell_beam;
            }
        }

        propagate_sky_bfs(self, &mut sky_queue, None);
        propagate_block_bfs(self, true, &mut warm_queue, None);
        propagate_block_bfs(self, false, &mut cool_queue, None);

        for i in 0..(w * h) {
            self.block_light[i] = self.warm_light[i].max(self.cool_light[i]);
        }
    }

    /// Wrap-safe localized dirty-region relight producing results byte-identical to `recompute_lighting_full`.
    pub fn recompute_light_region(&mut self, cx: i32, cy: i32, edit_radius: i32) {
        let w = self.width;
        let h = self.height;
        let cx_w = self.wrap_x(cx) as i32;
        let cy_c = cy.clamp(0, h as i32 - 1);
        let edit_r = edit_radius.max(0);
        let inner_half_x = edit_r.saturating_add(LIGHT_RADIUS);

        if inner_half_x.saturating_mul(2).saturating_add(2) >= w as i32 {
            self.recompute_lighting_full();
            return;
        }

        // Skylight vertical range: any edit in [cx - edit_r..=cx + edit_r] can alter direct
        // vertical skylight below it all the way to the bottom of the column, so sweep full Y
        // for the narrow horizontal window (2 * inner_half_x + 1 columns).
        let sky_y_lo = 0_usize;
        let sky_y_hi = h - 1;

        let blk_y_lo = cy_c.saturating_sub(inner_half_x).max(0) as usize;
        let blk_y_hi = cy_c.saturating_add(inner_half_x).min(h as i32 - 1) as usize;

        // 1. Clear interior sky and block light windows.
        for dx in -inner_half_x..=inner_half_x {
            let x = self.wrap_x(cx_w + dx);
            for y in sky_y_lo..=sky_y_hi {
                self.sky_light[y * w + x] = 0;
            }
            for y in blk_y_lo..=blk_y_hi {
                let idx = y * w + x;
                self.warm_light[idx] = 0;
                self.cool_light[idx] = 0;
                self.block_light[idx] = 0;
            }
        }

        let mut sky_queue = VecDeque::new();
        let mut warm_queue = VecDeque::new();
        let mut cool_queue = VecDeque::new();

        // 2. Re-seed interior vertical skylight beams and interior block emitters.
        for dx in -inner_half_x..=inner_half_x {
            let x = self.wrap_x(cx_w + dx);
            let mut beam = MAX_LIGHT;
            for y in 0..h {
                let idx = y * w + x;
                let tile = TileId::from_u8(self.tiles[idx]);
                let bw = BackwallId::from_u8(self.backwalls[idx]);

                if y >= blk_y_lo && y <= blk_y_hi {
                    let emit = tile.light_emission();
                    if emit > 0 {
                        if tile.is_cool_light() {
                            self.cool_light[idx] = emit;
                            cool_queue.push_back((x, y, emit));
                        } else {
                            self.warm_light[idx] = emit;
                            warm_queue.push_back((x, y, emit));
                        }
                    }
                }

                if beam == 0 {
                    continue;
                }
                if tile.is_opaque() {
                    self.sky_light[idx] = beam;
                    sky_queue.push_back((x, y, beam));
                    beam = 0;
                    continue;
                }
                let cell_beam = vertical_beam_step(tile, bw, beam);
                self.sky_light[idx] = cell_beam;
                sky_queue.push_back((x, y, cell_beam));
                beam = cell_beam;
            }
        }

        // 3. Seed 1-tile outer perimeter inflow boundaries (exact invariant: distance >= 16 from edit).
        let left_x = self.wrap_x(cx_w - inner_half_x - 1);
        let right_x = self.wrap_x(cx_w + inner_half_x + 1);

        for &bx in &[left_x, right_x] {
            for y in sky_y_lo..=sky_y_hi {
                let s = self.sky_light[y * w + bx];
                if s > 0 {
                    sky_queue.push_back((bx, y, s));
                }
            }
            for y in blk_y_lo..=blk_y_hi {
                let idx = y * w + bx;
                let wl = self.warm_light[idx];
                if wl > 0 {
                    warm_queue.push_back((bx, y, wl));
                }
                let cl = self.cool_light[idx];
                if cl > 0 {
                    cool_queue.push_back((bx, y, cl));
                }
            }
        }

        if blk_y_lo > 0 {
            let top_y = blk_y_lo - 1;
            for dx in -inner_half_x..=inner_half_x {
                let x = self.wrap_x(cx_w + dx);
                let idx = top_y * w + x;
                if self.warm_light[idx] > 0 {
                    warm_queue.push_back((x, top_y, self.warm_light[idx]));
                }
                if self.cool_light[idx] > 0 {
                    cool_queue.push_back((x, top_y, self.cool_light[idx]));
                }
            }
        }
        if blk_y_hi + 1 < h {
            let bot_y = blk_y_hi + 1;
            for dx in -inner_half_x..=inner_half_x {
                let x = self.wrap_x(cx_w + dx);
                let idx = bot_y * w + x;
                if self.warm_light[idx] > 0 {
                    warm_queue.push_back((x, bot_y, self.warm_light[idx]));
                }
                if self.cool_light[idx] > 0 {
                    cool_queue.push_back((x, bot_y, self.cool_light[idx]));
                }
            }
        }

        let sky_bounds = Some(BfsBounds {
            cx: cx_w,
            half_x: inner_half_x,
            y_lo: sky_y_lo,
            y_hi: sky_y_hi,
        });
        let blk_bounds = Some(BfsBounds {
            cx: cx_w,
            half_x: inner_half_x,
            y_lo: blk_y_lo,
            y_hi: blk_y_hi,
        });

        propagate_sky_bfs(self, &mut sky_queue, sky_bounds);
        propagate_block_bfs(self, true, &mut warm_queue, blk_bounds);
        propagate_block_bfs(self, false, &mut cool_queue, blk_bounds);

        for dx in -inner_half_x..=inner_half_x {
            let x = self.wrap_x(cx_w + dx);
            for y in blk_y_lo..=blk_y_hi {
                let idx = y * w + x;
                self.block_light[idx] = self.warm_light[idx].max(self.cool_light[idx]);
            }
        }
    }

    pub fn light_rgb_at(&self, x: i32, y: i32, day_brightness: f32) -> [f32; 3] {
        if y < 0 {
            return [
                0.14 + 0.86 * day_brightness,
                0.16 + 0.84 * day_brightness,
                0.24 + 0.76 * day_brightness,
            ];
        }
        if y >= self.height as i32 {
            return [0.04, 0.04, 0.06];
        }
        let idx = y as usize * self.width + self.wrap_x(x);
        let sky = (self.sky_light[idx] as f32 / MAX_LIGHT as f32) * (0.14 + 0.86 * day_brightness);
        let warm = self.warm_light[idx] as f32 / MAX_LIGHT as f32;
        let cool = self.cool_light[idx] as f32 / MAX_LIGHT as f32;

        let r = (sky * (0.74 + 0.26 * day_brightness) + warm * 1.05 + cool * 0.50).clamp(0.05, 1.08);
        let g = (sky * (0.80 + 0.20 * day_brightness) + warm * 0.86 + cool * 0.86).clamp(0.05, 1.05);
        let b = (sky * (0.96 + 0.04 * day_brightness) + warm * 0.54 + cool * 1.08).clamp(0.07, 1.08);
        [r, g, b]
    }

    pub fn corner_light_rgb(&self, vx: i32, vy: i32, day_brightness: f32) -> [f32; 3] {
        let vx_w = self.wrap_x(vx) as i32;
        let vy_prev = vy.saturating_sub(1);
        let samples = [
            self.light_rgb_at(vx_w - 1, vy_prev, day_brightness),
            self.light_rgb_at(vx_w, vy_prev, day_brightness),
            self.light_rgb_at(vx_w - 1, vy, day_brightness),
            self.light_rgb_at(vx_w, vy, day_brightness),
        ];
        [
            (samples[0][0] + samples[1][0] + samples[2][0] + samples[3][0]) * 0.25,
            (samples[0][1] + samples[1][1] + samples[2][1] + samples[3][1]) * 0.25,
            (samples[0][2] + samples[1][2] + samples[2][2] + samples[3][2]) * 0.25,
        ]
    }

    pub fn corner_ao(&self, vx: i32, vy: i32) -> f32 {
        let vx_w = self.wrap_x(vx) as i32;
        let vy_prev = vy.saturating_sub(1);
        let coords = [(vx_w - 1, vy_prev), (vx_w, vy_prev), (vx_w - 1, vy), (vx_w, vy)];
        let solid_count = coords
            .into_iter()
            .filter(|&(tx, ty)| self.tile_at(tx, ty).is_opaque())
            .count();
        [1.00, 0.96, 0.90, 0.83, 0.78][solid_count]
    }
}

#[derive(Clone, Copy)]
struct BfsBounds {
    cx: i32,
    half_x: i32,
    y_lo: usize,
    y_hi: usize,
}

impl BfsBounds {
    fn contains(self, world: &World, x: usize, y: usize) -> bool {
        y >= self.y_lo && y <= self.y_hi && world.angular_dist(x as i32, self.cx) <= self.half_x
    }
}

fn vertical_beam_step(tile: TileId, bw: BackwallId, beam: u8) -> u8 {
    if matches!(tile, TileId::GlassWindow | TileId::BlackGlass) {
        return beam;
    }
    if tile == TileId::Air {
        if bw.transmits_full_skylight() {
            return beam;
        }
        return beam.min(11);
    }
    if tile.is_foliage() || matches!(tile, TileId::Water | TileId::Ice) {
        return beam.saturating_sub(1);
    }
    if bw.transmits_full_skylight() {
        beam
    } else {
        beam.min(11)
    }
}

fn propagate_sky_bfs(
    world: &mut World,
    queue: &mut VecDeque<(usize, usize, u8)>,
    bounds: Option<BfsBounds>,
) {
    let w = world.width;
    let h = world.height;

    while let Some((x, y, light)) = queue.pop_front() {
        if light <= 1 {
            continue;
        }
        let neighbors = [
            ((x + w - 1) % w, y),
            ((x + 1) % w, y),
            (x, y.saturating_sub(1)),
            (x, (y + 1).min(h - 1)),
        ];

        for (nx, ny) in neighbors {
            if nx == x && ny == y {
                continue;
            }
            if let Some(b) = bounds
                && !b.contains(world, nx, ny)
            {
                continue;
            }
            let nidx = ny * w + nx;
            let ntile = TileId::from_u8(world.tiles[nidx]);
            let cost = if ntile.is_opaque() {
                SOLID_LIGHT_COST
            } else if matches!(ntile, TileId::GlassWindow | TileId::BlackGlass) {
                1
            } else {
                AIR_SKY_LIGHT_COST
            };
            let next_light = light.saturating_sub(cost);
            if next_light > world.sky_light[nidx] {
                world.sky_light[nidx] = next_light;
                queue.push_back((nx, ny, next_light));
            }
        }
    }
}

fn propagate_block_bfs(
    world: &mut World,
    is_warm: bool,
    queue: &mut VecDeque<(usize, usize, u8)>,
    bounds: Option<BfsBounds>,
) {
    let w = world.width;
    let h = world.height;

    while let Some((x, y, light)) = queue.pop_front() {
        if light <= 1 {
            continue;
        }
        let neighbors = [
            ((x + w - 1) % w, y),
            ((x + 1) % w, y),
            (x, y.saturating_sub(1)),
            (x, (y + 1).min(h - 1)),
        ];

        for (nx, ny) in neighbors {
            if nx == x && ny == y {
                continue;
            }
            if let Some(b) = bounds
                && !b.contains(world, nx, ny)
            {
                continue;
            }
            let nidx = ny * w + nx;
            let ntile = TileId::from_u8(world.tiles[nidx]);
            let cost = if ntile.is_opaque() {
                SOLID_LIGHT_COST
            } else {
                AIR_BLOCK_LIGHT_COST
            };
            let next_light = light.saturating_sub(cost);
            let channel = if is_warm {
                &mut world.warm_light
            } else {
                &mut world.cool_light
            };
            if next_light > channel[nidx] {
                channel[nidx] = next_light;
                queue.push_back((nx, ny, next_light));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{CustomRules, WorldSize};

    #[test]
    fn dirty_region_lighting_matches_full_recompute_across_wrap_seam_and_sky() {
        let mut rules = CustomRules::standard();
        rules.world_size = WorldSize::Quarter;
        let mut world = World::generate(2026, &rules);

        let w = world.width() as i32;
        let sy0 = world.origin_surface_y_at(0);
        let sy_spawn = world.origin_surface_y_at(world.spawn_x);

        let edits = [
            (0, sy0 - 1, TileId::Torch),
            (w - 1, sy0 - 2, TileId::Stone),
            (0, sy0 + 2, TileId::IceTorch),
            (world.spawn_x + 3, sy_spawn - 1, TileId::GlassWindow),
            (world.spawn_x + 3, sy_spawn - 6, TileId::Stone),
            (w - 1, sy0 - 2, TileId::Air),
        ];

        for (tx, ty, tile) in edits {
            world.edit_tile(tx, ty, tile);
            world.flush_dirty_lighting();

            let expected_sky = world.sky_light.clone();
            let expected_warm = world.warm_light.clone();
            let expected_cool = world.cool_light.clone();
            let expected_block = world.block_light.clone();

            world.recompute_lighting_full();
            assert_eq!(expected_sky, world.sky_light, "sky_light mismatch at ({tx}, {ty})");
            assert_eq!(expected_warm, world.warm_light, "warm_light mismatch at ({tx}, {ty})");
            assert_eq!(expected_cool, world.cool_light, "cool_light mismatch at ({tx}, {ty})");
            assert_eq!(expected_block, world.block_light, "block_light mismatch at ({tx}, {ty})");
        }
    }

    #[test]
    fn optical_rules_solid_penetration_glass_skylight_ice_torch_and_corner_wrap() {
        let mut rules = CustomRules::standard();
        rules.world_size = WorldSize::Quarter;
        let mut world = World::generate(17, &rules);
        let sy = world.origin_surface_y_at(world.spawn_x);

        // 1. Solid-earth penetration 4-5 blocks from lit air
        let wall_x = world.spawn_x + 4;
        for dy in 0..8 {
            world.set_tile(wall_x, sy + dy, TileId::Stone);
        }
        world.set_tile(wall_x - 1, sy, TileId::Air);
        world.recompute_lighting_full();

        // Top face at sy gets 15, then depths 1..=4 below receive 12, 9, 6, 3, and depth 5 is 0.
        assert_eq!(world.sky_light_at(wall_x, sy + 1), 12);
        assert_eq!(world.sky_light_at(wall_x, sy + 2), 9);
        assert_eq!(world.sky_light_at(wall_x, sy + 3), 6);
        assert_eq!(world.sky_light_at(wall_x, sy + 4), 3);
        assert_eq!(world.sky_light_at(wall_x, sy + 5), 0);

        // 2. GlassWindow transmits full skylight while solid and sheltered
        let gx = world.spawn_x + 10;
        let gsy = world.origin_surface_y_at(gx);
        for y in 0..gsy {
            world.set_tile(gx, y, TileId::Air);
        }
        world.set_tile(gx, gsy - 3, TileId::GlassWindow);
        world.recompute_lighting_full();
        assert!(TileId::GlassWindow.is_solid());
        assert!(world.is_sheltered_at(gx, gsy - 1));
        assert_eq!(world.sky_light_at(gx, gsy - 1), MAX_LIGHT);

        // 3. IceTorch emits cool light AND cools ambient temperature
        let ix = world.spawn_x - 3;
        let isy = world.origin_surface_y_at(ix);
        let temp_before = world.ambient_temperature_c(ix, isy - 1, 0.9, 0.0, &rules);
        world.edit_tile(ix, isy - 1, TileId::IceTorch);
        world.flush_dirty_lighting();
        assert_eq!(world.cool_light_at(ix, isy - 1), 13);
        assert_eq!(world.block_light_at(ix, isy - 1), 13);
        let temp_after = world.ambient_temperature_c(ix, isy - 1, 0.9, 0.0, &rules);
        assert!(temp_after < temp_before - 10.0);

        // 4. corner_light_rgb wraps cleanly across x = 0 / width - 1
        let c = world.corner_light_rgb(0, sy - 1, 1.0);
        let a0 = world.light_rgb_at(world.width() as i32 - 1, sy - 2, 1.0);
        let a1 = world.light_rgb_at(0, sy - 2, 1.0);
        let a2 = world.light_rgb_at(world.width() as i32 - 1, sy - 1, 1.0);
        let a3 = world.light_rgb_at(0, sy - 1, 1.0);
        for ch in 0..3 {
            let mean = (a0[ch] + a1[ch] + a2[ch] + a3[ch]) * 0.25;
            assert!((c[ch] - mean).abs() < 1e-5);
        }
    }

    #[test]
    fn dirty_region_lighting_matches_full_on_emitter_removal_deep_shaft_and_tall_gem_tree() {
        let mut rules = CustomRules::standard();
        rules.world_size = WorldSize::Quarter;
        let mut world = World::generate(2026, &rules);
        let w = world.width() as i32;
        let h = world.height() as i32;
        let sy0 = world.origin_surface_y_at(0);

        let assert_lighting_matches_full = |world: &mut World, label: &str| {
            let inc_sky = world.sky_light.clone();
            let inc_warm = world.warm_light.clone();
            let inc_cool = world.cool_light.clone();
            let inc_block = world.block_light.clone();
            world.recompute_lighting_full();
            assert_eq!(inc_sky, world.sky_light, "sky_light mismatch: {label}");
            assert_eq!(inc_warm, world.warm_light, "warm_light mismatch: {label}");
            assert_eq!(inc_cool, world.cool_light, "cool_light mismatch: {label}");
            assert_eq!(inc_block, world.block_light, "block_light mismatch: {label}");
        };

        // 1. Wrap-seam Torch and IceTorch add + remove
        world.edit_tile(0, sy0 - 1, TileId::Torch);
        world.edit_tile(w - 1, sy0 + 2, TileId::IceTorch);
        world.flush_dirty_lighting();
        assert_lighting_matches_full(&mut world, "wrap-seam emitter add");

        world.edit_tile(0, sy0 - 1, TileId::Air);
        world.edit_tile(w - 1, sy0 + 2, TileId::Air);
        world.flush_dirty_lighting();
        assert_lighting_matches_full(&mut world, "wrap-seam emitter removal");

        // 2. Deep vertical shaft dig, stone seal, and GlassWindow skylight at x = 0
        for y in 0..(h - 4) {
            world.edit_tile(0, y, TileId::Air);
        }
        world.flush_dirty_lighting();
        assert_lighting_matches_full(&mut world, "deep shaft dig");

        world.edit_tile(0, sy0 - 2, TileId::Stone);
        world.flush_dirty_lighting();
        assert_lighting_matches_full(&mut world, "deep shaft stone seal");

        world.edit_tile(0, sy0 - 2, TileId::GlassWindow);
        world.flush_dirty_lighting();
        assert_lighting_matches_full(&mut world, "deep shaft glass window");

        // 3. Tall 35-block WoodTrunk + glowing DiamondLeaves felling
        let tx = world.spawn_x + 2;
        let sy = world.origin_surface_y_at(tx);
        for dy in 1..=35 {
            world.set_tile(tx, sy - dy, TileId::WoodTrunk);
        }
        for dx in -1..=1 {
            world.set_tile(tx + dx, sy - 36, TileId::DiamondLeaves);
        }
        world.recompute_lighting_full();
        let drops = world.harvest_flora_at(tx, sy - 1);
        assert!(!drops.is_empty());
        world.flush_dirty_lighting();
        assert_lighting_matches_full(&mut world, "tall DiamondLeaves tree felling");

        // 4. Wrap-seam 30-block WoodTrunk + glowing RubyLeaves felling at x = 0
        let base_y = sy0.max(35);
        for dy in 1..=30 {
            world.set_tile(0, base_y - dy, TileId::WoodTrunk);
        }
        world.set_tile(w - 1, base_y - 31, TileId::RubyLeaves);
        world.set_tile(0, base_y - 31, TileId::RubyLeaves);
        world.set_tile(1, base_y - 31, TileId::RubyLeaves);
        world.recompute_lighting_full();
        let seam_drops = world.harvest_flora_at(0, base_y - 1);
        assert!(!seam_drops.is_empty());
        world.flush_dirty_lighting();
        assert_lighting_matches_full(&mut world, "wrap-seam tall RubyLeaves tree felling");
    }

    #[test]
    fn overflow_free_wrapped_x_offset_and_recompute_light_region() {
        use crate::ids::WrappedX;

        let x = WrappedX::from_i32(10, 192);
        let hi = x.offset(i32::MAX, 192);
        let lo = x.offset(i32::MIN, 192);
        assert_eq!(hi.as_i32(), (10_i64 + i32::MAX as i64).rem_euclid(192) as i32);
        assert_eq!(lo.as_i32(), (10_i64 + i32::MIN as i64).rem_euclid(192) as i32);

        let mut rules = CustomRules::standard();
        rules.world_size = WorldSize::Quarter;
        let mut world = World::generate(2026, &rules);
        world.recompute_light_region(0, 50, i32::MAX);
        world.recompute_light_region(i32::MIN, i32::MAX, i32::MIN);

        let expected_sky = world.sky_light.clone();
        let expected_warm = world.warm_light.clone();
        let expected_cool = world.cool_light.clone();
        let expected_block = world.block_light.clone();
        world.recompute_lighting_full();
        assert_eq!(expected_sky, world.sky_light);
        assert_eq!(expected_warm, world.warm_light);
        assert_eq!(expected_cool, world.cool_light);
        assert_eq!(expected_block, world.block_light);
    }

    #[test]
    fn d12_black_glass_transmits_full_skylight_with_wood_backwall() {
        let mut rules = CustomRules::standard();
        rules.world_size = WorldSize::Quarter;
        let mut world = World::generate(2027, &rules);

        let gx = world.spawn_x + 8;
        let bx = world.spawn_x + 12;
        let gsy = world.origin_surface_y_at(gx);
        let bsy = world.origin_surface_y_at(bx);

        for y in 0..gsy {
            world.set_tile(gx, y, TileId::Air);
            world.set_backwall(gx, y, BackwallId::None);
        }
        for y in 0..bsy {
            world.set_tile(bx, y, TileId::Air);
            world.set_backwall(bx, y, BackwallId::None);
        }

        world.set_backwall(gx, gsy - 3, BackwallId::WoodWall);
        world.edit_tile(gx, gsy - 3, TileId::GlassWindow);

        world.set_backwall(bx, bsy - 3, BackwallId::WoodWall);
        world.edit_tile(bx, bsy - 3, TileId::BlackGlass);
        world.flush_dirty_lighting();

        assert_eq!(world.sky_light_at(gx, gsy - 3), MAX_LIGHT);
        assert_eq!(world.sky_light_at(gx, gsy - 1), MAX_LIGHT);
        assert_eq!(world.sky_light_at(bx, bsy - 3), MAX_LIGHT);
        assert_eq!(world.sky_light_at(bx, bsy - 1), MAX_LIGHT);

        let inc_sky = world.sky_light.clone();
        world.recompute_lighting_full();
        assert_eq!(inc_sky, world.sky_light);
    }
}
