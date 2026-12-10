use crate::ids::{TileId, TilePos};
use crate::rules::CustomRules;
use crate::world::World;

pub const MAX_FLUID: u8 = 8;
pub const FREEZE_TEMP_C: f32 = 0.0;
pub const MELT_TEMP_C: f32 = 1.5;

impl World {
    pub fn total_fluid_volume(&self) -> u64 {
        self.fluid_level
            .iter()
            .zip(self.frozen_fluid.iter())
            .map(|(&liq, &ice)| liq as u64 + ice as u64)
            .sum()
    }

    pub fn is_water_at(&self, x: i32, y: i32) -> bool {
        self.fluid_level_at(x, y) >= 2
    }

    pub fn is_submerged_head(&self, x: f32, feet_y: f32) -> bool {
        let tx = x.floor() as i32;
        let head_y = (feet_y - 1.35).floor() as i32;
        self.is_water_at(tx, head_y)
    }

    pub fn has_kelp_oxygen(&self, x: f32, feet_y: f32) -> bool {
        let tx = x.floor() as i32;
        self.tile_at(tx, feet_y.floor() as i32) == TileId::Kelp
            || self.tile_at(tx, (feet_y - 1.0).floor() as i32) == TileId::Kelp
    }

    pub fn is_in_space(&self, y: f32) -> bool {
        y < self.space_altitude_y as f32
    }

    pub fn water_surface_y_at(&self, x: i32, y: i32) -> Option<f32> {
        let level = self.fluid_level_at(x, y);
        if level == 0 {
            return None;
        }
        Some(y as f32 + 1.0 - (level as f32 / MAX_FLUID as f32))
    }

    pub fn activate_fluid_around(&mut self, tx: i32, ty: i32) {
        let h = self.height as i32;
        let wx = self.wrap_x(tx) as i32;
        let offsets = [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)];
        for (dx, dy) in offsets {
            let Some(ny) = ty.checked_add(dy) else {
                continue;
            };
            if ny < 0 || ny >= h {
                continue;
            }
            let pos = TilePos::new(self.wrap_x(wx + dx) as i32, ny);
            if !self.active_fluid_cells.contains(&pos) {
                self.active_fluid_cells.push(pos);
            }
        }
    }

    pub fn step_fluid(
        &mut self,
        day_brightness: f32,
        axial_tilt: f32,
        rules: &CustomRules,
        budget: usize,
    ) {
        self.fluid_tick_counter = self.fluid_tick_counter.wrapping_add(1);
        let left_first = self.fluid_tick_counter.is_multiple_of(2);

        // Phase 1: Active-cell volume-conserving gravity & horizontal settling.
        let mut processed = 0_usize;
        let mut next_active = Vec::new();
        let current_cells = std::mem::take(&mut self.active_fluid_cells);

        for pos in current_cells {
            if processed >= budget {
                next_active.push(pos);
                continue;
            }
            processed += 1;

            let Some(idx) = self.tile_index(pos.x, pos.y) else {
                continue;
            };
            let level = self.fluid_level[idx];
            if level == 0 {
                continue;
            }

            let mut changed = false;

            // 1a. Downward gravity transfer
            if pos.y + 1 < self.height as i32 {
                let d_idx = (pos.y + 1) as usize * self.width + self.wrap_x(pos.x);
                let d_tile = TileId::from_u8(self.tiles[d_idx]);
                if d_tile.can_contain_fluid()
                    && self.frozen_fluid[d_idx] == 0
                    && self.fluid_level[d_idx] < MAX_FLUID
                {
                    let transfer = self.fluid_level[idx].min(MAX_FLUID - self.fluid_level[d_idx]);
                    if transfer > 0 {
                        self.fluid_level[idx] -= transfer;
                        self.fluid_level[d_idx] += transfer;
                        sync_fluid_tile(self, pos.x, pos.y, idx);
                        sync_fluid_tile(self, pos.x, pos.y + 1, d_idx);
                        enqueue_neighbors(self, pos.x, pos.y, &mut next_active);
                        enqueue_neighbors(self, pos.x, pos.y + 1, &mut next_active);
                        changed = true;
                    }
                }
            }

            // 1b. Horizontal equalization (only when supported below)
            let supported_below = if pos.y + 1 >= self.height as i32 {
                true
            } else {
                let d_idx = (pos.y + 1) as usize * self.width + self.wrap_x(pos.x);
                !TileId::from_u8(self.tiles[d_idx]).can_contain_fluid()
                    || self.fluid_level[d_idx] >= MAX_FLUID
            };

            if supported_below && self.fluid_level[idx] >= 2 {
                let dirs = if left_first { [-1_i32, 1_i32] } else { [1_i32, -1_i32] };
                for dx in dirs {
                    let nx = self.wrap_x(pos.x + dx) as i32;
                    let n_idx = pos.y as usize * self.width + nx as usize;
                    let n_tile = TileId::from_u8(self.tiles[n_idx]);
                    if !n_tile.can_contain_fluid() || self.frozen_fluid[n_idx] > 0 {
                        continue;
                    }
                    let cur = self.fluid_level[idx];
                    let nbr = self.fluid_level[n_idx];
                    if cur >= nbr + 2 {
                        let transfer = (cur - nbr) / 2;
                        self.fluid_level[idx] -= transfer;
                        self.fluid_level[n_idx] += transfer;
                        sync_fluid_tile(self, pos.x, pos.y, idx);
                        sync_fluid_tile(self, nx, pos.y, n_idx);
                        enqueue_neighbors(self, pos.x, pos.y, &mut next_active);
                        enqueue_neighbors(self, nx, pos.y, &mut next_active);
                        changed = true;
                    }
                }
            }

            if changed {
                enqueue_neighbors(self, pos.x, pos.y, &mut next_active);
            }
        }

        self.active_fluid_cells = next_active;

        // Phase 2: Rotating planetary thermal freeze/melt sweep (strict volume conservation).
        let slice_width = (self.width / 8).max(1);
        let start_col = ((self.fluid_tick_counter as usize % self.width) * slice_width) % self.width;

        for offset in 0..slice_width {
            let x = ((start_col + offset) % self.width) as i32;
            let sy = self.origin_surface_y[x as usize];
            let y_start = self
                .sea_level_y
                .saturating_sub(2)
                .clamp(1, self.height as i32 - 2);
            let y_end = sy.saturating_add(2).clamp(0, self.height as i32 - 2);

            for y in y_start..=y_end {
                let idx = y as usize * self.width + x as usize;
                let tile = TileId::from_u8(self.tiles[idx]);
                let exposed = y == 0
                    || !self.tile_at(x, y - 1).is_solid()
                    || self.tile_at(x, y - 1) == TileId::Ice;
                if !exposed {
                    continue;
                }

                if tile == TileId::Water && self.fluid_level[idx] > 0 && self.frozen_fluid[idx] == 0
                {
                    let temp = self.ambient_temperature_c(x, y, day_brightness, axial_tilt, rules);
                    if temp < FREEZE_TEMP_C {
                        let vol = self.fluid_level[idx];
                        self.tiles[idx] = TileId::Ice as u8;
                        self.frozen_fluid[idx] = vol;
                        self.fluid_level[idx] = 0;
                        self.mark_light_dirty(x, y);
                    }
                } else if tile == TileId::Ice
                    && self.frozen_fluid[idx] > 0
                    && self.fluid_level[idx] == 0
                {
                    let temp = self.ambient_temperature_c(x, y, day_brightness, axial_tilt, rules);
                    if temp > MELT_TEMP_C {
                        let vol = self.frozen_fluid[idx];
                        self.tiles[idx] = TileId::Water as u8;
                        self.fluid_level[idx] = vol;
                        self.frozen_fluid[idx] = 0;
                        self.activate_fluid_around(x, y);
                        self.mark_light_dirty(x, y);
                    }
                }
            }
        }
    }
}

