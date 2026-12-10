use std::collections::BTreeMap;
use std::f32::consts::TAU;

use crate::crafting::{ChestKind, ChestState, StationState};
use crate::ids::{BackwallId, Biome, GemKind, ItemId, StationKind, TileId, TilePos};
use crate::rules::{ClimateSetting, CustomRules, DensitySetting, OceanSetting};
use crate::types::ItemStack;
use crate::world::flora::{PlantSpecies, PlantState};
use crate::world::fluid::MAX_FLUID;
use crate::world::{World, cell_hash_f32, cell_hash_u32, splitmix32};

pub fn generate_world(seed: u32, rules: &CustomRules) -> World {
    let size = rules.world_size;
    let width = size.width();
    let height = size.height();
    let spawn_x = (width / 8) as i32;
    let surface_base_y = size.surface_base_y();
    let sea_level_y = size.sea_level_y();
    let space_altitude_y = size.space_altitude_y();
    let sky_island_floor_y = size.sky_island_floor_y();

    let total = width * height;
    let mut world = World {
        seed,
        size,
        width,
        height,
        spawn_x,
        surface_base_y,
        sea_level_y,
        space_altitude_y,
        sky_island_floor_y,
        tiles: vec![TileId::Air as u8; total],
        backwalls: vec![BackwallId::None as u8; total],
        fluid_level: vec![0; total],
        frozen_fluid: vec![0; total],
        wire_flags: vec![0; total],
        origin_surface_y: vec![surface_base_y; width],
        column_biome: vec![Biome::Temperate; width],
        explored: vec![0; total.div_ceil(8)],
        plants: BTreeMap::new(),
        chests: BTreeMap::new(),
        portal_chest: ChestState::new(ChestKind::Portal),
        troll_lairs: Vec::new(),
        stations: BTreeMap::new(),
        door_states: BTreeMap::new(),
        surface_y: vec![surface_base_y; width],
        sky_light: vec![0; total],
        warm_light: vec![0; total],
        cool_light: vec![0; total],
        block_light: vec![0; total],
        active_fluid_cells: Vec::new(),
        dirty_light_rects: Vec::new(),
        fluid_tick_counter: 0,
        power_dirty: true,
    };

    pass1_heightfield_biomes_and_strata(&mut world, rules);
    pass2_caves_and_magma(&mut world, rules);
    pass3_ores_gems_and_time_crystals(&mut world);
    pass4_treasure_chests_and_troll_lairs(&mut world, rules);
    pass5_sky_islands(&mut world, rules);
    pass6_surface_flora_and_kelp(&mut world, rules);
    pass7_cardinal_relic_pedestals(&mut world);
    pass8_spawn_portal_clearing(&mut world, rules);
    pass9_initial_derived_and_reveal(&mut world);

    world
}

