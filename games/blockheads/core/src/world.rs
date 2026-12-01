use std::collections::VecDeque;
use std::f32::consts::TAU;

use serde::{Deserialize, Serialize};

use crate::types::{BackwallId, Biome, SPAWN_X, SURFACE_BASE, TileId, WORLD_H, WORLD_W};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct World {
    pub seed: u32,
    pub tiles: Vec<u8>,
    pub backwalls: Vec<u8>,
    #[serde(skip)]
    pub sky_light: Vec<u8>,
    #[serde(skip)]
    pub block_light: Vec<u8>,
    #[serde(skip)]
    pub surface_y: Vec<i32>,
}

impl World {
    pub fn generate(seed: u32) -> Self {
        let len = WORLD_W * WORLD_H;
        let mut world = Self {
            seed,
            tiles: vec![TileId::Air as u8; len],
            backwalls: vec![BackwallId::None as u8; len],
            sky_light: vec![15; len],
            block_light: vec![0; len],
            surface_y: vec![SURFACE_BASE; WORLD_W],
        };

        let phase_a = (hash_u32(seed ^ 0xA1B2) as f32 / u32::MAX as f32) * TAU;
        let phase_b = (hash_u32(seed ^ 0xC3D4) as f32 / u32::MAX as f32) * TAU;
        let phase_c = (hash_u32(seed ^ 0xE5F6) as f32 / u32::MAX as f32) * TAU;

        // 1. Seamless spherical terrain height profile with Alpine peak and Desert basin.
        for x in 0..WORLD_W {
            let theta = (x as f32 / WORLD_W as f32) * TAU;
            let biome = biome_at_x(x as i32);

            let hills = (theta * 3.0 + phase_a).sin() * 3.0
                + (theta * 7.0 + phase_b).cos() * 1.8
                + (theta * 13.0 + phase_c).sin() * 0.9;

            // Smooth mountain elevation around x = 210 (Alpine biome).
            let mountain_dist = angular_dist(x as i32, 210);
            let mountain_lift = ((1.0 - (mountain_dist / 28.0)).max(0.0)).powf(1.6) * 14.0;

            // Smooth flat plaza right around the Spawn Portal (x = 128).
            let spawn_dist = angular_dist(x as i32, SPAWN_X);
            let spawn_flatten = (1.0 - (spawn_dist / 9.0)).clamp(0.0, 1.0);

            let raw_y = (SURFACE_BASE as f32 + hills - mountain_lift) * (1.0 - spawn_flatten)
                + (SURFACE_BASE as f32) * spawn_flatten;

            let sy = (raw_y.round() as i32).clamp(12, 46);
            world.surface_y[x] = sy;

            let soil_depth = match biome {
                Biome::Desert => 5,
                Biome::Alpine => 3,
                Biome::Temperate => 4,
            };

            for y in sy..(WORLD_H as i32) {
                let depth = y - sy;
                let tile = if y >= WORLD_H as i32 - 2 {
                    TileId::Bedrock
                } else if depth == 0 {
                    match biome {
                        Biome::Temperate => TileId::Grass,
                        Biome::Desert => TileId::Sand,
                        Biome::Alpine => {
                            if y < SURFACE_BASE - 3 {
                                TileId::Snow
                            } else {
                                TileId::Grass
                            }
                        }
                    }
                } else if depth < soil_depth {
                    match biome {
                        Biome::Desert => TileId::Sand,
                        Biome::Temperate | Biome::Alpine => TileId::Dirt,
                    }
                } else {
                    let stone_noise = periodic_noise(x, y, seed ^ 0x1111);
                    if stone_noise > 0.62 && depth < 24 {
                        TileId::Limestone
                    } else {
                        TileId::Stone
                    }
                };

                world.set_tile(x as i32, y, tile);
                let bw = if depth < soil_depth {
                    BackwallId::CaveDirt
                } else {
                    BackwallId::CaveStone
                };
                world.set_backwall(x as i32, y, bw);
            }
        }

        // 2. Carve classic winding underground caves + glowing magma pockets near bedrock.
        for x in 0..WORLD_W {
            let sy = world.surface_y[x];
            for y in (sy + 6)..(WORLD_H as i32 - 3) {
                let depth = y - sy;
                let n1 = periodic_noise(x, y, seed ^ 0x2222);
                let n2 = periodic_noise(x.wrapping_mul(2), y.wrapping_mul(2), seed ^ 0x3333);
                let cave_val = n1 * 0.68 + n2 * 0.32;

                // Protect the ground immediately beneath the Spawn Portal.
                if angular_dist(x as i32, SPAWN_X) < 6.0 && depth < 14 {
                    continue;
                }

                if cave_val > 0.72 {
                    world.set_tile(x as i32, y, TileId::Air);
                } else if y > WORLD_H as i32 - 11 && cave_val < 0.22 {
                    world.set_tile(x as i32, y, TileId::Magma);
                }
            }
        }

        // 3. Seed classic Blockheads ore veins by strata depth.
        for x in 0..WORLD_W {
            let sy = world.surface_y[x];
            for y in (sy + 4)..(WORLD_H as i32 - 3) {
                if world.tile_at(x as i32, y) != TileId::Stone
                    && world.tile_at(x as i32, y) != TileId::Limestone
                {
                    continue;
                }
                let depth = y - sy;
                let r = cell_hash_f32(x as i32, y, seed ^ 0x55AA);
                let vein = if depth >= 36 && r < 0.012 {
                    Some(TileId::DiamondOre)
                } else if depth >= 28 && r < 0.026 {
                    Some(TileId::GoldOre)
                } else if depth >= 16 && r < 0.056 {
                    Some(TileId::IronOre)
                } else if depth >= 10 && r < 0.088 {
                    Some(TileId::TinOre)
                } else if depth >= 5 && r < 0.135 {
                    Some(TileId::CopperOre)
                } else if depth >= 4 && r < 0.195 {
                    Some(TileId::CoalOre)
                } else {
                    None
                };

                if let Some(ore) = vein {
                    world.set_tile(x as i32, y, ore);
                    if cell_hash_f32(x as i32 + 1, y, seed ^ 0x7711) < 0.45
                        && world.tile_at(x as i32 + 1, y) == TileId::Stone
                    {
                        world.set_tile(x as i32 + 1, y, ore);
                    }
                    if cell_hash_f32(x as i32, y + 1, seed ^ 0x7722) < 0.40
                        && world.tile_at(x as i32, y + 1) == TileId::Stone
                    {
                        world.set_tile(x as i32, y + 1, ore);
                    }
                }
            }
        }

        // 4. Plant classic Apple Trees, Pine Trees, and Desert Cacti.
        let mut x = 3_i32;
        while x < WORLD_W as i32 - 3 {
            if angular_dist(x, SPAWN_X) < 4.5 {
                x += 1;
                continue;
            }
            let sy = world.surface_y[wrap_x(x)];
            let biome = biome_at_x(x);
            let roll = cell_hash_f32(x, sy, seed ^ 0x9988);
            match biome {
                Biome::Temperate if roll < 0.34 => {
                    let has_apples = cell_hash_f32(x, sy + 7, seed ^ 0x4411) < 0.65;
                    let height = 4 + ((hash_u32(seed ^ (x as u32 * 31)) % 3) as i32);
                    world.plant_apple_tree(x, sy, height, has_apples);
                    x += 5;
                    continue;
                }
                Biome::Alpine if roll < 0.30 => {
                    let height = 5 + ((hash_u32(seed ^ (x as u32 * 17)) % 3) as i32);
                    world.plant_pine_tree(x, sy, height);
                    x += 4;
                    continue;
                }
                Biome::Desert if roll < 0.20 => {
                    let height = 2 + ((hash_u32(seed ^ (x as u32 * 13)) % 2) as i32);
                    for dy in 1..=height {
                        world.set_tile(x, sy - dy, TileId::Cactus);
                    }
                    x += 5;
                    continue;
                }
                _ => {}
            }
            x += 1;
        }

        // Guarantee welcoming apple trees near the Spawn Portal so frame 1 looks alive.
        let left_sy = world.surface_y[wrap_x(SPAWN_X - 6)];
        world.plant_apple_tree(SPAWN_X - 6, left_sy, 5, true);
        let right_sy = world.surface_y[wrap_x(SPAWN_X + 7)];
        world.plant_apple_tree(SPAWN_X + 7, right_sy, 5, true);

        // 5. Place the glowing Spawn Portal on a stone pedestal at SPAWN_X.
        let spawn_sy = world.surface_y[wrap_x(SPAWN_X)];
        for dx in -1..=1 {
            world.set_tile(SPAWN_X + dx, spawn_sy, TileId::StoneBrick);
            world.set_tile(SPAWN_X + dx, spawn_sy - 1, TileId::Air);
            world.set_tile(SPAWN_X + dx, spawn_sy - 2, TileId::Air);
        }
        world.set_tile(SPAWN_X, spawn_sy - 1, TileId::Portal);

        world.recompute_derived();
        world
    }

