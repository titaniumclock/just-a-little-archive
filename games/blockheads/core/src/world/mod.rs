pub mod flora;
pub mod fluid;
pub mod fog;
pub mod r#gen;
pub mod lighting;

use std::collections::BTreeMap;
use std::f32::consts::TAU;

use crate::crafting::{ChestState, StationState};
use crate::ids::{BackwallId, Biome, RailKind, StationKind, TileId, TilePos, WrappedX};
use crate::rules::{CustomRules, WorldSize};
use crate::types::DoorState;
use crate::world::flora::PlantState;
use crate::world::lighting::DirtyRect;

pub const YEAR_DAYS: u32 = 16;
pub const WIRE_HAS_WIRE: u8 = 0b0000_0001;
pub const WIRE_POWERED: u8 = 0b0000_0010;
pub const OVERLAY_ELEVATOR_SHAFT: u8 = 0b0000_0100;
pub const OVERLAY_ELEVATOR_POWERED: u8 = 0b0000_1000;
pub const WIRE_FLAGS_VALID_MASK: u8 = 0b0000_1111;

pub struct World {
    pub seed: u32,
    pub size: WorldSize,
    pub width: usize,
    pub height: usize,
    pub spawn_x: i32,
    pub surface_base_y: i32,
    pub sea_level_y: i32,
    pub space_altitude_y: i32,
    pub sky_island_floor_y: i32,

    pub tiles: Vec<u8>,
    pub backwalls: Vec<u8>,
    pub fluid_level: Vec<u8>,
    pub frozen_fluid: Vec<u8>,
    pub wire_flags: Vec<u8>,
    pub origin_surface_y: Vec<i32>,
    pub column_biome: Vec<Biome>,
    pub explored: Vec<u8>,

    pub plants: BTreeMap<TilePos, PlantState>,
    pub chests: BTreeMap<TilePos, ChestState>,
    pub portal_chest: ChestState,
    pub troll_lairs: Vec<TilePos>,
    pub stations: BTreeMap<TilePos, StationState>,
    pub door_states: BTreeMap<TilePos, DoorState>,

    pub surface_y: Vec<i32>,
    pub sky_light: Vec<u8>,
    pub warm_light: Vec<u8>,
    pub cool_light: Vec<u8>,
    pub block_light: Vec<u8>,
    pub active_fluid_cells: Vec<TilePos>,
    pub dirty_light_rects: Vec<DirtyRect>,
    pub fluid_tick_counter: u32,
    pub power_dirty: bool,
}

impl World {
    pub fn generate(seed: u32, rules: &CustomRules) -> Self {
        r#gen::generate_world(seed, rules)
    }

    pub const fn width(&self) -> usize {
        self.width
    }

    pub const fn height(&self) -> usize {
        self.height
    }

    pub const fn sea_level(&self) -> i32 {
        self.sea_level_y
    }

    pub const fn space_altitude_y(&self) -> i32 {
        self.space_altitude_y
    }

    pub fn spawn_portal_pos(&self) -> TilePos {
        let sx = self.wrap_x(self.spawn_x);
        TilePos::new(self.spawn_x, self.origin_surface_y[sx] - 1)
    }

    pub fn is_spawn_portal_pos(&self, pos: TilePos) -> bool {
        let sp = self.spawn_portal_pos();
        pos.y == sp.y && self.wrap_x(pos.x) == self.wrap_x(sp.x)
    }

    pub fn is_mineable_at(&self, pos: TilePos) -> bool {
        let tile = self.tile_at(pos.x, pos.y);
        tile.is_mineable() && !(tile == TileId::Portal && self.is_spawn_portal_pos(pos))
    }

    pub fn portal_positions(&self) -> Vec<TilePos> {
        let sp = self.spawn_portal_pos();
        let sp_norm = TilePos::new(self.wrap_x(sp.x) as i32, sp.y);
        let mut portals = Vec::new();
        if self.tile_at(sp_norm.x, sp_norm.y) == TileId::Portal {
            portals.push(sp_norm);
        }
        for y in 0..self.height {
            for x in 0..self.width {
                if TileId::from_u8(self.tiles[y * self.width + x]) == TileId::Portal {
                    let pos = TilePos::new(x as i32, y as i32);
                    if pos != sp_norm {
                        portals.push(pos);
                    }
                }
            }
        }
        portals
    }