fn pass1_heightfield_biomes_and_strata(world: &mut World, rules: &CustomRules) {
    let w = world.width as i32;
    let h = world.height as i32;
    let phase_a = (splitmix32(world.seed ^ 0x1357_9BDF) & 0xFFFF) as f32 / 65535.0 * TAU;
    let phase_b = (splitmix32(world.seed ^ 0x2468_ACE0) & 0xFFFF) as f32 / 65535.0 * TAU;
    let ocean_depth = rules.oceans.max_depth() as f32;

    let cardinals = [0, w / 4, w / 2, 3 * w / 4];
    let ocean_centers: &[f32] = if world.width >= 384 {
        &[0.375, 0.625, 0.875]
    } else {
        &[0.375, 0.875]
    };

    for x in 0..w {
        let u = x as f32 / w as f32;
        let theta = u * TAU;
        let lat = world.latitude_at(x);
        let abs_lat = lat.abs();

        let rolling = (theta * 3.0 + phase_a).sin() * 3.2
            + (theta * 7.0 + phase_b).cos() * 1.8
            + (theta * 13.0 + phase_a * 0.5).sin() * 0.9;

        let polar_ridge = if abs_lat > 0.72 {
            ((abs_lat - 0.72) / 0.28) * -5.0
        } else {
            0.0
        };

        let mut ocean_dip = 0.0_f32;
        if ocean_depth > 0.0 {
            for &center_u in ocean_centers {
                let center_x = (center_u * w as f32).round() as i32;
                let dist = world.angular_dist(x, center_x) as f32;
                let radius = (w as f32 * 0.068).max(12.0);
                if dist < radius {
                    let t = 1.0 - dist / radius;
                    ocean_dip = ocean_dip.max((t * t) * (ocean_depth + 4.0));
                }
            }
        }

        // Flatten Spawn clearing and 4 cardinal shrines above sea level.
        let spawn_dist = world.angular_dist(x, world.spawn_x);
        let min_cardinal_dist = cardinals
            .iter()
            .map(|&c| world.angular_dist(x, c))
            .min()
            .unwrap_or(w);

        let mut sy_f = world.surface_base_y as f32 + rolling + polar_ridge + ocean_dip;
        if spawn_dist <= 10 {
            sy_f = world.surface_base_y as f32;
        } else if spawn_dist < 18 {
            let blend = (spawn_dist - 10) as f32 / 8.0;
            sy_f = world.surface_base_y as f32 * (1.0 - blend) + sy_f * blend;
        }
        if min_cardinal_dist <= 6 {
            sy_f = sy_f.min((world.sea_level_y - 3) as f32);
        }

        let sy = (sy_f.round() as i32).clamp(world.sky_island_floor_y + 4, h - 48);
        world.origin_surface_y[x as usize] = sy;

        let biome = if spawn_dist <= 12 {
            Biome::Temperate
        } else if abs_lat >= 0.72 {
            Biome::Polar
        } else if abs_lat <= 0.25 {
            match rules.rainfall {
                ClimateSetting::Dry => Biome::Desert,
                ClimateSetting::Wet => Biome::Tropical,
                ClimateSetting::Normal => {
                    if u < 0.5 {
                        Biome::Desert
                    } else {
                        Biome::Tropical
                    }
                }
            }
        } else if sy > world.sea_level_y && rules.oceans != OceanSetting::None {
            Biome::Ocean
        } else if sy <= world.surface_base_y - 8 {
            Biome::Alpine
        } else {
            Biome::Temperate
        };
        world.column_biome[x as usize] = biome;

        // Fill ocean water & polar sea ice (strictly volume-conserving from tick 0).
        if sy > world.sea_level_y && rules.oceans != OceanSetting::None {
            for y in world.sea_level_y..sy {
                let idx = y as usize * world.width + x as usize;
                let freeze_surface = (abs_lat >= 0.68 || matches!(rules.temperature, crate::rules::TemperatureSetting::Frozen))
                    && y < world.sea_level_y + 2;
                if freeze_surface {
                    world.tiles[idx] = TileId::Ice as u8;
                    world.frozen_fluid[idx] = MAX_FLUID;
                    world.fluid_level[idx] = 0;
                } else {
                    world.tiles[idx] = TileId::Water as u8;
                    world.fluid_level[idx] = MAX_FLUID;
                    world.frozen_fluid[idx] = 0;
                }
            }
        }

        // Fill terrain strata.
        let soil_depth = 4 + (cell_hash_u32(x, 7, world.seed) % 3) as i32;
        for y in sy..h {
            let depth = y - sy;
            let hval = cell_hash_f32(x, y, world.seed ^ 0x55AA_1234);
            let idx = y as usize * world.width + x as usize;

            if y >= h - 2 {
                world.tiles[idx] = TileId::Bedrock as u8;
                world.backwalls[idx] = BackwallId::CaveStone as u8;
                continue;
            }

            let tile = if depth < soil_depth {
                match biome {
                    Biome::Polar => {
                        if depth == 0 {
                            TileId::Snow
                        } else if hval < 0.22 {
                            TileId::Gravel
                        } else {
                            TileId::Dirt
                        }
                    }
                    Biome::Desert => {
                        if depth < 2 {
                            if hval < 0.12 {
                                TileId::BlackSand
                            } else {
                                TileId::Sand
                            }
                        } else {
                            TileId::Sandstone
                        }
                    }
                    Biome::Ocean => {
                        if depth == 0 {
                            TileId::Sand
                        } else if hval < 0.35 {
                            TileId::Clay
                        } else {
                            TileId::Gravel
                        }
                    }
                    Biome::Alpine => {
                        if depth == 0 {
                            TileId::Snow
                        } else {
                            TileId::Dirt
                        }
                    }
                    Biome::Tropical | Biome::Temperate | Biome::SkyIsland | Biome::Space => {
                        if depth == 0 {
                            TileId::Grass
                        } else if hval < 0.16 {
                            TileId::Clay
                        } else if hval < 0.26 {
                            TileId::Gravel
                        } else {
                            TileId::Dirt
                        }
                    }
                }
            } else if biome == Biome::Desert && depth < 14 {
                TileId::Sandstone
            } else if depth < 26 && hval < 0.24 {
                TileId::Limestone
            } else if depth >= 20 && hval > 0.80 {
                TileId::Marble
            } else if hval < 0.04 {
                TileId::Gravel
            } else {
                TileId::Stone
            };

            world.tiles[idx] = tile as u8;
            world.backwalls[idx] = if depth < soil_depth + 2 {
                if biome == Biome::Desert {
                    BackwallId::CaveSand as u8
                } else {
                    BackwallId::CaveDirt as u8
                }
            } else if tile == TileId::Marble {
                BackwallId::CaveMarble as u8
            } else if tile == TileId::Limestone {
                BackwallId::CaveLimestone as u8
            } else {
                BackwallId::CaveStone as u8
            };
        }
    }
}