    pub fn recompute_derived(&mut self) {
        self.recompute_surface_y();
        self.recompute_lighting();
    }

    pub fn recompute_surface_y(&mut self) {
        if self.surface_y.len() != WORLD_W {
            self.surface_y.resize(WORLD_W, SURFACE_BASE);
        }
        for x in 0..WORLD_W {
            let mut found = WORLD_H as i32 - 2;
            for y in 0..(WORLD_H as i32) {
                if self.tile_at(x as i32, y).is_solid() {
                    found = y;
                    break;
                }
            }
            self.surface_y[x] = found;
        }
    }

    pub fn recompute_lighting(&mut self) {
        let len = WORLD_W * WORLD_H;
        if self.sky_light.len() != len {
            self.sky_light.resize(len, 0);
        }
        if self.block_light.len() != len {
            self.block_light.resize(len, 0);
        }
        self.sky_light.fill(0);
        self.block_light.fill(0);

        let mut sky_queue = VecDeque::with_capacity(WORLD_W * 4);
        let mut block_queue = VecDeque::with_capacity(256);

        // Seed open-sky sunlight columns and point-light emitters.
        for x in 0..WORLD_W {
            let mut blocked = false;
            for y in 0..WORLD_H {
                let idx = y * WORLD_W + x;
                let tile = TileId::from_u8(self.tiles[idx]);
                if !blocked {
                    if tile.is_opaque() {
                        blocked = true;
                        // Surface face receives sky light so top ground blocks stay bright.
                        self.sky_light[idx] = 15;
                        sky_queue.push_back((x as i32, y as i32, 13_u8));
                    } else {
                        let bw = BackwallId::from_u8(self.backwalls[idx]);
                        let level = if bw == BackwallId::None { 15 } else { 11 };
                        self.sky_light[idx] = level;
                        if y > 0 {
                            sky_queue.push_back((x as i32, y as i32, level));
                        }
                    }
                }

                let emit = tile.light_emission();
                if emit > 0 {
                    self.block_light[idx] = emit;
                    block_queue.push_back((x as i32, y as i32, emit));
                }
            }
        }

        // BFS propagate sunlight into caves & under ledges.
        while let Some((x, y, light)) = sky_queue.pop_front() {
            if light <= 2 {
                continue;
            }
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let ny = y + dy;
                if ny < 0 || ny >= WORLD_H as i32 {
                    continue;
                }
                let nx = wrap_x(x + dx);
                let nidx = ny as usize * WORLD_W + nx;
                let ntile = TileId::from_u8(self.tiles[nidx]);
                let step_cost = if ntile.is_opaque() { 4 } else { 2 };
                let next_light = light.saturating_sub(step_cost);
                if next_light > self.sky_light[nidx] {
                    self.sky_light[nidx] = next_light;
                    if !ntile.is_opaque() {
                        sky_queue.push_back((nx as i32, ny, next_light));
                    }
                }
            }
        }

