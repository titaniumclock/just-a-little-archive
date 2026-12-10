use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::ids::{GemKind, ItemId, TileId, TilePos};
use crate::rules::CustomRules;
use crate::types::{DAY_DURATION_SECS, TileDrop};
use crate::world::World;
use crate::world::r#gen::place_tree;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TempRange {
    pub min_c: f32,
    pub max_c: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlantSpecies {
    AppleTree,
    PineTree,
    PalmTree,
    Coffee,
    Flax,
    Carrot,
    Kelp,
    GemTree(GemKind),
}

impl PlantSpecies {
    pub const fn accepts_soil(self, soil: TileId) -> bool {
        match self {
            Self::AppleTree | Self::Coffee | Self::Flax | Self::Carrot | Self::GemTree(_) => {
                matches!(soil, TileId::Grass | TileId::Dirt | TileId::Compost)
            }
            Self::PineTree => {
                matches!(
                    soil,
                    TileId::Snow | TileId::Grass | TileId::Dirt | TileId::Compost
                )
            }
            Self::PalmTree => {
                matches!(
                    soil,
                    TileId::Sand | TileId::Grass | TileId::Dirt | TileId::Compost
                )
            }
            Self::Kelp => {
                matches!(
                    soil,
                    TileId::Sand | TileId::Dirt | TileId::Clay | TileId::Compost
                )
            }
        }
    }

    pub const fn min_sky_light(self) -> u8 {
        match self {
            Self::Kelp => 3,
            Self::PineTree | Self::Flax | Self::Carrot => 7,
            Self::AppleTree | Self::Coffee | Self::GemTree(_) => 8,
            Self::PalmTree => 9,
        }
    }

    pub const fn ideal_temp_range(self) -> TempRange {
        match self {
            Self::AppleTree => TempRange { min_c: 4.0, max_c: 36.0 },
            Self::PineTree => TempRange { min_c: -22.0, max_c: 26.0 },
            Self::PalmTree => TempRange { min_c: 16.0, max_c: 44.0 },
            Self::Coffee => TempRange { min_c: 14.0, max_c: 38.0 },
            Self::Flax => TempRange { min_c: 4.0, max_c: 34.0 },
            Self::Carrot => TempRange { min_c: 0.0, max_c: 30.0 },
            Self::Kelp => TempRange { min_c: -2.0, max_c: 36.0 },
            Self::GemTree(_) => TempRange { min_c: -15.0, max_c: 40.0 },
        }
    }

    pub const fn base_stages_per_day(self) -> f32 {
        match self {
            Self::AppleTree | Self::PalmTree => 1.5,
            Self::PineTree => 1.4,
            Self::Coffee => 2.2,
            Self::Flax | Self::Carrot => 2.5,
            Self::Kelp => 2.0,
            Self::GemTree(_) => 0.6,
        }
    }

    pub const fn is_underwater_only(self) -> bool {
        matches!(self, Self::Kelp)
    }