fn pass2_caves_and_magma(world: &mut World, rules: &CustomRules) {
    let threshold = match rules.caves {
        DensitySetting::None => return,
        DensitySetting::Sparse => 0.77,
        DensitySetting::Normal => 0.72,
        DensitySetting::Abundant => 0.67,
    };

    let w = world.width as i32;
    let h = world.height as i32;
    let p1 = cell_hash_f32(11, 17, world.seed) * TAU;
    let p2 = cell_hash_f32(23, 31, world.seed) * TAU;

    for x in 0..w {
        let sy = world.origin_surface_y[x as usize];
        let is_ocean = world.column_biome[x as usize] == Biome::Ocean;
        let spawn_dist = world.angular_dist(x, world.spawn_x);
        let theta = x as f32 / w as f32 * TAU;

        for y in (sy + 4)..(h - 2) {
            let depth = y - sy;
            if spawn_dist < 7 && depth < 14 {
                continue;
            }
            if is_ocean && depth < 5 {
                continue;
            }

            let wave = ((theta * 9.0 + y as f32 * 0.23 + p1).sin()
                * (theta * 5.0 - y as f32 * 0.17 + p2).cos()
                + 1.0)
                * 0.5;
            let jitter = cell_hash_f32(x, y, world.seed ^ 0xCAFE_BABE) * 0.32;
            let cave_val = wave * 0.68 + jitter;

            let idx = y as usize * world.width + x as usize;
            if y >= h - 10 && cave_val < 0.23 {
                world.tiles[idx] = TileId::Magma as u8;
            } else if cave_val > threshold {
                world.tiles[idx] = TileId::Air as u8;
            }
        }
    }
}