        // BFS propagate warm radial light from Portal, Torches, Campfires, Furnaces, Magma.
        while let Some((x, y, light)) = block_queue.pop_front() {
            if light <= 1 {
                continue;
            }
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let ny = y + dy;
                if ny < 0 || ny >= WORLD_H as i32 {
                    continue;
                }
                let nx = wrap_x(x + dx);
                let nidx = ny as usize * WORLD_W + nx;
                let ntile = TileId::from_u8(self.tiles[nidx]);
                let step_cost = if ntile.is_opaque() { 3 } else { 1 };
                let next_light = light.saturating_sub(step_cost);
                if next_light > self.block_light[nidx] {
                    self.block_light[nidx] = next_light;
                    if !ntile.is_opaque() || next_light > 4 {
                        block_queue.push_back((nx as i32, ny, next_light));
                    }
                }
            }
        }
    }

    pub fn tile_at(&self, x: i32, y: i32) -> TileId {
        if y < 0 {
            return TileId::Air;
        }
        if y >= WORLD_H as i32 {
            return TileId::Bedrock;
        }
        let wx = wrap_x(x);
        TileId::from_u8(self.tiles[y as usize * WORLD_W + wx])
    }

    pub fn set_tile(&mut self, x: i32, y: i32, tile: TileId) {
        if y < 0 || y >= WORLD_H as i32 {
            return;
        }
        let wx = wrap_x(x);
        self.tiles[y as usize * WORLD_W + wx] = tile as u8;
    }

    pub fn backwall_at(&self, x: i32, y: i32) -> BackwallId {
        if y < 0 || y >= WORLD_H as i32 {
            return BackwallId::None;
        }
        let wx = wrap_x(x);
        BackwallId::from_u8(self.backwalls[y as usize * WORLD_W + wx])
    }

    pub fn set_backwall(&mut self, x: i32, y: i32, bw: BackwallId) {
        if y < 0 || y >= WORLD_H as i32 {
            return;
        }
        let wx = wrap_x(x);
        self.backwalls[y as usize * WORLD_W + wx] = bw as u8;
    }

    pub fn light_rgb_at(&self, x: i32, y: i32, day_brightness: f32) -> [f32; 3] {
        if y < 0 {
            return [
                0.14 + 0.86 * day_brightness,
                0.16 + 0.84 * day_brightness,
                0.24 + 0.76 * day_brightness,
            ];
        }
        if y >= WORLD_H as i32 {
            return [0.06, 0.06, 0.08];
        }
        let wx = wrap_x(x);
        let idx = y as usize * WORLD_W + wx;
        let sky = (self.sky_light[idx] as f32 / 15.0) * (0.16 + 0.84 * day_brightness);
        let blk = self.block_light[idx] as f32 / 15.0;

        // Moonlight tint at night + warm amber torchlight glow.
        let r = (sky * (0.72 + 0.28 * day_brightness) + blk * 1.05).clamp(0.06, 1.05);
        let g = (sky * (0.78 + 0.22 * day_brightness) + blk * 0.86).clamp(0.06, 1.02);
        let b = (sky * (0.95 + 0.05 * day_brightness) + blk * 0.56).clamp(0.08, 1.00);
        [r, g, b]
    }

    pub fn is_standable(&self, x: i32, y: i32) -> bool {
        if y <= 1 || y >= WORLD_H as i32 - 1 {
            return false;
        }
        let feet = self.tile_at(x, y);
        let head = self.tile_at(x, y - 1);
        let below = self.tile_at(x, y + 1);
        !feet.is_solid() && !head.is_solid() && (below.is_solid() || feet.is_climbable() || below.is_climbable())
    }

    fn plant_apple_tree(&mut self, x: i32, ground_y: i32, height: i32, with_apples: bool) {
        if ground_y < height + 3 {
            return;
        }
        for dy in 1..=height {
            self.set_tile(x, ground_y - dy, TileId::WoodTrunk);
        }
        let top = ground_y - height;
        for ly in (top - 2)..=top {
            let span = if ly == top - 2 { 1 } else { 2 };
            for lx in (x - span)..=(x + span) {
                if lx == x && ly == top {
                    continue;
                }
                if self.tile_at(lx, ly) == TileId::Air {
                    let is_apple = with_apples && ((lx.wrapping_mul(7) + ly.wrapping_mul(13)).rem_euclid(4) == 0);
                    self.set_tile(
                        lx,
                        ly,
                        if is_apple {
                            TileId::AppleLeaves
                        } else {
                            TileId::Leaves
                        },
                    );
                }
            }
        }
    }

    fn plant_pine_tree(&mut self, x: i32, ground_y: i32, height: i32) {
        if ground_y < height + 3 {
            return;
        }
        for dy in 1..=height {
            self.set_tile(x, ground_y - dy, TileId::WoodTrunk);
        }
        let top = ground_y - height;
        for row in 0..4 {
            let ly = top - 2 + row;
            let span = match row {
                0 => 0,
                1 => 1,
                2 => 2,
                _ => 1,
            };
            for lx in (x - span)..=(x + span) {
                if self.tile_at(lx, ly) == TileId::Air {
                    self.set_tile(lx, ly, TileId::PineLeaves);
                }
            }
        }
    }
}