    pub fn wrap_x(&self, x: i32) -> usize {
        x.rem_euclid(self.width as i32) as usize
    }

    pub fn wrap_x_typed(&self, x: i32) -> WrappedX {
        WrappedX::from_i32(x, self.width)
    }

    pub fn wrap_x_f32(&self, x: f32) -> f32 {
        let w = self.width as f32;
        let wrapped = x.rem_euclid(w);
        if wrapped >= w { 0.0 } else { wrapped }
    }

    pub fn shortest_dx(&self, from_x: f32, to_x: f32) -> f32 {
        let w = self.width as f32;
        let mut dx = (to_x - from_x).rem_euclid(w);
        if dx > w * 0.5 {
            dx -= w;
        }
        dx
    }

    pub fn shortest_dx_i32(&self, from_x: i32, to_x: i32) -> i32 {
        let w = self.width as i32;
        let from_w = self.wrap_x(from_x) as i32;
        let to_w = self.wrap_x(to_x) as i32;
        let mut dx = (to_w - from_w).rem_euclid(w);
        if dx > w / 2 {
            dx -= w;
        }
        dx
    }

    pub fn angular_dist(&self, a: i32, b: i32) -> i32 {
        self.shortest_dx_i32(a, b).abs()
    }

    pub fn tile_index(&self, x: i32, y: i32) -> Option<usize> {
        if y < 0 || y >= self.height as i32 {
            return None;
        }
        Some(y as usize * self.width + self.wrap_x(x))
    }

    /// Signed meridian latitude in `[-1.0, 1.0]`:
    /// `+1.0` North Pole (`0`), `+0.5` Spawn (`W/8`), `0.0` Equators (`W/4`, `3W/4`),
    /// `-1.0` South Pole (`W/2`).
    pub fn latitude_at(&self, x: i32) -> f32 {
        let u = self.wrap_x(x) as f32 / self.width as f32;
        if u <= 0.5 {
            1.0 - 4.0 * u
        } else {
            -1.0 + 4.0 * (u - 0.5)
        }
    }

    pub fn biome_at(&self, x: i32) -> Biome {
        self.column_biome[self.wrap_x(x)]
    }

    pub fn biome_at_pos(&self, x: i32, y: i32) -> Biome {
        if y < self.space_altitude_y {
            return Biome::Space;
        }
        if y < self.sky_island_floor_y && self.has_nearby_sky_island(x, y) {
            return Biome::SkyIsland;
        }
        self.biome_at(x)
    }

    fn has_nearby_sky_island(&self, x: i32, y: i32) -> bool {
        let wx = self.wrap_x(x) as i32;
        for dy in -4..=4 {
            let Some(ty) = y.checked_add(dy) else {
                continue;
            };
            for dx in -4..=4 {
                if self.tile_at(wx + dx, ty).is_solid() {
                    return true;
                }
            }
        }
        false
    }

    pub fn origin_surface_y_at(&self, x: i32) -> i32 {
        self.origin_surface_y[self.wrap_x(x)]
    }

    pub fn depth_m_at(&self, x: i32, y: i32) -> i32 {
        y.saturating_sub(self.origin_surface_y_at(x))
    }

    pub fn tile_at(&self, x: i32, y: i32) -> TileId {
        if y < 0 {
            return TileId::Air;
        }
        if y >= self.height as i32 {
            return TileId::Bedrock;
        }
        let idx = y as usize * self.width + self.wrap_x(x);
        TileId::from_u8(self.tiles[idx])
    }

    pub fn set_tile(&mut self, x: i32, y: i32, tile: TileId) {
        let Some(idx) = self.tile_index(x, y) else {
            return;
        };
        let prev = TileId::from_u8(self.tiles[idx]);
        self.tiles[idx] = tile as u8;
        if prev.affects_power_grid() || tile.affects_power_grid() {
            self.power_dirty = true;
        }
    }