fn pass3_ores_gems_and_time_crystals(world: &mut World) {
    let w = world.width as i32;
    let h = world.height as i32;
    let mut time_crystal_clusters = 0_usize;

    for x in 0..w {
        let sy = world.origin_surface_y[x as usize];
        let biome = world.column_biome[x as usize];
        let span = (h - 3 - sy).max(1) as f32;

        for y in (sy + 4)..(h - 3) {
            let tile = world.tile_at(x, y);
            if !matches!(
                tile,
                TileId::Stone | TileId::Limestone | TileId::Sandstone | TileId::Marble
            ) {
                continue;
            }
            let depth = y - sy;
            let frac = depth as f32 / span;
            let roll = cell_hash_f32(x, y, world.seed ^ 0x0E0E_5511);

            let chosen = if frac >= 0.76 && roll < 0.010 {
                Some((TileId::DiamondOre, 2))
            } else if frac >= 0.65 && roll < 0.022 {
                Some((TileId::PlatinumOre, 2))
            } else if frac >= 0.62 && roll < 0.034 {
                Some((TileId::RubyOre, 2))
            } else if frac >= 0.54 && roll < 0.052 {
                Some((TileId::TitaniumOre, 2))
            } else if frac >= 0.48 && roll < 0.066 {
                Some((TileId::EmeraldOre, 2))
            } else if frac >= 0.44 && roll < 0.072 {
                time_crystal_clusters += 1;
                Some((TileId::TimeCrystalOre, 1))
            } else if depth >= 20 && (0.35..=0.90).contains(&frac) && roll < 0.095 {
                let oil_chance = if matches!(biome, Biome::Desert | Biome::Ocean) {
                    0.095
                } else {
                    0.082
                };
                if roll < oil_chance {
                    Some((TileId::OilDeposit, 3))
                } else {
                    None
                }
            } else if frac >= 0.35 && roll < 0.112 {
                Some((TileId::GoldOre, 2))
            } else if (0.32..=0.72).contains(&frac) && roll < 0.126 {
                Some((TileId::SapphireOre, 2))
            } else if (0.18..=0.56).contains(&frac) && roll < 0.144 {
                Some((TileId::AmethystOre, 2))
            } else if frac >= 0.16 && roll < 0.182 {
                Some((TileId::IronOre, 3))
            } else if (0.10..=0.68).contains(&frac) && roll < 0.214 {
                Some((TileId::TinOre, 3))
            } else if (0.06..=0.68).contains(&frac) && roll < 0.252 {
                Some((TileId::CopperOre, 3))
            } else if (0.05..=0.85).contains(&frac) && roll < 0.295 {
                Some((TileId::CoalOre, 3))
            } else {
                None
            };

            if let Some((ore, cluster_sz)) = chosen {
                place_ore_cluster(world, x, y, ore, cluster_sz);
            }
        }
    }

    // Guarantee every seeded world has reachable Time Crystals, Titanium, Platinum, Oil, and all 5 Gems.
    let guarantees: &[(TileId, f32, i32)] = &[
        (TileId::CoalOre, 0.15, 3),
        (TileId::CopperOre, 0.20, 3),
        (TileId::TinOre, 0.25, 3),
        (TileId::IronOre, 0.35, 3),
        (TileId::AmethystOre, 0.38, 2),
        (TileId::SapphireOre, 0.48, 2),
        (TileId::GoldOre, 0.52, 2),
        (TileId::OilDeposit, 0.58, 3),
        (TileId::EmeraldOre, 0.62, 2),
        (TileId::TitaniumOre, 0.70, 2),
        (TileId::RubyOre, 0.76, 2),
        (TileId::PlatinumOre, 0.82, 2),
        (TileId::DiamondOre, 0.88, 2),
    ];

    for (i, &(ore, frac, sz)) in guarantees.iter().enumerate() {
        let tx = world.wrap_x(world.spawn_x + 12 + (i as i32) * 11) as i32;
        let sy = world.origin_surface_y[tx as usize];
        let ty = (sy + ((h - 4 - sy) as f32 * frac) as i32).clamp(sy + 5, h - 4);
        place_ore_cluster(world, tx, ty, ore, sz);
    }

    let needed_tc = 3_usize.saturating_sub(time_crystal_clusters);
    for i in 0..needed_tc {
        let tx = world.wrap_x(world.spawn_x + 24 + (i as i32) * (w / 4)) as i32;
        let sy = world.origin_surface_y[tx as usize];
        let ty = (sy + ((h - 4 - sy) as f32 * 0.60) as i32).clamp(sy + 14, h - 5);
        world.set_tile(tx, ty, TileId::TimeCrystalOre);
    }
}

fn place_ore_cluster(world: &mut World, cx: i32, cy: i32, ore: TileId, count: i32) {
    let offsets = [(0, 0), (1, 0), (0, 1), (-1, 0), (0, -1)];
    for &(dx, dy) in offsets.iter().take(count as usize) {
        let ny = cy + dy;
        if ny >= world.height as i32 - 3 {
            continue;
        }
        let cur = world.tile_at(cx + dx, ny);
        if matches!(
            cur,
            TileId::Stone | TileId::Limestone | TileId::Sandstone | TileId::Marble | TileId::Dirt
        ) {
            world.set_tile(cx + dx, ny, ore);
        }
    }
}