pub fn wrap_x(x: i32) -> usize {
    x.rem_euclid(WORLD_W as i32) as usize
}

pub fn wrap_x_f32(x: f32) -> f32 {
    let w = WORLD_W as f32;
    let m = x % w;
    if m < 0.0 { m + w } else { m }
}

pub fn shortest_dx(from_x: f32, to_x: f32) -> f32 {
    let w = WORLD_W as f32;
    let mut d = (to_x - from_x) % w;
    if d > w * 0.5 {
        d -= w;
    } else if d < -w * 0.5 {
        d += w;
    }
    d
}

pub fn biome_at_x(x: i32) -> Biome {
    let wx = wrap_x(x);
    if (24..82).contains(&wx) {
        Biome::Desert
    } else if (184..238).contains(&wx) {
        Biome::Alpine
    } else {
        Biome::Temperate
    }
}

fn angular_dist(a: i32, b: i32) -> f32 {
    let w = WORLD_W as i32;
    let d = (a - b).rem_euclid(w);
    d.min(w - d) as f32
}

fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

fn cell_hash_f32(x: i32, y: i32, seed: u32) -> f32 {
    let wx = wrap_x(x) as u32;
    let h = hash_u32(wx.wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263) ^ seed);
    (h & 0x00FF_FFFF) as f32 / 16_777_216.0
}

fn periodic_noise(x: usize, y: i32, seed: u32) -> f32 {
    let theta = (x as f32 / WORLD_W as f32) * TAU;
    let fy = y as f32 * 0.21;
    let s1 = (hash_u32(seed) as f32 / u32::MAX as f32) * TAU;
    let s2 = (hash_u32(seed ^ 0x9E37_79B9) as f32 / u32::MAX as f32) * TAU;
    let v = (theta * 12.0 + s1).sin() * (fy + s2).cos()
        + 0.5 * (theta * 24.0 - fy * 1.4 + s2).cos()
        + 0.25 * (theta * 36.0 + fy * 2.1).sin();
    (v / 1.75) * 0.5 + 0.5
}