    /// Gameplay tile mutation that keeps fluid, flora, live surface cache, power dirty flag, and lighting synchronized.
    pub fn edit_tile(&mut self, x: i32, y: i32, tile: TileId) {
        let Some(idx) = self.tile_index(x, y) else {
            return;
        };
        let wx = self.wrap_x(x) as i32;
        let prev = TileId::from_u8(self.tiles[idx]);

        let final_tile = if tile == TileId::Air && self.fluid_level[idx] > 0 {
            TileId::Water
        } else {
            tile
        };

        if final_tile != TileId::Ice {
            self.frozen_fluid[idx] = 0;
        }
        if !final_tile.can_contain_fluid() {
            self.fluid_level[idx] = 0;
        } else if final_tile == TileId::Water && self.fluid_level[idx] == 0 {
            self.fluid_level[idx] = fluid::MAX_FLUID;
        }

        if prev != final_tile && !final_tile.is_foliage() {
            self.plants.remove(&TilePos::new(wx, y));
        }

        self.tiles[idx] = final_tile as u8;
        if prev.affects_power_grid() || final_tile.affects_power_grid() {
            self.power_dirty = true;
        }
        if y >= self.sky_island_floor_y {
            self.recompute_column_surface_y(wx as usize);
        }
        self.mark_light_dirty(wx, y);
        self.activate_fluid_around(wx, y);
    }

    pub fn backwall_at(&self, x: i32, y: i32) -> BackwallId {
        let Some(idx) = self.tile_index(x, y) else {
            return BackwallId::None;
        };
        BackwallId::from_u8(self.backwalls[idx])
    }

    pub fn set_backwall(&mut self, x: i32, y: i32, bw: BackwallId) {
        let Some(idx) = self.tile_index(x, y) else {
            return;
        };
        self.backwalls[idx] = bw as u8;
        self.mark_light_dirty(x, y);
    }

    pub fn wire_powered_at(&self, x: i32, y: i32) -> bool {
        let Some(idx) = self.tile_index(x, y) else {
            return false;
        };
        (self.wire_flags[idx] & WIRE_POWERED) != 0
    }

    pub fn has_wire_at(&self, x: i32, y: i32) -> bool {
        let Some(idx) = self.tile_index(x, y) else {
            return false;
        };
        (self.wire_flags[idx] & WIRE_HAS_WIRE) != 0 || self.tile_at(x, y) == TileId::CopperWire
    }

    pub fn set_wire_at(&mut self, x: i32, y: i32, present: bool) {
        let Some(idx) = self.tile_index(x, y) else {
            return;
        };
        if present {
            self.wire_flags[idx] |= WIRE_HAS_WIRE;
        } else {
            self.wire_flags[idx] &= !(WIRE_HAS_WIRE | WIRE_POWERED);
        }
        self.power_dirty = true;
    }

    pub fn has_elevator_shaft_at(&self, x: i32, y: i32) -> bool {
        let Some(idx) = self.tile_index(x, y) else {
            return false;
        };
        (self.wire_flags[idx] & OVERLAY_ELEVATOR_SHAFT) != 0
            || matches!(self.tile_at(x, y), TileId::ElevatorShaft | TileId::ElevatorMotor)
    }

    pub fn is_concealed_elevator_shaft_at(&self, x: i32, y: i32) -> bool {
        self.tile_at(x, y).is_solid() && self.has_elevator_shaft_at(x, y)
    }

    pub fn set_elevator_shaft_at(&mut self, x: i32, y: i32, present: bool) {
        let Some(idx) = self.tile_index(x, y) else {
            return;
        };
        if present {
            self.wire_flags[idx] |= OVERLAY_ELEVATOR_SHAFT;
        } else {
            self.wire_flags[idx] &= !(OVERLAY_ELEVATOR_SHAFT | OVERLAY_ELEVATOR_POWERED);
        }
        self.power_dirty = true;
    }

    pub fn rail_at(&self, x: i32, y: i32) -> Option<RailKind> {
        self.tile_at(x, y).rail_kind()
    }

    pub fn elevator_powered_at(&self, x: i32, y: i32) -> bool {
        let Some(idx) = self.tile_index(x, y) else {
            return false;
        };
        self.has_elevator_shaft_at(x, y) && (self.wire_flags[idx] & OVERLAY_ELEVATOR_POWERED) != 0
    }

    pub fn fluid_level_at(&self, x: i32, y: i32) -> u8 {
        let Some(idx) = self.tile_index(x, y) else {
            return 0;
        };
        self.fluid_level[idx]
    }