fn pass4_treasure_chests_and_troll_lairs(world: &mut World, rules: &CustomRules) {
    let w = world.width as i32;
    let h = world.height as i32;

    // Cave Troll lairs (3..=6 vaulted chambers)
    let lair_count = match world.size {
        crate::rules::WorldSize::Quarter => 3,
        crate::rules::WorldSize::Half => 4,
        crate::rules::WorldSize::Standard => 5,
        crate::rules::WorldSize::Large => 6,
    };

    for i in 0..lair_count {
        let base_x = (i * w) / lair_count + (w / (lair_count * 2));
        let lx = world.wrap_x(base_x) as i32;
        let sy = world.origin_surface_y[lx as usize];
        let ly = (sy + ((h - 6 - sy) as f32 * 0.56) as i32).clamp(sy + 24, h - 8);

        for dy in -3..=0 {
            for dx in -2..=2 {
                world.set_tile(lx + dx, ly + dy, TileId::Air);
                world.set_backwall(lx + dx, ly + dy, BackwallId::CaveStone);
            }
        }
        for dx in -2..=2 {
            world.set_tile(lx + dx, ly + 1, TileId::Stone);
        }
        world.set_tile(lx - 3, ly, TileId::GoldOre);
        world.set_tile(lx + 3, ly, TileId::DiamondOre);
        world.troll_lairs.push(TilePos::new(lx, ly));
    }

    if rules.treasure == DensitySetting::None {
        return;
    }

    let chest_target = match rules.treasure {
        DensitySetting::None => 0,
        DensitySetting::Sparse => 4,
        DensitySetting::Normal => 8,
        DensitySetting::Abundant => 14,
    };

    for i in 0..chest_target {
        let tx = world.wrap_x((i * (w / chest_target.max(1))) + 17) as i32;
        let sy = world.origin_surface_y[tx as usize];
        let deep = i % 2 == 1;
        let frac = if deep { 0.68 } else { 0.30 };
        let ty = (sy + ((h - 6 - sy) as f32 * frac) as i32).clamp(sy + 10, h - 6);

        // Carve small alcove so chest is reachable and standing on stone.
        world.set_tile(tx, ty - 1, TileId::Air);
        world.set_tile(tx, ty, if deep { TileId::GoldChest } else { TileId::WoodChest });
        world.set_tile(tx, ty + 1, TileId::Stone);

        let loot = if deep {
            vec![
                ItemStack::new(ItemId::GoldCoin, 4),
                ItemStack::new(ItemId::TimeCrystal, 5),
                ItemStack::new(ItemId::TitaniumOre, 3),
                ItemStack::new(ItemId::Diamond, 1),
            ]
        } else {
            vec![
                ItemStack::new(ItemId::CopperCoin, 25),
                ItemStack::new(ItemId::IronIngot, 3),
                ItemStack::new(ItemId::Apple, 4),
                ItemStack::new(ItemId::Torch, 6),
            ]
        };
        let kind = if deep {
            ChestKind::Gold
        } else {
            ChestKind::Wooden
        };
        world
            .chests
            .insert(TilePos::new(tx, ty), ChestState::from_stacks(kind, loot));
    }
}