fn sync_fluid_tile(world: &mut World, x: i32, y: i32, idx: usize) {
    let tile = TileId::from_u8(world.tiles[idx]);
    let level = world.fluid_level[idx];
    if level > 0 && tile == TileId::Air {
        world.tiles[idx] = TileId::Water as u8;
        world.mark_light_dirty(x, y);
    } else if level == 0 && tile == TileId::Water {
        let revealed = if world.has_elevator_shaft_at(x, y) {
            TileId::ElevatorShaft
        } else if world.has_wire_at(x, y) {
            TileId::CopperWire
        } else {
            TileId::Air
        };
        world.tiles[idx] = revealed as u8;
        world.mark_light_dirty(x, y);
        if revealed != TileId::Air {
            world.power_dirty = true;
        }
    }
}

fn enqueue_neighbors(world: &World, x: i32, y: i32, out: &mut Vec<TilePos>) {
    let h = world.height as i32;
    let offsets = [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)];
    for (dx, dy) in offsets {
        let ny = y + dy;
        if ny < 0 || ny >= h {
            continue;
        }
        let pos = TilePos::new(world.wrap_x(x + dx) as i32, ny);
        if !out.contains(&pos) {
            out.push(pos);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{CustomRules, TemperatureSetting, WorldSize};

    #[test]
    fn ice_freeze_melt_and_flow_strictly_conserve_total_fluid_volume() {
        let mut rules = CustomRules::standard();
        rules.world_size = WorldSize::Quarter;
        let mut world = World::generate(55, &rules);

        // Carve a dry side pocket adjacent to ocean to force active flow too.
        let mut carved = false;
        for x in 0..world.width() as i32 {
            let y = world.sea_level_y + 1;
            if world.fluid_level_at(x, y) > 0 && world.tile_at(x + 1, y).is_solid() {
                world.edit_tile(x + 1, y, TileId::Air);
                carved = true;
                break;
            }
        }
        assert!(carved, "expected an ocean edge to test flow");

        let v0 = world.total_fluid_volume();
        assert!(v0 > 0);

        let mut frozen_rules = rules;
        frozen_rules.temperature = TemperatureSetting::Frozen;
        let mut hot_rules = rules;
        hot_rules.temperature = TemperatureSetting::Hot;

        let mut saw_freeze = false;
        let mut saw_melt = false;
        let initial_frozen: u64 = world.frozen_fluid.iter().map(|&v| v as u64).sum();
        let mut peak_frozen = initial_frozen;

        for tick in 0..50 {
            let active_rules = if tick < 25 { &frozen_rules } else { &hot_rules };
            world.step_fluid(if tick < 25 { 0.1 } else { 1.0 }, 0.0, active_rules, 128);
            assert_eq!(
                world.total_fluid_volume(),
                v0,
                "volume drifted on tick {tick}"
            );
            for i in 0..world.tiles.len() {
                assert!(
                    !(world.fluid_level[i] > 0 && world.frozen_fluid[i] > 0),
                    "liquid/frozen mutual exclusion violated at {i}"
                );
            }
            let cur_frozen: u64 = world.frozen_fluid.iter().map(|&v| v as u64).sum();
            if cur_frozen > initial_frozen {
                saw_freeze = true;
            }
            if tick < 25 {
                peak_frozen = peak_frozen.max(cur_frozen);
            } else if cur_frozen < peak_frozen {
                saw_melt = true;
            }
        }

        assert!(saw_freeze, "expected water to freeze under Frozen rules");
        assert!(saw_melt, "expected ice to melt under Hot rules");
    }
}