    pub fn frozen_fluid_at(&self, x: i32, y: i32) -> u8 {
        let Some(idx) = self.tile_index(x, y) else {
            return 0;
        };
        self.frozen_fluid[idx]
    }

    pub fn sky_light_at(&self, x: i32, y: i32) -> u8 {
        if y < 0 {
            return lighting::MAX_LIGHT;
        }
        let Some(idx) = self.tile_index(x, y) else {
            return 0;
        };
        self.sky_light[idx]
    }

    pub fn warm_light_at(&self, x: i32, y: i32) -> u8 {
        let Some(idx) = self.tile_index(x, y) else {
            return 0;
        };
        self.warm_light[idx]
    }

    pub fn cool_light_at(&self, x: i32, y: i32) -> u8 {
        let Some(idx) = self.tile_index(x, y) else {
            return 0;
        };
        self.cool_light[idx]
    }

    pub fn block_light_at(&self, x: i32, y: i32) -> u8 {
        let Some(idx) = self.tile_index(x, y) else {
            return 0;
        };
        self.block_light[idx]
    }

    pub fn is_sheltered_at(&self, x: i32, y: i32) -> bool {
        if self.backwall_at(x, y).provides_shelter()
            || y.checked_sub(1)
                .is_some_and(|py| self.backwall_at(x, py).provides_shelter())
        {
            return true;
        }
        for dy in 1..=8 {
            let Some(ty) = y.checked_sub(dy) else {
                break;
            };
            if ty < 0 {
                break;
            }
            let tile = self.tile_at(x, ty);
            if tile.is_solid() || tile.is_door_or_trapdoor() {
                return true;
            }
        }
        false
    }

    pub fn recompute_column_surface_y(&mut self, wx: usize) {
        let start_y = (self.sky_island_floor_y.max(0) as usize).min(self.height - 1);
        let mut sy = (self.height - 2) as i32;
        for y in start_y..self.height {
            if TileId::from_u8(self.tiles[y * self.width + wx]).is_solid() {
                sy = y as i32;
                break;
            }
        }
        self.surface_y[wx] = sy;
    }

    pub fn recompute_surface_y(&mut self) {
        for wx in 0..self.width {
            self.recompute_column_surface_y(wx);
        }
    }

    pub fn recompute_derived(&mut self) {
        self.recompute_surface_y();
        self.recompute_lighting_full();
    }

    pub fn season_axial_tilt(days_survived: u32, time_of_day: f32) -> f32 {
        let phase =
            ((days_survived.saturating_sub(1) as f32 + time_of_day) / YEAR_DAYS as f32) * TAU;
        phase.sin()
    }

    pub fn season_for_day(days_survived: u32) -> crate::types::Season {
        match (days_survived.saturating_sub(1) % YEAR_DAYS) / 4 {
            0 => crate::types::Season::Spring,
            1 => crate::types::Season::Summer,
            2 => crate::types::Season::Autumn,
            _ => crate::types::Season::Winter,
        }
    }

    pub fn ambient_temperature_c(
        &self,
        x: i32,
        y: i32,
        day_brightness: f32,
        axial_tilt: f32,
        rules: &CustomRules,
    ) -> f32 {
        let wx = self.wrap_x(x) as i32;
        let cy = y.clamp(-16, self.height as i32 + 16);
        let lat = self.latitude_at(wx);
        let abs_lat = lat.abs();
        let origin_sy = self.origin_surface_y_at(wx);
        let depth = cy.saturating_sub(origin_sy);

        let lat_base = 36.0 - 48.0 * abs_lat.powf(1.35);
        let seasonal = lat * axial_tilt * 14.0;
        let diurnal_weight = if depth <= 0 {
            1.0
        } else {
            (1.0 - depth as f32 / 10.0).clamp(0.0, 1.0)
        };
        let diurnal = (day_brightness - 0.5) * 14.0 * diurnal_weight;
        let rules_offset = rules.temperature.offset_c();

        let mut env_temp = lat_base + seasonal + diurnal + rules_offset;

        if cy < self.space_altitude_y {
            env_temp = env_temp.min(-35.0);
        } else if cy < origin_sy {
            env_temp -= 0.65 * origin_sy.saturating_sub(cy) as f32;
        } else if depth > 0 {
            let cave_blend = (depth as f32 / 18.0).clamp(0.0, 1.0);
            env_temp = env_temp * (1.0 - cave_blend) + (14.0 + rules_offset * 0.25) * cave_blend;
            let rows_from_bottom = (self.height as i32 - 2).saturating_sub(cy).max(0);
            if rows_from_bottom < 12 {
                let geo_t = (12 - rows_from_bottom) as f32 / 12.0;
                env_temp += geo_t * 28.0;
            }
        }

        let mut warm_bonus = 0.0_f32;
        let mut cool_penalty = 0.0_f32;
        for dy in -6..=6 {
            let ty = cy + dy;
            if ty < 0 || ty >= self.height as i32 {
                continue;
            }
            for dx in -6..=6 {
                let Some(src) = self.tile_at(wx + dx, ty).heat_source() else {
                    continue;
                };
                let dist = ((dx * dx + dy * dy) as f32).sqrt();
                if dist <= src.radius {
                    let atten = 1.0 - dist / (src.radius + 0.5);
                    let delta = src.delta_temp_c * atten;
                    if delta >= 0.0 {
                        warm_bonus = warm_bonus.max(delta);
                    } else {
                        cool_penalty = cool_penalty.min(delta);
                    }
                }
            }
        }

        (env_temp + warm_bonus + cool_penalty).clamp(-45.0, 65.0)
    }