fn pass5_sky_islands(world: &mut World, rules: &CustomRules) {
    let base_count = match rules.sky_islands {
        DensitySetting::None => return,
        DensitySetting::Sparse => 3,
        DensitySetting::Normal => 6,
        DensitySetting::Abundant => 10,
    };

    let w = world.width as i32;
    let y_lo = world.space_altitude_y + 6;
    let y_hi = world.sky_island_floor_y - 4;
    if y_hi <= y_lo {
        return;
    }

    let anchor_x = world.spawn_x + 18;
    let y_span = (y_hi - y_lo + 1) as u32;

    for i in 0..base_count {
        let cx = world.wrap_x(anchor_x + (i * w) / base_count) as i32;
        let hash = cell_hash_u32(cx, i, world.seed ^ 0x5EED_5EED);
        let top_y = y_lo + (hash % y_span) as i32;
        let half_w = 4 + ((hash >> 8) % 4) as i32;
        let thickness = 3 + ((hash >> 12) % 3) as i32;

        for dx in -half_w..=half_w {
            let taper = ((dx.abs() as f32 / (half_w + 1) as f32) * thickness as f32).floor() as i32;
            let col_thick = (thickness - taper).max(1);
            for dy in 0..col_thick {
                let ty = top_y + dy;
                if ty >= world.sky_island_floor_y - 1 {
                    continue;
                }
                let tile = if dy == 0 {
                    TileId::Grass
                } else if dy == 1 {
                    TileId::Dirt
                } else if (dx + dy).rem_euclid(3) == 0 {
                    TileId::Marble
                } else {
                    TileId::Stone
                };
                world.set_tile(cx + dx, ty, tile);
            }

            // Draping vines underneath sky island
            if dx.abs() < half_w && (dx + i).rem_euclid(3) == 0 {
                let vine_start = top_y + col_thick;
                let vine_len = 2 + (cell_hash_u32(cx + dx, top_y, world.seed) % 3) as i32;
                for v in 0..vine_len {
                    let vy = vine_start + v;
                    if vy < world.sky_island_floor_y - 1 && world.tile_at(cx + dx, vy) == TileId::Air
                    {
                        world.set_tile(cx + dx, vy, TileId::Vine);
                    }
                }
            }
        }

        // Plant a Gem Tree cycling through all 5 GemKinds
        let gem = GemKind::ALL[i as usize % GemKind::ALL.len()];
        let tree_x = world.wrap_x(cx - 2) as i32;
        if top_y - 5 > world.space_altitude_y {
            place_tree(world, tree_x, top_y - 1, PlantSpecies::GemTree(gem), 4);
        }

        // Sky treasure chest
        if rules.treasure != DensitySetting::None {
            let chest_x = world.wrap_x(cx + 2) as i32;
            world.set_tile(chest_x, top_y - 1, TileId::GoldChest);
            world.chests.insert(
                TilePos::new(chest_x, top_y - 1),
                ChestState::from_stacks(
                    ChestKind::Gold,
                    vec![
                        ItemStack::new(gem.gem_item(), 3),
                        ItemStack::new(ItemId::TitaniumIngot, 2),
                        ItemStack::new(ItemId::Fuel, 4),
                        ItemStack::new(ItemId::TimeCrystal, 8),
                    ],
                ),
            );
        }
    }
}

fn pass6_surface_flora_and_kelp(world: &mut World, rules: &CustomRules) {
    let w = world.width as i32;
    let tree_step = match rules.trees {
        DensitySetting::None => 0,
        DensitySetting::Sparse => 18,
        DensitySetting::Normal => 11,
        DensitySetting::Abundant => 7,
    };
    let plant_step = match rules.plants {
        DensitySetting::None => 0,
        DensitySetting::Sparse => 14,
        DensitySetting::Normal => 8,
        DensitySetting::Abundant => 5,
    };

    for x in 0..w {
        let biome = world.column_biome[x as usize];
        let sy = world.origin_surface_y[x as usize];

        // Underwater Kelp columns in Ocean basins (preserving MAX_FLUID!)
        if biome == Biome::Ocean && plant_step > 0 && x % plant_step == 2 {
            let depth = sy - world.sea_level_y;
            if depth >= 3 {
                let max_h = (depth - 1).clamp(2, 6) as u8;
                for k in 1..=max_h as i32 {
                    let ky = sy - k;
                    if world.tile_at(x, ky) == TileId::Water {
                        world.set_tile(x, ky, TileId::Kelp);
                    }
                }
                world.plants.insert(
                    TilePos::new(x, sy - 1),
                    PlantState {
                        species: PlantSpecies::Kelp,
                        stage: 3,
                        growth: 0.0,
                        max_height: max_h,
                    },
                );
            }
            continue;
        }

        if world.angular_dist(x, world.spawn_x) <= 9 {
            continue;
        }

        let cardinals = [0, w / 4, w / 2, 3 * w / 4];
        if cardinals.iter().any(|&c| world.angular_dist(x, c) <= 5) {
            continue;
        }

        if sy > world.sea_level_y {
            continue;
        }

        if tree_step > 0 && x % tree_step == 3 {
            match biome {
                Biome::Temperate => {
                    place_tree(world, x, sy - 1, PlantSpecies::AppleTree, 4);
                }
                Biome::Polar | Biome::Alpine => {
                    place_tree(world, x, sy - 1, PlantSpecies::PineTree, 5);
                }
                Biome::Tropical => {
                    place_tree(world, x, sy - 1, PlantSpecies::PalmTree, 5);
                }
                Biome::Desert => {
                    let ch = 2 + (cell_hash_u32(x, sy, world.seed) % 3) as i32;
                    for dy in 1..=ch {
                        world.set_tile(x, sy - dy, TileId::Cactus);
                    }
                }
                _ => {}
            }
        } else if plant_step > 0 && x % plant_step == 0 {
            if world.tile_at(x, sy - 1) != TileId::Air {
                continue;
            }
            match biome {
                Biome::Temperate => {
                    let species = if x % 2 == 0 {
                        PlantSpecies::Flax
                    } else {
                        PlantSpecies::Carrot
                    };
                    let tile = if species == PlantSpecies::Flax {
                        TileId::FlaxCrop
                    } else {
                        TileId::CarrotCrop
                    };
                    world.set_tile(x, sy - 1, tile);
                    world.plants.insert(
                        TilePos::new(x, sy - 1),
                        PlantState {
                            species,
                            stage: 3,
                            growth: 0.0,
                            max_height: 1,
                        },
                    );
                }
                Biome::Tropical => {
                    world.set_tile(x, sy - 1, TileId::CoffeePlant);
                    world.plants.insert(
                        TilePos::new(x, sy - 1),
                        PlantState {
                            species: PlantSpecies::Coffee,
                            stage: 3,
                            growth: 0.0,
                            max_height: 1,
                        },
                    );
                }
                _ => {}
            }
        }
    }
}