    pub const fn sapling_tile(self) -> TileId {
        match self {
            Self::AppleTree | Self::GemTree(_) => TileId::AppleSapling,
            Self::PineTree => TileId::PineSapling,
            Self::PalmTree => TileId::PalmSapling,
            Self::Coffee => TileId::CoffeePlant,
            Self::Flax => TileId::FlaxCrop,
            Self::Carrot => TileId::CarrotCrop,
            Self::Kelp => TileId::Kelp,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PlantState {
    pub species: PlantSpecies,
    pub stage: u8,
    pub growth: f32,
    pub max_height: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlantError {
    OutOfBounds,
    RequiresWater,
    CannotPlantInWater,
    CellOccupied,
    InvalidSoil,
}

impl World {
    pub fn try_plant(&mut self, tx: i32, ty: i32, species: PlantSpecies) -> Result<(), PlantError> {
        if ty < 2 || ty >= self.height as i32 - 2 {
            return Err(PlantError::OutOfBounds);
        }
        let wx = self.wrap_x(tx) as i32;
        let current = self.tile_at(wx, ty);
        let fluid = self.fluid_level_at(wx, ty);

        if species.is_underwater_only() {
            if current != TileId::Water || fluid < 4 {
                return Err(PlantError::RequiresWater);
            }
        } else {
            if fluid > 0 {
                return Err(PlantError::CannotPlantInWater);
            }
            if current != TileId::Air {
                return Err(PlantError::CellOccupied);
            }
        }

        let soil = self.tile_at(wx, ty + 1);
        if !species.accepts_soil(soil) {
            return Err(PlantError::InvalidSoil);
        }

        let max_height = match species {
            PlantSpecies::AppleTree | PlantSpecies::GemTree(_) => 4,
            PlantSpecies::PineTree | PlantSpecies::PalmTree => 5,
            PlantSpecies::Kelp => 5,
            _ => 1,
        };

        self.set_tile(wx, ty, species.sapling_tile());
        self.plants.insert(
            TilePos::new(wx, ty),
            PlantState {
                species,
                stage: 0,
                growth: 0.0,
                max_height,
            },
        );
        self.mark_light_dirty(wx, ty);
        Ok(())
    }

    pub fn step_flora(
        &mut self,
        scaled_dt: f32,
        day_brightness: f32,
        axial_tilt: f32,
        rules: &CustomRules,
    ) {
        let positions: Vec<TilePos> = self.plants.keys().copied().collect();
        let mut to_remove = Vec::new();
        let mut mature_trees = Vec::new();

        for pos in positions {
            let Some(mut state) = self.plants.get(&pos).copied() else {
                continue;
            };

            if state.species.is_underwater_only() && self.fluid_level_at(pos.x, pos.y) < 4 {
                self.edit_tile(pos.x, pos.y, TileId::Air);
                to_remove.push(pos);
                continue;
            }

            let soil = self.tile_at(pos.x, pos.y + 1);
            if !state.species.accepts_soil(soil) {
                to_remove.push(pos);
                continue;
            }

            let soil_mult = if soil == TileId::Compost { 2.5 } else { 1.0 };
            let sky = self.sky_light_at(pos.x, pos.y);
            let light_mult = if sky < state.species.min_sky_light() || day_brightness < 0.20 {
                0.0
            } else {
                (sky as f32 / 15.0) * day_brightness.max(0.35)
            };

            let temp = self.ambient_temperature_c(pos.x, pos.y, day_brightness, axial_tilt, rules);
            let range = state.species.ideal_temp_range();
            let temp_mult = if temp >= range.min_c && temp <= range.max_c {
                1.0
            } else if temp >= range.min_c - 6.0 && temp <= range.max_c + 6.0 {
                0.25
            } else {
                0.0
            };

            let delta = (scaled_dt / DAY_DURATION_SECS)
                * state.species.base_stages_per_day()
                * soil_mult
                * light_mult
                * temp_mult;
            if delta <= 0.0 {
                continue;
            }

            state.growth += delta;
            if state.stage < 3 {
                while state.growth >= 1.0 && state.stage < 3 {
                    state.growth -= 1.0;
                    state.stage += 1;
                    if state.species == PlantSpecies::Kelp {
                        let grow_y = pos.y - state.stage as i32;
                        if grow_y > self.sea_level_y
                            && self.tile_at(pos.x, grow_y) == TileId::Water
                            && self.fluid_level_at(pos.x, grow_y) >= 4
                        {
                            self.set_tile(pos.x, grow_y, TileId::Kelp);
                            self.mark_light_dirty(pos.x, grow_y);
                        }
                    } else if state.stage == 3
                        && matches!(
                            state.species,
                            PlantSpecies::AppleTree
                                | PlantSpecies::PineTree
                                | PlantSpecies::PalmTree
                                | PlantSpecies::GemTree(_)
                        )
                    {
                        mature_trees.push((pos, state.species, state.max_height));
                    }
                }
            } else if state.growth >= 1.5 {
                state.growth = 0.0;
                if state.species == PlantSpecies::AppleTree {
                    regrow_apple_leaf(self, pos);
                }
            }

            self.plants.insert(pos, state);
        }

        for pos in to_remove {
            self.plants.remove(&pos);
        }

        for (pos, species, max_h) in mature_trees {
            place_tree(self, pos.x, pos.y, species, max_h);
            let h = max_h.clamp(3, 7) as i32;
            let top_y = (pos.y - h - 2).max(0);
            let mid_y = (pos.y + top_y) / 2;
            let half_y = (pos.y - top_y + 1) / 2;
            self.recompute_light_region(pos.x, mid_y, half_y.max(2));
        }
    }

    pub fn harvest_flora_at(&mut self, tx: i32, ty: i32) -> Vec<TileDrop> {
        let wx = self.wrap_x(tx) as i32;
        let tile = self.tile_at(wx, ty);

        // Kelp harvest: clear upward contiguous Kelp while strictly preserving Water fluid level!
        if tile == TileId::Kelp {
            let mut count = 0_u32;
            let mut cy = ty;
            while cy >= 0 && self.tile_at(wx, cy) == TileId::Kelp {
                if let Some(idx) = self.tile_index(wx, cy) {
                    if self.fluid_level[idx] > 0 {
                        self.tiles[idx] = TileId::Water as u8;
                    } else {
                        self.tiles[idx] = TileId::Air as u8;
                    }
                    self.mark_light_dirty(wx, cy);
                }
                self.plants.remove(&TilePos::new(wx, cy));
                count += 1;
                cy -= 1;
            }
            return vec![TileDrop::new(ItemId::Kelp, count)];
        }

        // Fruit / Gem leaf plucking without chopping trunk
        if tile == TileId::AppleLeaves {
            self.edit_tile(wx, ty, TileId::Leaves);
            return vec![TileDrop::new(ItemId::Apple, 1)];
        }
        if let Some(gem) = gem_for_leaf(tile) {
            self.edit_tile(wx, ty, TileId::Leaves);
            return vec![TileDrop::new(gem.gem_item(), 1)];
        }

        // Crop harvesting
        let pos = TilePos::new(wx, ty);
        if let Some(mut state) = self.plants.get(&pos).copied() {
            match state.species {
                PlantSpecies::Coffee => {
                    if state.stage >= 3 {
                        state.stage = 2;
                        state.growth = 0.0;
                        self.plants.insert(pos, state);
                        return vec![TileDrop::new(ItemId::CoffeeCherry, 2)];
                    }
                    self.plants.remove(&pos);
                    self.edit_tile(wx, ty, TileId::Air);
                    return vec![TileDrop::new(ItemId::CoffeeCherry, 1)];
                }
                PlantSpecies::Flax => {
                    self.plants.remove(&pos);
                    self.edit_tile(wx, ty, TileId::Air);
                    if state.stage >= 3 {
                        return vec![
                            TileDrop::new(ItemId::Flax, 2),
                            TileDrop::new(ItemId::FlaxSeed, 2),
                        ];
                    }
                    return vec![TileDrop::new(ItemId::FlaxSeed, 1)];
                }
                PlantSpecies::Carrot => {
                    self.plants.remove(&pos);
                    self.edit_tile(wx, ty, TileId::Air);
                    if state.stage >= 3 {
                        return vec![TileDrop::new(ItemId::Carrot, 2)];
                    }
                    return vec![TileDrop::new(ItemId::Carrot, 1)];
                }
                _ => {}
            }
        }

        // Tree felling: bounded BFS over connected trunk & canopy above chop point
        if matches!(tile, TileId::WoodTrunk | TileId::PalmTrunk) {
            let mut drops: Vec<TileDrop> = Vec::new();
            let mut queue = VecDeque::new();
            let mut cleared = 0_usize;
            let mut min_y = ty;
            let mut max_y = ty;
            queue.push_back((wx, ty));

            while let Some((cx, cy)) = queue.pop_front() {
                if cleared >= 48 {
                    break;
                }
                let t = self.tile_at(cx, cy);
                if !is_tree_part(t) {
                    continue;
                }
                if let Some(drop) = t.drop_item() {
                    add_drop(&mut drops, drop);
                }
                self.set_tile(cx, cy, TileId::Air);
                self.plants.remove(&TilePos::new(cx, cy));
                min_y = min_y.min(cy);
                max_y = max_y.max(cy);
                cleared += 1;

                let nbrs = [(cx, cy - 1), (cx - 1, cy), (cx + 1, cy)];
                for (nx, ny) in nbrs {
                    if ny < 0 || ny > ty {
                        continue;
                    }
                    if self.angular_dist(nx, wx) > 2 {
                        continue;
                    }
                    if is_tree_part(self.tile_at(nx, ny)) {
                        queue.push_back((self.wrap_x(nx) as i32, ny));
                    }
                }
            }
            if cleared > 0 {
                let mid_y = (min_y + max_y) / 2;
                let half_y = (max_y - min_y + 1) / 2;
                self.recompute_light_region(wx, mid_y, half_y.max(2));
            }
            return drops;
        }

        Vec::new()
    }
}

fn regrow_apple_leaf(world: &mut World, root: TilePos) {
    for dy in 3..=6 {
        for dx in -2..=2 {
            let tx = world.wrap_x(root.x + dx) as i32;
            let ty = root.y - dy;
            if world.tile_at(tx, ty) == TileId::Leaves {
                world.set_tile(tx, ty, TileId::AppleLeaves);
                return;
            }
        }
    }
}

const fn is_tree_part(tile: TileId) -> bool {
    matches!(
        tile,
        TileId::WoodTrunk
            | TileId::PalmTrunk
            | TileId::Leaves
            | TileId::AppleLeaves
            | TileId::PineLeaves
            | TileId::PalmLeaves
            | TileId::AmethystLeaves
            | TileId::SapphireLeaves
            | TileId::EmeraldLeaves
            | TileId::RubyLeaves
            | TileId::DiamondLeaves
    )
}

const fn gem_for_leaf(tile: TileId) -> Option<GemKind> {
    match tile {
        TileId::AmethystLeaves => Some(GemKind::Amethyst),
        TileId::SapphireLeaves => Some(GemKind::Sapphire),
        TileId::EmeraldLeaves => Some(GemKind::Emerald),
        TileId::RubyLeaves => Some(GemKind::Ruby),
        TileId::DiamondLeaves => Some(GemKind::Diamond),
        _ => None,
    }
}

fn add_drop(drops: &mut Vec<TileDrop>, drop: TileDrop) {
    if let Some(existing) = drops.iter_mut().find(|d| d.item == drop.item) {
        existing.qty += drop.qty;
    } else {
        drops.push(drop);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::WorldSize;

    #[test]
    fn compost_accelerates_growth_glass_allows_indoor_growth_and_kelp_preserves_water() {
        let mut rules = CustomRules::standard();
        rules.world_size = WorldSize::Quarter;
        let mut world = World::generate(88, &rules);
        let sx = world.spawn_x;
        let sy = world.origin_surface_y_at(sx);

        // Dry air refuses Kelp
        assert_eq!(
            world.try_plant(sx + 2, sy - 1, PlantSpecies::Kelp),
            Err(PlantError::RequiresWater)
        );

        // Compare Carrot on Dirt vs Compost
        let x_dirt = sx + 2;
        let x_compost = sx + 4;
        world.edit_tile(x_dirt, sy, TileId::Dirt);
        world.edit_tile(x_compost, sy, TileId::Compost);
        world.edit_tile(x_dirt, sy - 1, TileId::Air);
        world.edit_tile(x_compost, sy - 1, TileId::Air);
        world.flush_dirty_lighting();

        world
            .try_plant(x_dirt, sy - 1, PlantSpecies::Carrot)
            .expect("plant on dirt");
        world
            .try_plant(x_compost, sy - 1, PlantSpecies::Carrot)
            .expect("plant on compost");

        // Indoor GlassWindow vs sealed dark Stone chamber
        let x_glass = sx + 10;
        let gsy = world.origin_surface_y_at(x_glass);
        for y in 0..gsy {
            world.set_tile(x_glass, y, TileId::Air);
        }
        world.edit_tile(x_glass, gsy, TileId::Dirt);
        world.edit_tile(x_glass, gsy - 2, TileId::GlassWindow);

        let x_dark = sx + 20;
        let dsy = world.origin_surface_y_at(x_dark);
        world.edit_tile(x_dark, dsy, TileId::Dirt);
        world.edit_tile(x_dark, dsy - 1, TileId::Air);
        for dx in -5..=5 {
            world.edit_tile(x_dark + dx, dsy - 2, TileId::Stone);
            world.edit_tile(x_dark + dx, dsy - 3, TileId::Stone);
            world.edit_tile(x_dark + dx, dsy - 4, TileId::Stone);
        }
        for dy in -4..=0 {
            world.edit_tile(x_dark - 4, dsy + dy, TileId::Stone);
            world.edit_tile(x_dark - 3, dsy + dy, TileId::Stone);
            world.edit_tile(x_dark - 2, dsy + dy, TileId::Stone);
            world.edit_tile(x_dark + 2, dsy + dy, TileId::Stone);
            world.edit_tile(x_dark + 3, dsy + dy, TileId::Stone);
            world.edit_tile(x_dark + 4, dsy + dy, TileId::Stone);
        }
        world.recompute_lighting_full();

        world
            .try_plant(x_glass, gsy - 1, PlantSpecies::Flax)
            .expect("plant under glass");
        world
            .try_plant(x_dark, dsy - 1, PlantSpecies::Flax)
            .expect("plant in dark");

        for _ in 0..20 {
            world.step_flora(5.0, 1.0, 0.0, &rules);
        }

        let p_dirt = world.plants[&TilePos::new(x_dirt, sy - 1)];
        let p_compost = world.plants[&TilePos::new(x_compost, sy - 1)];
        let dirt_progress = p_dirt.stage as f32 + p_dirt.growth;
        let compost_progress = p_compost.stage as f32 + p_compost.growth;
        assert!(compost_progress > dirt_progress * 2.0);

        let p_glass = world.plants[&TilePos::new(x_glass, gsy - 1)];
        let p_dark = world.plants[&TilePos::new(x_dark, dsy - 1)];
        assert!(p_glass.stage as f32 + p_glass.growth > 0.2);
        assert_eq!(p_dark.stage, 0);
        assert_eq!(p_dark.growth, 0.0);

        // Kelp harvest preserves exact ocean fluid volume
        let v_before = world.total_fluid_volume();
        let kelp_pos = world
            .plants
            .iter()
            .find(|(_, st)| st.species == PlantSpecies::Kelp)
            .map(|(&pos, _)| pos)
            .expect("ocean should contain generated kelp");
        let drops = world.harvest_flora_at(kelp_pos.x, kelp_pos.y);
        assert!(!drops.is_empty());
        assert_eq!(world.total_fluid_volume(), v_before);
    }

    #[test]
    fn sapling_maturity_preserves_glass_water_and_spawn_portal() {
        use crate::sim::Simulation;

        let mut rules = CustomRules::standard();
        rules.world_size = WorldSize::Quarter;
        let mut sim = Simulation::new(42, rules);
        let sx = sim.world().spawn_x + 4;
        let sy = sim.world().origin_surface_y_at(sx);

        // 1. Build a GlassWindow ceiling holding a walled Water tank above an AppleSapling on Compost
        for y in 0..sy {
            sim.world_mut().edit_tile(sx, y, TileId::Air);
        }
        sim.world_mut().edit_tile(sx, sy, TileId::Compost);
        sim.world_mut().edit_tile(sx, sy - 2, TileId::GlassWindow);
        sim.world_mut().edit_tile(sx - 1, sy - 3, TileId::Stone);
        sim.world_mut().edit_tile(sx + 1, sy - 3, TileId::Stone);
        sim.world_mut().edit_tile(sx, sy - 3, TileId::Water);
        sim.world_mut().recompute_lighting_full();

        let vol_before = sim.world().total_fluid_volume();
        sim.world_mut()
            .try_plant(sx, sy - 1, PlantSpecies::AppleTree)
            .expect("plant apple sapling under glass+water");

        for _ in 0..120 {
            sim.world_mut().step_flora(5.0, 1.0, 0.0, &rules);
        }

        assert_eq!(sim.world().plants[&TilePos::new(sx, sy - 1)].stage, 3);
        assert_eq!(sim.world().tile_at(sx, sy - 1), TileId::WoodTrunk);
        assert_eq!(sim.world().fluid_level_at(sx, sy - 1), 0);
        assert_eq!(sim.world().tile_at(sx, sy - 2), TileId::GlassWindow);
        assert_eq!(sim.world().tile_at(sx, sy - 3), TileId::Water);
        assert_eq!(sim.world().fluid_level_at(sx, sy - 3), crate::world::fluid::MAX_FLUID);
        assert_eq!(sim.world().total_fluid_volume(), vol_before);

        // Clean save round-trip must succeed with zero fluid invariant violations
        let saved = sim.to_save_json();
        Simulation::from_save_json(&saved).expect("save round-trip after sapling under glass+water");

        // 2. Sapling maturing directly below Spawn Portal never overwrites TileId::Portal
        let portal = sim.world().spawn_portal_pos();
        sim.world_mut().edit_tile(portal.x, portal.y + 1, TileId::Air);
        sim.world_mut().edit_tile(portal.x, portal.y + 2, TileId::Air);
        sim.world_mut().edit_tile(portal.x, portal.y + 3, TileId::Compost);
        sim.world_mut().recompute_lighting_full();
        sim.world_mut()
            .try_plant(portal.x, portal.y + 2, PlantSpecies::AppleTree)
            .expect("plant sapling below portal");

        for _ in 0..120 {
            sim.world_mut().step_flora(5.0, 1.0, 0.0, &rules);
        }

        assert_eq!(sim.world().tile_at(portal.x, portal.y), TileId::Portal);
        let saved_after_portal = sim.to_save_json();
        Simulation::from_save_json(&saved_after_portal).expect("save round-trip after portal test");
    }
}