    pub fn station_level_at(&self, pos: TilePos) -> u8 {
        let key = TilePos::new(self.wrap_x(pos.x) as i32, pos.y);
        self.stations.get(&key).map_or(1, |s| s.level)
    }

    pub fn ensure_station(&mut self, pos: TilePos, kind: StationKind) -> &mut StationState {
        let key = TilePos::new(self.wrap_x(pos.x) as i32, pos.y);
        self.stations
            .entry(key)
            .or_insert_with(|| StationState::new(kind))
    }

    pub fn set_station_level(&mut self, pos: TilePos, kind: StationKind, level: u8) {
        let clamped = level.clamp(1, kind.max_level());
        let st = self.ensure_station(pos, kind);
        st.kind = kind;
        st.level = clamped;
    }
}

pub(crate) fn splitmix32(mut x: u32) -> u32 {
    x = x.wrapping_add(0x9E37_79B9);
    let mut z = x;
    z = (z ^ (z >> 16)).wrapping_mul(0x85EB_CA6B);
    z = (z ^ (z >> 13)).wrapping_mul(0xC2B2_AE35);
    z ^ (z >> 16)
}

pub(crate) fn cell_hash_u32(wx: i32, y: i32, seed: u32) -> u32 {
    let mixed = (wx as u32)
        .wrapping_mul(374_761_393)
        ^ (y as u32).wrapping_mul(668_265_263)
        ^ seed.wrapping_mul(2_246_822_519);
    splitmix32(mixed)
}