fn pass7_cardinal_relic_pedestals(world: &mut World) {
    let w = world.width as i32;
    let shrines = [
        (0, ItemId::NorthPoleHat, TileId::IceTorch),
        (w / 4, ItemId::SunriseHat, TileId::Torch),
        (w / 2, ItemId::SouthPoleBoots, TileId::IceTorch),
        (3 * w / 4, ItemId::SunsetSkirt, TileId::Torch),
    ];

    for (cx, relic, torch) in shrines {
        let sy = world.origin_surface_y[world.wrap_x(cx)];
        for dx in -2..=2 {
            let tx = world.wrap_x(cx + dx) as i32;
            world.origin_surface_y[tx as usize] = sy;
            world.set_tile(tx, sy, TileId::MarbleBlock);
            for dy in 1..=4 {
                world.set_tile(tx, sy - dy, TileId::Air);
                let idx = (sy - dy) as usize * world.width + tx as usize;
                world.fluid_level[idx] = 0;
                world.frozen_fluid[idx] = 0;
            }
        }
        world.set_tile(cx - 2, sy - 1, torch);
        world.set_tile(cx + 2, sy - 1, torch);
        world.set_tile(cx, sy - 1, TileId::GoldChest);
        world.chests.insert(
            TilePos::new(world.wrap_x(cx) as i32, sy - 1),
            ChestState::from_stacks(
                ChestKind::Gold,
                vec![
                    ItemStack::new(relic, 1),
                    ItemStack::new(ItemId::GoldCoin, 5),
                    ItemStack::new(ItemId::TimeCrystal, 5),
                ],
            ),
        );
    }
}

fn pass8_spawn_portal_clearing(world: &mut World, rules: &CustomRules) {
    let sx = world.spawn_x;
    let sy = world.origin_surface_y[world.wrap_x(sx)];

    for dx in -8..=8 {
        let tx = world.wrap_x(sx + dx) as i32;
        world.origin_surface_y[tx as usize] = sy;
        world.column_biome[tx as usize] = Biome::Temperate;
        world.set_tile(tx, sy, TileId::Grass);
        for dy in 1..=5 {
            let idx = (sy - dy) as usize * world.width + tx as usize;
            world.tiles[idx] = TileId::Air as u8;
            world.fluid_level[idx] = 0;
            world.frozen_fluid[idx] = 0;
            world.plants.remove(&TilePos::new(tx, sy - dy));
        }
    }

    for dx in -1..=1 {
        world.set_tile(sx + dx, sy, TileId::StoneBrick);
    }
    world.set_tile(sx, sy - 1, TileId::Portal);
    world
        .stations
        .insert(TilePos::new(sx, sy - 1), StationState::new(StationKind::Portal));

    if rules.trees != DensitySetting::None {
        place_tree(world, sx - 6, sy - 1, PlantSpecies::AppleTree, 4);
        place_tree(world, sx + 7, sy - 1, PlantSpecies::AppleTree, 4);
    }
}

fn pass9_initial_derived_and_reveal(world: &mut World) {
    world.recompute_derived();
    let sy = world.origin_surface_y[world.wrap_x(world.spawn_x)];
    world.reveal_circle(world.spawn_x, sy - 1, 12);
}

pub(crate) fn place_tree(
    world: &mut World,
    root_x: i32,
    root_y: i32,
    species: PlantSpecies,
    trunk_h: u8,
) {
    let wx = world.wrap_x(root_x) as i32;
    let trunk_tile = match species {
        PlantSpecies::PalmTree => TileId::PalmTrunk,
        _ => TileId::WoodTrunk,
    };
    let h = trunk_h.clamp(3, 7) as i32;
    let mut grown_h = 0_i32;
    for dy in 0..h {
        let ty = root_y - dy;
        if ty <= 1 {
            break;
        }
        let existing = world.tile_at(wx, ty);
        let can_grow_trunk = matches!(
            existing,
            TileId::Air | TileId::AppleSapling | TileId::PineSapling | TileId::PalmSapling
        ) && world.fluid_level_at(wx, ty) == 0
            && world.frozen_fluid_at(wx, ty) == 0;
        if !can_grow_trunk {
            break;
        }
        world.set_tile(wx, ty, trunk_tile);
        grown_h += 1;
    }

    if grown_h == 0 {
        return;
    }

    let can_place_leaf = |world: &World, x: i32, y: i32| -> bool {
        y > 1
            && world.tile_at(x, y) == TileId::Air
            && world.fluid_level_at(x, y) == 0
            && world.frozen_fluid_at(x, y) == 0
    };

    let crown_y = root_y - grown_h;
    match species {
        PlantSpecies::AppleTree => {
            for dy in -1_i32..=1 {
                for dx in -2_i32..=2 {
                    if dx.abs() == 2 && dy == -1 {
                        continue;
                    }
                    let ty = crown_y + dy;
                    if !can_place_leaf(world, wx + dx, ty) {
                        continue;
                    }
                    let leaf = if (dx + dy).rem_euclid(3) == 0 {
                        TileId::AppleLeaves
                    } else {
                        TileId::Leaves
                    };
                    world.set_tile(wx + dx, ty, leaf);
                }
            }
        }
        PlantSpecies::PineTree => {
            for dy in -2..=1 {
                let rad = (dy + 2).min(2);
                for dx in -rad..=rad {
                    let ty = crown_y + dy;
                    if !can_place_leaf(world, wx + dx, ty) {
                        continue;
                    }
                    world.set_tile(wx + dx, ty, TileId::PineLeaves);
                }
            }
        }
        PlantSpecies::PalmTree => {
            for dx in -2..=2 {
                if can_place_leaf(world, wx + dx, crown_y) {
                    world.set_tile(wx + dx, crown_y, TileId::PalmLeaves);
                }
            }
            if can_place_leaf(world, wx, crown_y - 1) {
                world.set_tile(wx, crown_y - 1, TileId::PalmLeaves);
            }
        }
        PlantSpecies::GemTree(gem) => {
            let leaf = gem.leaves_tile();
            for dy in -1_i32..=1 {
                for dx in -2_i32..=2 {
                    if dx.abs() == 2 && dy == -1 {
                        continue;
                    }
                    let ty = crown_y + dy;
                    if !can_place_leaf(world, wx + dx, ty) {
                        continue;
                    }
                    world.set_tile(wx + dx, ty, leaf);
                }
            }
        }
        _ => {}
    }

    world.plants.insert(
        TilePos::new(wx, root_y),
        PlantState {
            species,
            stage: 3,
            growth: 0.0,
            max_height: trunk_h,
        },
    );
}