pub(crate) fn cell_hash_f32(wx: i32, y: i32, seed: u32) -> f32 {
    (cell_hash_u32(wx, y, seed) & 0x00FF_FFFF) as f32 / 16_777_215.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::ItemId;
    use crate::rules::{DensitySetting, OceanSetting};

    #[test]
    fn all_world_sizes_satisfy_wrap_and_depth_bounds() {
        for preset in WorldSize::ALL {
            let mut rules = CustomRules::standard();
            rules.world_size = preset;
            let world = World::generate(42, &rules);
            assert_eq!(world.width(), preset.width());
            assert_eq!(world.height(), preset.height());
            assert_eq!(world.width() % 64, 0);
            assert_eq!(world.origin_surface_y.len(), world.width());
            let min_sy = world.origin_surface_y.iter().copied().min().unwrap_or(0);
            let max_depth = world.height() as i32 - min_sy;
            assert!(max_depth <= 256, "max depth {max_depth} exceeds 256");
        }
    }

    #[test]
    fn origin_surface_y_stays_fixed_after_digging_and_roofing() {
        let rules = CustomRules::standard();
        let mut world = World::generate(99, &rules);
        let tx = world.spawn_x + 4;
        let orig = world.origin_surface_y_at(tx);

        for dy in 0..25 {
            world.edit_tile(tx, orig + dy, TileId::Air);
        }
        world.edit_tile(tx, orig - 8, TileId::Stone);
        world.flush_dirty_lighting();

        assert_eq!(world.origin_surface_y_at(tx), orig);
        assert_eq!(world.depth_m_at(tx, orig + 20), 20);
        assert!(world.surface_y[world.wrap_x(tx)] != orig);
    }

    #[test]
    fn spherical_cardinal_geometry_and_four_relics_exist() {
        let rules = CustomRules::standard();
        let world = World::generate(1234, &rules);
        let w = world.width() as i32;

        assert!((world.latitude_at(0) - 1.0).abs() < 1e-4);
        assert!((world.latitude_at(w / 8) - 0.5).abs() < 1e-4);
        assert!(world.latitude_at(w / 4).abs() < 1e-4);
        assert!((world.latitude_at(w / 2) + 1.0).abs() < 1e-4);
        assert!(world.latitude_at(3 * w / 4).abs() < 1e-4);

        let expected = [
            (0, ItemId::NorthPoleHat),
            (w / 4, ItemId::SunriseHat),
            (w / 2, ItemId::SouthPoleBoots),
            (3 * w / 4, ItemId::SunsetSkirt),
        ];

        for (cx, relic) in expected {
            let sy = world.origin_surface_y_at(cx);
            let pos = TilePos::new(cx, sy - 1);
            assert_eq!(world.tile_at(cx, sy - 1), TileId::GoldChest);
            assert_eq!(world.tile_at(cx, sy - 2), TileId::Air);
            assert!(world.tile_at(cx, sy).is_solid());
            let chest = world.chests.get(&pos).expect("cardinal relic chest");
            assert!(
                chest.iter().any(|stack| stack.item == relic),
                "missing relic {relic:?} at x={cx}"
            );
        }
    }

    #[test]
    fn standard_world_contains_all_v16_features_and_respects_custom_rule_toggles() {
        let std_world = World::generate(777, &CustomRules::standard());

        let has_tile = |target: TileId| {
            std_world
                .tiles
                .iter()
                .any(|&raw| TileId::from_u8(raw) == target)
        };

        assert!(has_tile(TileId::Water));
        assert!(has_tile(TileId::Kelp));
        assert!(has_tile(TileId::Portal));
        assert!(has_tile(TileId::CoalOre));
        assert!(has_tile(TileId::CopperOre));
        assert!(has_tile(TileId::TinOre));
        assert!(has_tile(TileId::IronOre));
        assert!(has_tile(TileId::GoldOre));
        assert!(has_tile(TileId::OilDeposit));
        assert!(has_tile(TileId::TitaniumOre));
        assert!(has_tile(TileId::PlatinumOre));
        assert!(has_tile(TileId::AmethystOre));
        assert!(has_tile(TileId::SapphireOre));
        assert!(has_tile(TileId::EmeraldOre));
        assert!(has_tile(TileId::RubyOre));
        assert!(has_tile(TileId::DiamondOre));
        assert!(has_tile(TileId::TimeCrystalOre));
        assert!(has_tile(TileId::Vine));
        assert!(has_tile(TileId::AppleLeaves));
        assert!(!std_world.troll_lairs.is_empty());
        assert!(std_world.chests.len() >= 6);

        let mut dry_no_sky = CustomRules::standard();
        dry_no_sky.oceans = OceanSetting::None;
        dry_no_sky.sky_islands = DensitySetting::None;
        dry_no_sky.caves = DensitySetting::None;
        let filtered = World::generate(777, &dry_no_sky);

        assert!(!filtered.tiles.iter().any(|&raw| TileId::from_u8(raw) == TileId::Water));
        assert!(!filtered.tiles.iter().any(|&raw| TileId::from_u8(raw) == TileId::Vine));
        for y in 0..filtered.sky_island_floor_y {
            for x in 0..filtered.width() as i32 {
                assert!(
                    !filtered.tile_at(x, y).is_solid(),
                    "unexpected sky island block at ({x}, {y})"
                );
            }
        }
    }

    #[test]
    fn sky_islands_stay_below_space_have_solid_ground_no_overlap_and_all_five_gem_trees() {
        use crate::ids::GemKind;
        use crate::world::flora::PlantSpecies;

        let check_world = |preset: WorldSize, seed: u32, density: DensitySetting, expected_chests: usize| {
            let mut rules = CustomRules::standard();
            rules.world_size = preset;
            rules.sky_islands = density;
            let world = World::generate(seed, &rules);

            for y in 0..world.space_altitude_y {
                for x in 0..world.width() as i32 {
                    assert_eq!(
                        world.tile_at(x, y),
                        TileId::Air,
                        "tile entered Space at ({x}, {y}) for {preset:?} seed={seed} density={density:?}"
                    );
                }
            }

            let sky_chests: Vec<TilePos> = world
                .chests
                .keys()
                .copied()
                .filter(|pos| pos.y < world.sky_island_floor_y)
                .collect();
            assert_eq!(
                sky_chests.len(),
                expected_chests,
                "sky chest count mismatch for {preset:?} seed={seed} density={density:?}"
            );

            for &pos in &sky_chests {
                assert!(
                    pos.y >= world.space_altitude_y,
                    "sky chest in Space at {pos:?}"
                );
                assert_eq!(world.tile_at(pos.x, pos.y), TileId::GoldChest);
                assert!(
                    world.tile_at(pos.x, pos.y + 1).is_solid(),
                    "floating sky chest at {pos:?} for {preset:?} seed={seed}"
                );
            }

            for i in 0..sky_chests.len() {
                for j in (i + 1)..sky_chests.len() {
                    let dist = world.angular_dist(sky_chests[i].x, sky_chests[j].x);
                    assert!(
                        dist >= 15,
                        "sky islands too close ({dist}) for {preset:?} seed={seed} density={density:?}"
                    );
                }
            }

            for gem in GemKind::ALL {
                assert!(
                    world
                        .tiles
                        .iter()
                        .any(|&raw| TileId::from_u8(raw) == gem.leaves_tile()),
                    "missing {gem:?} leaves for {preset:?} seed={seed} density={density:?}"
                );
                assert!(
                    world.plants.iter().any(|(&pos, st)| {
                        st.species == PlantSpecies::GemTree(gem)
                            && pos.y >= world.space_altitude_y
                            && world.tile_at(pos.x, pos.y + 1).is_solid()
                    }),
                    "missing grounded {gem:?} tree for {preset:?} seed={seed} density={density:?}"
                );
            }
        };

        for preset in WorldSize::ALL {
            for seed in [0_u32, 1, 42, 777, 1234, u32::MAX] {
                check_world(preset, seed, DensitySetting::Normal, 6);
            }
        }
        for seed in [0_u32, 42, u32::MAX] {
            check_world(WorldSize::Quarter, seed, DensitySetting::Abundant, 10);
        }
    }

    #[test]
    fn edit_tile_preserves_fluid_ice_plant_invariants_and_save_round_trip() {
        use crate::rules::TemperatureSetting;
        use crate::world::flora::PlantSpecies;

        let mut rules = CustomRules::standard();
        rules.world_size = WorldSize::Quarter;
        let mut sim = crate::sim::Simulation::new(77, rules);

        // Freeze exposed ocean surface tiles via genuine step_fluid so Water, frozen Ice, and Kelp all coexist.
        let mut frozen_rules = rules;
        frozen_rules.temperature = TemperatureSetting::Frozen;
        for _ in 0..8 {
            sim.world_mut().step_fluid(0.1, 0.0, &frozen_rules, 64);
        }

        let w = sim.world().width();
        let mut water_cells = Vec::new();
        let mut frozen_ice_cell = None;
        for (idx, &raw) in sim.world().tiles.iter().enumerate() {
            let tile = TileId::from_u8(raw);
            let x = (idx % w) as i32;
            let y = (idx / w) as i32;
            if tile == TileId::Water && sim.world().fluid_level[idx] > 0 && water_cells.len() < 2 {
                water_cells.push((x, y));
            }
            if tile == TileId::Ice && sim.world().frozen_fluid[idx] > 0 && frozen_ice_cell.is_none()
            {
                frozen_ice_cell = Some((x, y));
            }
        }
        assert_eq!(water_cells.len(), 2, "expected at least 2 ocean Water tiles");
        let ice_pos = frozen_ice_cell.expect("expected frozen Ice tile");
        let kelp_pos = sim
            .world()
            .plants
            .iter()
            .find(|(_, st)| st.species == PlantSpecies::Kelp)
            .map(|(&pos, _)| pos)
            .expect("expected underwater Kelp plant");

        // 1. Place Ice onto Water
        let (wx0, wy0) = water_cells[0];
        sim.world_mut().edit_tile(wx0, wy0, TileId::Ice);
        assert_eq!(sim.world().tile_at(wx0, wy0), TileId::Ice);
        assert_eq!(sim.world().fluid_level_at(wx0, wy0), 0);
        assert_eq!(sim.world().frozen_fluid_at(wx0, wy0), 0);

        // 2. Place Torch onto frozen Ice
        sim.world_mut().edit_tile(ice_pos.0, ice_pos.1, TileId::Torch);
        assert_eq!(sim.world().tile_at(ice_pos.0, ice_pos.1), TileId::Torch);
        assert_eq!(sim.world().fluid_level_at(ice_pos.0, ice_pos.1), 0);
        assert_eq!(sim.world().frozen_fluid_at(ice_pos.0, ice_pos.1), 0);

        // 3. Place Torch onto Water
        let (wx1, wy1) = water_cells[1];
        sim.world_mut().edit_tile(wx1, wy1, TileId::Torch);
        assert_eq!(sim.world().tile_at(wx1, wy1), TileId::Torch);
        assert_eq!(sim.world().fluid_level_at(wx1, wy1), 0);
        assert_eq!(sim.world().frozen_fluid_at(wx1, wy1), 0);

        // 4. Edit Air onto underwater Kelp restores Water and removes plant metadata
        sim.world_mut().edit_tile(kelp_pos.x, kelp_pos.y, TileId::Air);
        assert_eq!(sim.world().tile_at(kelp_pos.x, kelp_pos.y), TileId::Water);
        assert!(sim.world().fluid_level_at(kelp_pos.x, kelp_pos.y) > 0);
        assert_eq!(sim.world().frozen_fluid_at(kelp_pos.x, kelp_pos.y), 0);
        assert!(!sim.world().plants.contains_key(&kelp_pos));

        // Verify all fluid/tile invariants across the entire world
        for i in 0..sim.world().tiles.len() {
            let tile = TileId::from_u8(sim.world().tiles[i]);
            let liq = sim.world().fluid_level[i];
            let ice = sim.world().frozen_fluid[i];
            assert!(liq <= fluid::MAX_FLUID);
            assert!(ice <= fluid::MAX_FLUID);
            assert!(!(liq > 0 && ice > 0));
            assert!(!(ice > 0 && tile != TileId::Ice));
            assert!(!(liq > 0 && !tile.can_contain_fluid()));
            assert!(!(tile == TileId::Water && liq == 0));
        }

        let saved = sim.to_save_json();
        assert!(crate::sim::Simulation::from_save_json(&saved).is_ok());
    }

    #[test]
    fn extreme_i32_coords_and_clamped_sky_floor_never_overflow_or_hang() {
        let mut rules = CustomRules::standard();
        rules.world_size = WorldSize::Quarter;
        let mut world = World::generate(19, &rules);
        let half_w = (world.width() as i32) / 2;

        for (a, b) in [
            (i32::MIN, i32::MAX),
            (i32::MAX, i32::MIN),
            (i32::MIN, 0),
            (0, i32::MAX),
        ] {
            let dx = world.shortest_dx_i32(a, b);
            assert!((-half_w..=half_w).contains(&dx));
            let ad = world.angular_dist(a, b);
            assert!((0..=half_w).contains(&ad));
        }

        let _ = world.depth_m_at(i32::MIN, i32::MIN);
        let _ = world.depth_m_at(i32::MAX, i32::MAX);
        let t1 = world.ambient_temperature_c(i32::MAX, i32::MIN, 0.5, 0.0, &rules);
        let t2 = world.ambient_temperature_c(i32::MIN, i32::MAX, 0.5, 0.0, &rules);
        assert!(t1.is_finite() && (-45.0..=65.0).contains(&t1));
        assert!(t2.is_finite() && (-45.0..=65.0).contains(&t2));
        let _ = world.is_sheltered_at(i32::MIN, i32::MIN);
        let _ = world.biome_at_pos(i32::MAX, world.space_altitude_y + 1);
        world.reveal_circle(i32::MAX, i32::MIN, 8);

        world.sky_island_floor_y = i32::MAX;
        let bytes = world.minimap_bytes(&[], 0, &[]);
        assert_eq!(&bytes[0..4], b"BHMM");
    }
}
