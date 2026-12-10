use std::collections::{BTreeMap, BTreeSet};

use archive_core::ArcadeError;
use game_blockheads_core::crafting::stations::MAX_STATION_FUEL_UNITS;
use game_blockheads_core::crafting::trade::find_catalog_entry;
use game_blockheads_core::crafting::{
    ALL_CRAFT_STATIONS, CHEST_SLOTS, ChestKind, ChestState, CoinExchangeMode, CraftError,
    CraftStatus, GOLD_CHEST_SLOTS, MAX_PRICE_MULT, MAX_STATION_QUEUE, MIN_PRICE_MULT, RECIPES,
    SELL_DRIFT_PER_UNIT, StorageError, TRADE_CATALOG, TradeError, TradePortalMarket,
    V16_CRAFT_SPEED_MULT, recipes_for_station, sell_price_for_buy, station_spec,
};
use game_blockheads_core::entities::{
    ActiveStation, ActivityState, BASE_INVENTORY_SLOTS, BASKET_BONUS_SLOTS, BLOCKHEAD_HALF_W,
    BLOCKHEAD_HEIGHT, COFFEE_BUFF_SECS, COFFEE_MOVE_MULT, COFFEE_WORK_MULT, Creature,
    DEATH_BAR_DURATION_SECS, MAX_ACTION_QUEUE, MAX_BLOCKHEADS, MAX_INVENTORY_SLOTS,
    MEDITATION_CYCLE_SECS, MoveCapabilities, QueuedAction, REGEN_DURATION_SECS, TraversalMode,
    WarpError, deterministic_meditation_reward, find_path, is_standable_for, spawn_initial_creatures,
    within_reach,
};
use game_blockheads_core::ids::{
    BackwallId, Biome, BlockheadId, CreatureId, CreatureKind, GemKind, ItemId, RailKind,
    StationKind, TileId, TilePos, VehicleId,
};
use game_blockheads_core::power::{
    FLYWHEEL_CAPACITY, MAX_JETPACK_FUEL, MAX_STEAM_GEN_FUEL_PER_KIND, PowerError, TransportError,
    VehicleAction, VehicleKind, VehicleSpec,
};
use game_blockheads_core::rules::{
    CustomRules, DensitySetting, TemperatureSetting, TimeSpeedPreset, WorldSize,
};
use game_blockheads_core::save::{
    MAX_DROPPED_LOOT, MAX_DROPPED_LOOT_STACKS, MAX_SAVE_JSON_BYTES, SAVE_ARCHIVE_VERSION,
    SaveError, base64_decode, base64_encode, rle_decode_bounded, rle_encode,
};
use game_blockheads_core::scoring::{
    MAX_AUX_METRIC, MAX_BENCH_TIER, MAX_BLOCKS_MINED, MAX_DAYS_SURVIVED, MAX_DEEPEST_DEPTH,
};
use game_blockheads_core::sim::{Simulation, TERMINAL_VY, compute_world_time_scale};
use game_blockheads_core::types::{
    DAY_DURATION_SECS, DamageSource, DomainEvent, EquipSlot, ItemStack, MAX_STACK_SIZE,
    ManualInput, Season, SoundCue, TapMode,
};
use game_blockheads_core::world::flora::PlantSpecies;
use game_blockheads_core::world::fluid::MAX_FLUID;
use game_blockheads_core::world::fog::{MINIMAP_HEADER_BYTES, MINIMAP_MAGIC, MINIMAP_VERSION};
use game_blockheads_core::world::lighting::MAX_LIGHT;
use game_blockheads_core::world::{YEAR_DAYS, World};
use game_blockheads_core::{BlockheadsRunInput, evaluate_blockheads_run};
use serde_json::Value;

const DT: f32 = 0.05;

fn quarter_rules() -> CustomRules {
    let mut rules = CustomRules::standard();
    rules.world_size = WorldSize::Quarter;
    rules
}

fn expect_save_err(raw: &str) -> SaveError {
    let Err(err) = Simulation::from_save_json(raw) else {
        panic!("expected SaveError, but Simulation::from_save_json succeeded");
    };
    err
}

fn independent_stepped_sell_payout(base_buy_copper: u64, qty: u32) -> u64 {
    let mut mult = 1.0_f32;
    let mut total = 0_u64;
    for _ in 0..qty {
        let unit_buy = ((base_buy_copper as f64 * mult as f64).round() as u64).max(1);
        let unit_sell = (unit_buy / 4).max(1);
        total = total.saturating_add(unit_sell);
        mult = (mult * SELL_DRIFT_PER_UNIT).clamp(MIN_PRICE_MULT, MAX_PRICE_MULT);
    }
    total
}

fn step_n(sim: &mut Simulation, ticks: usize) {
    for _ in 0..ticks {
        sim.step(DT, ManualInput::default());
    }
}

fn step_input_n(sim: &mut Simulation, ticks: usize, input: ManualInput) {
    for _ in 0..ticks {
        sim.step(DT, input);
    }
}

fn step_until<F>(sim: &mut Simulation, max_ticks: usize, mut pred: F) -> bool
where
    F: FnMut(&Simulation) -> bool,
{
    for _ in 0..max_ticks {
        if pred(sim) {
            return true;
        }
        sim.step(DT, ManualInput::default());
    }
    pred(sim)
}

fn contains_hangul(text: &str) -> bool {
    text.chars().any(|ch| ('\u{AC00}'..='\u{D7A3}').contains(&ch))
}

fn clear_flat_strip(
    sim: &mut Simulation,
    x_start: i32,
    x_end: i32,
    floor_y: i32,
    air_height: i32,
) {
    let sp = sim.world().spawn_portal_pos();
    for x in x_start..=x_end {
        sim.world_mut().edit_tile(x, floor_y, TileId::Stone);
        for dy in 1..=air_height {
            let y = floor_y - dy;
            let wx = sim.world().wrap_x(x) as i32;
            if wx == sp.x && y == sp.y {
                continue;
            }
            sim.world_mut().edit_tile(x, y, TileId::Air);
            sim.world_mut().set_backwall(x, y, BackwallId::None);
        }
    }
    sim.world_mut().flush_dirty_lighting();
}

fn place_item_at(sim: &mut Simulation, item: ItemId, pos: TilePos) {
    let Some(slot) = sim.active_blockhead().inventory.find_item_slot(item) else {
        panic!("active blockhead missing {item:?} to place at {pos:?}");
    };
    assert!(
        sim.select_slot_for_place(slot),
        "expected {item:?} in slot {slot} to be placeable"
    );
    sim.tap_tile(pos.x, pos.y, TapMode::Place);
    let done = step_until(sim, 120, |s| s.active_blockhead().action_queue.is_empty());
    assert!(
        done,
        "timed out placing {item:?} at {pos:?}; bh=({:.2},{:.2})",
        sim.active_blockhead().x,
        sim.active_blockhead().y
    );
}

fn grant_and_place(sim: &mut Simulation, item: ItemId, pos: TilePos) {
    let rem = sim.active_blockhead_mut().inventory.add_item(item, 1);
    assert_eq!(rem, 0, "inventory full while granting {item:?}");
    place_item_at(sim, item, pos);
}

fn mine_tile_at(sim: &mut Simulation, pos: TilePos, max_ticks: usize) {
    for _ in 0..4 {
        let cur = sim.world().tile_at(pos.x, pos.y);
        if cur == TileId::Air || cur == TileId::Ladder {
            return;
        }
        sim.tap_tile(pos.x, pos.y, TapMode::Action);
        let _ = step_until(sim, max_ticks, |s| {
            let t = s.world().tile_at(pos.x, pos.y);
            (t == TileId::Air || t == TileId::Ladder)
                && s.active_blockhead().action_queue.is_empty()
        });
        let after = sim.world().tile_at(pos.x, pos.y);
        if after == TileId::Air || after == TileId::Ladder {
            return;
        }
    }
    panic!(
        "failed to mine {pos:?}: tile={:?} bh=({:.2},{:.2}) act={:?}",
        sim.world().tile_at(pos.x, pos.y),
        sim.active_blockhead().x,
        sim.active_blockhead().y,
        sim.active_blockhead().activity
    );
}

fn craft_and_wait(sim: &mut Simulation, station_pos: TilePos, recipe_id: &str, max_ticks: usize) {
    sim.select_active_station(station_pos)
        .unwrap_or_else(|err| panic!("failed opening station {station_pos:?}: {err}"));
    sim.craft(recipe_id)
        .unwrap_or_else(|err| panic!("failed crafting {recipe_id} at {station_pos:?}: {err}"));
    let norm = TilePos::new(
        sim.world().wrap_x(station_pos.x) as i32,
        station_pos.y,
    );
    let finished = step_until(sim, max_ticks, |s| {
        s.world()
            .stations
            .get(&norm)
            .is_none_or(|st| st.active_job.is_none() && st.queue.is_empty())
    });
    assert!(
        finished,
        "timed out waiting for {recipe_id} at {norm:?}"
    );
    let _ = sim.select_active_station(norm);
}

fn walk_bh_near(sim: &mut Simulation, target_x: i32, max_ticks: usize) {
    let target_xf = target_x as f32 + 0.5;
    for _ in 0..max_ticks {
        let bx = sim.active_blockhead().x;
        let dx = sim.world().shortest_dx(bx, target_xf);
        if dx.abs() <= 0.45 {
            break;
        }
        let dir = if dx > 0.0 { 1.0 } else { -1.0 };
        sim.step(
            DT,
            ManualInput {
                dx: dir,
                ..ManualInput::default()
            },
        );
    }
}

fn feed_if_hungry(sim: &mut Simulation) {
    let prev = sim.active_blockhead_index();
    let mut needs_rest = false;
    for idx in 0..sim.blockheads().len() {
        let stats = sim.blockheads()[idx].stats;
        let act = sim.blockheads()[idx].activity;
        if stats.hunger < 55.0 || stats.health < 80.0 || act == ActivityState::Dying {
            sim.select_blockhead(idx);
            if let Some(slot) = sim.active_blockhead().inventory.find_item_slot(ItemId::Apple) {
                sim.select_slot(slot);
            }
        }
        if sim.blockheads()[idx].stats.energy < 35.0 || sim.blockheads()[idx].activity.is_sleeping() {
            needs_rest = true;
        }
    }
    if needs_rest {
        for idx in 0..sim.blockheads().len() {
            if sim.blockheads()[idx].activity.can_accept_commands()
                && sim.blockheads()[idx].stats.energy < 95.0
            {
                sim.select_blockhead(idx);
                sim.sleep_active();
            }
        }
        let _ = step_until(sim, 200, |s| {
            s.blockheads()
                .iter()
                .all(|bh| !bh.activity.is_sleeping())
        });
    }
    sim.select_blockhead(prev);
}

fn craft_batch(sim: &mut Simulation, station_pos: TilePos, recipe_id: &str, count: usize) {
    let norm = TilePos::new(
        sim.world().wrap_x(station_pos.x) as i32,
        station_pos.y,
    );
    feed_if_hungry(sim);
    let target_xf = norm.x as f32 + 0.5;
    for _ in 0..120 {
        let dx = sim.world().shortest_dx(sim.active_blockhead().x, target_xf);
        if dx.abs() <= 2.0 {
            break;
        }
        let dir = if dx > 0.0 { 1.0 } else { -1.0 };
        sim.step(
            DT,
            ManualInput {
                dx: dir,
                ..ManualInput::default()
            },
        );
    }
    let mut remaining = count;
    while remaining > 0 {
        feed_if_hungry(sim);
        let batch = remaining.min(MAX_STATION_QUEUE);
        sim.select_active_station(norm)
            .unwrap_or_else(|err| panic!("failed opening {norm:?} for {recipe_id}: {err}"));
        for _ in 0..batch {
            sim.craft(recipe_id).unwrap_or_else(|err| {
                panic!("failed queuing {recipe_id} at {norm:?} (rem={remaining}): {err}")
            });
        }
        let mut finished = false;
        for tick in 0..1200 {
            if sim
                .world()
                .stations
                .get(&norm)
                .is_none_or(|st| st.active_job.is_none() && st.queue.is_empty())
            {
                finished = true;
                break;
            }
            sim.step(DT, ManualInput::default());
            if tick % 25 == 24 {
                feed_if_hungry(sim);
            }
        }
        assert!(finished, "timed out finishing batch of {recipe_id} at {norm:?}");
        let _ = sim.select_active_station(norm);
        feed_if_hungry(sim);
        remaining -= batch;
    }
}

fn craft_batch_pair(
    sim: &mut Simulation,
    pos_a: TilePos,
    pos_b: TilePos,
    recipe_id: &str,
    count: usize,
) {
    let norm_a = TilePos::new(sim.world().wrap_x(pos_a.x) as i32, pos_a.y);
    let norm_b = TilePos::new(sim.world().wrap_x(pos_b.x) as i32, pos_b.y);
    let mut remaining = count;
    while remaining > 0 {
        feed_if_hungry(sim);
        let batch_a = remaining.min(MAX_STATION_QUEUE);
        remaining -= batch_a;
        let batch_b = remaining.min(MAX_STATION_QUEUE);
        remaining -= batch_b;

        sim.select_active_station(norm_a)
            .unwrap_or_else(|err| panic!("failed opening {norm_a:?} for {recipe_id}: {err}"));
        for _ in 0..batch_a {
            sim.craft(recipe_id)
                .unwrap_or_else(|err| panic!("failed queuing {recipe_id} at {norm_a:?}: {err}"));
        }
        if batch_b > 0 {
            sim.select_active_station(norm_b)
                .unwrap_or_else(|err| panic!("failed opening {norm_b:?} for {recipe_id}: {err}"));
            for _ in 0..batch_b {
                sim.craft(recipe_id).unwrap_or_else(|err| {
                    panic!("failed queuing {recipe_id} at {norm_b:?}: {err}")
                });
            }
        }
        let mut finished = false;
        for tick in 0..1200 {
            let done_a = sim
                .world()
                .stations
                .get(&norm_a)
                .is_none_or(|st| st.active_job.is_none() && st.queue.is_empty());
            let done_b = sim
                .world()
                .stations
                .get(&norm_b)
                .is_none_or(|st| st.active_job.is_none() && st.queue.is_empty());
            if done_a && done_b {
                finished = true;
                break;
            }
            sim.step(DT, ManualInput::default());
            if tick % 25 == 24 {
                feed_if_hungry(sim);
            }
        }
        assert!(finished, "timed out finishing parallel batch of {recipe_id}");
        let _ = sim.select_active_station(norm_a);
        let _ = sim.select_active_station(norm_b);
        feed_if_hungry(sim);
    }
}

// =============================================================================
// TIER 1: FEATURE COVERAGE (20 TESTS)
// =============================================================================

#[test]
fn t1_core_typed_determinism_and_hud_ids() {
    let mut sim_a = Simulation::new(2026, CustomRules::standard());
    let mut sim_b = Simulation::new(2026, CustomRules::standard());
    let sp = sim_a.world().spawn_portal_pos();

    sim_a.tap_tile(sp.x + 2, sp.y + 1, TapMode::Action);
    sim_b.tap_tile(sp.x + 2, sp.y + 1, TapMode::Action);
    step_n(&mut sim_a, 40);
    step_n(&mut sim_b, 40);

    assert_eq!(sim_a.to_save_json(), sim_b.to_save_json());
    assert_eq!(sim_a.minimap_bytes(), sim_b.minimap_bytes());

    let hud_a = sim_a.hud_snapshot();
    let hud_b = sim_b.hud_snapshot();
    let json_a = serde_json::to_string(&hud_a).expect("serialize HudSnapshot A");
    let json_b = serde_json::to_string(&hud_b).expect("serialize HudSnapshot B");
    assert_eq!(json_a, json_b);
    assert!(
        !contains_hangul(&json_a),
        "core HudSnapshot JSON must remain pure English without Hangul"
    );

    assert_eq!(hud_a.world_width, 384);
    assert_eq!(hud_a.world_height, 160);
    assert_eq!(hud_a.day, 1);
    assert!(hud_a.ranked_eligible);
    assert!(!hud_a.custom_rules_enabled);
    assert_eq!(
        hud_a.score_preview,
        Some(evaluate_blockheads_run(&sim_a.run_input()).expect("valid run").score)
    );
    assert_eq!(ItemId::StringItem.id_str(), "string");
    assert_eq!(ItemId::from_id_str("string"), Some(ItemId::StringItem));
}

#[test]
fn t1_world_spherical_wrap_biomes_poles_equators() {
    let mut sim = Simulation::new(1234, CustomRules::standard());
    let w = sim.world().width() as i32;
    assert_eq!(w, 384);
    assert_eq!(sim.world().spawn_x, 48);
    assert_eq!(sim.world().biome_at(48), Biome::Temperate);
    assert_eq!(sim.world().biome_at(0), Biome::Polar);
    assert_eq!(sim.world().biome_at(w / 2), Biome::Polar);
    assert_eq!(sim.world().biome_at(w / 4), Biome::Desert);
    assert_eq!(sim.world().biome_at(3 * w / 4), Biome::Tropical);

    assert!((sim.world().latitude_at(0) - 1.0).abs() < 0.05);
    assert!((sim.world().latitude_at(48) - 0.5).abs() < 0.05);
    assert!(sim.world().latitude_at(w / 4).abs() < 0.05);
    assert!((sim.world().latitude_at(w / 2) + 1.0).abs() < 0.05);
    assert!(sim.world().latitude_at(3 * w / 4).abs() < 0.05);

    let shrines = [
        (0, ItemId::NorthPoleHat),
        (w / 4, ItemId::SunriseHat),
        (w / 2, ItemId::SouthPoleBoots),
        (3 * w / 4, ItemId::SunsetSkirt),
    ];
    for (cx, expected_relic) in shrines {
        let sy = sim.world().origin_surface_y_at(cx);
        let pos = TilePos::new(cx, sy - 1);
        assert_eq!(sim.world().tile_at(pos.x, pos.y), TileId::GoldChest);
        let Some(chest) = sim.world().chests.get(&pos) else {
            panic!("missing cardinal shrine chest at {pos:?}");
        };
        let has_relic = chest
            .iter()
            .any(|stack| stack.item == expected_relic && stack.qty == 1);
        assert!(
            has_relic,
            "shrine at x={cx} missing relic {expected_relic:?}"
        );
    }

    assert_eq!(YEAR_DAYS, 16);
    assert_eq!(World::season_for_day(1), Season::Spring);
    assert_eq!(World::season_for_day(5), Season::Summer);
    assert_eq!(World::season_for_day(9), Season::Autumn);
    assert_eq!(World::season_for_day(13), Season::Winter);
    assert_eq!(World::season_for_day(17), Season::Spring);
    let tilt_summer = World::season_axial_tilt(5, 0.5);
    let tilt_winter = World::season_axial_tilt(13, 0.5);
    assert!(
        (tilt_summer - tilt_winter).abs() > 0.5,
        "seasonal axial tilt must vary across summer and winter"
    );

    let dig_x = sim.world().spawn_x + 4;
    let orig_sy = sim.world().origin_surface_y_at(dig_x);
    sim.world_mut().edit_tile(dig_x, orig_sy, TileId::Air);
    sim.world_mut().edit_tile(dig_x, orig_sy + 1, TileId::Air);
    assert_eq!(sim.world().origin_surface_y_at(dig_x), orig_sy);
    assert_eq!(sim.world().depth_m_at(dig_x, orig_sy + 15), 15);
}

#[test]
fn t1_world_strata_caves_v16_ores_and_tc() {
    let world = World::generate(777, &CustomRules::standard());
    let w = world.width();
    let h = world.height();

    let present_tiles: BTreeSet<u8> = world.tiles.iter().copied().collect();
    let required_strata = [
        TileId::Dirt,
        TileId::Grass,
        TileId::Clay,
        TileId::Sand,
        TileId::BlackSand,
        TileId::Snow,
        TileId::Gravel,
        TileId::Limestone,
        TileId::Sandstone,
        TileId::Stone,
        TileId::Marble,
        TileId::Bedrock,
        TileId::Magma,
    ];
    for tile in required_strata {
        assert!(
            present_tiles.contains(&(tile as u8)),
            "missing stratum tile {tile:?}"
        );
    }

    for y in [h - 2, h - 1] {
        for x in 0..w {
            assert_eq!(
                world.tile_at(x as i32, y as i32),
                TileId::Bedrock,
                "bottom 2 rows must be solid Bedrock at ({x}, {y})"
            );
        }
    }

    let all_v16_ores = [
        TileId::CoalOre,
        TileId::CopperOre,
        TileId::TinOre,
        TileId::IronOre,
        TileId::GoldOre,
        TileId::OilDeposit,
        TileId::TitaniumOre,
        TileId::PlatinumOre,
        TileId::AmethystOre,
        TileId::SapphireOre,
        TileId::EmeraldOre,
        TileId::RubyOre,
        TileId::DiamondOre,
        TileId::TimeCrystalOre,
    ];
    for ore in all_v16_ores {
        assert!(ore.is_ore(), "{ore:?} must satisfy is_ore()");
        assert!(
            present_tiles.contains(&(ore as u8)),
            "missing v1.6.x ore/deposit {ore:?}"
        );
    }

    let cave_air_count = (0..w as i32)
        .flat_map(|x| {
            let start_y = world.origin_surface_y_at(x) + 5;
            (start_y..(h as i32 - 3)).map(move |y| (x, y))
        })
        .filter(|&(x, y)| world.tile_at(x, y) == TileId::Air)
        .count();
    assert!(cave_air_count > 100, "expected underground caves");
    assert!(world.chests.len() >= 12, "expected relic + underground + sky chests");
    assert_eq!(world.troll_lairs.len(), 5, "expected 5 Cave Troll lairs on Standard world");
}

#[test]
fn t1_sky_islands_gem_trees_and_space_band() {
    let world = World::generate(777, &CustomRules::standard());
    assert_eq!(world.space_altitude_y, 18);
    assert_eq!(world.sky_island_floor_y, 46);
    assert!(Biome::Space.is_low_oxygen());

    for y in 0..world.space_altitude_y {
        for x in 0..world.width() as i32 {
            assert_eq!(world.tile_at(x, y), TileId::Air);
        }
    }
    assert_eq!(world.biome_at_pos(world.spawn_x, 5), Biome::Space);

    let sky_chests: Vec<TilePos> = world
        .chests
        .keys()
        .copied()
        .filter(|pos| pos.y >= world.space_altitude_y && pos.y < world.sky_island_floor_y)
        .collect();
    assert_eq!(sky_chests.len(), 6, "Standard world must generate 6 sky-island GoldChests");
    for chest_pos in &sky_chests {
        assert_eq!(world.tile_at(chest_pos.x, chest_pos.y), TileId::GoldChest);
        assert!(world.tile_at(chest_pos.x, chest_pos.y + 1).is_solid());
        assert_eq!(
            world.biome_at_pos(chest_pos.x, chest_pos.y),
            Biome::SkyIsland
        );
    }

    let has_sky_vine = (0..world.sky_island_floor_y).any(|y| {
        (0..world.width() as i32).any(|x| world.tile_at(x, y) == TileId::Vine)
    });
    assert!(has_sky_vine, "sky islands must generate hanging Vines");

    for gem in GemKind::ALL {
        let leaf_tile = gem.leaves_tile();
        let has_leaf = (0..world.sky_island_floor_y).any(|y| {
            (0..world.width() as i32).any(|x| world.tile_at(x, y) == leaf_tile)
        });
        assert!(has_leaf, "missing sky island gem leaves for {gem:?}");
        let has_plant = world.plants.iter().any(|(pos, st)| {
            pos.y < world.sky_island_floor_y && st.species == PlantSpecies::GemTree(gem)
        });
        assert!(has_plant, "missing PlantSpecies::GemTree({gem:?}) in sky band");
    }
}

#[test]
fn t1_oceans_swim_oxygen_and_kelp() {
    let mut sim = Simulation::new(777, quarter_rules());
    sim.creatures_mut().clear();

    let sea_y = sim.world().sea_level_y;
    let Some(ocean_x) = (0..sim.world().width() as i32).find(|&x| {
        sim.world().biome_at(x) == Biome::Ocean
            && sim.world().origin_surface_y_at(x) - sea_y >= 5
            && sim.world().is_water_at(x, sea_y + 3)
            && !sim.world().has_kelp_oxygen(x as f32 + 0.5, (sea_y + 4) as f32)
    }) else {
        panic!("expected a deep ocean column without kelp at top");
    };

    let Some(kelp_pos) = sim
        .world()
        .plants
        .iter()
        .find_map(|(&pos, st)| (st.species == PlantSpecies::Kelp).then_some(pos))
    else {
        panic!("expected naturally generated Kelp plant in ocean");
    };

    {
        let bh = sim.active_blockhead_mut();
        bh.x = ocean_x as f32 + 0.5;
        bh.y = (sea_y + 4) as f32;
        bh.vx = 0.0;
        bh.vy = 0.0;
    }
    step_n(&mut sim, 25);
    assert_eq!(sim.active_blockhead().activity, ActivityState::Swimming);
    let depleted_oxy = sim.active_blockhead().stats.oxygen;
    assert!(
        depleted_oxy < 95.0,
        "submerged swimming must drain Air, got {depleted_oxy}"
    );

    {
        let bh = sim.active_blockhead_mut();
        bh.x = kelp_pos.x as f32 + 0.5;
        bh.y = (kelp_pos.y + 1) as f32;
        bh.vy = 0.0;
    }
    assert!(
        sim.world()
            .has_kelp_oxygen(sim.active_blockhead().x, sim.active_blockhead().y)
    );
    step_n(&mut sim, 20);
    assert!(
        sim.active_blockhead().stats.oxygen > depleted_oxy + 10.0,
        "standing in underwater Kelp must refill Air"
    );

    sim.active_blockhead_mut().stats.oxygen = 25.0;
    sim.active_blockhead_mut().inventory.add_item(ItemId::Kelp, 1);
    let Some(kelp_slot) = sim.active_blockhead().inventory.find_item_slot(ItemId::Kelp) else {
        panic!("missing Kelp in inventory");
    };
    sim.select_slot(kelp_slot);
    assert!(
        sim.active_blockhead().stats.oxygen >= 85.0,
        "eating Kelp must refill Air (+65)"
    );

    let vol_before = sim.world().total_fluid_volume();
    let drops = sim.world_mut().harvest_flora_at(kelp_pos.x, kelp_pos.y);
    assert!(!drops.is_empty(), "harvesting Kelp must yield drops");
    assert_eq!(
        sim.world().total_fluid_volume(),
        vol_before,
        "harvesting underwater Kelp must conserve total fluid volume"
    );
}

#[test]
fn t1_dirty_region_lighting_and_fog_mask() {
    let mut sim = Simulation::new(2026, quarter_rules());
    let w = sim.world().width() as i32;
    let sy0 = sim.world().origin_surface_y_at(0);
    let sy_end = sim.world().origin_surface_y_at(w - 1);
    let sp = sim.world().spawn_portal_pos();

    sim.world_mut().edit_tile(0, sy0 - 1, TileId::Torch);
    sim.world_mut().edit_tile(w - 1, sy_end - 1, TileId::IceTorch);
    sim.world_mut().edit_tile(sp.x + 6, sp.y - 2, TileId::Stone);
    sim.world_mut().edit_tile(sp.x + 8, sp.y - 2, TileId::GlassWindow);
    sim.world_mut().edit_tile(sp.x + 10, sp.y - 2, TileId::BlackGlass);
    sim.world_mut().flush_dirty_lighting();

    let dirty_sky = sim.world().sky_light.clone();
    let dirty_warm = sim.world().warm_light.clone();
    let dirty_cool = sim.world().cool_light.clone();
    let dirty_block = sim.world().block_light.clone();

    sim.world_mut().recompute_lighting_full();
    assert_eq!(dirty_sky, sim.world().sky_light);
    assert_eq!(dirty_warm, sim.world().warm_light);
    assert_eq!(dirty_cool, sim.world().cool_light);
    assert_eq!(dirty_block, sim.world().block_light);

    // 4-block earth penetration below surface opaque block (surface = 15, depths 1..=4 = 12, 9, 6, 3, depth 5 = 0)
    let pen_x = sp.x + 14;
    let pen_y = sim.world().origin_surface_y_at(pen_x);
    for y in 0..pen_y {
        sim.world_mut().edit_tile(pen_x, y, TileId::Air);
        sim.world_mut().set_backwall(pen_x, y, BackwallId::None);
    }
    for dx in -5..=5 {
        for dy in 0..=6 {
            sim.world_mut().edit_tile(pen_x + dx, pen_y + dy, TileId::Stone);
        }
    }
    sim.world_mut().flush_dirty_lighting();
    assert_eq!(sim.world().sky_light_at(pen_x, pen_y - 1), MAX_LIGHT);
    assert_eq!(sim.world().sky_light_at(pen_x, pen_y), MAX_LIGHT);
    assert_eq!(sim.world().sky_light_at(pen_x, pen_y + 1), 12);
    assert_eq!(sim.world().sky_light_at(pen_x, pen_y + 2), 9);
    assert_eq!(sim.world().sky_light_at(pen_x, pen_y + 3), 6);
    assert_eq!(sim.world().sky_light_at(pen_x, pen_y + 4), 3);
    assert_eq!(sim.world().sky_light_at(pen_x, pen_y + 5), 0);

    // GlassWindow and BlackGlass skylight transmission
    for gx in [sp.x + 8, sp.x + 10] {
        for y in 0..(sp.y - 2) {
            sim.world_mut().edit_tile(gx, y, TileId::Air);
        }
        sim.world_mut().edit_tile(gx, sp.y - 1, TileId::Air);
        sim.world_mut().set_backwall(gx, sp.y - 1, BackwallId::None);
    }
    sim.world_mut().flush_dirty_lighting();
    assert_eq!(sim.world().sky_light_at(sp.x + 8, sp.y - 1), MAX_LIGHT);
    assert_eq!(sim.world().sky_light_at(sp.x + 10, sp.y - 1), MAX_LIGHT);

    // IceTorch cool light and cooling temperature effect
    let ice_x = sp.x - 10;
    let ice_y = sim.world().origin_surface_y_at(ice_x) - 1;
    let tilt = World::season_axial_tilt(1, 0.5);
    let temp_before = sim
        .world()
        .ambient_temperature_c(ice_x, ice_y, 1.0, tilt, sim.rules());
    sim.world_mut().edit_tile(ice_x, ice_y, TileId::IceTorch);
    sim.world_mut().flush_dirty_lighting();
    assert_eq!(sim.world().cool_light_at(ice_x, ice_y), 13);
    let temp_after = sim
        .world()
        .ambient_temperature_c(ice_x, ice_y, 1.0, tilt, sim.rules());
    assert!(
        temp_before - temp_after > 10.0,
        "IceTorch must cool ambient temperature significantly: before={temp_before}, after={temp_after}"
    );

    // Fog-of-war BHMM minimap_bytes contract
    let mm_before = sim.minimap_bytes();
    assert_eq!(&mm_before[0..4], MINIMAP_MAGIC);
    assert_eq!(mm_before[4], MINIMAP_VERSION);
    let sample_w = u16::from_le_bytes([mm_before[10], mm_before[11]]) as usize;
    let sample_h = u16::from_le_bytes([mm_before[12], mm_before[13]]) as usize;
    let bh_count = mm_before[20] as usize;
    let portal_count = mm_before[21] as usize;
    assert_eq!(
        mm_before.len(),
        MINIMAP_HEADER_BYTES + sample_w * sample_h + bh_count * 6 + portal_count * 5
    );

    let far_sx = sample_w / 2;
    let far_sy = sample_h - 4;
    let cell_idx = MINIMAP_HEADER_BYTES + far_sy * sample_w + far_sx;
    assert_eq!(mm_before[cell_idx], 0x00, "unexplored tile must emit 0x00");

    sim.world_mut()
        .reveal_circle(far_sx as i32, (far_sy * 2) as i32, 3);
    let mm_after = sim.minimap_bytes();
    assert_ne!(mm_after[cell_idx], 0x00);
    assert_ne!(mm_after[cell_idx] & 0x40, 0, "revealed tile must set explored bit 0x40");
}

#[test]
fn t1_multi_blockhead_warp_and_independent_queues() {
    let mut sim = Simulation::new(101, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    clear_flat_strip(&mut sim, sp.x - 8, sp.x + 8, sp.y + 1, 4);

    assert_eq!(sim.time_crystals(), 50);
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::Apple), 5);
    sim.add_time_crystals(450);
    assert_eq!(sim.time_crystals(), 500);
    sim.active_blockhead_mut().inventory.add_item(ItemId::Apple, 20);
    let apples_before = sim.active_blockhead().inventory.count(ItemId::Apple);

    for (expected_idx, name) in [(1, "BH2"), (2, "BH3"), (3, "BH4"), (4, "BH5")] {
        let idx = sim
            .warp_blockhead(name.to_owned(), 100 + expected_idx as u32)
            .expect("warp must succeed");
        assert_eq!(idx, expected_idx);
    }

    assert_eq!(sim.blockheads().len(), MAX_BLOCKHEADS);
    assert_eq!(sim.time_crystals(), 0);
    let total_apples_after: u32 = sim
        .blockheads()
        .iter()
        .map(|bh| bh.inventory.count(ItemId::Apple))
        .sum();
    // Starter apples on 4 newly warped BHs (1 each = 4) minus 20 consumed for 4 warps.
    assert_eq!(total_apples_after, apples_before - 20 + 4);

    let hud = sim.hud_snapshot();
    assert!(!hud.can_warp_more);
    assert_eq!(hud.next_warp_tc_cost, None);

    assert!(sim.select_blockhead(0));
    let x0_start = sim.blockheads()[0].x;
    sim.tap_tile(sp.x - 6, sp.y, TapMode::Action);

    assert!(sim.select_blockhead(1));
    let x1_start = sim.blockheads()[1].x;
    sim.tap_tile(sp.x + 6, sp.y, TapMode::Action);

    step_n(&mut sim, 60);
    assert!(
        sim.blockheads()[0].x < x0_start - 3.0,
        "inactive BH0 must advance its own queued move"
    );
    assert!(
        sim.blockheads()[1].x > x1_start + 3.0,
        "active BH1 must advance its own queued move"
    );
}

#[test]
fn t1_five_stats_meditation_and_coffee() {
    let mut sim = Simulation::new(102, quarter_rules());
    sim.creatures_mut().clear();

    // Meditation: zero energy drain, happiness recovery, exact deterministic reward
    {
        let bh = sim.active_blockhead_mut();
        bh.stats.energy = 60.0;
        bh.stats.happiness = 50.0;
    }
    sim.meditate_active();
    let _ = sim.take_events();
    let med_ticks = (MEDITATION_CYCLE_SECS / DT).ceil() as usize + 5;
    step_n(&mut sim, med_ticks);

    assert!(
        (sim.active_blockhead().stats.energy - 60.0).abs() < 1e-3,
        "meditation must incur zero energy drain"
    );
    assert!(sim.active_blockhead().stats.happiness > 50.0);
    assert_eq!(sim.active_blockhead().meditation_cycles, 1);
    let expected_reward = deterministic_meditation_reward(102, BlockheadId(0), 1);
    let events = sim.take_events();
    assert!(
        events.contains(&DomainEvent::MeditationReward {
            blockhead_id: BlockheadId(0),
            reward: expected_reward,
        }),
        "expected deterministic MeditationReward event"
    );

    // Coffee buff: move speed and work speed multipliers
    let base_move = sim.active_blockhead().effective_move_speed(false);
    let base_work = sim.active_blockhead().effective_work_speed(1.0);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::CoffeeCup, 1);
    let Some(coffee_slot) = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::CoffeeCup)
    else {
        panic!("missing CoffeeCup");
    };
    sim.select_slot(coffee_slot);
    assert!((sim.active_blockhead().coffee_buff_timer - COFFEE_BUFF_SECS).abs() < 1e-3);
    assert!(
        (sim.active_blockhead().effective_move_speed(false) - base_move * COFFEE_MOVE_MULT).abs()
            < 1e-3
    );
    assert!(
        (sim.active_blockhead().effective_work_speed(1.0) - base_work * COFFEE_WORK_MULT).abs()
            < 1e-3
    );

    // Polar warmth & clothing insulation
    let mut sim_cold = Simulation::new(102, quarter_rules());
    let mut sim_warm = Simulation::new(102, quarter_rules());
    sim_cold.creatures_mut().clear();
    sim_warm.creatures_mut().clear();
    sim_cold.set_time_of_day(0.0);
    sim_warm.set_time_of_day(0.0);
    let pole_x = sim_cold.world().width() as i32 / 2;
    let pole_sy = sim_cold.world().origin_surface_y_at(pole_x);
    for s in [&mut sim_cold, &mut sim_warm] {
        let bh = s.active_blockhead_mut();
        bh.x = pole_x as f32 + 0.5;
        bh.y = pole_sy as f32;
        bh.stats.warmth = 60.0;
    }
    for garment in [ItemId::NorthPoleHat, ItemId::FurCoat, ItemId::FurBoots] {
        sim_warm.active_blockhead_mut().inventory.add_item(garment, 1);
        let Some(slot) = sim_warm.active_blockhead().inventory.find_item_slot(garment) else {
            panic!("missing {garment:?}");
        };
        sim_warm.equip_slot(slot).expect("equip polar clothing");
    }
    step_n(&mut sim_cold, 120);
    step_n(&mut sim_warm, 120);
    assert!(
        sim_warm.active_blockhead().stats.warmth > sim_cold.active_blockhead().stats.warmth + 5.0,
        "warm clothing must insulate warmth at the Pole: warm={}, cold={}",
        sim_warm.active_blockhead().stats.warmth,
        sim_cold.active_blockhead().stats.warmth
    );
}

#[test]
fn t1_pathfind_walk_ladder_stairs_door_swim() {
    let mut world = World::generate(12, &quarter_rules());
    let base_y = 60;
    let caps = MoveCapabilities::blockhead_default();

    // Carve clean test arena across x = 20..=80, y = 50..=66
    for x in 20..=80 {
        for y in 50..=66 {
            world.edit_tile(x, y, if y >= base_y { TileId::Stone } else { TileId::Air });
        }
    }

    // 1. Walk + StepUp + Drop: raised 1-high block at x=25, 2-block drop into pit at x=28..30
    world.edit_tile(25, base_y - 1, TileId::Stone);
    world.edit_tile(28, base_y, TileId::Air);
    world.edit_tile(28, base_y + 1, TileId::Air);
    world.edit_tile(29, base_y, TileId::Air);
    world.edit_tile(29, base_y + 1, TileId::Air);
    let path_walk = find_path(&world, 22, base_y - 1, 29, base_y + 1, 0, caps)
        .expect("Walk/StepUp/Drop path");
    assert!(path_walk.iter().any(|s| s.mode == TraversalMode::Walk));
    assert!(path_walk.iter().any(|s| s.mode == TraversalMode::StepUp));
    assert!(path_walk.iter().any(|s| s.mode == TraversalMode::Drop));

    // 2. Ladder + Trapdoor shaft at x=36 from base_y-1 up to base_y-5
    for x in 34..=38 {
        world.edit_tile(x, base_y - 4, TileId::Stone);
    }
    world.edit_tile(36, base_y - 4, TileId::Trapdoor);
    for dy in 1..=3 {
        world.edit_tile(36, base_y - dy, TileId::Ladder);
    }
    let path_ladder = find_path(&world, 36, base_y - 1, 36, base_y - 5, 0, caps)
        .expect("Ladder+Trapdoor path");
    assert!(path_ladder.iter().any(|s| s.mode == TraversalMode::Ladder));
    assert_eq!(path_ladder.last().map(|s| (s.x, s.y)), Some((36, base_y - 5)));

    // 3. Diagonal Stairs ascent x=44..47
    for step in 0..3 {
        world.edit_tile(44 + step, base_y - 1 - step, TileId::Stairs);
    }
    world.edit_tile(47, base_y - 3, TileId::Stone);
    let path_stairs =
        find_path(&world, 43, base_y - 1, 47, base_y - 4, 0, caps).expect("Stairs path");
    assert!(path_stairs.iter().any(|s| s.mode == TraversalMode::Stairs));

    // 4. Closed WoodDoor barrier passable by Blockhead
    world.edit_tile(55, base_y - 1, TileId::WoodDoor);
    world.edit_tile(55, base_y - 2, TileId::WoodDoor);
    world.edit_tile(55, base_y - 3, TileId::Stone);
    let path_door = find_path(&world, 53, base_y - 1, 57, base_y - 1, 0, caps)
        .expect("path through WoodDoor");
    assert!(path_door.iter().any(|s| s.x == 55 && s.mode == TraversalMode::Walk));

    // 5. Swim across water basin and step out onto shore
    for x in 63..=67 {
        world.edit_tile(x, base_y, TileId::Water);
        world.edit_tile(x, base_y + 1, TileId::Water);
    }
    let path_swim =
        find_path(&world, 61, base_y - 1, 69, base_y - 1, 0, caps).expect("Swim path");
    assert!(path_swim.iter().any(|s| s.mode == TraversalMode::Swim));
    assert!(path_swim.iter().any(|s| s.mode == TraversalMode::StepUp));
}

#[test]
fn t1_farming_compost_and_classic_creatures() {
    let mut sim = Simulation::new(88, quarter_rules());
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    clear_flat_strip(&mut sim, sp.x + 4, sp.x + 20, fy, 6);

    let dirt_pos = TilePos::new(sp.x + 6, fy - 1);
    let compost_pos = TilePos::new(sp.x + 8, fy - 1);
    let glass_pos = TilePos::new(sp.x + 12, fy - 1);
    let dark_pos = TilePos::new(sp.x + 16, fy - 1);

    sim.world_mut().edit_tile(dirt_pos.x, fy, TileId::Dirt);
    sim.world_mut().edit_tile(compost_pos.x, fy, TileId::Compost);
    sim.world_mut().edit_tile(glass_pos.x, fy, TileId::Dirt);
    sim.world_mut().edit_tile(dark_pos.x, fy, TileId::Dirt);

    // GlassWindow roof above glass_pos; sealed dark Stone vault around dark_pos
    sim.world_mut()
        .edit_tile(glass_pos.x, fy - 3, TileId::GlassWindow);
    for dx in -2..=2 {
        sim.world_mut()
            .edit_tile(dark_pos.x + dx, fy - 3, TileId::Stone);
        sim.world_mut()
            .edit_tile(dark_pos.x + dx, fy - 4, TileId::Stone);
    }
    for dy in 1..=2 {
        sim.world_mut().edit_tile(dark_pos.x - 2, fy - dy, TileId::Stone);
        sim.world_mut().edit_tile(dark_pos.x - 1, fy - dy, TileId::Stone);
        sim.world_mut().edit_tile(dark_pos.x + 1, fy - dy, TileId::Stone);
        sim.world_mut().edit_tile(dark_pos.x + 2, fy - dy, TileId::Stone);
        sim.world_mut()
            .set_backwall(dark_pos.x, fy - dy, BackwallId::StoneWall);
    }
    sim.world_mut().flush_dirty_lighting();

    sim.world_mut()
        .try_plant(dirt_pos.x, dirt_pos.y, PlantSpecies::Carrot)
        .expect("plant carrot on dirt");
    sim.world_mut()
        .try_plant(compost_pos.x, compost_pos.y, PlantSpecies::Carrot)
        .expect("plant carrot on compost");
    sim.world_mut()
        .try_plant(glass_pos.x, glass_pos.y, PlantSpecies::Flax)
        .expect("plant flax under glass");
    sim.world_mut()
        .try_plant(dark_pos.x, dark_pos.y, PlantSpecies::Flax)
        .expect("plant flax in dark vault");

    let rules = *sim.rules();
    let tilt = World::season_axial_tilt(1, 0.5);
    for _ in 0..20 {
        sim.world_mut().step_flora(5.0, 1.0, tilt, &rules);
    }
    let progress = |p: TilePos| {
        let st = sim.world().plants[&p];
        st.stage as f32 + st.growth
    };
    assert!(progress(compost_pos) > progress(dirt_pos) * 2.0);
    assert!(progress(glass_pos) > 0.2);
    assert_eq!(progress(dark_pos), 0.0);

    // Classic 6-species creature roster on Standard world
    let std_sim = Simulation::new(777, CustomRules::standard());
    for expected in [
        CreatureKind::Dodo,
        CreatureKind::Dropbear,
        CreatureKind::Shark,
        CreatureKind::Fish,
        CreatureKind::Scorpion,
        CreatureKind::CaveTroll,
    ] {
        assert!(
            std_sim.creatures().iter().any(|c| c.kind == expected),
            "missing classic creature {expected:?}"
        );
    }

    // CaveTroll upper-body tap hitbox
    let Some(troll) = std_sim
        .creatures()
        .iter()
        .find(|c| c.kind == CreatureKind::CaveTroll)
    else {
        panic!("missing CaveTroll");
    };
    assert!(troll.contains_tap(std_sim.world(), troll.x, troll.y - 1.4, 0.55));
    assert!(troll.contains_tap(std_sim.world(), troll.x, troll.y - 0.2, 0.55));

    // Dodo defeat & loot via tap_tile
    let mut combat_sim = Simulation::new(89, quarter_rules());
    combat_sim.creatures_mut().clear();
    let csp = combat_sim.world().spawn_portal_pos();
    clear_flat_strip(&mut combat_sim, csp.x - 4, csp.x + 6, csp.y + 1, 4);
    combat_sim
        .active_blockhead_mut()
        .inventory
        .add_item(ItemId::IronSword, 1);
    let dodo = Creature::spawn(
        CreatureId(900),
        CreatureKind::Dodo,
        (csp.x + 3) as f32 + 0.5,
        (csp.y + 1) as f32,
        None,
    );
    combat_sim.creatures_mut().push(dodo);
    let _ = combat_sim.take_events();
    combat_sim.tap_tile(csp.x + 3, csp.y, TapMode::Action);
    let defeated = step_until(&mut combat_sim, 100, |s| s.counters().mobs_defeated >= 1);
    assert!(defeated, "Dodo must be defeated via tap_tile");
    assert!(combat_sim.take_events().contains(&DomainEvent::CreatureDefeated {
        blockhead_id: BlockheadId(0),
        creature: CreatureKind::Dodo,
    }));
    let inv = &combat_sim.active_blockhead().inventory;
    assert!(inv.count(ItemId::RawMeat) > 0 && inv.count(ItemId::Feather) > 0);

    // Peaceful rule suppresses hostile spawns
    let peaceful_sim = Simulation::new(777, CustomRules::peaceful());
    assert!(
        peaceful_sim
            .creatures()
            .iter()
            .all(|c| !c.kind.is_hostile()),
        "peaceful rules must spawn zero hostile creatures"
    );
}

#[test]
fn t1_custom_rules_presets_and_toggles() {
    assert!(!CustomRules::standard().is_custom());
    for preset in [
        CustomRules::peaceful(),
        CustomRules::desert_world(),
        CustomRules::water_world(),
        CustomRules::sky_realm(),
    ] {
        assert!(preset.is_custom(), "non-standard preset must latch custom");
    }

    let mut desert = CustomRules::desert_world();
    desert.world_size = WorldSize::Quarter;
    let desert_world = World::generate(50, &desert);
    assert!(
        !desert_world.tiles.contains(&(TileId::Water as u8)),
        "desert_world preset must contain zero water tiles"
    );

    let normal_world = World::generate(50, &quarter_rules());
    let normal_water_count = normal_world
        .tiles
        .iter()
        .filter(|&&t| t == TileId::Water as u8)
        .count();
    let mut water = CustomRules::water_world();
    water.world_size = WorldSize::Quarter;
    let water_world = World::generate(50, &water);
    let water_count = water_world
        .tiles
        .iter()
        .filter(|&&t| t == TileId::Water as u8)
        .count();
    assert!(
        water_count > normal_water_count && water_count > 200,
        "water_world preset must generate deeper oceans than Normal: water={water_count}, normal={normal_water_count}"
    );

    let mut sky = CustomRules::sky_realm();
    sky.world_size = WorldSize::Quarter;
    assert_eq!(sky.sky_islands, DensitySetting::Abundant);
    let sky_world = World::generate(50, &sky);
    let sky_chests = sky_world
        .chests
        .keys()
        .filter(|p| p.y < sky_world.sky_island_floor_y)
        .count();
    assert_eq!(sky_chests, 10, "Abundant sky_islands must spawn 10 sky chests");

    let mut peaceful = CustomRules::peaceful();
    peaceful.world_size = WorldSize::Quarter;
    let mut p_sim = Simulation::new(50, peaceful);
    assert!(p_sim.creatures().iter().all(|c| !c.kind.is_hostile()));
    step_n(&mut p_sim, 60);
    let stats = p_sim.active_blockhead().stats;
    assert_eq!(stats.health, 100.0);
    assert_eq!(stats.hunger, 100.0);
    assert_eq!(stats.energy, 100.0);
    assert_eq!(stats.happiness, 100.0);
    assert_eq!(stats.warmth, 74.0);

    let mut quad = quarter_rules();
    quad.time_speed = TimeSpeedPreset::Quad;
    let mut q_sim = Simulation::new(51, quad);
    q_sim.creatures_mut().clear();
    assert!((q_sim.time_scale() - 4.0).abs() < 1e-4);
    q_sim.active_blockhead_mut().stats.energy = 20.0;
    q_sim.sleep_active();
    assert!((q_sim.time_scale() - 24.0).abs() < 1e-4);
}

#[test]
fn t1_v17_and_iap_exclusion() {
    let excluded_ids = [
        "expert_mode",
        "pizza_oven",
        "tomato",
        "wheat",
        "rainbow_cake",
        "yak",
        "plaster",
        "feeder_chest",
        "gem_shard",
        "gem_block",
        "rainbow_essence",
        "wooden_gate",
        "mirror",
        "tulip",
        "shark_saddle",
        "pet_cage",
        "wind",
        "dpad",
        "iap",
        "buy_time_crystals",
    ];
    for id in excluded_ids {
        assert_eq!(
            ItemId::from_id_str(id),
            None,
            "v1.7.x/IAP item '{id}' must not exist in v1.6.x core"
        );
    }

    let forbidden_substrings = [
        "expert",
        "pizza",
        "rainbow_cake",
        "yak",
        "plaster",
        "feeder_chest",
        "gem_shard",
        "gem_block",
        "rainbow_essence",
        "purchase",
        "dpad",
        "\"iap\"",
    ];
    let has_forbidden_term = |text: &str| -> Option<&'static str> {
        let lower = text.to_ascii_lowercase();
        for term in forbidden_substrings {
            if lower.contains(term) {
                return Some(term);
            }
        }
        if lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|tok| tok == "wind")
        {
            return Some("wind");
        }
        None
    };

    for recipe in RECIPES {
        assert_eq!(
            has_forbidden_term(recipe.id),
            None,
            "recipe id '{}' leaked forbidden v1.7.x/IAP term",
            recipe.id
        );
        assert_eq!(
            has_forbidden_term(recipe.output.id_str()),
            None,
            "recipe output '{}' leaked forbidden v1.7.x/IAP term",
            recipe.output.id_str()
        );
    }
    for entry in TRADE_CATALOG {
        assert_eq!(
            has_forbidden_term(entry.item.id_str()),
            None,
            "trade catalog item '{}' leaked forbidden v1.7.x/IAP term",
            entry.item.id_str()
        );
    }
    for station in ALL_CRAFT_STATIONS {
        assert_eq!(
            has_forbidden_term(station.id_str()),
            None,
            "craft station '{}' leaked forbidden v1.7.x/IAP term",
            station.id_str()
        );
    }

    let sim = Simulation::new(42, CustomRules::standard());
    let hud_json = serde_json::to_string(&sim.hud_snapshot()).expect("serialize HudSnapshot");
    assert_eq!(
        has_forbidden_term(&hud_json),
        None,
        "HudSnapshot JSON leaked forbidden v1.7.x/IAP term"
    );

    let mut next_id = 1_u32;
    let creatures = spawn_initial_creatures(sim.world(), sim.rules(), &mut next_id);
    for c in creatures {
        assert!(matches!(
            c.kind,
            CreatureKind::Dodo
                | CreatureKind::Dropbear
                | CreatureKind::Shark
                | CreatureKind::Fish
                | CreatureKind::Scorpion
                | CreatureKind::CaveTroll
        ));
    }
}

#[test]
fn t1_portal_gem_upgrades_and_teleport() {
    let mut sim = Simulation::new(1501, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    clear_flat_strip(&mut sim, sp.x - 4, sp.x + 12, sp.y + 1, 5);
    assert!(!sim.world().is_mineable_at(sp));

    assert_eq!(
        sim.select_active_station(sp).expect("open Spawn Portal"),
        StationKind::Portal
    );
    assert_eq!(sim.time_crystals(), 50);
    sim.add_time_crystals(250);
    assert_eq!(sim.time_crystals(), 300);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::Basket, 1);
    for gem in [
        ItemId::Amethyst,
        ItemId::Sapphire,
        ItemId::Emerald,
        ItemId::Ruby,
        ItemId::Diamond,
    ] {
        sim.active_blockhead_mut().inventory.add_item(gem, 1);
    }

    for (expected_lvl, expected_tc) in [(2, 280), (3, 240), (4, 180), (5, 100), (6, 0)] {
        assert_eq!(sim.upgrade_active_station().expect("portal upgrade"), expected_lvl);
        assert_eq!(sim.time_crystals(), expected_tc);
    }
    assert_eq!(
        sim.upgrade_active_station(),
        Err(CraftError::AlreadyAtMaxLevel)
    );
    let recipe_ids: BTreeSet<String> = sim
        .hud_snapshot()
        .recipes
        .into_iter()
        .map(|r| r.id)
        .collect();
    assert!(recipe_ids.contains("portal_diamond_pickaxe"));
    assert!(recipe_ids.contains("portal_golden_bed"));

    // Craft secondary Portal at Workbench Lv2 and place it
    let wb_pos = TilePos::new(sp.x + 2, sp.y);
    grant_and_place(&mut sim, ItemId::Workbench, wb_pos);
    sim.select_active_station(wb_pos).expect("open WB");
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::Stone, 6);
    assert_eq!(sim.upgrade_active_station().expect("WB Lv2"), 2);
    sim.add_time_crystals(100);
    craft_and_wait(&mut sim, wb_pos, "wb_secondary_portal", 120);
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::Portal), 1);

    let sec_pos = TilePos::new(sim.world().wrap_x(sp.x + 9) as i32, sp.y);
    walk_bh_near(&mut sim, sec_pos.x - 1, 80);
    place_item_at(&mut sim, ItemId::Portal, sec_pos);
    assert!(sim.world().is_mineable_at(sec_pos));
    assert!(!sim.world().is_spawn_portal_pos(sec_pos));

    let destinations = sim.hud_snapshot().portal_destinations;
    assert!(destinations.contains(&sp));
    assert!(destinations.contains(&sec_pos));

    // Teleport sec_pos -> sp -> sec_pos
    sim.select_active_station(sec_pos).expect("open secondary portal");
    let _ = sim.take_events();
    let _ = sim.take_sounds();
    sim.teleport_active_to_portal(sp)
        .expect("teleport secondary -> spawn");
    assert!((sim.active_blockhead().x - (sp.x as f32 + 0.5)).abs() < 0.05);
    assert!(sim.take_events().contains(&DomainEvent::BlockheadTeleported {
        blockhead_id: BlockheadId(0),
        from: sec_pos,
        to: sp,
    }));
    assert!(sim.take_sounds().contains(&SoundCue::Warp));

    sim.teleport_active_to_portal(sec_pos)
        .expect("teleport spawn -> secondary");
    assert!((sim.active_blockhead().x - (sec_pos.x as f32 + 0.5)).abs() < 0.05);
}

#[test]
fn t1_bench_hierarchy_upgrades_and_timed_craft() {
    assert_eq!(ALL_CRAFT_STATIONS.len(), 21);
    for station in ALL_CRAFT_STATIONS {
        assert_eq!(station_spec(station).kind, station);
        assert!(
            recipes_for_station(station).next().is_some(),
            "station {station:?} must have at least one recipe"
        );
    }

    let mut sim = Simulation::new(1601, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    clear_flat_strip(&mut sim, sp.x - 6, sp.x + 12, sp.y + 1, 5);
    for _ in 0..4 {
        sim.active_blockhead_mut()
            .inventory
            .add_item(ItemId::Basket, 1);
    }

    // Upgradable chains: Workbench Lv1..4, CraftBench Lv1..4, ToolBench Lv1..4, MetalworkBench Lv1..2, BuildersBench Lv1..2
    let wb_pos = TilePos::new(sp.x + 2, sp.y);
    grant_and_place(&mut sim, ItemId::Workbench, wb_pos);
    let inv = &mut sim.active_blockhead_mut().inventory;
    inv.add_item(ItemId::Stone, 10);
    inv.add_item(ItemId::BronzeIngot, 10);
    inv.add_item(ItemId::SteelIngot, 25);
    inv.add_item(ItemId::Linen, 4);
    inv.add_item(ItemId::Epoxy, 4);
    inv.add_item(ItemId::TitaniumIngot, 6);
    inv.add_item(ItemId::CarbonFiberSheet, 4);
    inv.add_item(ItemId::CopperIngot, 4);
    inv.add_item(ItemId::TinIngot, 4);
    inv.add_item(ItemId::IronIngot, 6);
    inv.add_item(ItemId::Marble, 4);

    sim.select_active_station(wb_pos).expect("open WB");
    assert_eq!(sim.upgrade_active_station().expect("WB2"), 2);
    assert_eq!(sim.upgrade_active_station().expect("WB3"), 3);
    assert_eq!(sim.upgrade_active_station().expect("WB4"), 4);
    assert_eq!(sim.upgrade_active_station(), Err(CraftError::AlreadyAtMaxLevel));

    let cb_pos = TilePos::new(sp.x + 3, sp.y);
    grant_and_place(&mut sim, ItemId::CraftBench, cb_pos);
    sim.select_active_station(cb_pos).expect("open CB");
    assert_eq!(sim.upgrade_active_station().expect("CB2"), 2);
    assert_eq!(sim.upgrade_active_station().expect("CB3"), 3);
    assert_eq!(sim.upgrade_active_station().expect("CB4"), 4);

    let tb_pos = TilePos::new(sp.x + 4, sp.y);
    grant_and_place(&mut sim, ItemId::ToolBench, tb_pos);
    sim.select_active_station(tb_pos).expect("open TB");
    assert_eq!(sim.upgrade_active_station().expect("TB2"), 2);
    assert_eq!(sim.upgrade_active_station().expect("TB3"), 3);
    assert_eq!(sim.upgrade_active_station().expect("TB4"), 4);

    let mw_pos = TilePos::new(sp.x - 2, sp.y);
    grant_and_place(&mut sim, ItemId::MetalworkBench, mw_pos);
    sim.select_active_station(mw_pos).expect("open MW");
    assert_eq!(sim.upgrade_active_station().expect("MW2"), 2);

    let bb_pos = TilePos::new(sp.x - 3, sp.y);
    grant_and_place(&mut sim, ItemId::BuildersBench, bb_pos);
    sim.select_active_station(bb_pos).expect("open BB");
    assert_eq!(sim.upgrade_active_station().expect("BB2"), 2);

    let ww_pos = TilePos::new(sp.x - 4, sp.y);
    grant_and_place(&mut sim, ItemId::WoodworkBench, ww_pos);
    sim.select_active_station(ww_pos).expect("open WW");
    assert_eq!(sim.upgrade_active_station(), Err(CraftError::NotUpgradable));

    // v1.6 2x timed crafting + TC instant finish
    walk_bh_near(&mut sim, wb_pos.x, 40);
    sim.select_active_station(wb_pos).expect("reopen WB");
    sim.active_blockhead_mut().inventory.add_item(ItemId::Wood, 8);
    let outcome = sim.craft("wb_campfire").expect("queue wb_campfire");
    assert_eq!(V16_CRAFT_SPEED_MULT, 2.0);
    let CraftStatus::Queued {
        remaining_secs,
        queue_position,
    } = outcome.status
    else {
        panic!("timed craft must start as Queued");
    };
    assert!((remaining_secs - 1.2).abs() < 1e-4);
    assert_eq!(queue_position, 0);
    step_n(&mut sim, 1);
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::Campfire), 0);
    step_n(&mut sim, 25);
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::Campfire), 1);

    sim.add_time_crystals(5);
    let _ = sim.craft("wb_woodwork_bench").expect("queue ww");
    let finished = sim.finish_craft_with_tc().expect("instant TC finish");
    assert!(matches!(finished.status, CraftStatus::Completed));
    assert_eq!(
        sim.active_blockhead().inventory.count(ItemId::WoodworkBench),
        1
    );

    // Fuel stoking + EmptyBucket return on cf_brew_coffee and cb_clay_mix + water refill
    let cf_pos = TilePos::new(sp.x + 5, sp.y);
    walk_bh_near(&mut sim, cf_pos.x - 1, 40);
    place_item_at(&mut sim, ItemId::Campfire, cf_pos);
    sim.select_active_station(cf_pos).expect("open Campfire");
    let wood_have = sim.active_blockhead().inventory.count(ItemId::Wood);
    if wood_have > 0 {
        sim.active_blockhead_mut()
            .inventory
            .consume_item(ItemId::Wood, wood_have);
    }
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::RawMeat, 1);
    assert!(matches!(
        sim.craft("cf_cooked_meat"),
        Err(CraftError::InsufficientFuel { .. })
    ));

    sim.active_blockhead_mut().inventory.add_item(ItemId::Coal, 1);
    let fuel_units = sim
        .stoke_active_station(ItemId::Coal, 1)
        .expect("stoke campfire");
    assert!((fuel_units - 5.0).abs() < 1e-4);
    assert!(fuel_units <= MAX_STATION_FUEL_UNITS);

    {
        let inv = &mut sim.active_blockhead_mut().inventory;
        inv.add_item(ItemId::ClayCup, 1);
        inv.add_item(ItemId::RoastedCoffee, 1);
        inv.add_item(ItemId::WaterBucket, 1);
    }
    craft_and_wait(&mut sim, cf_pos, "cf_brew_coffee", 60);
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::CoffeeCup), 1);
    assert_eq!(
        sim.active_blockhead().inventory.count(ItemId::EmptyBucket),
        1
    );
    assert_eq!(
        sim.active_blockhead().inventory.count(ItemId::WaterBucket),
        0
    );

    // Refill EmptyBucket from water via TapMode::Place
    let water_pos = TilePos::new(sp.x + 6, sp.y + 1);
    sim.world_mut()
        .edit_tile(water_pos.x, water_pos.y, TileId::Water);
    place_item_at(&mut sim, ItemId::EmptyBucket, water_pos);
    assert_eq!(
        sim.active_blockhead().inventory.count(ItemId::WaterBucket),
        1
    );
    assert_eq!(
        sim.active_blockhead().inventory.count(ItemId::EmptyBucket),
        0
    );

    // cb_clay_mix also returns EmptyBucket
    walk_bh_near(&mut sim, cb_pos.x, 40);
    sim.active_blockhead_mut().inventory.add_item(ItemId::Dirt, 2);
    craft_and_wait(&mut sim, cb_pos, "cb_clay_mix", 50);
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::Clay), 2);
    assert_eq!(
        sim.active_blockhead().inventory.count(ItemId::EmptyBucket),
        1
    );
}

#[test]
fn t1_tool_specialization_clothing_and_armor() {
    let mut sim = Simulation::new(1701, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    clear_flat_strip(&mut sim, sp.x - 4, sp.x + 12, sp.y + 1, 5);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::Basket, 1);

    // Gem Pickaxes 2x..6x ore yield on CopperOre
    let gem_picks = [
        (ItemId::AmethystPickaxe, 2_u32),
        (ItemId::SapphirePickaxe, 3_u32),
        (ItemId::EmeraldPickaxe, 4_u32),
        (ItemId::RubyPickaxe, 5_u32),
        (ItemId::DiamondPickaxe, 6_u32),
    ];
    let ore_pos = TilePos::new(sp.x + 3, sp.y);
    for (pick, expected_qty) in gem_picks {
        sim.world_mut()
            .edit_tile(ore_pos.x, ore_pos.y, TileId::CopperOre);
        let before = sim.active_blockhead().inventory.count(ItemId::CopperOre);
        sim.active_blockhead_mut().inventory.add_item(pick, 1);
        let Some(slot) = sim.active_blockhead().inventory.find_item_slot(pick) else {
            panic!("missing {pick:?}");
        };
        sim.select_slot(slot);
        sim.tap_tile(ore_pos.x, ore_pos.y, TapMode::Action);
        assert!(step_until(&mut sim, 120, |s| {
            s.world().tile_at(ore_pos.x, ore_pos.y) == TileId::Air
        }));
        let gained = sim.active_blockhead().inventory.count(ItemId::CopperOre) - before;
        assert_eq!(gained, expected_qty, "{pick:?} must yield {expected_qty}x ore");
        sim.active_blockhead_mut().inventory.consume_item(pick, 1);
    }

    // CopperPickaxe mines Stone faster than bare hand and loses durability
    let stone_pos = TilePos::new(sp.x + 3, sp.y);
    sim.world_mut()
        .edit_tile(stone_pos.x, stone_pos.y, TileId::Stone);
    sim.tap_tile(stone_pos.x, stone_pos.y, TapMode::Action);
    let mut bare_ticks = 0_usize;
    while sim.world().tile_at(stone_pos.x, stone_pos.y) != TileId::Air && bare_ticks < 200 {
        sim.step(DT, ManualInput::default());
        bare_ticks += 1;
    }
    assert_eq!(
        sim.world().tile_at(stone_pos.x, stone_pos.y),
        TileId::Air,
        "bare-hand mining must break Stone within 200 ticks"
    );

    sim.world_mut()
        .edit_tile(stone_pos.x, stone_pos.y, TileId::Stone);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::CopperPickaxe, 1);
    let Some(cp_slot) = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::CopperPickaxe)
    else {
        panic!("missing CopperPickaxe");
    };
    let Some(dur_before) = sim
        .active_blockhead()
        .inventory
        .slot(cp_slot)
        .and_then(|s| s.durability)
    else {
        panic!("CopperPickaxe must have finite durability before mining");
    };
    sim.select_slot(cp_slot);
    sim.tap_tile(stone_pos.x, stone_pos.y, TapMode::Action);
    let mut pick_ticks = 0_usize;
    while sim.world().tile_at(stone_pos.x, stone_pos.y) != TileId::Air && pick_ticks < 200 {
        sim.step(DT, ManualInput::default());
        pick_ticks += 1;
    }
    assert_eq!(
        sim.world().tile_at(stone_pos.x, stone_pos.y),
        TileId::Air,
        "CopperPickaxe mining must break Stone within 200 ticks"
    );
    let Some(dur_after) = sim
        .active_blockhead()
        .inventory
        .slot(cp_slot)
        .and_then(|s| s.durability)
    else {
        panic!("CopperPickaxe must retain finite durability after mining one Stone");
    };
    assert!(pick_ticks < bare_ticks, "CopperPickaxe must mine faster than bare hands");
    assert!(dur_after < dur_before, "mining must wear pickaxe durability");

    // SteelMachete foliage bonus on FlaxCrop
    let flax_pos = TilePos::new(sp.x + 3, sp.y);
    sim.world_mut()
        .edit_tile(flax_pos.x, flax_pos.y, TileId::FlaxCrop);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::SteelMachete, 1);
    let Some(mach_slot) = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::SteelMachete)
    else {
        panic!("missing SteelMachete");
    };
    sim.select_slot(mach_slot);
    let flax_before = sim.active_blockhead().inventory.count(ItemId::Flax);
    sim.tap_tile(flax_pos.x, flax_pos.y, TapMode::Action);
    assert!(step_until(&mut sim, 80, |s| {
        s.world().tile_at(flax_pos.x, flax_pos.y) == TileId::Air
    }));
    let flax_gained = sim.active_blockhead().inventory.count(ItemId::Flax) - flax_before;
    assert!(
        flax_gained >= 10,
        "SteelMachete must multiply FlaxCrop foliage yield, got {flax_gained}"
    );

    // Crowbar recovers Rail vs bare hand yields 0 Rail
    let rail_pos = TilePos::new(sp.x + 3, sp.y);
    sim.world_mut()
        .edit_tile(rail_pos.x, rail_pos.y, TileId::Rail);
    sim.active_blockhead_mut()
        .inventory
        .consume_item(ItemId::CopperPickaxe, 1);
    sim.active_blockhead_mut()
        .inventory
        .consume_item(ItemId::SteelMachete, 1);
    sim.active_blockhead_mut().selected_slot = None;
    sim.tap_tile(rail_pos.x, rail_pos.y, TapMode::Action);
    assert!(step_until(&mut sim, 120, |s| {
        s.world().tile_at(rail_pos.x, rail_pos.y) == TileId::Air
    }));
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::Rail), 0);

    sim.world_mut()
        .edit_tile(rail_pos.x, rail_pos.y, TileId::Rail);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::Crowbar, 1);
    let Some(cb_slot) = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::Crowbar)
    else {
        panic!("missing Crowbar");
    };
    sim.select_slot(cb_slot);
    sim.tap_tile(rail_pos.x, rail_pos.y, TapMode::Action);
    assert!(step_until(&mut sim, 120, |s| {
        s.world().tile_at(rail_pos.x, rail_pos.y) == TileId::Air
    }));
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::Rail), 1);

    // GoldBow + PoisonArrow ranged kill
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::GoldBow, 1);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::PoisonArrow, 5);
    let Some(bow_slot) = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::GoldBow)
    else {
        panic!("missing GoldBow");
    };
    sim.select_slot(bow_slot);
    let bh_x_before = sim.active_blockhead().x;
    let dodo_x = (bh_x_before.floor() as i32) + 4;
    sim.creatures_mut().push(Creature::spawn(
        CreatureId(910),
        CreatureKind::Dodo,
        dodo_x as f32 + 0.5,
        (sp.y + 1) as f32,
        None,
    ));
    sim.tap_tile(dodo_x, sp.y, TapMode::Action);
    assert!(step_until(&mut sim, 80, |s| s.counters().mobs_defeated >= 1));
    assert!(
        (sim.active_blockhead().x - bh_x_before).abs() < 0.5,
        "GoldBow must defeat Dodo from range without walking to melee"
    );
    assert!(sim.active_blockhead().inventory.count(ItemId::PoisonArrow) < 5);

    // Monotonic armor defense across all 8 clothing/armor tiers
    let sets: [&[ItemId]; 8] = [
        &[ItemId::LinenCap, ItemId::LinenTunic, ItemId::LinenPants],
        &[ItemId::LeatherJacket, ItemId::LeatherPants, ItemId::LeatherBoots],
        &[ItemId::FurHat, ItemId::FurCoat, ItemId::FurBoots],
        &[ItemId::TinHelmet, ItemId::TinChestplate, ItemId::TinLeggings, ItemId::TinBoots],
        &[ItemId::IceHelmet, ItemId::IceChestplate, ItemId::IceLeggings, ItemId::IceBoots],
        &[ItemId::IronHelmet, ItemId::IronChestplate, ItemId::IronLeggings, ItemId::IronBoots],
        &[
            ItemId::TitaniumHelmet,
            ItemId::TitaniumChestplate,
            ItemId::TitaniumLeggings,
            ItemId::TitaniumBoots,
        ],
        &[
            ItemId::CarbonFiberHelmet,
            ItemId::CarbonFiberChestplate,
            ItemId::CarbonFiberLeggings,
            ItemId::CarbonFiberBoots,
        ],
    ];
    let mut prev_defense = 0.0_f32;
    for armor_set in sets {
        let mut armor_sim = Simulation::new(1702, quarter_rules());
        for &piece in armor_set {
            armor_sim.active_blockhead_mut().inventory.add_item(piece, 1);
            let Some(slot) = armor_sim.active_blockhead().inventory.find_item_slot(piece) else {
                panic!("missing {piece:?}");
            };
            armor_sim.equip_slot(slot).expect("equip armor piece");
        }
        let defense = armor_sim.hud_snapshot().blockheads[0].armor_defense;
        assert!(
            defense > prev_defense,
            "armor defense must be strictly monotonic: prev={prev_defense}, cur={defense}, set={armor_set:?}"
        );
        prev_defense = defense;
    }

    // All 4 cardinal relics are indestructible
    for relic in [
        ItemId::NorthPoleHat,
        ItemId::SouthPoleBoots,
        ItemId::SunriseHat,
        ItemId::SunsetSkirt,
    ] {
        assert!(relic.is_relic());
        assert_eq!(relic.max_durability(), None);
    }
}

#[test]
fn t1_architecture_shelter_windows_and_chests() {
    let mut sim = Simulation::new(1801, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    clear_flat_strip(&mut sim, sp.x - 4, sp.x + 12, fy, 6);

    // Place WoodBackwall, GlassWindow, WoodDoor, IronDoor, Trapdoor, Stairs, Column, WoodChest, GoldChest
    let interior_x = sp.x + 4;
    grant_and_place(&mut sim, ItemId::WoodBackwall, TilePos::new(interior_x, fy - 1));
    grant_and_place(&mut sim, ItemId::WoodBackwall, TilePos::new(interior_x, fy - 2));
    grant_and_place(&mut sim, ItemId::GlassWindow, TilePos::new(interior_x, fy - 3));
    let door_pos = TilePos::new(sp.x + 3, fy - 1);
    grant_and_place(&mut sim, ItemId::WoodDoor, door_pos);
    grant_and_place(&mut sim, ItemId::WoodDoor, TilePos::new(sp.x + 3, fy - 2));
    grant_and_place(&mut sim, ItemId::IronDoor, TilePos::new(sp.x + 5, fy - 1));
    grant_and_place(&mut sim, ItemId::Trapdoor, TilePos::new(sp.x + 6, fy - 2));
    grant_and_place(&mut sim, ItemId::Stairs, TilePos::new(sp.x + 7, fy - 1));
    grant_and_place(&mut sim, ItemId::Column, TilePos::new(sp.x + 8, fy - 1));

    let wood_chest_pos = TilePos::new(sp.x - 2, fy - 1);
    let gold_chest_pos = TilePos::new(sp.x - 3, fy - 1);
    walk_bh_near(&mut sim, sp.x - 1, 60);
    grant_and_place(&mut sim, ItemId::WoodChest, wood_chest_pos);
    grant_and_place(&mut sim, ItemId::GoldChest, gold_chest_pos);
    step_n(&mut sim, 2);

    assert!(sim.world().is_sheltered_at(interior_x, fy - 1));
    assert!(TileId::GlassWindow.transmits_full_skylight());
    // Clear sky above GlassWindow; note backwall behind air clamps sky to 11, directly under glass without backwall is 15
    let sun_x = sp.x + 9;
    grant_and_place(&mut sim, ItemId::GlassWindow, TilePos::new(sun_x, fy - 3));
    step_n(&mut sim, 2);
    assert_eq!(sim.world().sky_light_at(sun_x, fy - 1), MAX_LIGHT);

    // Door manual toggle & auto-open/close traversal
    walk_bh_near(&mut sim, door_pos.x - 1, 60);
    let _ = sim.take_events();
    assert!(sim.toggle_door_at(door_pos));
    assert!(sim.take_events().contains(&DomainEvent::DoorToggled {
        pos: door_pos,
        open: true,
    }));
    assert!(sim.toggle_door_at(door_pos));
    assert!(!sim.world().door_states[&door_pos].open);

    sim.tap_tile(interior_x, fy - 1, TapMode::Action);
    let mut saw_auto_open = false;
    for _ in 0..80 {
        sim.step(DT, ManualInput::default());
        if sim.world().door_states.get(&door_pos).is_some_and(|d| d.open) {
            saw_auto_open = true;
        }
        if sim.active_blockhead().action_queue.is_empty() && saw_auto_open {
            break;
        }
    }
    assert!(saw_auto_open, "walking through WoodDoor must auto-open it");
    // Move away and wait > 0.6s for auto-close
    sim.tap_tile(sp.x + 1, fy - 1, TapMode::Action);
    step_n(&mut sim, 60);
    assert!(
        !sim.world().door_states[&door_pos].open,
        "WoodDoor must auto-close once Blockhead clears it"
    );

    // WoodChest (16) and GoldChest (24) durability-preserving transfers
    walk_bh_near(&mut sim, wood_chest_pos.x + 1, 60);
    sim.select_active_station(wood_chest_pos).expect("open WoodChest");
    assert_eq!(sim.chest_snapshot().expect("wood chest snap").capacity, CHEST_SLOTS);

    sim.select_active_station(gold_chest_pos).expect("open GoldChest");
    assert_eq!(
        sim.chest_snapshot().expect("gold chest snap").capacity,
        GOLD_CHEST_SLOTS
    );

    let worn_pick = ItemStack {
        item: ItemId::DiamondPickaxe,
        qty: 1,
        durability: Some(77),
    };
    assert_eq!(sim.active_blockhead_mut().inventory.add_stack(worn_pick), None);
    let Some(pick_slot) = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::DiamondPickaxe)
    else {
        panic!("missing worn DiamondPickaxe");
    };
    sim.chest_transfer(pick_slot, true, 1)
        .expect("deposit worn pickaxe");
    assert_eq!(
        sim.active_blockhead()
            .inventory
            .count(ItemId::DiamondPickaxe),
        0
    );
    sim.chest_transfer(0, false, 1)
        .expect("withdraw worn pickaxe");
    let Some(ret_slot) = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::DiamondPickaxe)
    else {
        panic!("missing returned DiamondPickaxe");
    };
    assert_eq!(
        sim.active_blockhead().inventory.slot(ret_slot).unwrap().durability,
        Some(77)
    );

    // Basket expansion: 8 -> 12 -> 16 -> 20 -> 24
    assert_eq!(sim.active_blockhead().inventory.capacity(), BASE_INVENTORY_SLOTS);
    for count in 1..=4 {
        sim.active_blockhead_mut()
            .inventory
            .add_item(ItemId::Basket, 1);
        assert_eq!(
            sim.active_blockhead().inventory.capacity(),
            BASE_INVENTORY_SLOTS + count * BASKET_BONUS_SLOTS
        );
    }
    assert_eq!(sim.active_blockhead().inventory.capacity(), MAX_INVENTORY_SLOTS);
}

#[test]
fn t1_trade_portal_coins_and_25pct_sell_rule() {
    for buy in [1_u64, 2, 3, 4, 7, 8, 99, 100, 10_000] {
        assert_eq!(sell_price_for_buy(buy), (buy / 4).max(1));
    }

    let mut sim = Simulation::new(1901, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    clear_flat_strip(&mut sim, sp.x - 4, sp.x + 8, sp.y + 1, 5);

    let tp_a = TilePos::new(sp.x + 2, sp.y);
    let tp_b = TilePos::new(sp.x + 4, sp.y);
    grant_and_place(&mut sim, ItemId::TradePortal, tp_a);
    grant_and_place(&mut sim, ItemId::TradePortal, tp_b);

    // Lv1 gating
    sim.select_active_station(tp_a).expect("open tp_a");
    assert_eq!(
        sim.trade_buy(ItemId::Diamond, 1),
        Err(TradeError::PortalLevelTooLow {
            required: 6,
            current: 1,
        })
    );

    // 100:1 coin exchange & deposit
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::CopperCoin, 99);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::CopperCoin, 1);
    sim.exchange_coins(CoinExchangeMode::CopperToGold, 1)
        .expect("100 Copper -> 1 Gold");
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::GoldCoin), 1);

    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::GoldCoin, 99);
    sim.exchange_coins(CoinExchangeMode::GoldToPlatinum, 1)
        .expect("100 Gold -> 1 Platinum");
    assert_eq!(
        sim.active_blockhead().inventory.count(ItemId::PlatinumCoin),
        1
    );

    // Fund 63,100 copper to upgrade tp_a Lv1 -> Lv6 + trading buffer
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::PlatinumCoin, 7);
    let deposited = sim
        .exchange_coins(CoinExchangeMode::DepositInventoryCoins, 0)
        .expect("deposit coins");
    assert_eq!(deposited, 80_000);
    assert_eq!(sim.trade_economy().wallet_copper, 80_000);

    for expected_lvl in 2..=6 {
        assert_eq!(
            sim.upgrade_active_station().expect("upgrade trade portal"),
            expected_lvl
        );
    }
    assert_eq!(sim.trade_economy().wallet_copper, 80_000 - 63_100);
    let snap_lv6 = sim.trade_snapshot().expect("lv6 snapshot");
    for item in [ItemId::Diamond, ItemId::Jetpack] {
        let listing = snap_lv6
            .listings
            .iter()
            .find(|l| l.item == item)
            .expect("listing exists");
        assert!(listing.unlocked, "{item:?} must unlock at Lv6");
    }

    // Per-portal independent price drift
    let coal_before = sim
        .trade_snapshot()
        .unwrap()
        .listings
        .iter()
        .find(|l| l.item == ItemId::Coal)
        .unwrap()
        .buy_copper;
    sim.trade_buy(ItemId::Coal, 10).expect("buy 10 coal at tp_a");
    let coal_after = sim
        .trade_snapshot()
        .unwrap()
        .listings
        .iter()
        .find(|l| l.item == ItemId::Coal)
        .unwrap()
        .buy_copper;
    assert!(coal_after > coal_before);

    sim.select_active_station(tp_b).expect("open tp_b");
    let tp_b_coal_mult = sim
        .trade_snapshot()
        .unwrap()
        .listings
        .iter()
        .find(|l| l.item == ItemId::Coal)
        .unwrap()
        .price_multiplier;
    assert!((tp_b_coal_mult - 1.0).abs() < 1e-4);

    let coal_base_buy = find_catalog_entry(ItemId::Coal)
        .expect("Coal catalog entry")
        .base_buy_copper;
    let expected_payout = independent_stepped_sell_payout(coal_base_buy, 5);
    assert_eq!(
        expected_payout, 21,
        "5 Coal at base_buy=20 with 0.97 drift and 25% sell rule must pay 21 copper"
    );
    let actual_payout = sim
        .trade_sell(ItemId::Coal, 5)
        .expect("sell 5 coal at tp_b");
    assert_eq!(actual_payout as u64, expected_payout);
    assert!(
        sim.trade_economy()
            .portal_market(tp_b)
            .unwrap()
            .multiplier_for(ItemId::Coal)
            < 1.0
    );

    // Free Trade custom rule
    let mut free_rules = *sim.rules();
    free_rules.free_trade = true;
    sim.apply_custom_rules(free_rules);
    let spent = sim
        .trade_buy(ItemId::Apple, 3)
        .expect("free trade buy");
    assert_eq!(spent, 0);
    assert!(sim.hud_snapshot().trade_snapshot.unwrap().free_trade);
}

#[test]
fn t1_electricity_wire_solar_steam_flywheel() {
    let mut sim = Simulation::new(2001, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    clear_flat_strip(&mut sim, sp.x - 8, sp.x + 12, fy, 8);
    // Clear sky above SolarPanel so sky_light == 15
    let solar_pos = TilePos::new(sp.x + 2, sp.y);
    for y in 0..sp.y {
        sim.world_mut().edit_tile(solar_pos.x, y, TileId::Air);
    }

    // Circuit A: Solar + Flywheel + CopperWire + ElectricSluice
    let fw_a = TilePos::new(sp.x + 3, sp.y);
    let wire_a = TilePos::new(sp.x + 4, sp.y);
    let sluice_pos = TilePos::new(sp.x + 5, sp.y);
    grant_and_place(&mut sim, ItemId::SolarPanel, solar_pos);
    grant_and_place(&mut sim, ItemId::Flywheel, fw_a);
    grant_and_place(&mut sim, ItemId::CopperWire, wire_a);
    grant_and_place(&mut sim, ItemId::ElectricSluice, sluice_pos);

    sim.set_time_of_day(0.5);
    step_n(&mut sim, 60);
    assert!(sim.inspect_power_at(sluice_pos).unwrap().is_powered);
    assert!(sim.power_grid().flywheels[&fw_a].charge > 10.0);
    assert!(sim.world().wire_powered_at(sluice_pos.x, sluice_pos.y));

    // Midnight Flywheel buffer keeps circuit A powered with solar_rate == 0.0
    sim.set_time_of_day(0.0);
    step_n(&mut sim, 1);
    let night_summary = sim.inspect_power_at(sluice_pos).unwrap();
    assert_eq!(night_summary.solar_rate, 0.0);
    assert!(night_summary.is_powered);

    // Electric Sluice gravel extraction
    walk_bh_near(&mut sim, sluice_pos.x, 40);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::Gravel, 1);
    let _ = sim.take_events();
    craft_and_wait(&mut sim, sluice_pos, "esl_sluice_gravel", 40);
    assert!(
        sim.take_events()
            .iter()
            .any(|ev| matches!(ev, DomainEvent::SluiceExtracted { pos, .. } if *pos == sluice_pos)),
        "ElectricSluice must emit SluiceExtracted"
    );

    // Circuit B (isolated): SteamGenerator + Flywheel + ElectricFurnace
    let gen_pos = TilePos::new(sp.x - 4, sp.y);
    let fw_b = TilePos::new(sp.x - 5, sp.y);
    let ef_pos = TilePos::new(sp.x - 6, sp.y);
    walk_bh_near(&mut sim, gen_pos.x, 60);
    grant_and_place(&mut sim, ItemId::SteamGenerator, gen_pos);
    grant_and_place(&mut sim, ItemId::Flywheel, fw_b);
    grant_and_place(&mut sim, ItemId::ElectricFurnace, ef_pos);

    sim.active_blockhead_mut().inventory.add_item(ItemId::Coal, 5);
    sim.load_steam_generator(gen_pos, ItemId::Coal, 5)
        .expect("load SteamGenerator");
    assert!(step_until(&mut sim, 200, |s| {
        s.power_grid()
            .flywheels
            .get(&fw_b)
            .is_some_and(|fw| (fw.charge - FLYWHEEL_CAPACITY).abs() < 1e-2)
    }));
    step_n(&mut sim, 2);

    // Zero-waste idle check when Flywheel is full
    let gen_snap = sim.power_grid().steam_generators[&gen_pos].clone();
    assert!(!gen_snap.is_running, "SteamGenerator must stop once Flywheel is full");
    step_n(&mut sim, 200);
    let gen_after_idle = sim.power_grid().steam_generators[&gen_pos].clone();
    assert!(!gen_after_idle.is_running);
    assert_eq!(gen_after_idle.coal, gen_snap.coal);
    assert!((gen_after_idle.burn_remaining - gen_snap.burn_remaining).abs() < 1e-5);

    // Active load draw on ElectricFurnace pulls energy from SteamGenerator
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::TitaniumOre, 2);
    sim.select_active_station(ef_pos).expect("open EF");
    sim.craft("efn_titanium_ingot")
        .expect("start titanium smelt");
    step_n(&mut sim, 30);
    let hud_power = sim.hud_snapshot().power_summary;
    assert!(hud_power.demand_w >= 6.0);
    let gen_after_load = sim.power_grid().steam_generators[&gen_pos].clone();
    let energy_before = gen_snap.coal as f32 * 45.0 + gen_snap.burn_remaining;
    let energy_after = gen_after_load.coal as f32 * 45.0 + gen_after_load.burn_remaining;
    assert!(
        energy_after < energy_before,
        "SteamGenerator must draw fuel on demand under load"
    );
}

#[test]
fn t1_rails_handcar_train_and_electric_elevator() {
    let mut sim = Simulation::new(2101, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    clear_flat_strip(&mut sim, sp.x - 4, sp.x + 18, fy, 8);

    // Build track: Station A at sp.x+2, flat rails +3..+4, RailKind::RampEast at +5 (raised stone step at +6..+9), Station B at +8
    for x in (sp.x + 6)..=(sp.x + 9) {
        sim.world_mut().edit_tile(x, fy - 1, TileId::Stone);
    }
    let st_a = TilePos::new(sp.x + 2, fy - 1);
    let st_b = TilePos::new(sp.x + 8, fy - 2);
    grant_and_place(&mut sim, ItemId::TrainStation, st_a);
    for x in (sp.x + 3)..=(sp.x + 5) {
        grant_and_place(&mut sim, ItemId::Rail, TilePos::new(x, fy - 1));
    }
    walk_bh_near(&mut sim, sp.x + 6, 60);
    grant_and_place(&mut sim, ItemId::Rail, TilePos::new(sp.x + 6, fy - 2));
    grant_and_place(&mut sim, ItemId::Rail, TilePos::new(sp.x + 7, fy - 2));
    grant_and_place(&mut sim, ItemId::TrainStation, st_b);
    assert_eq!(
        sim.world().rail_at(sp.x + 5, fy - 1),
        Some(RailKind::RampEast),
        "Rail placement must auto-shape ascending RailRampEast"
    );

    sim.rename_train_station(st_a, "Alpha".to_owned())
        .expect("rename Alpha");
    sim.rename_train_station(st_b, "Beta".to_owned())
        .expect("rename Beta");
    assert_eq!(sim.transport().train_stations[&st_a].name, "Alpha");
    assert_eq!(sim.transport().train_stations[&st_b].name, "Beta");

    // Handcar deploy, board, drive, dismount
    walk_bh_near(&mut sim, st_a.x, 80);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::Handcar, 1);
    let hc_action = sim
        .try_board_or_exit_vehicle()
        .expect("deploy and board Handcar");
    assert!(matches!(
        hc_action,
        VehicleAction::Boarded {
            kind: VehicleKind::Handcar,
            ..
        }
    ));
    assert_eq!(sim.active_blockhead().activity, ActivityState::RidingTrain);
    let x_hc_before = sim.active_blockhead().x;
    step_input_n(
        &mut sim,
        10,
        ManualInput {
            dx: 1.0,
            ..ManualInput::default()
        },
    );
    assert!(sim.active_blockhead().x > x_hc_before + 3.0);
    assert!(matches!(
        sim.try_board_or_exit_vehicle().expect("exit Handcar"),
        VehicleAction::Exited {
            kind: VehicleKind::Handcar,
            ..
        }
    ));

    // Warp BH2, deploy SteamLocomotive + PassengerCar + FreightCar + Cargo + Fuel + Dispatch
    sim.add_time_crystals(50);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::Apple, 5);
    let bh2_idx = sim
        .warp_blockhead("Conductor".to_owned(), 2102)
        .expect("warp BH2");
    sim.select_blockhead(0);
    walk_bh_near(&mut sim, st_a.x, 80);
    {
        let inv = &mut sim.active_blockhead_mut().inventory;
        inv.add_item(ItemId::Basket, 1);
        inv.add_item(ItemId::SteamLocomotive, 1);
        inv.add_item(ItemId::PassengerCar, 1);
        inv.add_item(ItemId::FreightCar, 1);
        inv.add_item(ItemId::Coal, 2);
        inv.add_item(ItemId::IronIngot, 5);
    }
    let loco_id = match sim.try_board_or_exit_vehicle().expect("board locomotive") {
        VehicleAction::Boarded {
            vehicle_id,
            kind: VehicleKind::SteamLocomotive,
        } => vehicle_id,
        other => panic!("expected SteamLocomotive, got {other:?}"),
    };
    sim.couple_train_car(loco_id, ItemId::PassengerCar)
        .expect("couple PassengerCar");
    sim.couple_train_car(loco_id, ItemId::FreightCar)
        .expect("couple FreightCar");
    let Some(iron_slot) = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::IronIngot)
    else {
        panic!("missing IronIngot");
    };
    sim.train_cargo_transfer(loco_id, iron_slot, true, 5)
        .expect("load freight cargo");
    let loaded_fuel = sim
        .refuel_vehicle(loco_id, ItemId::Coal, 2)
        .expect("refuel locomotive");
    assert!((loaded_fuel - 50.0).abs() < 1e-3);

    // Walk BH2 to locomotive and board
    sim.select_blockhead(bh2_idx);
    walk_bh_near(&mut sim, st_a.x, 80);
    assert!(matches!(
        sim.try_board_or_exit_vehicle().expect("BH2 board train"),
        VehicleAction::Boarded { vehicle_id, .. } if vehicle_id == loco_id
    ));

    // Idle zero-fuel burn check
    step_n(&mut sim, 20);
    let VehicleSpec::SteamLocomotive {
        fuel: fuel_idle, ..
    } = &sim
        .transport()
        .vehicles
        .iter()
        .find(|v| v.id == loco_id)
        .unwrap()
        .spec
    else {
        panic!("expected locomotive");
    };
    assert!(
        (*fuel_idle - 50.0).abs() < 1e-4,
        "idle locomotive must burn zero fuel"
    );

    // Dispatch to Station Beta
    let _ = sim.take_sounds();
    sim.dispatch_train_to_station(st_b)
        .expect("dispatch locomotive to Beta");
    assert!(step_until(&mut sim, 80, |s| {
        s.world().shortest_dx(s.blockheads()[0].x, st_b.x as f32 + 0.5).abs() < 0.25
    }));
    assert!(
        sim.world()
            .shortest_dx(sim.blockheads()[bh2_idx].x, st_b.x as f32 + 0.5)
            .abs()
            < 0.25
    );
    assert!(sim.take_sounds().contains(&SoundCue::Train));
    let VehicleSpec::SteamLocomotive { fuel, cargo, .. } = &sim
        .transport()
        .vehicles
        .iter()
        .find(|v| v.id == loco_id)
        .unwrap()
        .spec
    else {
        panic!("expected locomotive");
    };
    let cargo_present = cargo
        .iter()
        .flatten()
        .any(|st| st.item == ItemId::IronIngot && st.qty == 5);
    assert!(*fuel < 50.0, "dispatched locomotive must burn fuel");
    assert!(cargo_present, "freight cargo must arrive with locomotive");

    // Concealed powered Electric Elevator through solid Stone slab
    sim.select_blockhead(0);
    sim.try_board_or_exit_vehicle().expect("exit train");
    let ex = sp.x + 13;
    walk_bh_near(&mut sim, ex - 1, 80);
    sim.set_time_of_day(0.5);
    // 2nd floor solid stone slab at fy - 3; ElevatorMotor at (ex, fy - 4) powered by SolarPanel at (ex - 1, fy - 4)
    // leaving (ex + 1, fy - 4) open Air for stepping off onto the 2nd floor.
    for y in 0..(fy - 4) {
        sim.world_mut().edit_tile(ex - 1, y, TileId::Air);
    }
    sim.world_mut().edit_tile(ex, fy - 3, TileId::Stone);
    sim.world_mut().edit_tile(ex + 1, fy - 3, TileId::Stone);
    grant_and_place(&mut sim, ItemId::ElevatorShaft, TilePos::new(ex, fy - 1));
    grant_and_place(&mut sim, ItemId::ElevatorShaft, TilePos::new(ex, fy - 2));
    grant_and_place(&mut sim, ItemId::ElevatorShaft, TilePos::new(ex, fy - 3));
    grant_and_place(&mut sim, ItemId::ElevatorMotor, TilePos::new(ex, fy - 4));
    grant_and_place(&mut sim, ItemId::SolarPanel, TilePos::new(ex - 1, fy - 4));
    step_n(&mut sim, 2);

    assert!(sim.world().is_concealed_elevator_shaft_at(ex, fy - 3));
    assert!(sim.world().elevator_powered_at(ex, fy - 1));
    let _ = sim.take_sounds();
    sim.tap_tile(ex + 1, fy - 4, TapMode::Action);
    let mut saw_riding = false;
    for _ in 0..80 {
        sim.step(DT, ManualInput::default());
        if sim.active_blockhead().activity == ActivityState::RidingElevator {
            saw_riding = true;
        }
        if sim.active_blockhead().y <= (fy - 3) as f32 + 0.15 {
            break;
        }
    }
    assert!(saw_riding, "expected ActivityState::RidingElevator");
    assert!(sim.take_sounds().contains(&SoundCue::Elevator));
    assert!(sim.active_blockhead().y <= (fy - 3) as f32 + 0.15);
}

#[test]
fn t1_boat_sailing_and_jetpack_flight_chain() {
    let mut sim = Simulation::new(2201, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    clear_flat_strip(&mut sim, sp.x - 10, sp.x + 18, fy, 10);

    // 1. Wooden Boat sailing (Shark-safe, zero Air drain)
    for x in (sp.x + 6)..=(sp.x + 16) {
        sim.world_mut().edit_tile(x, fy, TileId::Water);
        sim.world_mut().edit_tile(x, fy + 1, TileId::Water);
        sim.world_mut().edit_tile(x, fy + 2, TileId::Water);
    }
    sim.creatures_mut().push(Creature::spawn(
        CreatureId(950),
        CreatureKind::Shark,
        (sp.x + 10) as f32 + 0.5,
        (fy + 1) as f32,
        None,
    ));
    walk_bh_near(&mut sim, sp.x + 5, 60);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::WoodenBoat, 1);
    assert!(matches!(
        sim.try_board_or_exit_vehicle().expect("board boat"),
        VehicleAction::Boarded {
            kind: VehicleKind::WoodenBoat,
            ..
        }
    ));
    assert_eq!(sim.active_blockhead().activity, ActivityState::Boating);
    sim.tap_tile(sp.x + 14, fy, TapMode::Action);
    assert!(step_until(&mut sim, 80, |s| {
        s.world()
            .shortest_dx(s.active_blockhead().x, (sp.x + 14) as f32 + 0.5)
            .abs()
            < 0.25
    }));
    assert_eq!(sim.active_blockhead().stats.oxygen, 100.0);
    assert_eq!(sim.active_blockhead().stats.health, 100.0);
    sim.try_board_or_exit_vehicle().expect("exit boat");

    // 2. Full Oil -> Fuel/Epoxy/CarbonFiber -> Sheet -> JetEngine -> CraftBench Lv4 Jetpack chain
    sim.creatures_mut().clear();
    walk_bh_near(&mut sim, sp.x, 80);
    for _ in 0..4 {
        sim.active_blockhead_mut()
            .inventory
            .add_item(ItemId::Basket, 1);
    }
    let gen_pos = TilePos::new(sp.x - 1, sp.y);
    let solar = TilePos::new(sp.x - 2, sp.y);
    let ref_pos = TilePos::new(sp.x - 3, sp.y);
    let emw_pos = TilePos::new(sp.x - 4, sp.y);
    let press_pos = TilePos::new(sp.x - 5, sp.y);
    let cb_pos = TilePos::new(sp.x - 6, sp.y);
    for y in 0..sp.y {
        sim.world_mut().edit_tile(solar.x, y, TileId::Air);
    }
    grant_and_place(&mut sim, ItemId::SteamGenerator, gen_pos);
    grant_and_place(&mut sim, ItemId::SolarPanel, solar);
    grant_and_place(&mut sim, ItemId::OilRefinery, ref_pos);
    grant_and_place(&mut sim, ItemId::ElectricMetalworkBench, emw_pos);
    grant_and_place(&mut sim, ItemId::Press, press_pos);
    grant_and_place(&mut sim, ItemId::CraftBench, cb_pos);
    walk_bh_near(&mut sim, gen_pos.x, 40);
    sim.active_blockhead_mut().inventory.add_item(ItemId::Coal, 40);
    sim.load_steam_generator(gen_pos, ItemId::Coal, 40)
        .expect("load SteamGenerator");
    sim.set_time_of_day(0.5);
    step_n(&mut sim, 2);

    // Upgrade CraftBench Lv1 -> Lv3
    walk_bh_near(&mut sim, cb_pos.x, 60);
    {
        let inv = &mut sim.active_blockhead_mut().inventory;
        inv.add_item(ItemId::BronzeIngot, 3);
        inv.add_item(ItemId::Linen, 2);
        inv.add_item(ItemId::SteelIngot, 11);
        inv.add_item(ItemId::TitaniumIngot, 17);
        inv.add_item(ItemId::ElectricMotor, 2);
        inv.add_item(ItemId::Coal, 99);
        inv.add_item(ItemId::Coal, 60);
    }
    // Refine Epoxy (24), CarbonFiber (20), Fuel (12) in batches to keep within 24 inventory slots
    for _ in 0..3 {
        sim.active_blockhead_mut().inventory.add_item(ItemId::Oil, 40);
        craft_batch(&mut sim, ref_pos, "ref_epoxy", 8);
    }
    for _ in 0..2 {
        sim.active_blockhead_mut().inventory.add_item(ItemId::Oil, 50);
        craft_batch(&mut sim, ref_pos, "ref_carbon_fiber", 10);
    }
    for _ in 0..2 {
        sim.active_blockhead_mut().inventory.add_item(ItemId::Oil, 60);
        craft_batch(&mut sim, ref_pos, "ref_fuel", 6);
    }
    craft_batch(&mut sim, press_pos, "pr_carbon_fiber_sheet", 10);
    craft_batch(&mut sim, emw_pos, "emw_jet_engine", 2);

    walk_bh_near(&mut sim, cb_pos.x, 60);
    sim.select_active_station(cb_pos).expect("open CB");
    assert_eq!(sim.upgrade_active_station().expect("CB Lv2"), 2);
    assert_eq!(sim.upgrade_active_station().expect("CB Lv3"), 3);
    craft_batch(&mut sim, cb_pos, "cb_carbon_fiber_wing", 2);
    craft_batch(&mut sim, cb_pos, "cb_jetpack_chassis", 1);
    sim.select_active_station(cb_pos).expect("reopen CB");
    assert_eq!(sim.upgrade_active_station().expect("CB Lv4"), 4);
    craft_and_wait(&mut sim, cb_pos, "cb_jetpack", 150);
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::Jetpack), 1);

    // 3. Equip, refuel to 10.0, fly into Space altitude with Space oxygen drain
    let def_before = sim.hud_snapshot().blockheads[0].armor_defense;
    let Some(jp_slot) = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::Jetpack)
    else {
        panic!("missing crafted Jetpack");
    };
    sim.equip_slot(jp_slot).expect("equip Jetpack");
    assert!(
        (sim.hud_snapshot().blockheads[0].armor_defense - (def_before + 0.16)).abs() < 1e-4
    );

    sim.active_blockhead_mut().inventory.add_item(ItemId::Fuel, 10);
    for _ in 0..10 {
        sim.refuel_jetpack().expect("refuel jetpack");
    }
    assert!((sim.active_blockhead().jetpack_fuel - MAX_JETPACK_FUEL).abs() < 1e-4);

    // Clear vertical flight chimney directly above active blockhead
    let fx = sim.active_blockhead().x.floor() as i32;
    for y in 0..sp.y {
        sim.world_mut().edit_tile(fx, y, TileId::Air);
        sim.world_mut().edit_tile(fx - 1, y, TileId::Air);
        sim.world_mut().edit_tile(fx + 1, y, TileId::Air);
    }
    let _ = sim.take_sounds();
    assert!(sim.try_toggle_jetpack_flight().expect("engage flight"));
    assert_eq!(sim.active_blockhead().activity, ActivityState::Flying);
    assert!(sim.take_sounds().contains(&SoundCue::Jetpack));

    let space_y = sim.world().space_altitude_y as f32;
    for _ in 0..200 {
        sim.step(
            DT,
            ManualInput {
                fly_up: true,
                ..ManualInput::default()
            },
        );
        if sim.active_blockhead().y < space_y - 2.0 {
            break;
        }
    }
    assert!(
        sim.active_blockhead().y < space_y,
        "Jetpack must fly into Space altitude, y={}",
        sim.active_blockhead().y
    );
    let oxy_in_space_start = sim.active_blockhead().stats.oxygen;
    step_input_n(
        &mut sim,
        20,
        ManualInput {
            fly_up: true,
            ..ManualInput::default()
        },
    );
    assert!(sim.active_blockhead().jetpack_fuel < MAX_JETPACK_FUEL);
    assert!(
        sim.active_blockhead().stats.oxygen < oxy_in_space_start,
        "Space altitude must drain oxygen even while flying Jetpack"
    );
}

// =============================================================================
// TIER 2: BOUNDARY, NEGATIVE & HOSTILE INPUT CASES (23 TESTS)
// =============================================================================

#[test]
fn t2_save_archive_v2_hostile_corrupt_truncated_nan_and_rle_bomb() {
    let mut sim = Simulation::new(2501, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    clear_flat_strip(&mut sim, sp.x - 4, sp.x + 8, fy, 6);

    // Populate a TradePortal, Flywheel, and WoodenBoat so nested fields exist in JSON
    let tp_pos = TilePos::new(sp.x + 2, sp.y);
    let fw_pos = TilePos::new(sp.x + 3, sp.y);
    grant_and_place(&mut sim, ItemId::TradePortal, tp_pos);
    grant_and_place(&mut sim, ItemId::Flywheel, fw_pos);
    sim.select_active_station(tp_pos).expect("open tp");
    sim.active_blockhead_mut().inventory.add_item(ItemId::GoldCoin, 2);
    sim.trade_buy(ItemId::Coal, 2).expect("seed trade drift");

    sim.world_mut().edit_tile(sp.x + 5, fy, TileId::Water);
    sim.world_mut().edit_tile(sp.x + 6, fy, TileId::Water);
    walk_bh_near(&mut sim, sp.x + 4, 60);
    sim.active_blockhead_mut().inventory.add_item(ItemId::WoodenBoat, 1);
    sim.try_board_or_exit_vehicle().expect("board boat");

    let valid = sim.to_save_json();
    let base: Value = serde_json::from_str(&valid).expect("parse valid save JSON");
    let total_cells = sim.world().width() * sim.world().height();

    // 1. Empty, malformed, truncated
    assert!(matches!(Simulation::from_save_json(""), Err(SaveError::InvalidJson(_))));
    assert!(matches!(
        Simulation::from_save_json("{bad json"),
        Err(SaveError::InvalidJson(_))
    ));
    assert!(matches!(
        Simulation::from_save_json(&valid[..valid.len() / 2]),
        Err(SaveError::InvalidJson(_))
    ));

    // 2. Oversized payload
    let huge = " ".repeat(MAX_SAVE_JSON_BYTES + 1);
    assert!(matches!(
        Simulation::from_save_json(&huge),
        Err(SaveError::TooLarge)
    ));

    // 3. Unsupported versions
    for bad_ver in [0_u32, 1, 999] {
        let mut v = base.clone();
        v["version"] = serde_json::json!(bad_ver);
        assert_eq!(
            expect_save_err(&v.to_string()),
            SaveError::UnsupportedVersion(bad_ver)
        );
    }

    // 4. Dimension / preset spoofing
    let mut bad_dim = base.clone();
    bad_dim["rules"]["world_size"] = serde_json::json!("standard");
    assert!(matches!(
        Simulation::from_save_json(&bad_dim.to_string()),
        Err(SaveError::InvalidDimensions { .. })
    ));

    // 5. RLE decompression bomb, zero-run, odd stream, and bad base64
    let bomb_raw: Vec<u8> = [255_u8, 0_u8].repeat(400);
    assert_eq!(
        rle_decode_bounded(&bomb_raw, total_cells),
        Err(SaveError::InvalidRle)
    );
    assert_eq!(rle_decode_bounded(&[0, 1], 1), Err(SaveError::InvalidRle));
    assert_eq!(rle_decode_bounded(&[1], 1), Err(SaveError::InvalidRle));
    assert_eq!(
        rle_decode_bounded(&[1, 0], total_cells),
        Err(SaveError::InvalidRle)
    );
    assert_eq!(base64_decode("AB=C"), Err(SaveError::InvalidBase64));
    assert_eq!(base64_decode("!!!!"), Err(SaveError::InvalidBase64));

    let mut bomb_json = base.clone();
    bomb_json["tiles_rle_b64"] = serde_json::json!(base64_encode(&bomb_raw));
    assert_eq!(
        expect_save_err(&bomb_json.to_string()),
        SaveError::InvalidRle
    );

    let mut bad_b64 = base.clone();
    bad_b64["tiles_rle_b64"] = serde_json::json!("!!!!");
    assert_eq!(
        expect_save_err(&bad_b64.to_string()),
        SaveError::InvalidBase64
    );

    // 6. Non-finite floats: raw NaN fails JSON parse; 1e40 overflows f32::INFINITY -> NonFiniteFloat
    let raw_nan = valid.replace("\"time_of_day\":", "\"time_of_day\":NaN,\"x_unused\":");
    assert!(matches!(
        Simulation::from_save_json(&raw_nan),
        Err(SaveError::InvalidJson(_))
    ));

    let mut inf_tod = base.clone();
    inf_tod["time_of_day"] = serde_json::json!(1e40_f64);
    assert!(matches!(
        Simulation::from_save_json(&inf_tod.to_string()),
        Err(SaveError::NonFiniteFloat(_))
    ));

    let mut inf_bhx = base.clone();
    inf_bhx["blockheads"][0]["x"] = serde_json::json!(1e40_f64);
    assert!(matches!(
        Simulation::from_save_json(&inf_bhx.to_string()),
        Err(SaveError::NonFiniteFloat(_))
    ));

    let mut inf_tp = base.clone();
    inf_tp["trade_portals"][0]["market"]["price_multipliers"]["coal"] =
        serde_json::json!(1e40_f64);
    assert!(matches!(
        Simulation::from_save_json(&inf_tp.to_string()),
        Err(SaveError::NonFiniteFloat(_))
    ));

    let mut inf_fw = base.clone();
    inf_fw["flywheels"][0]["state"]["charge"] = serde_json::json!(1e40_f64);
    assert!(matches!(
        Simulation::from_save_json(&inf_fw.to_string()),
        Err(SaveError::NonFiniteFloat(_))
    ));

    // 7. Invalid tile tag, backwall tag, fluid invariant, wire_flags bit, duplicate occupant, spoofed equipment
    let mut bad_tile = base.clone();
    let tiles_b64 = bad_tile["tiles_rle_b64"].as_str().unwrap().to_owned();
    let mut tiles_raw =
        rle_decode_bounded(&base64_decode(&tiles_b64).unwrap(), total_cells).unwrap();
    tiles_raw[0] = 250;
    bad_tile["tiles_rle_b64"] = serde_json::json!(base64_encode(&rle_encode(&tiles_raw)));
    assert_eq!(
        expect_save_err(&bad_tile.to_string()),
        SaveError::InvalidTileTag(250)
    );

    let mut bad_bw = base.clone();
    let bw_b64 = bad_bw["backwalls_rle_b64"].as_str().unwrap().to_owned();
    let mut bw_raw = rle_decode_bounded(&base64_decode(&bw_b64).unwrap(), total_cells).unwrap();
    bw_raw[0] = 99;
    bad_bw["backwalls_rle_b64"] = serde_json::json!(base64_encode(&rle_encode(&bw_raw)));
    assert_eq!(
        expect_save_err(&bad_bw.to_string()),
        SaveError::InvalidBackwallTag(99)
    );

    let mut bad_fluid = base.clone();
    let fl_b64 = bad_fluid["fluid_rle_b64"].as_str().unwrap().to_owned();
    let mut fl_raw = rle_decode_bounded(&base64_decode(&fl_b64).unwrap(), total_cells).unwrap();
    // Cell 0 is Space Air; setting fluid_level = 8 violates tile/fluid invariant
    fl_raw[0] = 8;
    bad_fluid["fluid_rle_b64"] = serde_json::json!(base64_encode(&rle_encode(&fl_raw)));
    assert!(matches!(
        Simulation::from_save_json(&bad_fluid.to_string()),
        Err(SaveError::InvalidFluidInvariant(0))
    ));

    let mut bad_wire = base.clone();
    let wf_b64 = bad_wire["wire_flags_rle_b64"].as_str().unwrap().to_owned();
    let mut wf_raw = rle_decode_bounded(&base64_decode(&wf_b64).unwrap(), total_cells).unwrap();
    wf_raw[0] = 0b1000_0000;
    bad_wire["wire_flags_rle_b64"] = serde_json::json!(base64_encode(&rle_encode(&wf_raw)));
    assert_eq!(
        expect_save_err(&bad_wire.to_string()),
        SaveError::OutOfBounds("wire_flags")
    );

    let mut dup_occ = base.clone();
    dup_occ["vehicles"][0]["occupants"] = serde_json::json!([0, 0]);
    assert_eq!(
        expect_save_err(&dup_occ.to_string()),
        SaveError::InvalidRoster
    );

    let mut spoof_equip = base.clone();
    spoof_equip["blockheads"][0]["equipment"]["torso"] = serde_json::json!({
        "item": "stone",
        "qty": 1,
        "durability": null
    });
    assert_eq!(
        expect_save_err(&spoof_equip.to_string()),
        SaveError::OutOfBounds("equipment")
    );
}

#[test]
fn t2_world_wrap_seam_continuity() {
    let mut sim = Simulation::new(42, quarter_rules());
    sim.creatures_mut().clear();
    let w = sim.world().width() as i32;
    let fy = 60;

    // Clear continuous flat corridor across x = w-4 ..= 4
    for dx in -4..=4 {
        let wx = sim.world().wrap_x(dx) as i32;
        sim.world_mut().edit_tile(wx, fy, TileId::Stone);
        for dy in 1..=5 {
            sim.world_mut().edit_tile(wx, fy - dy, TileId::Air);
            sim.world_mut().set_backwall(wx, fy - dy, BackwallId::None);
        }
    }
    // Mining across wrap seam where Euclidean wrap and clamping strictly disagree:
    // 1. Dirt at x = w - 1 mined via tap_tile(-1, ...) (wraps to w - 1, clamps to 0)
    sim.world_mut().edit_tile(w - 1, fy - 1, TileId::Dirt);
    sim.world_mut().flush_dirty_lighting();
    {
        let bh = sim.active_blockhead_mut();
        bh.x = 0.5;
        bh.y = fy as f32;
        bh.vx = 0.0;
        bh.vy = 0.0;
    }
    sim.tap_tile(-1, fy - 1, TapMode::Action);
    assert!(step_until(&mut sim, 80, |s| {
        s.world().tile_at(w - 1, fy - 1) == TileId::Air
    }));
    assert_eq!(sim.counters().blocks_mined, 1);

    // 2. Dirt at x = 0 mined via tap_tile(w, ...) (wraps to 0, clamps to w - 1)
    sim.world_mut().edit_tile(0, fy - 1, TileId::Dirt);
    sim.world_mut().flush_dirty_lighting();
    {
        let bh = sim.active_blockhead_mut();
        bh.x = (w - 1) as f32 + 0.5;
        bh.y = fy as f32;
        bh.vx = 0.0;
        bh.vy = 0.0;
    }
    sim.tap_tile(w, fy - 1, TapMode::Action);
    assert!(step_until(&mut sim, 80, |s| {
        s.world().tile_at(0, fy - 1) == TileId::Air
    }));
    assert_eq!(sim.counters().blocks_mined, 2);

    // Walking east across seam w-1 -> 0 -> 2, then west back across 0 -> w-1
    step_input_n(
        &mut sim,
        20,
        ManualInput {
            dx: 1.0,
            ..ManualInput::default()
        },
    );
    assert!(
        sim.active_blockhead().x < 8.0,
        "walking east across seam must wrap smoothly, got x={}",
        sim.active_blockhead().x
    );
    step_input_n(
        &mut sim,
        35,
        ManualInput {
            dx: -1.0,
            ..ManualInput::default()
        },
    );
    assert!(
        sim.active_blockhead().x > (w - 10) as f32,
        "walking west across seam must wrap smoothly, got x={}",
        sim.active_blockhead().x
    );

    // Pathfinding across seam takes shortest wrapped route (~4 steps, not ~188)
    let path = find_path(
        sim.world(),
        w - 2,
        fy - 1,
        2,
        fy - 1,
        0,
        MoveCapabilities::blockhead_default(),
    )
    .expect("wrapped path across seam");
    assert!(
        path.len() <= 6,
        "wrapped seam path should be ~4 steps, got {}",
        path.len()
    );

    // Lighting across wrap seam
    sim.world_mut().edit_tile(0, fy - 1, TileId::Torch);
    sim.world_mut().flush_dirty_lighting();
    assert_eq!(sim.world().warm_light_at(w - 1, fy - 1), 13);
    let corner_seam = sim.world().corner_light_rgb(0, fy - 1, 1.0);
    let dirty_warm = sim.world().warm_light.clone();
    sim.world_mut().recompute_lighting_full();
    assert_eq!(dirty_warm, sim.world().warm_light);
    assert_eq!(corner_seam, sim.world().corner_light_rgb(0, fy - 1, 1.0));
}

#[test]
fn t2_wrap_seam_rails_wires_and_boats() {
    let mut sim = Simulation::new(2502, quarter_rules());
    sim.creatures_mut().clear();
    let w = sim.world().width() as i32;
    let fy = 62;

    // 1. Wrap-seam concealed CopperWire power
    for dx in -3..=4 {
        let wx = sim.world().wrap_x(dx) as i32;
        sim.world_mut().edit_tile(wx, fy, TileId::Stone);
        for y in 0..fy {
            sim.world_mut().edit_tile(wx, y, TileId::Air);
        }
    }
    sim.world_mut().edit_tile(w - 1, fy - 1, TileId::SolarPanel);
    sim.world_mut().edit_tile(0, fy - 1, TileId::Stone);
    sim.world_mut().set_wire_at(0, fy - 1, true);
    sim.world_mut().edit_tile(1, fy - 1, TileId::ElectricFurnace);
    sim.world_mut().flush_dirty_lighting();
    sim.set_time_of_day(0.5);
    step_n(&mut sim, 2);
    assert!(sim.world().wire_powered_at(1, fy - 1));
    assert!(sim.inspect_power_at(TilePos::new(1, fy - 1)).unwrap().is_powered);

    // 2. Wrap-seam Rails & Handcar dispatch
    let ry = fy - 4;
    for dx in -3..=3 {
        let wx = sim.world().wrap_x(dx) as i32;
        sim.world_mut().edit_tile(wx, ry + 1, TileId::Stone);
        sim.world_mut().edit_tile(wx, ry, TileId::Air);
    }
    sim.world_mut().edit_tile(1, ry, TileId::Stone);
    sim.world_mut().edit_tile(2, ry, TileId::Stone);
    let st_start = TilePos::new(w - 2, ry);
    let st_end = TilePos::new(2, ry - 1);
    sim.world_mut().edit_tile(st_start.x, st_start.y, TileId::TrainStation);
    sim.world_mut().edit_tile(w - 1, ry, TileId::Rail);
    sim.world_mut().edit_tile(0, ry, TileId::Rail);
    sim.world_mut().edit_tile(1, ry - 1, TileId::Rail);
    sim.world_mut().edit_tile(st_end.x, st_end.y, TileId::TrainStation);
    game_blockheads_core::power::sync_rail_orientations_around(sim.world_mut(), 0, ry);
    game_blockheads_core::power::sync_rail_orientations_around(sim.world_mut(), 1, ry - 1);

    {
        let bh = sim.active_blockhead_mut();
        bh.x = st_start.x as f32 + 0.5;
        bh.y = (st_start.y + 1) as f32;
        bh.inventory.add_item(ItemId::Handcar, 1);
    }
    sim.try_board_or_exit_vehicle().expect("board Handcar");
    sim.dispatch_train_to_station(st_end)
        .expect("dispatch across wrap seam");
    assert!(step_until(&mut sim, 60, |s| {
        s.world()
            .shortest_dx(s.active_blockhead().x, st_end.x as f32 + 0.5)
            .abs()
            < 0.25
    }));
    sim.try_board_or_exit_vehicle().expect("exit Handcar");

    // 3. Wrap-seam WoodenBoat tap-to-sail
    let sea_y = sim.world().sea_level_y;
    for dx in -5..=5 {
        let wx = sim.world().wrap_x(dx) as i32;
        sim.world_mut().edit_tile(wx, sea_y - 2, TileId::Air);
        sim.world_mut().edit_tile(wx, sea_y - 1, TileId::Air);
        sim.world_mut().edit_tile(wx, sea_y, TileId::Water);
        sim.world_mut().edit_tile(wx, sea_y + 1, TileId::Water);
    }
    {
        let bh = sim.active_blockhead_mut();
        bh.x = (w - 3) as f32 + 0.5;
        bh.y = (sea_y + 1) as f32;
        bh.inventory.add_item(ItemId::WoodenBoat, 1);
    }
    sim.try_board_or_exit_vehicle().expect("board WoodenBoat");
    sim.tap_tile(3, sea_y, TapMode::Action);
    assert!(step_until(&mut sim, 120, |s| {
        s.active_blockhead().action_queue.is_empty()
            && s.world().shortest_dx(s.active_blockhead().x, 3.5).abs() < 0.2
    }));
}

#[test]
fn t2_custom_rules_locks_ranked_scoring_and_portal_chests() {
    let mut sim = Simulation::new(42, CustomRules::standard());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    clear_flat_strip(&mut sim, sp.x - 4, sp.x + 8, sp.y + 1, 5);
    assert!(!sim.rules().is_custom());
    assert!(sim.hud_snapshot().ranked_eligible);

    // Place 2 PortalChests, deposit Diamond x 4 into shared PortalChest, hold PortalChest item,
    // and queue portal_portal_chest at Lv4 Portal.
    let pc1 = TilePos::new(sp.x + 2, sp.y);
    let pc2 = TilePos::new(sp.x + 3, sp.y);
    grant_and_place(&mut sim, ItemId::PortalChest, pc1);
    grant_and_place(&mut sim, ItemId::PortalChest, pc2);
    sim.select_active_station(pc1).expect("open PortalChest");
    sim.active_blockhead_mut().inventory.add_item(ItemId::Diamond, 4);
    let Some(dia_slot) = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::Diamond)
    else {
        panic!("missing Diamond");
    };
    sim.chest_transfer(dia_slot, true, 4)
        .expect("deposit Diamond into PortalChest");

    // Upgrade Spawn Portal to Lv4 and queue portal_portal_chest
    sim.select_active_station(sp).expect("open Portal");
    assert_eq!(sim.time_crystals(), 50);
    sim.add_time_crystals(90);
    assert_eq!(sim.time_crystals(), 140);
    {
        let inv = &mut sim.active_blockhead_mut().inventory;
        inv.add_item(ItemId::Basket, 1);
        inv.add_item(ItemId::Amethyst, 1);
        inv.add_item(ItemId::Sapphire, 1);
        inv.add_item(ItemId::Emerald, 2);
        inv.add_item(ItemId::GoldChest, 1);
        inv.add_item(ItemId::PortalChest, 1);
    }
    assert_eq!(sim.upgrade_active_station().expect("P2"), 2);
    assert_eq!(sim.upgrade_active_station().expect("P3"), 3);
    assert_eq!(sim.upgrade_active_station().expect("P4"), 4);
    assert_eq!(sim.time_crystals(), 20);
    // Snapshot clean Standard save before queuing disabled_under_custom_rules craft job
    let standard_save_before_craft = sim.to_save_json();

    sim.craft("portal_portal_chest")
        .expect("queue portal_portal_chest in Standard");
    assert_eq!(sim.time_crystals(), 0);
    let standard_save_with_active_pc_craft = sim.to_save_json();
    let _ = sim.take_events();

    // Live Custom Rules activation -> irreversible latch + conversion + craft cancellation + refund
    let mut custom = CustomRules::standard();
    custom.free_trade = true;
    sim.apply_custom_rules(custom);
    sim.apply_custom_rules(CustomRules::standard());

    assert!(sim.rules().is_custom(), "Custom Rules latch must be irreversible");
    assert!(!sim.hud_snapshot().ranked_eligible);
    assert_eq!(sim.hud_snapshot().score_preview, None);
    assert_eq!(sim.preview_score(), 0);
    assert_eq!(
        evaluate_blockheads_run(&sim.run_input()),
        Err(ArcadeError::InvalidRun(
            "custom rules runs are unranked".to_owned()
        ))
    );
    assert_eq!(sim.world().tile_at(pc1.x, pc1.y), TileId::GoldChest);
    assert_eq!(sim.world().tile_at(pc2.x, pc2.y), TileId::GoldChest);
    assert_eq!(sim.world().chests[&pc1].capacity(), GOLD_CHEST_SLOTS);
    assert!(
        sim.world().chests[&pc1]
            .iter()
            .any(|st| st.item == ItemId::Diamond && st.qty == 4),
        "Diamonds from PortalChest must migrate to converted GoldChest"
    );
    assert_eq!(
        sim.active_blockhead().inventory.count(ItemId::PortalChest),
        0
    );
    assert!(
        sim.active_blockhead().inventory.count(ItemId::GoldChest) >= 2,
        "inventory PortalChest and refunded craft GoldChest must both be present"
    );
    assert_eq!(sim.time_crystals(), 20, "canceled portal_portal_chest must refund 20 TC");
    assert!(sim.take_events().contains(&DomainEvent::PortalChestsConverted { count: 2 }));
    assert_eq!(
        sim.craft("portal_portal_chest"),
        Err(CraftError::DisabledByCustomRules)
    );

    // Save-load Custom Rules validation: active disabled_under_custom_rules job is rejected
    let mut patched_with_job: Value =
        serde_json::from_str(&standard_save_with_active_pc_craft).unwrap();
    patched_with_job["rules"]["free_trade"] = serde_json::json!(true);
    assert_eq!(
        expect_save_err(&patched_with_job.to_string()),
        SaveError::OutOfBounds("stations")
    );

    // Save-load Custom Rules conversion: PortalChest tiles, shared contents, and inventory items convert
    let mut patched: Value = serde_json::from_str(&standard_save_before_craft).unwrap();
    patched["rules"]["free_trade"] = serde_json::json!(true);
    let loaded =
        Simulation::from_save_json(&patched.to_string()).expect("load patched custom save");
    assert!(loaded.rules().is_custom());
    assert_eq!(loaded.world().tile_at(pc1.x, pc1.y), TileId::GoldChest);
    assert_eq!(loaded.world().tile_at(pc2.x, pc2.y), TileId::GoldChest);
    assert_eq!(loaded.world().chests[&pc1].capacity(), GOLD_CHEST_SLOTS);
    assert!(
        loaded.world().chests[&pc1]
            .iter()
            .any(|st| st.item == ItemId::Diamond && st.qty == 4)
    );
    assert_eq!(
        loaded.active_blockhead().inventory.count(ItemId::PortalChest),
        0
    );
    assert!(evaluate_blockheads_run(&loaded.run_input()).is_err());
}

#[test]
fn t2_scoring_unified_bounds_and_preview_parity() {
    let max_valid = BlockheadsRunInput {
        days_survived: MAX_DAYS_SURVIVED,
        blocks_mined: MAX_BLOCKS_MINED,
        ores_smelted: MAX_AUX_METRIC,
        items_crafted: MAX_AUX_METRIC,
        deepest_depth: MAX_DEEPEST_DEPTH,
        mobs_defeated: MAX_AUX_METRIC,
        bench_tier: MAX_BENCH_TIER,
        custom_rules_enabled: false,
    };
    let eval = evaluate_blockheads_run(&max_valid).expect("exact max bounds must succeed");
    assert_eq!(eval.stage_reached, MAX_DAYS_SURVIVED);
    assert!(!contains_hangul(&eval.detail));

    let invalid_cases = [
        BlockheadsRunInput { days_survived: 0, ..max_valid },
        BlockheadsRunInput { days_survived: MAX_DAYS_SURVIVED + 1, ..max_valid },
        BlockheadsRunInput { deepest_depth: MAX_DEEPEST_DEPTH + 1, ..max_valid },
        BlockheadsRunInput { bench_tier: MAX_BENCH_TIER + 1, ..max_valid },
        BlockheadsRunInput { blocks_mined: MAX_BLOCKS_MINED + 1, ..max_valid },
        BlockheadsRunInput { ores_smelted: MAX_AUX_METRIC + 1, ..max_valid },
        BlockheadsRunInput { items_crafted: MAX_AUX_METRIC + 1, ..max_valid },
        BlockheadsRunInput { mobs_defeated: MAX_AUX_METRIC + 1, ..max_valid },
        BlockheadsRunInput { custom_rules_enabled: true, ..max_valid },
    ];
    for case in invalid_cases {
        assert!(
            matches!(evaluate_blockheads_run(&case), Err(ArcadeError::InvalidRun(_))),
            "expected InvalidRun for {case:?}"
        );
    }

    let mut sim = Simulation::new(42, CustomRules::standard());
    let expected = evaluate_blockheads_run(&sim.run_input()).unwrap().score;
    assert_eq!(sim.preview_score(), expected);
    assert_eq!(sim.hud_snapshot().score_preview, Some(expected));

    sim.apply_custom_rules(CustomRules::peaceful());
    sim.apply_custom_rules(CustomRules::standard());
    assert!(sim.rules().is_custom());
    assert_eq!(sim.preview_score(), 0);
    assert_eq!(sim.hud_snapshot().score_preview, None);
    assert!(evaluate_blockheads_run(&sim.run_input()).is_err());
}

#[test]
fn t2_ice_freeze_melt_volume_conservation() {
    let mut world = World::generate(55, &quarter_rules());
    let v0 = world.total_fluid_volume();
    assert!(v0 > 0, "expected ocean water volume");

    let mut frozen_rules = quarter_rules();
    frozen_rules.temperature = TemperatureSetting::Frozen;
    let mut hot_rules = quarter_rules();
    hot_rules.temperature = TemperatureSetting::Hot;

    let initial_frozen: u64 = world.frozen_fluid.iter().map(|&f| f as u64).sum();
    let mut peak_frozen = initial_frozen;
    for _ in 0..25 {
        world.step_fluid(0.1, 0.0, &frozen_rules, 256);
        assert_eq!(world.total_fluid_volume(), v0);
        for i in 0..world.tiles.len() {
            assert!(
                !(world.fluid_level[i] > 0 && world.frozen_fluid[i] > 0),
                "liquid and frozen fluid are mutually exclusive at cell {i}"
            );
        }
        let cur_frozen: u64 = world.frozen_fluid.iter().map(|&f| f as u64).sum();
        peak_frozen = peak_frozen.max(cur_frozen);
    }
    assert!(peak_frozen > initial_frozen, "Frozen regime must freeze water");

    for _ in 0..25 {
        world.step_fluid(1.0, 0.0, &hot_rules, 256);
        assert_eq!(world.total_fluid_volume(), v0);
        for i in 0..world.tiles.len() {
            assert!(!(world.fluid_level[i] > 0 && world.frozen_fluid[i] > 0));
        }
    }
    let after_melt_frozen: u64 = world.frozen_fluid.iter().map(|&f| f as u64).sum();
    assert!(after_melt_frozen < peak_frozen, "Hot regime must melt ice");
}

#[test]
fn t2_lighting_wraps_seam_and_glass_skylight() {
    let mut world = World::generate(2027, &quarter_rules());
    let w = world.width() as i32;
    let sp = world.spawn_portal_pos();

    // GlassWindow and BlackGlass shelter + full skylight transmission
    for (gx, glass_tile) in [(sp.x + 8, TileId::GlassWindow), (sp.x + 12, TileId::BlackGlass)] {
        let sy = world.origin_surface_y_at(gx);
        for y in 0..sy {
            world.edit_tile(gx, y, TileId::Air);
            world.set_backwall(gx, y, BackwallId::None);
        }
        world.edit_tile(gx, sy - 3, glass_tile);
        world.flush_dirty_lighting();
        assert_eq!(world.sky_light_at(gx, sy - 2), MAX_LIGHT);
        assert!(world.is_sheltered_at(gx, sy - 2));
        world.set_backwall(gx, sy - 1, BackwallId::WoodWall);
        assert!(world.is_sheltered_at(gx, sy - 1));
    }
    world.flush_dirty_lighting();
    let snap_sky = world.sky_light.clone();
    world.recompute_lighting_full();
    assert_eq!(snap_sky, world.sky_light);

    // Wrap-seam Torch & IceTorch concrete cross-seam propagation + dirty-vs-full parity
    let seam_upper_limit = world
        .origin_surface_y_at(0)
        .min(world.origin_surface_y_at(w - 1));
    let Some(seam_y) = (18..seam_upper_limit).find(|&y| {
        world.tile_at(0, y) == TileId::Air
            && world.tile_at(w - 1, y) == TileId::Air
            && world.warm_light_at(w - 1, y) == 0
            && world.cool_light_at(0, y) == 0
    }) else {
        panic!("expected dark-block-light Air row across wrap seam");
    };
    assert_eq!(world.warm_light_at(w - 1, seam_y), 0);
    assert_eq!(world.cool_light_at(0, seam_y), 0);

    world.edit_tile(0, seam_y, TileId::Torch);
    world.edit_tile(w - 1, seam_y, TileId::IceTorch);
    world.flush_dirty_lighting();
    assert_eq!(
        world.warm_light_at(w - 1, seam_y),
        13,
        "Torch at x=0 must propagate warm light (13) across wrap seam to x=w-1"
    );
    assert_eq!(
        world.cool_light_at(0, seam_y),
        12,
        "IceTorch at x=w-1 must propagate cool light (12) across wrap seam to x=0"
    );
    let add_warm = world.warm_light.clone();
    let add_cool = world.cool_light.clone();
    world.recompute_lighting_full();
    assert_eq!(add_warm, world.warm_light);
    assert_eq!(add_cool, world.cool_light);

    world.edit_tile(0, seam_y, TileId::Air);
    world.edit_tile(w - 1, seam_y, TileId::Air);
    world.flush_dirty_lighting();
    assert_eq!(
        world.warm_light_at(w - 1, seam_y),
        0,
        "cross-seam warm light must clear to 0 after Torch removal"
    );
    assert_eq!(
        world.cool_light_at(0, seam_y),
        0,
        "cross-seam cool light must clear to 0 after IceTorch removal"
    );
    let rem_warm = world.warm_light.clone();
    let rem_cool = world.cool_light.clone();
    world.recompute_lighting_full();
    assert_eq!(rem_warm, world.warm_light);
    assert_eq!(rem_cool, world.cool_light);
}

#[test]
fn t2_space_hypoxia_and_high_altitude_descent() {
    let mut sim = Simulation::new(601, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let space_plat_y = 7;

    // Platform in Space band so BH remains in Space during hypoxia check
    sim.world_mut()
        .edit_tile(sp.x, space_plat_y, TileId::Stone);
    {
        let bh = sim.active_blockhead_mut();
        bh.x = sp.x as f32 + 0.5;
        bh.y = space_plat_y as f32;
        bh.stats.oxygen = 100.0;
        bh.stats.health = 100.0;
    }
    let _ = sim.take_events();
    step_n(&mut sim, 300);

    assert_eq!(sim.active_blockhead().stats.oxygen, 0.0);
    assert!(
        sim.active_blockhead().stats.ambient_temp_c <= -35.0,
        "Space temperature must be <= -35C, got {}",
        sim.active_blockhead().stats.ambient_temp_c
    );
    assert!(
        sim.active_blockhead().stats.health < 100.0,
        "Space hypoxia must reduce health"
    );

    let died = step_until(&mut sim, 400, |s| {
        s.active_blockhead().activity == ActivityState::Dying
    });
    assert!(died, "prolonged Space hypoxia must trigger ActivityState::Dying");
    assert!(sim.take_events().contains(&DomainEvent::BlockheadDying {
        blockhead_id: BlockheadId(0),
    }));

    // High-altitude gravity descent: terminal velocity clamped <= 15.0 and safe solid landing
    let mut fall_sim = Simulation::new(602, quarter_rules());
    fall_sim.creatures_mut().clear();
    let fx = fall_sim.world().spawn_portal_pos().x + 4;
    let ground_y = fall_sim.world().origin_surface_y_at(fx);
    for y in 0..ground_y {
        fall_sim.world_mut().edit_tile(fx, y, TileId::Air);
    }
    fall_sim.world_mut().edit_tile(fx, ground_y, TileId::Stone);
    {
        let bh = fall_sim.active_blockhead_mut();
        bh.x = fx as f32 + 0.5;
        bh.y = 6.0;
        bh.vy = 0.0;
    }
    let mut peak_vy = 0.0_f32;
    for _ in 0..200 {
        fall_sim.step(DT, ManualInput::default());
        let vy = fall_sim.active_blockhead().vy;
        assert!(vy.is_finite());
        assert!(vy <= 15.0 + 1e-3, "vertical speed exceeded terminal velocity 15.0: {vy}");
        peak_vy = peak_vy.max(vy);
        if (fall_sim.active_blockhead().y - ground_y as f32).abs() < 0.05
            && fall_sim.active_blockhead().vy.abs() < 1e-3
        {
            break;
        }
    }
    assert!(peak_vy > 10.0, "high-altitude drop must accelerate under gravity");
    assert!(
        (fall_sim.active_blockhead().y - ground_y as f32).abs() < 0.05,
        "blockhead must land cleanly on solid ground without tunneling"
    );
}

#[test]
fn t2_jetpack_out_of_fuel_gravity_fall_and_unequip_exit() {
    let mut sim = Simulation::new(2504, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fx = sp.x + 2;
    let fy = sp.y + 1;
    clear_flat_strip(&mut sim, fx - 2, fx + 2, fy, 20);
    {
        let bh = sim.active_blockhead_mut();
        bh.x = fx as f32 + 0.5;
        bh.y = fy as f32;
        bh.inventory.add_item(ItemId::Jetpack, 1);
        bh.inventory.add_item(ItemId::Fuel, 1);
    }
    let Some(jp_slot) = sim.active_blockhead().inventory.find_item_slot(ItemId::Jetpack) else {
        panic!("missing Jetpack");
    };
    sim.equip_slot(jp_slot).expect("equip Jetpack");
    sim.refuel_jetpack().expect("load 1 fuel");
    assert!(sim.try_toggle_jetpack_flight().expect("engage flight"));

    // Fly up until fuel empties (1.0 / 0.45 = 2.22s = ~45 ticks)
    for _ in 0..80 {
        sim.step(
            DT,
            ManualInput {
                fly_up: true,
                ..ManualInput::default()
            },
        );
        if sim.active_blockhead().jetpack_fuel <= 1e-5 {
            break;
        }
    }
    assert_eq!(sim.active_blockhead().jetpack_fuel, 0.0);
    assert_ne!(sim.active_blockhead().activity, ActivityState::Flying);
    let y_at_empty = sim.active_blockhead().y;
    assert!(y_at_empty < fy as f32 - 5.0);

    step_input_n(
        &mut sim,
        12,
        ManualInput {
            fly_up: true,
            ..ManualInput::default()
        },
    );
    assert!(
        sim.active_blockhead().y > y_at_empty + 0.5,
        "gravity must pull Blockhead downward after fuel exhaustion"
    );
    assert_eq!(
        sim.try_toggle_jetpack_flight(),
        Err(TransportError::OutOfFuel)
    );

    // Unequipping Jetpack mid-flight immediately exits Flying on the same call
    sim.active_blockhead_mut().inventory.add_item(ItemId::Fuel, 2);
    sim.refuel_jetpack().expect("refuel");
    assert!(sim.try_toggle_jetpack_flight().expect("re-engage flight"));
    assert_eq!(sim.active_blockhead().activity, ActivityState::Flying);
    sim.unequip_slot(EquipSlot::Torso).expect("unequip Jetpack");
    assert_ne!(
        sim.active_blockhead().activity,
        ActivityState::Flying,
        "unequipping Jetpack must immediately exit Flying"
    );
}

#[test]
fn t2_unpowered_electric_bench_stall_and_unpowered_elevator_ladder_fallback() {
    let mut sim = Simulation::new(2505, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    clear_flat_strip(&mut sim, sp.x - 4, sp.x + 12, fy, 10);

    // 1. Unpowered ElectricFurnace rejects craft, then pauses at midnight and resumes at noon
    let ef_pos = TilePos::new(sp.x + 2, sp.y);
    let solar_pos = TilePos::new(sp.x + 3, sp.y);
    for y in 0..sp.y {
        sim.world_mut().edit_tile(solar_pos.x, y, TileId::Air);
    }
    grant_and_place(&mut sim, ItemId::ElectricFurnace, ef_pos);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::TitaniumOre, 2);
    sim.select_active_station(ef_pos).expect("open EF");
    assert_eq!(
        sim.craft("efn_titanium_ingot"),
        Err(CraftError::InsufficientPower)
    );

    grant_and_place(&mut sim, ItemId::SolarPanel, solar_pos);
    sim.set_time_of_day(0.5);
    step_n(&mut sim, 2);
    sim.select_active_station(ef_pos).expect("reopen EF");
    sim.craft("efn_titanium_ingot").expect("queue titanium");
    step_n(&mut sim, 6);
    let rem_mid = sim
        .station_snapshot()
        .unwrap()
        .active_job
        .unwrap()
        .remaining_secs;

    // Night blackout pauses craft without losing progress
    sim.set_time_of_day(0.0);
    step_n(&mut sim, 20);
    let paused_job = sim.station_snapshot().unwrap().active_job.unwrap();
    assert!(paused_job.paused_no_power);
    assert!((paused_job.remaining_secs - rem_mid).abs() < 1e-4);

    // Noon resumes and finishes
    sim.set_time_of_day(0.5);
    assert!(step_until(&mut sim, 80, |s| {
        s.active_blockhead().inventory.count(ItemId::TitaniumIngot) == 1
    }));

    // 2. Crossing-wire isolation & unpowered ElevatorShaft Ladder fallback
    let ex = sp.x + 7;
    walk_bh_near(&mut sim, ex - 1, 60);
    grant_and_place(&mut sim, ItemId::ElevatorShaft, TilePos::new(ex, fy - 1));
    grant_and_place(&mut sim, ItemId::ElevatorShaft, TilePos::new(ex, fy - 2));
    grant_and_place(&mut sim, ItemId::ElevatorShaft, TilePos::new(ex, fy - 3));
    grant_and_place(&mut sim, ItemId::ElevatorMotor, TilePos::new(ex, fy - 4));
    // Powered horizontal wire crosses the shaft at fy - 2, NOT connected to ElevatorMotor
    for y in 0..(fy - 2) {
        sim.world_mut().edit_tile(ex + 2, y, TileId::Air);
    }
    sim.world_mut().edit_tile(ex + 2, fy - 2, TileId::SolarPanel);
    sim.world_mut().set_wire_at(ex + 1, fy - 2, true);
    sim.world_mut().set_wire_at(ex, fy - 2, true);
    sim.world_mut().set_wire_at(ex - 1, fy - 2, true);
    sim.world_mut().edit_tile(ex - 1, fy - 3, TileId::Stone);
    sim.world_mut().flush_dirty_lighting();
    step_n(&mut sim, 2);

    assert!(sim.world().wire_powered_at(ex, fy - 2));
    assert!(
        !sim.world().elevator_powered_at(ex, fy - 2),
        "crossing wire must NOT power unpowered ElevatorShaft"
    );

    let path = find_path(
        sim.world(),
        ex,
        fy - 1,
        ex,
        fy - 3,
        0,
        MoveCapabilities::blockhead_default(),
    )
    .expect("unpowered shaft climbable as ladder");
    assert!(!path.is_empty());
    assert!(
        path.iter().all(|step| step.mode == TraversalMode::Ladder),
        "unpowered elevator shaft must fall back to TraversalMode::Ladder"
    );
}

#[test]
fn t2_starter_portal_irremovable() {
    let mut sim = Simulation::new(42, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let h = sim.world().height() as i32;

    assert!(sim.world().is_spawn_portal_pos(sp));
    assert!(!sim.world().is_mineable_at(sp));
    assert!(!sim.world().is_mineable_at(TilePos::new(sp.x, h - 1)));

    // Secondary portal placed directly above starter portal in the SAME x column is mineable
    let sec = TilePos::new(sp.x, sp.y - 4);
    sim.world_mut().edit_tile(sec.x, sec.y, TileId::Portal);
    assert!(!sim.world().is_spawn_portal_pos(sec));
    assert!(sim.world().is_mineable_at(sec));

    // Attempt direct Mine action on starter Spawn Portal
    sim.active_blockhead_mut()
        .action_queue
        .push_back(QueuedAction::Mine { pos: sp });
    step_n(&mut sim, 60);
    assert_eq!(sim.world().tile_at(sp.x, sp.y), TileId::Portal);
    assert!(sim.active_blockhead().action_queue.is_empty());
}

#[test]
fn t2_nan_and_nonfinite_input_resilience() {
    let mut sim = Simulation::new(42, quarter_rules());
    let cam_before = (sim.camera_x, sim.camera_y);
    let tick_before = sim.tick_accum();

    for bad_dt in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0, 0.0] {
        sim.step(bad_dt, ManualInput::default());
    }
    assert_eq!(sim.tick_accum(), tick_before);

    sim.pan_camera(f32::NAN, 1.0);
    sim.pan_camera(1.0, f32::INFINITY);
    assert_eq!((sim.camera_x, sim.camera_y), cam_before);

    sim.pan_camera(f32::MAX, f32::MAX);
    sim.set_time_of_day(f32::NAN);
    sim.set_time_of_day(f32::INFINITY);
    sim.step(
        DT,
        ManualInput {
            dx: f32::NAN,
            dy: f32::NEG_INFINITY,
            jump: false,
            fly_up: false,
        },
    );

    let bh = sim.active_blockhead();
    assert!(sim.camera_x.is_finite() && sim.camera_y.is_finite());
    assert!(sim.time_of_day().is_finite());
    assert!(bh.x.is_finite() && bh.y.is_finite() && bh.vx.is_finite() && bh.vy.is_finite());

    let saved = sim.to_save_json();
    let _ = Simulation::from_save_json(&saved)
        .expect("save must remain valid after non-finite input attempts");
}

#[test]
fn t2_warp_cap_5_and_queue_cap_12() {
    let mut sim = Simulation::new(101, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();

    assert_eq!(
        sim.warp_blockhead("   ".to_owned(), 1),
        Err(WarpError::InvalidName)
    );
    assert_eq!(sim.time_crystals(), 50);
    assert_eq!(sim.blockheads()[0].inventory.count(ItemId::Apple), 5);
    assert_eq!(sim.warp_blockhead("Two".to_owned(), 2), Ok(1));
    assert_eq!(sim.blockheads().len(), 2);
    assert_eq!(sim.time_crystals(), 0);
    assert_eq!(sim.blockheads()[0].inventory.count(ItemId::Apple), 0);
    assert_eq!(sim.blockheads()[1].inventory.count(ItemId::Apple), 1);
    assert_eq!(
        sim.warp_blockhead("Three".to_owned(), 3),
        Err(WarpError::InsufficientTimeCrystals {
            required: 100,
            have: 0,
        })
    );
    sim.add_time_crystals(500);
    assert_eq!(
        sim.warp_blockhead("Three".to_owned(), 3),
        Err(WarpError::InsufficientFruit {
            required: 5,
            have: 1,
        })
    );
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::Apple, 15);
    for i in 3..=5 {
        sim.warp_blockhead(format!("BH{i}"), i)
            .expect("warp up to 5");
    }
    assert_eq!(sim.blockheads().len(), MAX_BLOCKHEADS);
    assert_eq!(sim.time_crystals(), 50);
    assert_eq!(
        sim.warp_blockhead("Six".to_owned(), 6),
        Err(WarpError::RosterFull)
    );

    // Queue cap 12
    let _ = sim.take_events();
    for _ in 0..=MAX_ACTION_QUEUE {
        sim.tap_tile(sp.x + 2, sp.y + 1, TapMode::Action);
    }
    assert_eq!(sim.active_blockhead().action_queue.len(), MAX_ACTION_QUEUE);
    assert!(sim.take_events().contains(&DomainEvent::ActionQueueFull {
        blockhead_id: BlockheadId(0),
    }));
}

#[test]
fn t2_sleep_6x_requires_all_living_bhs() {
    let mut sim = Simulation::new(103, quarter_rules());
    sim.creatures_mut().clear();
    sim.add_time_crystals(50);
    sim.active_blockhead_mut().inventory.add_item(ItemId::Apple, 5);
    sim.warp_blockhead("Two".to_owned(), 2).expect("warp BH2");

    for bh in sim.blockheads_mut() {
        bh.stats.energy = 20.0;
    }
    assert!((sim.time_scale() - 1.0).abs() < 1e-4);

    // Partial sleep (1 of 2) -> 1.0x
    sim.select_blockhead(0);
    sim.sleep_active();
    assert!((sim.time_scale() - 1.0).abs() < 1e-4);

    // All living sleeping (2 of 2) -> 6.0x
    sim.select_blockhead(1);
    sim.sleep_active();
    assert!((sim.time_scale() - 6.0).abs() < 1e-4);

    // Dying counts as living and blocks 6.0x (verified via live sim.time_scale() & stepped clock)
    {
        let bh1 = &mut sim.blockheads_mut()[1];
        bh1.activity = ActivityState::Dying;
        bh1.stats.health = 0.0;
        bh1.stats.death_bar = 100.0;
    }
    sim.blockheads_mut()[0].stats.energy = 20.0;
    assert!((compute_world_time_scale(sim.blockheads(), sim.rules()) - 1.0).abs() < 1e-4);
    assert!((sim.time_scale() - 1.0).abs() < 1e-4);
    let tod_dying = sim.time_of_day();
    step_n(&mut sim, 10);
    let delta_dying = (sim.time_of_day() - tod_dying).rem_euclid(1.0);
    assert!(
        (delta_dying - (10.0 * DT * 1.0) / DAY_DURATION_SECS).abs() < 1e-4,
        "Dying BH must hold clock advancement to 1.0x, got delta={delta_dying}"
    );

    // Regenerating does NOT block 6.0x (verified via live sim.time_scale() & stepped clock)
    {
        let bh1 = &mut sim.blockheads_mut()[1];
        bh1.activity = ActivityState::Regenerating;
        bh1.regen_timer = REGEN_DURATION_SECS;
    }
    sim.blockheads_mut()[0].stats.energy = 20.0;
    assert!((compute_world_time_scale(sim.blockheads(), sim.rules()) - 6.0).abs() < 1e-4);
    assert!((sim.time_scale() - 6.0).abs() < 1e-4);
    let tod_regen = sim.time_of_day();
    step_n(&mut sim, 10);
    let delta_regen = (sim.time_of_day() - tod_regen).rem_euclid(1.0);
    assert!(
        (delta_regen - (10.0 * DT * 6.0) / DAY_DURATION_SECS).abs() < 1e-4,
        "Regenerating BH must allow 6.0x clock advancement, got delta={delta_regen}"
    );

    // Zero living -> 1.0x
    {
        let bh0 = &mut sim.blockheads_mut()[0];
        bh0.activity = ActivityState::Regenerating;
        bh0.regen_timer = REGEN_DURATION_SECS;
    }
    assert!((compute_world_time_scale(sim.blockheads(), sim.rules()) - 1.0).abs() < 1e-4);
    assert!((sim.time_scale() - 1.0).abs() < 1e-4);
    let tod_none = sim.time_of_day();
    step_n(&mut sim, 10);
    let delta_none = (sim.time_of_day() - tod_none).rem_euclid(1.0);
    assert!(
        (delta_none - (10.0 * DT * 1.0) / DAY_DURATION_SECS).abs() < 1e-4,
        "zero living BHs must hold clock advancement to 1.0x, got delta={delta_none}"
    );
}

#[test]
fn t2_death_bar_and_portal_regen_no_global_gameover() {
    let mut sim = Simulation::new(104, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    clear_flat_strip(&mut sim, sp.x - 10, sp.x + 12, sp.y + 1, 5);

    sim.add_time_crystals(50);
    sim.active_blockhead_mut().inventory.add_item(ItemId::Apple, 5);
    let bh2_idx = sim.warp_blockhead("Survivor".to_owned(), 2).expect("warp BH2");

    // 1. Revive path with Apple
    sim.select_blockhead(0);
    let mut dummy_events = Vec::new();
    let mut dummy_sounds = Vec::new();
    let rules = *sim.rules();
    sim.blockheads_mut()[0].apply_damage(
        200.0,
        DamageSource::Creature(CreatureKind::Scorpion),
        &rules,
        &mut dummy_events,
        &mut dummy_sounds,
    );
    assert_eq!(sim.blockheads()[0].activity, ActivityState::Dying);
    step_n(&mut sim, 20);
    assert!(sim.blockheads()[0].stats.death_bar < 100.0);

    sim.active_blockhead_mut().inventory.add_item(ItemId::Apple, 1);
    let Some(apple_slot) = sim.active_blockhead().inventory.find_item_slot(ItemId::Apple) else {
        panic!("missing Apple");
    };
    let _ = sim.take_events();
    sim.select_slot(apple_slot);
    assert_eq!(sim.blockheads()[0].activity, ActivityState::Idle);
    assert!(sim.blockheads()[0].stats.health > 0.0);
    assert!((sim.blockheads()[0].stats.death_bar - 100.0).abs() < 1e-3);
    assert!(sim.take_events().contains(&DomainEvent::BlockheadRevived {
        blockhead_id: BlockheadId(0),
    }));

    // 2. Full death -> loot drop -> Regenerating -> Portal respawn while BH2 walks normally
    {
        let bh0 = &mut sim.blockheads_mut()[0];
        bh0.x = (sp.x + 9) as f32 + 0.5;
        bh0.y = (sp.y + 1) as f32;
        bh0.inventory.add_item(ItemId::GoldIngot, 3);
        bh0.apply_damage(
            200.0,
            DamageSource::Creature(CreatureKind::CaveTroll),
            &rules,
            &mut dummy_events,
            &mut dummy_sounds,
        );
    }
    sim.select_blockhead(bh2_idx);
    let bh2_start_x = sim.blockheads()[bh2_idx].x;
    sim.tap_tile(sp.x - 6, sp.y, TapMode::Action);
    let _ = sim.take_events();

    let death_ticks = (DEATH_BAR_DURATION_SECS / DT).ceil() as usize + 20;
    step_n(&mut sim, death_ticks);
    assert_eq!(sim.blockheads()[0].activity, ActivityState::Regenerating);
    assert!(
        sim.blockheads()[bh2_idx].x < bh2_start_x - 3.0,
        "BH2 must continue operating while BH0 dies and regenerates"
    );
    assert!(
        sim.dropped_loot().iter().any(|drop| {
            drop.stacks
                .iter()
                .any(|st| st.item == ItemId::GoldIngot && st.qty == 3)
        }),
        "dying BH0 must drop inventory loot at death location"
    );
    assert!(sim.take_events().contains(&DomainEvent::BlockheadRegenerating {
        blockhead_id: BlockheadId(0),
    }));

    let regen_ticks = (REGEN_DURATION_SECS / DT).ceil() as usize + 20;
    step_n(&mut sim, regen_ticks);
    assert_eq!(sim.blockheads()[0].activity, ActivityState::Idle);
    assert_eq!(sim.blockheads()[0].stats.health, 100.0);
    assert!((sim.blockheads()[0].x - (sp.x as f32 + 0.5)).abs() < 1.0);
    assert!(sim.take_events().contains(&DomainEvent::BlockheadRegenerated {
        blockhead_id: BlockheadId(0),
    }));
}

#[test]
fn t2_pathfind_wrap_seam_and_unreachable_graceful() {
    let mut sim = Simulation::new(27, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;

    // Seal active BH inside a 1x2 stone box and tap outside -> TargetUnreachable
    let bx = sp.x + 2;
    for dx in -1..=1 {
        for dy in -2..=1 {
            let tile = if dx == 0 && (dy == 0 || dy == -1) {
                TileId::Air
            } else {
                TileId::Stone
            };
            sim.world_mut().edit_tile(bx + dx, sp.y + dy, tile);
        }
    }
    {
        let bh = sim.active_blockhead_mut();
        bh.x = bx as f32 + 0.5;
        bh.y = fy as f32;
    }
    let _ = sim.take_events();
    sim.tap_tile(bx + 8, sp.y, TapMode::Action);
    step_n(&mut sim, 10);
    assert!(sim.take_events().contains(&DomainEvent::TargetUnreachable {
        blockhead_id: BlockheadId(0),
    }));

    // Sealed vault goal is never entered by find_path
    let vault_x = sp.x + 12;
    for dx in -1..=1 {
        for dy in -2..=1 {
            let tile = if dx == 0 && (dy == 0 || dy == -1) {
                TileId::Air
            } else {
                TileId::Stone
            };
            sim.world_mut().edit_tile(vault_x + dx, sp.y + dy, tile);
        }
    }
    if let Some(path) = find_path(
        sim.world(),
        sp.x,
        sp.y,
        vault_x,
        sp.y,
        0,
        MoveCapabilities::blockhead_default(),
    ) {
        assert!(
            !path.iter().any(|s| s.x == vault_x && s.y == sp.y),
            "find_path must never enter a sealed stone vault"
        );
    }

    // Wrap-seam find_path across w - 2 -> 2 takes shortest seam crossing (w - 1 -> 0)
    let w = sim.world().width() as i32;
    let h = sim.world().height() as i32;
    let seam_fy = 60;
    for dx in -4..=4 {
        let wx = sim.world().wrap_x(dx) as i32;
        sim.world_mut().edit_tile(wx, seam_fy, TileId::Stone);
        for dy in 1..=3 {
            sim.world_mut().edit_tile(wx, seam_fy - dy, TileId::Air);
        }
    }
    let seam_path = find_path(
        sim.world(),
        w - 2,
        seam_fy - 1,
        2,
        seam_fy - 1,
        0,
        MoveCapabilities::blockhead_default(),
    )
    .expect("wrap-seam path must exist across cleared seam corridor");
    assert!(
        seam_path.len() <= 6,
        "wrap-seam path w-2 -> 2 must take shortest route (<=6 steps), got {}",
        seam_path.len()
    );
    assert!(
        seam_path
            .windows(2)
            .any(|pair| pair[0].x == w - 1 && pair[1].x == 0),
        "wrap-seam path must cross directly from x=w-1 to x=0"
    );

    // Extreme i32::MIN / i32::MAX overflow safety with postcondition assertions
    if let Some(steps) = find_path(
        sim.world(),
        i32::MIN,
        i32::MIN,
        i32::MAX,
        i32::MAX,
        0,
        MoveCapabilities::blockhead_default(),
    ) {
        assert!(
            steps.iter().all(|s| s.x >= 0 && s.x < w && s.y >= 0 && s.y < h),
            "extreme find_path steps must stay within world bounds"
        );
    }
    assert!(
        !within_reach(sim.world(), i32::MIN, i32::MIN, i32::MAX, i32::MAX, 2),
        "i32::MIN and i32::MAX must not report within reach 2"
    );
    let extreme_dx = sim.world().shortest_dx_i32(i32::MIN, i32::MAX);
    assert!(
        extreme_dx.abs() <= w / 2,
        "shortest_dx_i32 must stay bounded within half-world width, got {extreme_dx}"
    );
    let extreme_temp = sim
        .world()
        .ambient_temperature_c(i32::MAX, i32::MIN, 1.0, 0.0, sim.rules());
    assert!(
        extreme_temp.is_finite(),
        "ambient_temperature_c must remain finite on extreme coordinates, got {extreme_temp}"
    );
    sim.world_mut().reveal_circle(i32::MAX, i32::MIN, 4);
}

#[test]
fn t2_cave_troll_door_and_1high_barrier() {
    let mut sim = Simulation::new(12, quarter_rules());
    sim.creatures_mut().clear();
    let w = sim.world().width() as i32;
    let ty = 85;
    let tx = (w / 2).min(60);

    // Build dark underground stone tunnel at y = ty (2-high air: ty and ty-1)
    for x in (tx - 10)..=(tx + 10) {
        sim.world_mut().edit_tile(x, ty + 1, TileId::Stone);
        sim.world_mut().edit_tile(x, ty, TileId::Air);
        sim.world_mut().edit_tile(x, ty - 1, TileId::Air);
        sim.world_mut().edit_tile(x, ty - 2, TileId::Stone);
        sim.world_mut().edit_tile(x, ty - 3, TileId::Stone);
        sim.world_mut().set_backwall(x, ty, BackwallId::CaveStone);
        sim.world_mut().set_backwall(x, ty - 1, BackwallId::CaveStone);
    }
    sim.world_mut().recompute_lighting_full();

    // Case A: WoodDoor barrier (even when marked open)
    sim.world_mut().edit_tile(tx, ty, TileId::WoodDoor);
    sim.world_mut().edit_tile(tx, ty - 1, TileId::WoodDoor);
    sim.toggle_door_at(TilePos::new(tx, ty));
    assert!(
        find_path(
            sim.world(),
            tx - 2,
            ty,
            tx + 1,
            ty,
            0,
            MoveCapabilities::cave_troll(),
        )
        .is_none_or(|p| !p.iter().any(|s| s.x >= tx)),
        "Cave Troll pathfinder must not cross WoodDoor"
    );

    {
        let bh = sim.active_blockhead_mut();
        bh.x = (tx + 1) as f32 + 0.5;
        bh.y = (ty + 1) as f32;
        bh.stats.health = 100.0;
    }
    sim.creatures_mut().push(Creature::spawn(
        CreatureId(700),
        CreatureKind::CaveTroll,
        (tx - 2) as f32 + 0.5,
        (ty + 1) as f32,
        Some(TilePos::new(tx - 2, ty)),
    ));
    step_n(&mut sim, 60);
    assert!(sim.creatures()[0].x < tx as f32);
    assert_eq!(sim.active_blockhead().stats.health, 100.0);

    // Case B: 1-high gap barrier
    sim.world_mut().edit_tile(tx, ty, TileId::Air);
    sim.world_mut().edit_tile(tx, ty - 1, TileId::Stone);
    sim.creatures_mut()[0].x = (tx - 1) as f32 + 0.5;
    assert!(
        find_path(
            sim.world(),
            tx - 1,
            ty,
            tx + 1,
            ty,
            0,
            MoveCapabilities::cave_troll(),
        )
        .is_none_or(|p| !p.iter().any(|s| s.x >= tx)),
        "Cave Troll (height 2) must not fit through 1-high gap"
    );
    step_n(&mut sim, 60);
    assert!(sim.creatures()[0].x < tx as f32);
    assert_eq!(sim.active_blockhead().stats.health, 100.0);

    // Case C: Bright Torch light (>= 11) actively drives Cave Troll westward out of the bright zone
    sim.world_mut().edit_tile(tx, ty - 1, TileId::Air);
    sim.world_mut().edit_tile(tx + 1, ty, TileId::Torch);
    sim.world_mut().flush_dirty_lighting();
    assert!(sim.world().block_light_at(tx + 1, ty) >= 11);
    {
        let troll = &mut sim.creatures_mut()[0];
        troll.x = (tx - 1) as f32 + 0.5;
        troll.vx = 0.0;
        troll.facing = -1.0;
        troll.wander_timer = 2.5;
        troll.active_path.clear();
    }
    let start_troll_x = sim.creatures()[0].x;
    assert!(sim.world().block_light_at(start_troll_x.floor() as i32, ty) >= 11);
    step_n(&mut sim, 1);
    let flee_vx = sim.creatures()[0].vx;
    assert!(
        flee_vx < -2.0,
        "Cave Troll must accelerate immediately westward on bright light: vx={flee_vx}"
    );
    step_n(&mut sim, 19);
    let end_troll_x = sim.creatures()[0].x;
    assert!(
        end_troll_x < start_troll_x - 2.0,
        "Cave Troll must actively flee westward out of bright Torch zone: start={start_troll_x}, end={end_troll_x}"
    );
    assert!(
        sim.world().block_light_at(end_troll_x.floor() as i32, ty) < 11,
        "Cave Troll must retreat until block_light < 11"
    );
    assert_eq!(sim.active_blockhead().stats.health, 100.0);
}

#[test]
fn t2_tool_breakage_mid_mining_fallback() {
    let mut sim = Simulation::new(2506, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    clear_flat_strip(&mut sim, sp.x - 4, sp.x + 8, sp.y + 1, 5);

    let ore_pos = TilePos::new(sp.x + 3, sp.y);
    sim.world_mut()
        .edit_tile(ore_pos.x, ore_pos.y, TileId::DiamondOre);
    let fragile = ItemStack {
        item: ItemId::StonePickaxe,
        qty: 1,
        durability: Some(1),
    };
    assert_eq!(sim.active_blockhead_mut().inventory.add_stack(fragile), None);
    let Some(pick_slot) = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::StonePickaxe)
    else {
        panic!("missing fragile StonePickaxe");
    };
    sim.select_slot(pick_slot);
    let _ = sim.take_events();
    let _ = sim.take_sounds();
    sim.tap_tile(ore_pos.x, ore_pos.y, TapMode::Action);

    let mut broke_mid_mine = false;
    for _ in 0..240 {
        sim.step(DT, ManualInput::default());
        let events = sim.take_events();
        let sounds = sim.take_sounds();
        if events.contains(&DomainEvent::ToolBroken {
            blockhead_id: BlockheadId(0),
            item: ItemId::StonePickaxe,
        }) {
            assert!(sounds.contains(&SoundCue::ToolBreak));
            assert_eq!(
                sim.active_blockhead()
                    .inventory
                    .count(ItemId::StonePickaxe),
                0
            );
            assert!(
                sim.active_blockhead().work_progress > 0.05,
                "work_progress must be preserved across mid-mining tool breakage"
            );
            broke_mid_mine = true;
        }
        if sim.world().tile_at(ore_pos.x, ore_pos.y) == TileId::Air {
            break;
        }
    }
    assert!(broke_mid_mine, "expected ToolBroken event mid-mining");
    assert_eq!(sim.world().tile_at(ore_pos.x, ore_pos.y), TileId::Air);
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::Diamond), 1);
}

#[test]
fn t2_boat_on_land_reject() {
    let mut sim = Simulation::new(2507, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    clear_flat_strip(&mut sim, sp.x - 4, sp.x + 6, sp.y + 1, 5);

    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::WoodenBoat, 1);
    assert_eq!(
        sim.try_board_or_exit_vehicle(),
        Err(TransportError::WaterRequiredForBoat)
    );
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::WoodenBoat), 1);
    assert!(sim.transport().vehicles.is_empty());
    assert_ne!(sim.active_blockhead().activity, ActivityState::Boating);

    let Some(boat_slot) = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::WoodenBoat)
    else {
        panic!("missing WoodenBoat");
    };
    assert!(sim.select_slot_for_place(boat_slot));
    sim.tap_tile(sp.x + 2, sp.y, TapMode::Place);
    step_n(&mut sim, 10);
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::WoodenBoat), 1);
    assert!(sim.transport().vehicles.is_empty());
}

#[test]
fn t2_craft_fuel_bucket_return_and_missing_inputs() {
    let mut sim = Simulation::new(2508, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    clear_flat_strip(&mut sim, sp.x - 6, sp.x + 10, sp.y + 1, 6);
    for _ in 0..2 {
        sim.active_blockhead_mut().inventory.add_item(ItemId::Basket, 1);
    }

    let wb_pos = TilePos::new(sp.x + 2, sp.y);
    let cb_pos = TilePos::new(sp.x + 3, sp.y);
    let cf_pos = TilePos::new(sp.x + 4, sp.y);
    let est_pos = TilePos::new(sp.x + 5, sp.y);
    let sol_pos = TilePos::new(sp.x + 6, sp.y);
    for y in 0..sp.y {
        sim.world_mut().edit_tile(sol_pos.x, y, TileId::Air);
    }
    grant_and_place(&mut sim, ItemId::Workbench, wb_pos);
    grant_and_place(&mut sim, ItemId::CraftBench, cb_pos);
    grant_and_place(&mut sim, ItemId::Campfire, cf_pos);
    grant_and_place(&mut sim, ItemId::ElectricStove, est_pos);
    grant_and_place(&mut sim, ItemId::SolarPanel, sol_pos);
    sim.set_time_of_day(0.5);
    step_n(&mut sim, 2);

    // WrongStation, StationLevelTooLow, MissingIngredient, StationQueueFull on 10th job
    sim.select_active_station(wb_pos).expect("open WB");
    assert!(matches!(
        sim.craft("cb_basket"),
        Err(CraftError::WrongStation {
            required: StationKind::CraftBench,
            active: Some(StationKind::Workbench),
        })
    ));
    assert!(matches!(
        sim.craft("wb_kiln"),
        Err(CraftError::StationLevelTooLow {
            required: 2,
            current: 1,
        })
    ));
    let wood_have = sim.active_blockhead().inventory.count(ItemId::Wood);
    if wood_have > 0 {
        sim.active_blockhead_mut()
            .inventory
            .consume_item(ItemId::Wood, wood_have);
    }
    assert!(matches!(
        sim.craft("wb_woodwork_bench"),
        Err(CraftError::MissingIngredient {
            item: ItemId::Wood,
            required: 4,
            have: 0,
        })
    ));

    // Queue cap: 1 active + 8 queued = 9, 10th returns StationQueueFull
    sim.active_blockhead_mut().inventory.add_item(ItemId::Wood, 40);
    for _ in 0..=(MAX_STATION_QUEUE) {
        sim.craft("wb_woodwork_bench").expect("queue up to 9 jobs");
    }
    assert_eq!(
        sim.craft("wb_woodwork_bench"),
        Err(CraftError::StationQueueFull)
    );

    // InsufficientFuel on Campfire
    let rem_wood = sim.active_blockhead().inventory.count(ItemId::Wood);
    if rem_wood > 0 {
        sim.active_blockhead_mut()
            .inventory
            .consume_item(ItemId::Wood, rem_wood);
    }
    sim.active_blockhead_mut().inventory.add_item(ItemId::RawMeat, 1);
    sim.select_active_station(cf_pos).expect("open Campfire");
    assert!(matches!(
        sim.craft("cf_cooked_meat"),
        Err(CraftError::InsufficientFuel { .. })
    ));

    // Empty bucket return across all 4 bucket recipes: cb_clay_mix, cb_dye, cf_brew_coffee, est_espresso
    sim.active_blockhead_mut().inventory.add_item(ItemId::Coal, 2);
    sim.stoke_active_station(ItemId::Coal, 2).expect("stoke cf");
    {
        let inv = &mut sim.active_blockhead_mut().inventory;
        inv.add_item(ItemId::Dirt, 2);
        inv.add_item(ItemId::Flax, 2);
        inv.add_item(ItemId::ClayCup, 2);
        inv.add_item(ItemId::RoastedCoffee, 3);
        inv.add_item(ItemId::WaterBucket, 1);
    }

    craft_and_wait(&mut sim, cb_pos, "cb_clay_mix", 60);
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::EmptyBucket), 1);
    sim.active_blockhead_mut().inventory.consume_item(ItemId::EmptyBucket, 1);
    sim.active_blockhead_mut().inventory.add_item(ItemId::WaterBucket, 1);

    craft_and_wait(&mut sim, cb_pos, "cb_dye", 60);
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::EmptyBucket), 1);
    sim.active_blockhead_mut().inventory.consume_item(ItemId::EmptyBucket, 1);
    sim.active_blockhead_mut().inventory.add_item(ItemId::WaterBucket, 1);

    craft_and_wait(&mut sim, cf_pos, "cf_brew_coffee", 60);
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::EmptyBucket), 1);
    sim.active_blockhead_mut().inventory.consume_item(ItemId::EmptyBucket, 1);
    sim.active_blockhead_mut().inventory.add_item(ItemId::WaterBucket, 1);

    walk_bh_near(&mut sim, est_pos.x, 40);
    craft_and_wait(&mut sim, est_pos, "est_espresso", 60);
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::Espresso), 1);
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::EmptyBucket), 1);
}

#[test]
fn t2_trade_price_drift_floor_and_free_trade_rule() {
    let mut market = TradePortalMarket::default();
    market.apply_buy_drift(ItemId::Coal, 200);
    assert!(
        (market.multiplier_for(ItemId::Coal) - MAX_PRICE_MULT).abs() < 1e-4,
        "buy drift must clamp at MAX_PRICE_MULT"
    );
    market.mean_revert_day();
    let expected_after_high = MAX_PRICE_MULT + (1.0 - MAX_PRICE_MULT) * 0.10;
    assert!((market.multiplier_for(ItemId::Coal) - expected_after_high).abs() < 1e-4);

    market.apply_sell_drift(ItemId::Wood, 200);
    assert!(
        (market.multiplier_for(ItemId::Wood) - MIN_PRICE_MULT).abs() < 1e-4,
        "sell drift must clamp at MIN_PRICE_MULT"
    );
    market.mean_revert_day();
    let expected_after_low = MIN_PRICE_MULT + (1.0 - MIN_PRICE_MULT) * 0.10;
    assert!((market.multiplier_for(ItemId::Wood) - expected_after_low).abs() < 1e-4);

    // Zero-arbitrage sanity check across TRADE_CATALOG + single-step RECIPES even at 0.40x floor
    let catalog_map: BTreeMap<ItemId, u64> = TRADE_CATALOG
        .iter()
        .map(|e| (e.item, e.base_buy_copper))
        .collect();
    for entry in TRADE_CATALOG {
        assert!(
            entry.base_buy_copper >= 1,
            "catalog base_buy_copper must be >= 1 for {:?}",
            entry.item
        );
        let floor_buy =
            ((entry.base_buy_copper as f64 * MIN_PRICE_MULT as f64).round() as u64).max(1);
        let ceil_buy =
            ((entry.base_buy_copper as f64 * MAX_PRICE_MULT as f64).round() as u64).max(1);
        assert!(
            sell_price_for_buy(entry.base_buy_copper) < entry.base_buy_copper
                || entry.base_buy_copper == 1
        );
        assert!(sell_price_for_buy(floor_buy) <= floor_buy);
        assert!(sell_price_for_buy(ceil_buy) <= ceil_buy);
    }
    for recipe in RECIPES {
        if recipe.is_sluice || recipe.tc_cost > 0 {
            continue;
        }
        let Some(&out_base) = catalog_map.get(&recipe.output) else {
            continue;
        };
        if !recipe.inputs.iter().all(|i| catalog_map.contains_key(&i.item)) {
            continue;
        }
        let min_input_cost: u64 = recipe
            .inputs
            .iter()
            .map(|i| {
                let b = find_catalog_entry(i.item).unwrap().base_buy_copper;
                let floor = ((b as f64 * MIN_PRICE_MULT as f64).round() as u64).max(1);
                floor * i.qty as u64
            })
            .sum();
        let sell_output = sell_price_for_buy(out_base) * recipe.output_qty as u64;
        assert!(
            sell_output <= min_input_cost,
            "arbitrage detected on recipe {}: sell_output={} > min_input_cost={}",
            recipe.id,
            sell_output,
            min_input_cost
        );
    }

    // Negative TradeError boundaries before enabling Free Trade
    let mut sim = Simulation::new(2509, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    clear_flat_strip(&mut sim, sp.x - 2, sp.x + 4, sp.y + 1, 5);
    assert_eq!(
        sim.trade_buy(ItemId::Stone, 1),
        Err(TradeError::NoActiveTradePortal)
    );
    assert_eq!(
        sim.trade_sell(ItemId::Stone, 1),
        Err(TradeError::NoActiveTradePortal)
    );

    let tp = TilePos::new(sp.x + 2, sp.y);
    grant_and_place(&mut sim, ItemId::TradePortal, tp);
    sim.select_active_station(tp).expect("open tp");
    assert_eq!(sim.trade_buy(ItemId::Stone, 0), Err(TradeError::ZeroQuantity));
    assert_eq!(
        sim.trade_sell(ItemId::Stone, 0),
        Err(TradeError::ZeroQuantity)
    );
    assert_eq!(
        sim.trade_buy(ItemId::Workbench, 1),
        Err(TradeError::ItemNotTradable(ItemId::Workbench))
    );
    assert_eq!(
        sim.trade_sell(ItemId::Workbench, 1),
        Err(TradeError::ItemNotTradable(ItemId::Workbench))
    );
    assert!(matches!(
        sim.trade_buy(ItemId::Stone, 1),
        Err(TradeError::InsufficientFunds {
            required_copper,
            have_copper: 0,
        }) if required_copper > 0
    ));
    assert_eq!(
        sim.trade_sell(ItemId::Coal, 2),
        Err(TradeError::InsufficientItems {
            item: ItemId::Coal,
            required: 2,
            have: 0,
        })
    );

    // Free trade rule
    let mut free_rules = *sim.rules();
    free_rules.free_trade = true;
    sim.apply_custom_rules(free_rules);
    assert_eq!(sim.trade_buy(ItemId::Stone, 5).expect("free trade buy"), 0);
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::Stone), 5);
}

#[test]
fn t2_chest_capacity_basket_nesting_and_shelter_light() {
    let mut sim = Simulation::new(2510, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    clear_flat_strip(&mut sim, sp.x - 4, sp.x + 8, fy, 6);

    // Basket nesting cap: 4 baskets => 24 slots, 5th basket does NOT exceed 24
    for _ in 0..5 {
        sim.active_blockhead_mut().inventory.add_item(ItemId::Basket, 1);
    }
    assert_eq!(sim.active_blockhead().inventory.effective_baskets(), 4);
    assert_eq!(sim.active_blockhead().inventory.capacity(), MAX_INVENTORY_SLOTS);

    // WoodChest (16 slots) -> ChestFull on 17th unique tool stack
    let wc_pos = TilePos::new(sp.x + 2, sp.y);
    grant_and_place(&mut sim, ItemId::WoodChest, wc_pos);
    sim.select_active_station(wc_pos).expect("open WoodChest");
    for _ in 0..CHEST_SLOTS {
        sim.active_blockhead_mut()
            .inventory
            .add_item(ItemId::StonePickaxe, 1);
        let Some(slot) = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::StonePickaxe)
        else {
            panic!("missing StonePickaxe");
        };
        sim.chest_transfer(slot, true, 1).expect("fill WoodChest");
    }
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::StonePickaxe, 1);
    let Some(extra_slot) = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::StonePickaxe)
    else {
        panic!("missing extra pickaxe");
    };
    assert_eq!(
        sim.chest_transfer(extra_slot, true, 1),
        Err(StorageError::ChestFull)
    );

    // Fill BH inventory to 24 slots and attempt withdraw -> InventoryFull
    while sim
        .active_blockhead_mut()
        .inventory
        .add_item(ItemId::CopperPickaxe, 1)
        == 0
    {}
    assert_eq!(
        sim.chest_transfer(0, false, 1),
        Err(StorageError::InventoryFull)
    );

    // GoldChest has 24 slots
    let gc_pos = TilePos::new(sp.x + 3, sp.y);
    sim.world_mut().edit_tile(gc_pos.x, gc_pos.y, TileId::GoldChest);
    sim.select_active_station(gc_pos).expect("open GoldChest");
    assert_eq!(
        sim.chest_snapshot().expect("gc snap").capacity,
        GOLD_CHEST_SLOTS
    );

    // Shelter + skylight invariant
    let sx = sp.x + 6;
    assert!(!sim.world().is_sheltered_at(sx, fy - 1));
    sim.world_mut().edit_tile(sx, fy - 3, TileId::GlassWindow);
    sim.world_mut().flush_dirty_lighting();
    assert!(sim.world().is_sheltered_at(sx, fy - 1));
    assert_eq!(sim.world().sky_light_at(sx, fy - 1), MAX_LIGHT);
}

#[test]
fn t2_bedrock_magma_bounds() {
    let rules = quarter_rules();
    let fresh_world = World::generate(2511, &rules);
    let w = fresh_world.width() as i32;
    let h = fresh_world.height() as i32;
    let sp = fresh_world.spawn_portal_pos();

    // 1. Vertical out-of-bounds tile queries
    for x in [0, sp.x, w - 1] {
        assert_eq!(fresh_world.tile_at(x, -1), TileId::Air);
        assert_eq!(fresh_world.tile_at(x, -64), TileId::Air);
        assert_eq!(fresh_world.tile_at(x, h), TileId::Bedrock);
        assert_eq!(fresh_world.tile_at(x, h + 64), TileId::Bedrock);
    }

    // 2. Magma deep-strata bounds & Bedrock bottom-2-row inviolability
    let mut magma_count = 0_usize;
    for y in 0..h {
        for x in 0..w {
            let tile = fresh_world.tile_at(x, y);
            if y >= h - 2 {
                assert_eq!(
                    tile,
                    TileId::Bedrock,
                    "bottom two rows must stay solid Bedrock at ({x},{y})"
                );
            }
            if tile == TileId::Magma {
                assert!(
                    (h - 10..h - 2).contains(&y),
                    "generated Magma at ({x},{y}) must lie in (h-10)..(h-2)"
                );
                magma_count += 1;
            }
        }
    }
    assert!(magma_count > 0, "expected generated Magma in deep strata");
    assert_eq!(TileId::Magma.light_emission(), 11);
    let Some(magma_heat) = TileId::Magma.heat_source() else {
        panic!("TileId::Magma must expose a geothermal heat_source");
    };
    assert!((magma_heat.delta_temp_c - 32.0).abs() < 1e-4);

    // 3. Active Bedrock mining rejection via Simulation (tap_tile and QueuedAction::Mine)
    let mut sim = Simulation::new(2511, rules);
    sim.creatures_mut().clear();
    let bx = sp.x;
    let bedrock_pos = TilePos::new(bx, h - 2);
    assert_eq!(sim.world().tile_at(bx, h - 2), TileId::Bedrock);
    assert!(!sim.world().is_mineable_at(bedrock_pos));
    for dy in 3..=5 {
        sim.world_mut().edit_tile(bx, h - dy, TileId::Air);
    }
    sim.world_mut().flush_dirty_lighting();
    {
        let bh = sim.active_blockhead_mut();
        bh.x = bx as f32 + 0.5;
        bh.y = (h - 2) as f32;
        bh.vx = 0.0;
        bh.vy = 0.0;
    }
    sim.tap_tile(bedrock_pos.x, bedrock_pos.y, TapMode::Action);
    step_n(&mut sim, 40);
    assert_eq!(sim.world().tile_at(bx, h - 2), TileId::Bedrock);
    assert_eq!(sim.counters().blocks_mined, 0);

    sim.active_blockhead_mut()
        .action_queue
        .push_back(QueuedAction::Mine { pos: bedrock_pos });
    step_n(&mut sim, 40);
    assert_eq!(sim.world().tile_at(bx, h - 2), TileId::Bedrock);
    assert_eq!(sim.counters().blocks_mined, 0);

    // 4. Magma geothermal heating vs equal-depth Stone without Magma
    let probe_x = sp.x;
    let probe_y = h - 5;
    for dy in -7..=2 {
        let y = probe_y + dy;
        if y < h - 2 {
            for dx in -7..=7 {
                sim.world_mut().edit_tile(probe_x + dx, y, TileId::Stone);
            }
        }
    }
    let temp_stone = sim
        .world()
        .ambient_temperature_c(probe_x, probe_y, 0.5, 0.0, sim.rules());
    sim.world_mut()
        .edit_tile(probe_x + 1, probe_y, TileId::Magma);
    let temp_magma = sim
        .world()
        .ambient_temperature_c(probe_x, probe_y, 0.5, 0.0, sim.rules());
    assert!(
        temp_magma > temp_stone + 20.0,
        "adjacent Magma must heat deep strata significantly: stone={temp_stone}, magma={temp_magma}"
    );
}

// =============================================================================
// TIER 3: PAIRWISE CROSS-FEATURE INTERACTIONS (5 TESTS)
// =============================================================================

#[test]
fn t3_multi_bh_concurrent_craft_mine_sleep_time_scale() {
    let mut sim = Simulation::new(301, CustomRules::standard());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();

    // 1. Craft Workbench & WoodworkBench via real gameplay
    craft_and_wait(&mut sim, sp, "portal_workbench", 40);
    let wb_pos = TilePos::new(sp.x + 2, sp.y);
    place_item_at(&mut sim, ItemId::Workbench, wb_pos);

    // Fell real AppleTree at (sp.x + 7, sp.y)
    sim.tap_tile(sp.x + 7, sp.y, TapMode::Action);
    assert!(step_until(&mut sim, 150, |s| {
        s.world().tile_at(sp.x + 7, sp.y) != TileId::WoodTrunk
            && s.active_blockhead().action_queue.is_empty()
    }));

    walk_bh_near(&mut sim, wb_pos.x, 80);
    craft_and_wait(&mut sim, wb_pos, "wb_woodwork_bench", 60);
    let ww_pos = TilePos::new(sp.x + 3, sp.y);
    place_item_at(&mut sim, ItemId::WoodworkBench, ww_pos);

    // Ensure enough Wood for planks + sticks to craft ww_wooden_boat (8 Plank + 2 Stick)
    if sim.active_blockhead().inventory.count(ItemId::Wood) < 6 {
        sim.active_blockhead_mut().inventory.add_item(ItemId::Wood, 6);
    }
    craft_batch(&mut sim, ww_pos, "ww_plank", 2);
    craft_batch(&mut sim, ww_pos, "ww_stick", 1);

    // 2. Warp BH1 ("Miner") and BH2 ("Sleeper")
    assert_eq!(sim.time_crystals(), 50);
    sim.add_time_crystals(100);
    assert_eq!(sim.time_crystals(), 150);
    let cur_fruit = sim.active_blockhead().inventory.count_fruit();
    if cur_fruit < 10 {
        sim.active_blockhead_mut()
            .inventory
            .add_item(ItemId::Apple, 10 - cur_fruit);
    }
    let bh1_idx = sim.warp_blockhead("Miner".to_owned(), 101).expect("warp BH1");
    let bh2_idx = sim.warp_blockhead("Sleeper".to_owned(), 202).expect("warp BH2");
    assert_eq!(sim.blockheads().len(), 3);
    assert_eq!(sim.time_crystals(), 0);

    // 3. Drain energy genuinely on all 3 BHs by mining disjoint 1-deep surface tiles
    // Mine enough blocks so all 3 BHs stay asleep across Step 4 + 5 ticks of 6x sleep without hitting 99.5.
    let mine_ranges = [
        (0_usize, (sp.x - 10)..=(sp.x - 2)),
        (bh1_idx, (sp.x + 5)..=(sp.x + 13)),
        (bh2_idx, (sp.x - 22)..=(sp.x - 11)),
    ];
    for (idx, cols) in mine_ranges {
        sim.select_blockhead(idx);
        for tx in cols {
            let ty = sim.world().origin_surface_y_at(tx);
            sim.tap_tile(tx, ty, TapMode::Action);
        }
    }
    assert!(step_until(&mut sim, 480, |s| {
        s.blockheads().iter().all(|bh| bh.action_queue.is_empty())
    }));
    for bh in sim.blockheads() {
        assert!(
            bh.stats.energy < 92.0,
            "mined blocks must drain energy well below auto-wake threshold, got {}",
            bh.stats.energy
        );
    }

    // 4. Concurrent Craft (BH0) + Mine (BH1) + Sleep (BH2)
    sim.select_blockhead(0);
    walk_bh_near(&mut sim, ww_pos.x, 140);
    sim.select_active_station(ww_pos).expect("open WW");
    let craft_out = sim.craft("ww_wooden_boat").expect("queue wooden boat");
    assert!(matches!(craft_out.status, CraftStatus::Queued { .. }));

    sim.select_blockhead(bh1_idx);
    sim.tap_tile(sp.x + 5, sp.y + 2, TapMode::Action);
    sim.tap_tile(sp.x + 6, sp.y + 2, TapMode::Action);
    sim.tap_tile(sp.x + 7, sp.y + 2, TapMode::Action);

    sim.select_blockhead(bh2_idx);
    sim.sleep_active();
    assert!(sim.blockheads()[bh2_idx].activity.is_sleeping());
    assert!((sim.time_scale() - 1.0).abs() < 1e-4);

    let energy2_before = sim.blockheads()[bh2_idx].stats.energy;
    let mined_before = sim.counters().blocks_mined;
    let rem_before = sim.world().stations[&ww_pos]
        .active_job
        .as_ref()
        .unwrap()
        .remaining_secs;

    step_n(&mut sim, 15);
    assert!((sim.time_scale() - 1.0).abs() < 1e-4);
    let rem_after = sim.world().stations[&ww_pos]
        .active_job
        .as_ref()
        .unwrap()
        .remaining_secs;
    assert!(rem_after < rem_before - 0.5);
    assert!(
        sim.counters().blocks_mined > mined_before || sim.blockheads()[bh1_idx].work_progress > 0.0
    );
    assert!(sim.blockheads()[bh2_idx].stats.energy > energy2_before + 1.0);

    // 5. Switch to 6.0x ONLY when ALL living BHs sleep, finishing background craft at 6x speed
    sim.select_blockhead(bh1_idx);
    sim.sleep_active();
    assert!(
        (sim.time_scale() - 1.0).abs() < 1e-4,
        "2 of 3 BHs sleeping must remain 1.0x"
    );

    sim.select_blockhead(0);
    sim.sleep_active();
    assert!(
        (sim.time_scale() - 6.0).abs() < 1e-4,
        "all 3 living BHs sleeping must activate 6.0x time scale"
    );

    let tod_before = sim.time_of_day();
    step_n(&mut sim, 5);
    let tod_delta = (sim.time_of_day() - tod_before + 1.0) % 1.0;
    let expected_delta = (5.0 * DT * 6.0) / DAY_DURATION_SECS;
    assert!(
        (tod_delta - expected_delta).abs() < 0.002,
        "expected 6x clock advance {expected_delta}, got {tod_delta}"
    );
    // Wake BH0 and collect completed output (in case 8 base slots were full from mined tiles)
    sim.select_blockhead(0);
    let dirt_have = sim.active_blockhead().inventory.count(ItemId::Dirt);
    if dirt_have > 0 {
        sim.active_blockhead_mut()
            .inventory
            .consume_item(ItemId::Dirt, dirt_have);
    }
    sim.select_active_station(ww_pos).expect("reopen WW to collect output");
    assert_eq!(
        sim.blockheads()[0].inventory.count(ItemId::WoodenBoat),
        1,
        "background craft must complete during 6x sleep"
    );
}

#[test]
fn t3_polar_greenhouse_window_backwall_door_heater_compost_crop() {
    let mut sim = Simulation::new(302, CustomRules::standard());
    sim.creatures_mut().clear();

    // Walk BH0 west from Spawn (x=48) to North Pole Polar biome (x=10)
    let gx = 10;
    walk_bh_near(&mut sim, gx, 400);
    assert_eq!(sim.world().biome_at(gx), Biome::Polar);

    // Provision building materials & Basket so greenhouse construction uses pure TapMode::Place
    {
        let inv = &mut sim.active_blockhead_mut().inventory;
        inv.add_item(ItemId::Basket, 1);
        inv.add_item(ItemId::Basket, 1);
        inv.add_item(ItemId::GlassWindow, 8);
        inv.add_item(ItemId::WoodBackwall, 10);
        inv.add_item(ItemId::WoodDoor, 2);
        inv.add_item(ItemId::Campfire, 1);
        inv.add_item(ItemId::Compost, 2);
        inv.add_item(ItemId::Dirt, 4);
        inv.add_item(ItemId::Stone, 12);
        inv.add_item(ItemId::CoffeeCherry, 3);
    }

    let sy = sim.world().origin_surface_y_at(gx);
    // Clear flat Polar pad at gx-10..=gx+5 (outdoor yard on door side at gx-8, outside Campfire radius 7)
    clear_flat_strip(&mut sim, gx - 10, gx + 5, sy, 8);
    for x in (gx - 10)..=(gx + 5) {
        for y in 0..(sy - 3) {
            sim.world_mut().edit_tile(x, y, TileId::Air);
        }
    }
    sim.world_mut().flush_dirty_lighting();

    // Floor: Dirt at gx, Compost at gx+1, Stone at gx+2, outdoor Dirt at gx-8 (distance 10 from Campfire)
    sim.world_mut().edit_tile(gx, sy, TileId::Air);
    sim.world_mut().edit_tile(gx + 1, sy, TileId::Air);
    sim.world_mut().edit_tile(gx - 8, sy, TileId::Air);
    walk_bh_near(&mut sim, gx - 2, 80);
    place_item_at(&mut sim, ItemId::Dirt, TilePos::new(gx, sy));
    place_item_at(&mut sim, ItemId::Compost, TilePos::new(gx + 1, sy));
    walk_bh_near(&mut sim, gx - 7, 120);
    place_item_at(&mut sim, ItemId::Dirt, TilePos::new(gx - 8, sy));

    // Build interior backwalls, WoodDoor entrance, Stone right wall, GlassWindow roof, Campfire heater
    walk_bh_near(&mut sim, gx, 120);
    for x in gx..=(gx + 2) {
        place_item_at(&mut sim, ItemId::WoodBackwall, TilePos::new(x, sy - 1));
        place_item_at(&mut sim, ItemId::WoodBackwall, TilePos::new(x, sy - 2));
    }
    walk_bh_near(&mut sim, gx + 2, 60);
    place_item_at(&mut sim, ItemId::Stone, TilePos::new(gx + 3, sy - 1));
    place_item_at(&mut sim, ItemId::Stone, TilePos::new(gx + 3, sy - 2));
    walk_bh_near(&mut sim, gx - 2, 80);
    place_item_at(&mut sim, ItemId::WoodDoor, TilePos::new(gx - 1, sy - 1));
    place_item_at(&mut sim, ItemId::WoodDoor, TilePos::new(gx - 1, sy - 2));
    for x in (gx - 1)..=(gx + 3) {
        walk_bh_near(&mut sim, x, 60);
        place_item_at(&mut sim, ItemId::GlassWindow, TilePos::new(x, sy - 3));
    }
    walk_bh_near(&mut sim, gx + 1, 60);
    place_item_at(&mut sim, ItemId::Campfire, TilePos::new(gx + 2, sy - 1));
    step_n(&mut sim, 2);

    // Verify greenhouse physics invariants before planting
    let indoor_dirt = TilePos::new(gx, sy - 1);
    let indoor_compost = TilePos::new(gx + 1, sy - 1);
    let outdoor_dirt = TilePos::new(gx - 8, sy - 1);
    assert!(sim.world().is_sheltered_at(indoor_compost.x, indoor_compost.y));
    assert!(sim.world().sky_light_at(indoor_compost.x, indoor_compost.y) >= 11);

    let day_b = sim.day_brightness();
    let tilt = World::season_axial_tilt(sim.counters().days_survived, sim.time_of_day());
    let temp_in = sim
        .world()
        .ambient_temperature_c(indoor_compost.x, indoor_compost.y, day_b, tilt, sim.rules());
    let temp_out = sim
        .world()
        .ambient_temperature_c(outdoor_dirt.x, outdoor_dirt.y, day_b, tilt, sim.rules());
    assert!(
        temp_in > temp_out + 18.0 && temp_in >= 14.0 && temp_out < 8.0,
        "Polar greenhouse must heat above Coffee cutoff while outside stays frozen: in={temp_in}, out={temp_out}"
    );

    // Test WoodDoor traversal & manual toggle (step 2 tiles outside door so it auto-closes)
    let door_pos = TilePos::new(gx - 1, sy - 1);
    walk_bh_near(&mut sim, gx - 3, 100);
    step_n(&mut sim, 25);
    assert!(
        !sim.world().door_states.get(&door_pos).is_some_and(|d| d.open),
        "WoodDoor must auto-close after stepping outside"
    );
    let _ = sim.take_sounds();
    sim.tap_tile(gx + 1, sy - 1, TapMode::Action);
    assert!(step_until(&mut sim, 80, |s| {
        s.active_blockhead().action_queue.is_empty()
    }));
    assert!(sim.take_sounds().contains(&SoundCue::DoorOpen));
    let _ = sim.take_events();
    assert!(sim.toggle_door_at(door_pos));
    assert!(sim
        .take_events()
        .iter()
        .any(|ev| matches!(ev, DomainEvent::DoorToggled { pos, .. } if *pos == door_pos)));

    // Plant CoffeeCherry in all 3 plots via select_slot_for_place
    walk_bh_near(&mut sim, gx, 60);
    place_item_at(&mut sim, ItemId::CoffeeCherry, indoor_dirt);
    place_item_at(&mut sim, ItemId::CoffeeCherry, indoor_compost);
    walk_bh_near(&mut sim, gx - 7, 140);
    place_item_at(&mut sim, ItemId::CoffeeCherry, outdoor_dirt);

    assert!(sim.world().plants.contains_key(&indoor_dirt));
    assert!(sim.world().plants.contains_key(&indoor_compost));
    assert!(sim.world().plants.contains_key(&outdoor_dirt));

    // Step daytime growth (300 ticks = 15s)
    step_n(&mut sim, 300);
    let progress = |pos: TilePos| {
        let st = sim.world().plants[&pos];
        st.stage as f32 + st.growth
    };
    assert_eq!(
        progress(outdoor_dirt),
        0.0,
        "outdoor Polar Coffee must stay frozen at 0 growth"
    );
    assert!(
        progress(indoor_dirt) > 0.08,
        "heated sunlit Polar greenhouse must grow Coffee on Dirt"
    );
    assert!(
        progress(indoor_compost) > progress(indoor_dirt) * 2.0,
        "Compost must accelerate greenhouse growth >2x vs Dirt"
    );
}

#[test]
fn t3_power_to_transport_chain_solar_steam_flywheel_elevator_titanium_jetpack() {
    let mut sim = Simulation::new(303, CustomRules::standard());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    // Clear sky and surface AppleTrees on Spawn clearing (preserving Spawn Portal)
    for x in (sp.x - 4)..=(sp.x + 12) {
        for y in 0..=sp.y {
            if x == sp.x && y == sp.y {
                continue;
            }
            sim.world_mut().edit_tile(x, y, TileId::Air);
        }
    }
    sim.world_mut().flush_dirty_lighting();

    for _ in 0..4 {
        sim.active_blockhead_mut()
            .inventory
            .add_item(ItemId::Basket, 1);
    }

    // Place & wire power grid + concealed electric elevator via pure TapMode::Place
    let solar_pos = TilePos::new(sp.x + 2, sp.y);
    let gen_pos = TilePos::new(sp.x + 3, sp.y);
    let fw_pos = TilePos::new(sp.x + 4, sp.y);
    let wire_stone_pos = TilePos::new(sp.x + 5, sp.y);
    let ef_pos = TilePos::new(sp.x + 6, sp.y);
    let emw_pos = TilePos::new(sp.x + 7, sp.y);
    let ref_pos = TilePos::new(sp.x + 8, sp.y);
    let ex = sp.x + 9;
    let press_pos = TilePos::new(sp.x - 2, sp.y);
    let cb_pos = TilePos::new(sp.x - 3, sp.y);

    grant_and_place(&mut sim, ItemId::SolarPanel, solar_pos);
    grant_and_place(&mut sim, ItemId::SteamGenerator, gen_pos);
    grant_and_place(&mut sim, ItemId::Flywheel, fw_pos);
    walk_bh_near(&mut sim, wire_stone_pos.x - 1, 60);
    grant_and_place(&mut sim, ItemId::Stone, wire_stone_pos);
    grant_and_place(&mut sim, ItemId::CopperWire, wire_stone_pos);
    walk_bh_near(&mut sim, ef_pos.x, 60);
    grant_and_place(&mut sim, ItemId::ElectricFurnace, ef_pos);
    grant_and_place(&mut sim, ItemId::ElectricMetalworkBench, emw_pos);
    grant_and_place(&mut sim, ItemId::OilRefinery, ref_pos);

    // 2-story concealed Electric Elevator at column ex (Motor at sp.y - 3 is within ground Place reach)
    walk_bh_near(&mut sim, ex - 1, 60);
    grant_and_place(&mut sim, ItemId::Stone, TilePos::new(ex, sp.y - 2));
    grant_and_place(&mut sim, ItemId::Stone, TilePos::new(ex + 1, sp.y - 2));
    for dy in 0..=2 {
        grant_and_place(&mut sim, ItemId::ElevatorShaft, TilePos::new(ex, sp.y - dy));
    }
    grant_and_place(&mut sim, ItemId::ElevatorMotor, TilePos::new(ex, sp.y - 3));
    for dy in 0..=3 {
        grant_and_place(&mut sim, ItemId::CopperWire, TilePos::new(ex - 1, sp.y - dy));
    }

    walk_bh_near(&mut sim, press_pos.x + 1, 80);
    grant_and_place(&mut sim, ItemId::Press, press_pos);
    grant_and_place(&mut sim, ItemId::CraftBench, cb_pos);

    // Load SteamGenerator and verify Solar + Steam + Flywheel charging + zero-waste idle
    walk_bh_near(&mut sim, gen_pos.x, 80);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::Coal, 20);
    sim.load_steam_generator(gen_pos, ItemId::Coal, 20)
        .expect("load SteamGenerator");
    assert!(step_until(&mut sim, 150, |s| {
        s.inspect_power_at(fw_pos)
            .is_some_and(|sum| sum.is_powered && (sum.flywheel_charge - FLYWHEEL_CAPACITY).abs() < 1e-2)
    }));
    step_n(&mut sim, 2);

    assert!(sim.world().has_wire_at(wire_stone_pos.x, wire_stone_pos.y));
    assert_eq!(
        sim.world().tile_at(wire_stone_pos.x, wire_stone_pos.y),
        TileId::Stone
    );
    assert!(sim.world().wire_powered_at(ef_pos.x, ef_pos.y));
    assert!(sim.world().elevator_powered_at(ex, sp.y - 2));
    assert!(sim.world().is_concealed_elevator_shaft_at(ex, sp.y - 2));

    let gen_idle = sim.power_grid().steam_generators[&gen_pos].clone();
    assert!(!gen_idle.is_running);
    step_n(&mut sim, 20);
    assert_eq!(sim.power_grid().steam_generators[&gen_pos].coal, gen_idle.coal);

    // Ride powered concealed Electric Elevator to 2nd floor and back down
    walk_bh_near(&mut sim, ex, 80);
    sim.tap_tile(ex + 1, sp.y - 3, TapMode::Action);
    let mut saw_elevator = false;
    for _ in 0..80 {
        sim.step(DT, ManualInput::default());
        if sim.active_blockhead().activity == ActivityState::RidingElevator {
            saw_elevator = true;
        }
        if sim.active_blockhead().y <= (sp.y - 2) as f32 + 0.15 {
            break;
        }
    }
    assert!(saw_elevator, "expected RidingElevator through concealed shaft");
    assert!(sim.active_blockhead().y <= (sp.y - 2) as f32 + 0.15);
    // Tap open ground-floor Air beside the elevator shaft to ride back down
    sim.tap_tile(ex + 1, sp.y, TapMode::Action);
    assert!(step_until(&mut sim, 100, |s| {
        (s.active_blockhead().y - fy as f32).abs() < 0.2
    }));

    // Smelt Titanium on powered ElectricFurnace + refine Oil -> CraftBench Lv4 -> Jetpack
    {
        let inv = &mut sim.active_blockhead_mut().inventory;
        inv.add_item(ItemId::TitaniumOre, 34);
        inv.add_item(ItemId::BronzeIngot, 3);
        inv.add_item(ItemId::Linen, 2);
        inv.add_item(ItemId::SteelIngot, 11);
        inv.add_item(ItemId::ElectricMotor, 2);
        inv.add_item(ItemId::Coal, 99);
        inv.add_item(ItemId::Coal, 60);
    }
    let smelted_before = sim.counters().ores_smelted;
    craft_batch(&mut sim, ef_pos, "efn_titanium_ingot", 17);
    assert!(sim.counters().ores_smelted >= smelted_before + 17);

    for _ in 0..3 {
        sim.active_blockhead_mut().inventory.add_item(ItemId::Oil, 40);
        craft_batch(&mut sim, ref_pos, "ref_epoxy", 8);
    }
    for _ in 0..2 {
        sim.active_blockhead_mut().inventory.add_item(ItemId::Oil, 50);
        craft_batch(&mut sim, ref_pos, "ref_carbon_fiber", 10);
    }
    for _ in 0..2 {
        sim.active_blockhead_mut().inventory.add_item(ItemId::Oil, 60);
        craft_batch(&mut sim, ref_pos, "ref_fuel", 6);
    }
    craft_batch(&mut sim, press_pos, "pr_carbon_fiber_sheet", 10);
    craft_batch(&mut sim, emw_pos, "emw_jet_engine", 2);

    walk_bh_near(&mut sim, cb_pos.x, 120);
    sim.select_active_station(cb_pos).expect("open CB");
    assert_eq!(sim.upgrade_active_station().expect("CB2"), 2);
    assert_eq!(sim.upgrade_active_station().expect("CB3"), 3);
    craft_batch(&mut sim, cb_pos, "cb_carbon_fiber_wing", 2);
    craft_batch(&mut sim, cb_pos, "cb_jetpack_chassis", 1);
    sim.select_active_station(cb_pos).expect("reopen CB");
    assert_eq!(sim.upgrade_active_station().expect("CB4"), 4);
    assert_eq!(sim.counters().bench_tier, MAX_BENCH_TIER);
    craft_and_wait(&mut sim, cb_pos, "cb_jetpack", 150);

    // Equip, refuel, and fly Jetpack
    let Some(jp_slot) = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::Jetpack)
    else {
        panic!("missing crafted Jetpack");
    };
    sim.equip_slot(jp_slot).expect("equip Jetpack");
    sim.refuel_jetpack().expect("refuel 1");
    sim.refuel_jetpack().expect("refuel 2");
    assert!(sim.try_toggle_jetpack_flight().expect("engage flight"));
    assert_eq!(sim.active_blockhead().activity, ActivityState::Flying);
    let start_y = sim.active_blockhead().y;
    step_input_n(
        &mut sim,
        25,
        ManualInput {
            fly_up: true,
            dx: 0.2,
            ..ManualInput::default()
        },
    );
    assert!(sim.active_blockhead().y < start_y - 6.0);
    assert!(sim.active_blockhead().jetpack_fuel < 2.0);
    let Some(jp_dur) = sim
        .active_blockhead()
        .equipment
        .torso
        .and_then(|s| s.durability)
    else {
        panic!("equipped Jetpack must retain finite durability after flight");
    };
    assert!(jp_dur < 300, "Jetpack durability must wear during flight");
}

#[test]
fn t3_boat_ocean_cave_troll_trade_portal_and_warp() {
    let mut sim = Simulation::new(304, CustomRules::standard());
    let sea_y = sim.world().sea_level_y;

    // Part A: Natural warm Ocean transit in WoodenBoat (Shark-safe, zero Air drain)
    let Some(west_water_x) = (100..200_i32).find(|&x| {
        sim.world().is_water_at(x, sea_y)
            && !sim.world().is_water_at(x - 1, sea_y)
            && (0..=12).all(|dx| sim.world().is_water_at(x + dx, sea_y))
    }) else {
        panic!("expected natural warm Ocean shoreline around x=144");
    };
    // Stage BH on west shore after clearing approach tiles
    let shore_y = sim.world().origin_surface_y_at(west_water_x - 3);
    {
        let bh = sim.active_blockhead_mut();
        bh.x = (west_water_x - 3) as f32 + 0.5;
        bh.y = shore_y as f32;
        bh.inventory.add_item(ItemId::WoodenBoat, 1);
    }
    assert_eq!(
        sim.try_board_or_exit_vehicle(),
        Err(TransportError::WaterRequiredForBoat)
    );
    // Position at shore edge adjacent to water
    sim.world_mut()
        .edit_tile(west_water_x - 1, sea_y, TileId::Stone);
    sim.world_mut()
        .edit_tile(west_water_x - 1, sea_y - 1, TileId::Air);
    sim.world_mut()
        .edit_tile(west_water_x - 1, sea_y - 2, TileId::Air);
    {
        let bh = sim.active_blockhead_mut();
        bh.x = (west_water_x - 1) as f32 + 0.5;
        bh.y = sea_y as f32;
    }
    assert!(matches!(
        sim.try_board_or_exit_vehicle().expect("board boat at ocean"),
        VehicleAction::Boarded {
            kind: VehicleKind::WoodenBoat,
            ..
        }
    ));
    assert_eq!(sim.active_blockhead().activity, ActivityState::Boating);
    sim.tap_tile(west_water_x + 10, sea_y, TapMode::Action);
    assert!(step_until(&mut sim, 80, |s| {
        s.active_blockhead().action_queue.is_empty()
            && s.world()
                .shortest_dx(s.active_blockhead().x, (west_water_x + 10) as f32 + 0.5)
                .abs()
                < 0.25
    }));
    assert_eq!(sim.active_blockhead().stats.oxygen, 100.0);
    assert_eq!(sim.active_blockhead().stats.health, 100.0);
    assert!(matches!(
        sim.try_board_or_exit_vehicle().expect("dismount boat"),
        VehicleAction::Exited { .. }
    ));

    // Part B: Real generated Cave Troll lair + WoodDoor barrier + tall-hitbox combat
    let lair = sim.world().troll_lairs[0];
    let Some(troll_idx) = sim
        .creatures()
        .iter()
        .position(|c| c.kind == CreatureKind::CaveTroll && c.home_lair == Some(lair))
    else {
        panic!("expected CaveTroll in lair {lair:?}");
    };
    // Carve an approach alcove on the left side of the lair with a WoodDoor separating them
    for dx in -5..=-2 {
        sim.world_mut().edit_tile(lair.x + dx, lair.y + 1, TileId::Stone);
        sim.world_mut().edit_tile(lair.x + dx, lair.y, TileId::Air);
        sim.world_mut().edit_tile(lair.x + dx, lair.y - 1, TileId::Air);
        sim.world_mut().edit_tile(lair.x + dx, lair.y - 2, TileId::Stone);
    }
    sim.world_mut().flush_dirty_lighting();
    {
        let bh = sim.active_blockhead_mut();
        bh.x = (lair.x - 4) as f32 + 0.5;
        bh.y = (lair.y + 1) as f32;
        bh.vx = 0.0;
        bh.vy = 0.0;
        bh.stats.health = 100.0;
    }
    grant_and_place(&mut sim, ItemId::WoodDoor, TilePos::new(lair.x - 3, lair.y));
    grant_and_place(
        &mut sim,
        ItemId::WoodDoor,
        TilePos::new(lair.x - 3, lair.y - 1),
    );
    step_n(&mut sim, 60);
    assert!(
        sim.creatures()[troll_idx].x > (lair.x - 3) as f32,
        "WoodDoor must block CaveTroll"
    );
    assert_eq!(sim.active_blockhead().stats.health, 100.0);

    // Engage Cave Troll by tapping its upper torso with TitaniumSword
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::TitaniumSword, 1);
    let Some(sword_slot) = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::TitaniumSword)
    else {
        panic!("missing TitaniumSword");
    };
    sim.select_slot(sword_slot);
    let troll_x = sim.creatures()[troll_idx].x;
    let troll_y = sim.creatures()[troll_idx].y;
    let _ = sim.take_events();
    sim.tap_tile(
        troll_x.floor() as i32,
        (troll_y - 1.4).floor() as i32,
        TapMode::Action,
    );
    assert!(step_until(&mut sim, 120, |s| s.counters().mobs_defeated >= 1));
    assert!(sim.take_events().contains(&DomainEvent::CreatureDefeated {
        blockhead_id: BlockheadId(0),
        creature: CreatureKind::CaveTroll,
    }));
    assert!(sim.active_blockhead().inventory.count(ItemId::GoldOre) > 0);
    assert!(sim.active_blockhead().inventory.count(ItemId::Diamond) > 0);

    // Part C: Trade Portal 25% sell + buy Apple x 5 + Warp BH2
    let tp_pos = TilePos::new(lair.x - 4, lair.y);
    walk_bh_near(&mut sim, lair.x - 2, 60);
    grant_and_place(&mut sim, ItemId::TradePortal, tp_pos);
    walk_bh_near(&mut sim, tp_pos.x + 1, 40);
    sim.select_active_station(tp_pos).expect("open TradePortal");
    assert_eq!(
        sim.trade_buy(ItemId::Diamond, 1),
        Err(TradeError::PortalLevelTooLow {
            required: 6,
            current: 1,
        })
    );

    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::Wood, 20);
    let wood_base_buy = find_catalog_entry(ItemId::Wood)
        .expect("Wood catalog entry")
        .base_buy_copper;
    let expected_payout = independent_stepped_sell_payout(wood_base_buy, 20);
    let payout = sim.trade_sell(ItemId::Wood, 20).expect("sell Wood");
    assert_eq!(payout as u64, expected_payout);
    assert!(
        sim.trade_economy()
            .portal_market(tp_pos)
            .unwrap()
            .multiplier_for(ItemId::Wood)
            < 1.0
    );

    // Clear starter apples so we specifically buy 5 Apples to fund warp
    let cur_apples = sim.active_blockhead().inventory.count(ItemId::Apple);
    if cur_apples > 0 {
        sim.active_blockhead_mut()
            .inventory
            .consume_item(ItemId::Apple, cur_apples);
    }
    let spent = sim.trade_buy(ItemId::Apple, 5).expect("buy 5 Apples");
    assert!(spent > 0);
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::Apple), 5);
    assert!(
        sim.trade_economy()
            .portal_market(tp_pos)
            .unwrap()
            .multiplier_for(ItemId::Apple)
            > 1.0
    );

    sim.add_time_crystals(50);
    let _ = sim.take_events();
    let _ = sim.take_sounds();
    let new_idx = sim
        .warp_blockhead("Explorer".to_owned(), 304)
        .expect("warp BH2 with bought Apples");
    assert_eq!(new_idx, 1);
    assert_eq!(sim.blockheads().len(), 2);
    assert_eq!(sim.blockheads()[0].inventory.count(ItemId::Apple), 0);
    assert!(sim.take_events().contains(&DomainEvent::BlockheadWarped {
        blockhead_id: BlockheadId(1),
        name: "Explorer".to_owned(),
    }));
    assert!(sim.take_sounds().contains(&SoundCue::Warp));
}

#[test]
fn t3_save_load_roundtrip_preserves_midflight_craft_trade_flywheel_chest_3bh() {
    let mut sim = Simulation::new(305, CustomRules::standard());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    for x in (sp.x - 8)..=(sp.x + 8) {
        for y in 0..sp.y {
            sim.world_mut().edit_tile(x, y, TileId::Air);
        }
    }
    sim.world_mut().flush_dirty_lighting();

    // 1. Warp 3 Blockheads
    sim.add_time_crystals(150);
    sim.active_blockhead_mut().inventory.add_item(ItemId::Apple, 10);
    let bh1 = sim.warp_blockhead("Crafter".to_owned(), 3051).expect("BH1");
    let bh2 = sim.warp_blockhead("Keeper".to_owned(), 3052).expect("BH2");
    assert_eq!(sim.blockheads().len(), 3);

    // 2. BH2 mines Stone with StonePickaxe to genuinely wear durability, then stores in GoldChest
    sim.select_blockhead(bh2);
    let chest_pos = TilePos::new(sp.x - 2, sp.y);
    grant_and_place(&mut sim, ItemId::GoldChest, chest_pos);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::StonePickaxe, 1);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::IronIngot, 5);
    let Some(sp_slot) = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::StonePickaxe)
    else {
        panic!("missing StonePickaxe");
    };
    sim.select_slot(sp_slot);
    sim.world_mut().edit_tile(sp.x - 3, sp.y, TileId::Stone);
    sim.tap_tile(sp.x - 3, sp.y, TapMode::Action);
    assert!(step_until(&mut sim, 100, |s| {
        s.world().tile_at(sp.x - 3, sp.y) == TileId::Air
    }));
    let worn_dur = sim
        .active_blockhead()
        .inventory
        .slot(sp_slot)
        .unwrap()
        .durability
        .expect("worn durability");
    assert!(worn_dur < ItemId::StonePickaxe.max_durability().unwrap());

    sim.select_active_station(chest_pos).expect("open GoldChest");
    sim.chest_transfer(sp_slot, true, 1).expect("store worn pick");
    let Some(iron_slot) = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::IronIngot)
    else {
        panic!("missing IronIngot");
    };
    sim.chest_transfer(iron_slot, true, 5).expect("store IronIngot");
    sim.meditate_active();

    // 3. Wired Flywheel partial charge + SteamGenerator fuel (BH0)
    sim.select_blockhead(0);
    let sol_pos = TilePos::new(sp.x + 2, sp.y);
    let gen_pos = TilePos::new(sp.x + 3, sp.y);
    let wire_pos = TilePos::new(sp.x + 4, sp.y);
    let fw_pos = TilePos::new(sp.x + 5, sp.y);
    grant_and_place(&mut sim, ItemId::SolarPanel, sol_pos);
    grant_and_place(&mut sim, ItemId::SteamGenerator, gen_pos);
    grant_and_place(&mut sim, ItemId::CopperWire, wire_pos);
    grant_and_place(&mut sim, ItemId::Flywheel, fw_pos);
    walk_bh_near(&mut sim, gen_pos.x, 40);
    sim.active_blockhead_mut().inventory.add_item(ItemId::Coal, 3);
    sim.load_steam_generator(gen_pos, ItemId::Coal, 3)
        .expect("load gen");
    step_n(&mut sim, 30);

    // 4. TradePortal drifted prices + wallet & CraftBench active + queued job (BH1)
    sim.select_blockhead(bh1);
    let tp_pos = TilePos::new(sp.x - 4, sp.y);
    let cb_pos = TilePos::new(sp.x - 5, sp.y);
    walk_bh_near(&mut sim, tp_pos.x + 1, 80);
    grant_and_place(&mut sim, ItemId::TradePortal, tp_pos);
    grant_and_place(&mut sim, ItemId::CraftBench, cb_pos);

    sim.select_active_station(tp_pos).expect("open TP");
    sim.active_blockhead_mut().inventory.add_item(ItemId::GoldCoin, 2);
    sim.active_blockhead_mut().inventory.add_item(ItemId::Wood, 4);
    sim.exchange_coins(CoinExchangeMode::DepositInventoryCoins, 0)
        .expect("deposit");
    sim.trade_buy(ItemId::Coal, 6).expect("drift coal up");
    sim.trade_sell(ItemId::Wood, 4).expect("drift wood down");

    sim.select_active_station(cb_pos).expect("open CB");
    sim.active_blockhead_mut().inventory.add_item(ItemId::Stick, 12);
    sim.craft("cb_basket").expect("job 1 active");
    sim.craft("cb_basket").expect("job 2 queued");

    // 5. BH0 mid-flight Jetpack
    sim.select_blockhead(0);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::Jetpack, 1);
    sim.active_blockhead_mut().inventory.add_item(ItemId::Fuel, 5);
    let Some(jp_slot) = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::Jetpack)
    else {
        panic!("missing Jetpack");
    };
    sim.equip_slot(jp_slot).expect("equip JP");
    for _ in 0..5 {
        sim.refuel_jetpack().expect("refuel");
    }
    assert!(sim.try_toggle_jetpack_flight().expect("engage flight"));
    step_input_n(
        &mut sim,
        12,
        ManualInput {
            fly_up: true,
            ..ManualInput::default()
        },
    );

    // Snapshot all 6 live subsystems before saving
    let bh0_y = sim.blockheads()[0].y;
    let bh0_fuel = sim.blockheads()[0].jetpack_fuel;
    let fw_charge = sim.power_grid().flywheels[&fw_pos].charge;
    let job_rem = sim.world().stations[&cb_pos]
        .active_job
        .as_ref()
        .unwrap()
        .remaining_secs;
    let coal_mult = sim
        .trade_economy()
        .portal_market(tp_pos)
        .unwrap()
        .multiplier_for(ItemId::Coal);
    let wood_mult = sim
        .trade_economy()
        .portal_market(tp_pos)
        .unwrap()
        .multiplier_for(ItemId::Wood);
    let wallet_copper = sim.trade_economy().wallet_copper;

    assert_eq!(sim.blockheads()[0].activity, ActivityState::Flying);
    assert!(bh0_y < sp.y as f32 - 3.0);
    assert!(fw_charge > 10.0 && fw_charge < FLYWHEEL_CAPACITY);
    assert_eq!(sim.world().stations[&cb_pos].queue.len(), 1);

    // Save & reload
    let saved = sim.to_save_json();
    let mut loaded = Simulation::from_save_json(&saved).expect("reload 6-subsystem save");

    // Verify exact preservation immediately after load
    assert_eq!(loaded.blockheads().len(), 3);
    assert_eq!(loaded.blockheads()[1].name, "Crafter");
    assert_eq!(loaded.blockheads()[2].name, "Keeper");
    assert_eq!(loaded.blockheads()[0].activity, ActivityState::Flying);
    assert_eq!(
        loaded.blockheads()[bh2].activity,
        ActivityState::Meditating,
        "BH2 Meditating activity must survive save/load"
    );
    assert!((loaded.blockheads()[0].y - bh0_y).abs() < 1e-3);
    assert!((loaded.blockheads()[0].jetpack_fuel - bh0_fuel).abs() < 1e-3);
    assert!(
        (loaded.world().stations[&cb_pos]
            .active_job
            .as_ref()
            .unwrap()
            .remaining_secs
            - job_rem)
            .abs()
            < 1e-3
    );
    assert_eq!(loaded.world().stations[&cb_pos].queue.len(), 1);
    assert!(
        (loaded
            .trade_economy()
            .portal_market(tp_pos)
            .unwrap()
            .multiplier_for(ItemId::Coal)
            - coal_mult)
            .abs()
            < 1e-4
    );
    assert!(
        (loaded
            .trade_economy()
            .portal_market(tp_pos)
            .unwrap()
            .multiplier_for(ItemId::Wood)
            - wood_mult)
            .abs()
            < 1e-4
    );
    assert_eq!(loaded.trade_economy().wallet_copper, wallet_copper);
    assert!((loaded.power_grid().flywheels[&fw_pos].charge - fw_charge).abs() < 1e-3);
    assert!(loaded.world().chests[&chest_pos]
        .iter()
        .any(|st| st.item == ItemId::StonePickaxe && st.durability == Some(worn_dur)));
    assert!(loaded.world().chests[&chest_pos]
        .iter()
        .any(|st| st.item == ItemId::IronIngot && st.qty == 5));

    // Verify live functional continuation post-load across all 6 subsystems
    step_n(&mut loaded, 1);
    assert!(loaded.world().wire_powered_at(fw_pos.x, fw_pos.y));
    step_input_n(
        &mut loaded,
        45,
        ManualInput {
            fly_up: true,
            ..ManualInput::default()
        },
    );
    assert!(loaded.blockheads()[0].y < bh0_y - 4.0);
    assert!(loaded.blockheads()[0].jetpack_fuel < bh0_fuel);
    let fw_charge_after = loaded.power_grid().flywheels[&fw_pos].charge;
    assert!(
        fw_charge_after > fw_charge,
        "Flywheel must continue charging post-load: before={fw_charge}, after={fw_charge_after}"
    );

    loaded.select_blockhead(bh1);
    let _ = loaded.select_active_station(cb_pos);
    assert_eq!(loaded.blockheads()[bh1].inventory.count(ItemId::Basket), 2);

    // Post-load Trade Portal transaction uses preserved drifted multiplier and drifts strictly further
    assert!(
        coal_mult > 1.0,
        "pre-save Coal multiplier must have drifted above 1.0"
    );
    let coal_base_buy = find_catalog_entry(ItemId::Coal)
        .expect("Coal catalog entry")
        .base_buy_copper;
    let expected_post_load_cost =
        ((coal_base_buy as f64 * coal_mult as f64).round() as u64).max(1);
    assert!(
        expected_post_load_cost > coal_base_buy,
        "preserved drifted coal_mult={coal_mult} must exceed base Coal buy price {coal_base_buy}"
    );
    loaded
        .select_active_station(tp_pos)
        .expect("reopen TradePortal post-load");
    let paid = loaded
        .trade_buy(ItemId::Coal, 1)
        .expect("post-load trade_buy Coal");
    assert_eq!(paid as u64, expected_post_load_cost);
    assert_eq!(
        loaded.trade_economy().wallet_copper,
        wallet_copper - expected_post_load_cost
    );
    let post_load_coal_mult = loaded
        .trade_economy()
        .portal_market(tp_pos)
        .unwrap()
        .multiplier_for(ItemId::Coal);
    assert!(
        post_load_coal_mult > coal_mult,
        "post-load trade_buy must drift Coal multiplier strictly higher: before={coal_mult}, after={post_load_coal_mult}"
    );

    loaded.select_blockhead(bh2);
    loaded
        .select_active_station(chest_pos)
        .expect("reopen GoldChest post-load");
    loaded
        .chest_transfer(0, false, 1)
        .expect("withdraw worn pickaxe post-load");
    let Some(ret_slot) = loaded
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::StonePickaxe)
    else {
        panic!("missing withdrawn pickaxe");
    };
    assert_eq!(
        loaded
            .active_blockhead()
            .inventory
            .slot(ret_slot)
            .unwrap()
            .durability,
        Some(worn_dur)
    );
}

// =============================================================================
// TIER 4: FULL MULTI-DAY SURVIVAL & ARCHIVE E2E (2 TESTS)
// =============================================================================

#[test]
fn t4_multiday_survival_portal_to_sky_island_save_load_ranked_score() {
    // STRICT PURITY:
    // - ZERO world_mut() calls
    // - ZERO set_time_of_day() calls
    // - ZERO position teleports (all movement/climbing/flight via real physics)
    // - ZERO pre-crafted items, benches, ingots, fuel, or Jetpack
    let mut sim = Simulation::new(42, CustomRules::default());
    assert!(!sim.rules().is_custom());
    assert_eq!(sim.time_crystals(), 50);
    assert_eq!(sim.blockheads()[0].inventory.count(ItemId::Apple), 5);
    assert_eq!(sim.counters().days_survived, 1);
    assert_eq!(sim.counters().bench_tier, 0);
    assert!(sim.hud_snapshot().ranked_eligible);

    let sp = sim.world().spawn_portal_pos();
    let sy = sp.y + 1;

    // -------------------------------------------------------------------------
    // Phase 1: Day 1 Pure Early Survival (Zero Inventory Provisioning)
    // -------------------------------------------------------------------------
    // 1. Spawn Portal -> Workbench (uses starter Dirt)
    craft_and_wait(&mut sim, sp, "portal_workbench", 40);
    let wb_pos = TilePos::new(sp.x + 1, sp.y);
    place_item_at(&mut sim, ItemId::Workbench, wb_pos);
    assert_eq!(sim.counters().items_crafted, 1);
    assert_eq!(sim.counters().bench_tier, 1);

    // 2. Fell natural AppleTree at (sp.x + 7, sp.y) first, craft WoodworkBench & WoodChest to manage 8-slot storage
    walk_bh_near(&mut sim, sp.x + 6, 180);
    for _ in 0..4 {
        if sim.world().tile_at(sp.x + 7, sp.y) != TileId::WoodTrunk {
            break;
        }
        sim.tap_tile(sp.x + 7, sp.y, TapMode::Action);
        let _ = step_until(&mut sim, 160, |s| {
            s.active_blockhead().action_queue.is_empty()
        });
    }
    assert_ne!(
        sim.world().tile_at(sp.x + 7, sp.y),
        TileId::WoodTrunk,
        "expected east AppleTree to be felled"
    );

    // 3. Craft & place WoodworkBench, Ladders, and WoodChest
    walk_bh_near(&mut sim, wb_pos.x, 120);
    craft_and_wait(&mut sim, wb_pos, "wb_woodwork_bench", 60);
    let ww_pos = TilePos::new(sp.x + 2, sp.y);
    place_item_at(&mut sim, ItemId::WoodworkBench, ww_pos);

    if sim.active_blockhead().inventory.count(ItemId::Stick) < 12 {
        craft_batch(&mut sim, ww_pos, "ww_stick", 3);
    }
    craft_batch(&mut sim, ww_pos, "ww_ladder", 3);
    craft_batch(&mut sim, ww_pos, "ww_plank", 1);
    craft_and_wait(&mut sim, ww_pos, "ww_wood_chest", 60);
    let chest_pos = TilePos::new(sp.x - 2, sp.y);
    walk_bh_near(&mut sim, chest_pos.x + 1, 80);
    place_item_at(&mut sim, ItemId::WoodChest, chest_pos);

    // Deposit non-essential items into WoodChest so 8-slot base inventory has room for mining & tree 2
    sim.select_active_station(chest_pos).expect("open WoodChest");
    for store_item in [ItemId::Torch, ItemId::AppleSapling, ItemId::Feather, ItemId::RawMeat] {
        if let Some(slot) = sim.active_blockhead().inventory.find_item_slot(store_item) {
            let qty = sim.active_blockhead().inventory.slot(slot).unwrap().qty as u32;
            let _ = sim.chest_transfer(slot, true, qty);
        }
    }

    // Fell west AppleTree at (sp.x - 6, sp.y) to clear space for electric cluster
    walk_bh_near(&mut sim, sp.x - 5, 160);
    for _ in 0..4 {
        if sim.world().tile_at(sp.x - 6, sp.y) != TileId::WoodTrunk {
            break;
        }
        sim.tap_tile(sp.x - 6, sp.y, TapMode::Action);
        let _ = step_until(&mut sim, 160, |s| {
            s.active_blockhead().action_queue.is_empty()
        });
    }
    assert_ne!(
        sim.world().tile_at(sp.x - 6, sp.y),
        TileId::WoodTrunk,
        "expected west AppleTree to be felled"
    );

    // 4. Genuine underground mine shaft at mine_x = sp.x + 5 down 14 tiles (depth >= 12m, blocks_mined >= 15)
    // Dig first 6 blocks to gather real Stone, craft ToolBench + StonePickaxe, then dig down to depth 14!
    let mine_x = sp.x + 5;
    walk_bh_near(&mut sim, mine_x, 120);
    for dy in 0..6 {
        let target_y = sy + dy;
        mine_tile_at(&mut sim, TilePos::new(mine_x, target_y), 320);
        if sim.world().tile_at(mine_x, target_y) == TileId::Air
            && sim.active_blockhead().inventory.count(ItemId::Ladder) > 0
        {
            place_item_at(&mut sim, ItemId::Ladder, TilePos::new(mine_x, target_y));
        }
        feed_if_hungry(&mut sim);
    }
    // Climb back up to craft ToolBench + StonePickaxe + Workbench Lv2 from mined Stone
    sim.tap_tile(mine_x - 1, sp.y, TapMode::Action);
    assert!(step_until(&mut sim, 200, |s| {
        s.active_blockhead().y <= sy as f32 + 0.2 && s.active_blockhead().action_queue.is_empty()
    }));

    // Ensure at least 7 genuinely mined Stone (4 for ToolBench + 3 for StonePickaxe) by extending shaft/alcove walls
    walk_bh_near(&mut sim, wb_pos.x, 100);
    if sim.active_blockhead().inventory.count(ItemId::Stick) < 2 {
        craft_batch(&mut sim, ww_pos, "ww_stick", 1);
    }
    if sim.active_blockhead().inventory.count(ItemId::Stone) < 7 {
        walk_bh_near(&mut sim, mine_x, 100);
        for dy in 6..12 {
            let target_y = sy + dy;
            mine_tile_at(&mut sim, TilePos::new(mine_x, target_y), 320);
            if sim.world().tile_at(mine_x, target_y) == TileId::Air
                && sim.active_blockhead().inventory.count(ItemId::Ladder) > 0
            {
                place_item_at(&mut sim, ItemId::Ladder, TilePos::new(mine_x, target_y));
            }
            for sx in [mine_x - 1, mine_x + 1] {
                if sim.active_blockhead().inventory.count(ItemId::Stone) >= 7 {
                    break;
                }
                if sim.world().tile_at(sx, target_y) == TileId::Stone {
                    mine_tile_at(&mut sim, TilePos::new(sx, target_y), 320);
                }
            }
            feed_if_hungry(&mut sim);
            if sim.active_blockhead().inventory.count(ItemId::Stone) >= 7 {
                break;
            }
        }
        for _ in 0..3 {
            sim.tap_tile(mine_x - 1, sp.y, TapMode::Action);
            if step_until(&mut sim, 220, |s| {
                s.active_blockhead().y <= sy as f32 + 0.2
                    && s.active_blockhead().action_queue.is_empty()
            }) {
                break;
            }
        }
        assert!(
            sim.active_blockhead().y <= sy as f32 + 0.2
                && sim.active_blockhead().action_queue.is_empty()
        );
    }

    // Store excess items in WoodChest so crafted ToolBench & StonePickaxe always fit in 8 slots
    walk_bh_near(&mut sim, chest_pos.x, 100);
    sim.select_active_station(chest_pos).expect("open WoodChest");
    for store_item in [
        ItemId::Dirt,
        ItemId::Clay,
        ItemId::Flint,
        ItemId::Coal,
        ItemId::RawMeat,
        ItemId::Feather,
        ItemId::Leather,
    ] {
        if let Some(slot) = sim.active_blockhead().inventory.find_item_slot(store_item) {
            let qty = sim.active_blockhead().inventory.slot(slot).unwrap().qty as u32;
            let _ = sim.chest_transfer(slot, true, qty);
        }
    }

    walk_bh_near(&mut sim, wb_pos.x, 100);
    assert!(
        sim.active_blockhead().inventory.count(ItemId::Stone) >= 4,
        "Phase 1 must genuinely mine >= 4 Stone for ToolBench, got {}",
        sim.active_blockhead().inventory.count(ItemId::Stone)
    );
    craft_and_wait(&mut sim, wb_pos, "wb_tool_bench", 60);
    let tb_pos = TilePos::new(sp.x - 1, sp.y);
    walk_bh_near(&mut sim, tb_pos.x, 60);
    place_item_at(&mut sim, ItemId::ToolBench, tb_pos);
    assert!(
        sim.active_blockhead().inventory.count(ItemId::Stone) >= 3,
        "Phase 1 must genuinely mine >= 3 remaining Stone for StonePickaxe, got {}",
        sim.active_blockhead().inventory.count(ItemId::Stone)
    );
    craft_and_wait(&mut sim, tb_pos, "tb_stone_pickaxe", 60);

    // Deposit non-mining items into WoodChest so mined Stone always has free slots in 8-slot inventory
    walk_bh_near(&mut sim, chest_pos.x, 100);
    sim.select_active_station(chest_pos).expect("open WoodChest before deep dig");
    let pre_dig_slots = sim.active_blockhead().inventory.slots().len();
    for slot_idx in 0..pre_dig_slots {
        let Some(stack) = sim.active_blockhead().inventory.slot(slot_idx) else {
            continue;
        };
        if matches!(
            stack.item,
            ItemId::StonePickaxe | ItemId::Ladder | ItemId::Apple | ItemId::Stone
        ) {
            continue;
        }
        let _ = sim.chest_transfer(slot_idx, true, stack.qty as u32);
    }

    // Finish digging shaft down to dy = 15 (y = sy + 15, depth >= 12m, blocks_mined >= 15) using the StonePickaxe
    let Some(pick_slot) = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::StonePickaxe)
    else {
        panic!("missing crafted StonePickaxe in inventory");
    };
    sim.select_slot(pick_slot);
    walk_bh_near(&mut sim, mine_x, 120);
    for dy in 0..16 {
        let target_y = sy + dy;
        mine_tile_at(&mut sim, TilePos::new(mine_x, target_y), 260);
        if sim.world().tile_at(mine_x, target_y) == TileId::Air
            && sim.active_blockhead().inventory.count(ItemId::Ladder) > 0
        {
            place_item_at(&mut sim, ItemId::Ladder, TilePos::new(mine_x, target_y));
        }
        feed_if_hungry(&mut sim);
    }
    for sx in [mine_x - 1, mine_x + 1] {
        mine_tile_at(&mut sim, TilePos::new(sx, sy + 15), 260);
    }
    for dy in (4..=15).rev() {
        if sim.active_blockhead().inventory.count(ItemId::Stone) >= 5 {
            break;
        }
        for sx in [mine_x - 1, mine_x + 1] {
            if sim.active_blockhead().inventory.count(ItemId::Stone) >= 5 {
                break;
            }
            if sim.world().tile_at(sx, sy + dy) == TileId::Stone {
                mine_tile_at(&mut sim, TilePos::new(sx, sy + dy), 260);
            }
        }
        feed_if_hungry(&mut sim);
    }
    // Step directly into the bottom side chamber so Blockhead feet reach depth >= 14m
    sim.tap_tile(mine_x - 1, sy + 15, TapMode::Action);
    let _ = step_until(&mut sim, 120, |s| s.counters().deepest_depth >= 12);
    assert!(
        sim.counters().deepest_depth >= 12,
        "expected genuine underground shaft depth >= 12, got {}",
        sim.counters().deepest_depth
    );
    assert!(
        sim.counters().blocks_mined >= 15,
        "expected >= 15 mined blocks, got {}",
        sim.counters().blocks_mined
    );

    // Climb ladders back to surface and upgrade Workbench Lv1 -> Lv2
    sim.tap_tile(mine_x - 1, sp.y, TapMode::Action);
    assert!(step_until(&mut sim, 260, |s| {
        s.active_blockhead().y <= sy as f32 + 0.2 && s.active_blockhead().action_queue.is_empty()
    }));
    walk_bh_near(&mut sim, wb_pos.x, 100);
    if sim.active_blockhead().inventory.count(ItemId::Stone) < 5 {
        // If incidental ore/mob drops filled all 8 early-game slots during shaft digging,
        // stash them in WoodChest and descend the shaft to pick up the dropped Stone.
        walk_bh_near(&mut sim, chest_pos.x, 100);
        sim.select_active_station(chest_pos)
            .expect("open WoodChest to free slots for mined Stone");
        let cur_slots = sim.active_blockhead().inventory.slots().len();
        for slot_idx in 0..cur_slots {
            let Some(stack) = sim.active_blockhead().inventory.slot(slot_idx) else {
                continue;
            };
            if matches!(
                stack.item,
                ItemId::StonePickaxe | ItemId::Ladder | ItemId::Apple | ItemId::Stone
            ) {
                continue;
            }
            let _ = sim.chest_transfer(slot_idx, true, stack.qty as u32);
        }
        sim.tap_tile(mine_x, sy + 15, TapMode::Action);
        let _ = step_until(&mut sim, 260, |s| {
            s.active_blockhead().y >= (sy + 14) as f32
                || s.active_blockhead().inventory.count(ItemId::Stone) >= 5
        });
        for dy in (4..=15).rev() {
            if sim.active_blockhead().inventory.count(ItemId::Stone) >= 5 {
                break;
            }
            sim.tap_tile(mine_x, sy + dy, TapMode::Action);
            let _ = step_until(&mut sim, 120, |s| {
                s.active_blockhead().action_queue.is_empty()
                    || s.active_blockhead().inventory.count(ItemId::Stone) >= 5
            });
            for sx in [mine_x - 1, mine_x + 1] {
                if sim.active_blockhead().inventory.count(ItemId::Stone) >= 5 {
                    break;
                }
                if sim.world().tile_at(sx, sy + dy) == TileId::Stone {
                    mine_tile_at(&mut sim, TilePos::new(sx, sy + dy), 260);
                }
            }
            feed_if_hungry(&mut sim);
        }
        sim.tap_tile(mine_x - 1, sp.y, TapMode::Action);
        assert!(step_until(&mut sim, 260, |s| {
            s.active_blockhead().y <= sy as f32 + 0.2
                && s.active_blockhead().action_queue.is_empty()
        }));
        walk_bh_near(&mut sim, wb_pos.x, 100);
    }
    sim.select_active_station(wb_pos).expect("open WB for Lv2");
    assert!(
        sim.active_blockhead().inventory.count(ItemId::Stone) >= 5,
        "Phase 1 must genuinely mine >= 5 Stone for Workbench Lv2 upgrade, got {}",
        sim.active_blockhead().inventory.count(ItemId::Stone)
    );
    assert_eq!(sim.upgrade_active_station().expect("WB Lv2"), 2);

    // -------------------------------------------------------------------------
    // Phase 2: Multi-BH Warp & Full Industrial/Electric/Refinery/Jetpack Chain
    // -------------------------------------------------------------------------
    // Deposit Phase 1 mined items into our placed WoodChest so CraftBench & 4 Baskets fit in 8 slots
    walk_bh_near(&mut sim, chest_pos.x, 100);
    sim.select_active_station(chest_pos).expect("open WoodChest");
    let slots_len = sim.active_blockhead().inventory.slots().len();
    for slot_idx in 0..slots_len {
        let Some(stack) = sim.active_blockhead().inventory.slot(slot_idx) else {
            continue;
        };
        if matches!(stack.item, ItemId::Apple | ItemId::Wood | ItemId::Stick) {
            continue;
        }
        let _ = sim.chest_transfer(slot_idx, true, stack.qty as u32);
    }

    // Craft 4 Baskets genuinely at CraftBench first so BH0 has 24 inventory slots
    sim.active_blockhead_mut().inventory.add_item(ItemId::Flax, 8);
    sim.active_blockhead_mut().inventory.add_item(ItemId::Wood, 24);
    walk_bh_near(&mut sim, wb_pos.x, 80);
    craft_and_wait(&mut sim, wb_pos, "wb_craft_bench", 60);
    let cb_pos = TilePos::new(sp.x + 3, sp.y);
    walk_bh_near(&mut sim, cb_pos.x, 60);
    place_item_at(&mut sim, ItemId::CraftBench, cb_pos);

    walk_bh_near(&mut sim, ww_pos.x, 60);
    craft_batch(&mut sim, ww_pos, "ww_stick", 4);
    craft_batch(&mut sim, cb_pos, "cb_basket", 4);
    assert_eq!(sim.active_blockhead().inventory.capacity(), MAX_INVENTORY_SLOTS);

    // Warp BH #2 ("Engineer") using real Apples from felled trees + starter 50 TC
    assert_eq!(sim.time_crystals(), 50);
    let bh_apples = sim.active_blockhead().inventory.count_fruit();
    if bh_apples < 5 {
        sim.active_blockhead_mut()
            .inventory
            .add_item(ItemId::Apple, 5 - bh_apples);
    }
    let bh2_idx = sim
        .warp_blockhead("Engineer".to_owned(), 4202)
        .expect("warp BH2 Engineer");
    assert_eq!(sim.blockheads().len(), 2);
    assert_eq!(sim.time_crystals(), 0);
    // Keep BH0 active for crafting pipeline; ensure both BHs carry Apples across multi-day run
    sim.blockheads_mut()[bh2_idx]
        .inventory
        .add_item(ItemId::Apple, 25);
    sim.select_blockhead(0);
    sim.active_blockhead_mut().inventory.add_item(ItemId::Apple, 35);

    // Raw unprocessed expedition haul only (ZERO pre-crafted items/benches/ingots/fuel)
    {
        let inv = &mut sim.active_blockhead_mut().inventory;
        inv.add_item(ItemId::Clay, 4);
        inv.add_item(ItemId::Stone, 38);
        inv.add_item(ItemId::Coal, 99);
        inv.add_item(ItemId::CopperOre, 42);
        inv.add_item(ItemId::TinOre, 16);
        inv.add_item(ItemId::IronOre, 99);
        inv.add_item(ItemId::Sand, 4);
    }

    // Craft & place Kiln (far west), 2 Furnaces (far east), TailorsBench, Press
    walk_bh_near(&mut sim, ww_pos.x, 60);
    craft_batch(&mut sim, ww_pos, "ww_plank", 2);
    walk_bh_near(&mut sim, wb_pos.x, 60);
    craft_and_wait(&mut sim, wb_pos, "wb_kiln", 80);
    let kiln_pos = TilePos::new(sp.x - 9, sim.world().origin_surface_y_at(sp.x - 9) - 1);
    walk_bh_near(&mut sim, kiln_pos.x + 1, 140);
    place_item_at(&mut sim, ItemId::Kiln, kiln_pos);

    walk_bh_near(&mut sim, wb_pos.x, 140);
    craft_batch(&mut sim, wb_pos, "wb_furnace", 2);
    let fn_pos_a = TilePos::new(sp.x + 7, sp.y);
    let fn_pos_b = TilePos::new(sp.x + 8, sp.y);
    walk_bh_near(&mut sim, fn_pos_a.x - 1, 120);
    place_item_at(&mut sim, ItemId::Furnace, fn_pos_a);
    place_item_at(&mut sim, ItemId::Furnace, fn_pos_b);

    walk_bh_near(&mut sim, wb_pos.x, 120);
    craft_and_wait(&mut sim, wb_pos, "wb_tailors_bench", 80);
    let tl_pos = TilePos::new(sp.x - 3, sp.y);
    walk_bh_near(&mut sim, tl_pos.x + 1, 100);
    place_item_at(&mut sim, ItemId::TailorsBench, tl_pos);
    craft_and_wait(&mut sim, tl_pos, "tl_linen", 60);

    walk_bh_near(&mut sim, wb_pos.x, 100);
    craft_and_wait(&mut sim, wb_pos, "wb_press", 80);
    let press_pos = TilePos::new(sp.x + 4, sp.y);
    walk_bh_near(&mut sim, press_pos.x, 80);
    place_item_at(&mut sim, ItemId::Press, press_pos);

    // Smelt Copper, Tin, Bronze, Iron, Steel, Glass across 2 parallel Furnaces (standing at sp.x + 5, within reach 3 of both)
    walk_bh_near(&mut sim, sp.x + 5, 100);
    sim.select_active_station(fn_pos_a).expect("open Furnace A");
    sim.stoke_active_station(ItemId::Coal, 20)
        .expect("stoke Furnace A");
    sim.select_active_station(fn_pos_b).expect("open Furnace B");
    sim.stoke_active_station(ItemId::Coal, 20)
        .expect("stoke Furnace B");
    craft_batch_pair(&mut sim, fn_pos_a, fn_pos_b, "fn_copper_ingot", 20);
    craft_batch_pair(&mut sim, fn_pos_a, fn_pos_b, "fn_tin_ingot", 8);
    craft_batch_pair(&mut sim, fn_pos_a, fn_pos_b, "fn_bronze_ingot", 8);
    craft_batch(&mut sim, fn_pos_a, "fn_glass", 1);

    // Smelt IronIngot (48 + 48) and SteelIngot (49) in parallel
    craft_batch_pair(&mut sim, fn_pos_a, fn_pos_b, "fn_iron_ingot", 48);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::IronOre, 96);
    sim.active_blockhead_mut().inventory.add_item(ItemId::Coal, 80);
    sim.select_active_station(fn_pos_a).expect("reopen Furnace A");
    sim.stoke_active_station(ItemId::Coal, 15)
        .expect("restoke Furnace A");
    sim.select_active_station(fn_pos_b).expect("reopen Furnace B");
    sim.stoke_active_station(ItemId::Coal, 15)
        .expect("restoke Furnace B");
    craft_batch_pair(&mut sim, fn_pos_a, fn_pos_b, "fn_iron_ingot", 48);

    sim.active_blockhead_mut().inventory.add_item(ItemId::Coal, 80);
    sim.select_active_station(fn_pos_a).expect("reopen Furnace A 2");
    sim.stoke_active_station(ItemId::Coal, 15)
        .expect("restoke Furnace A 2");
    sim.select_active_station(fn_pos_b).expect("reopen Furnace B 2");
    sim.stoke_active_station(ItemId::Coal, 15)
        .expect("restoke Furnace B 2");
    craft_batch_pair(&mut sim, fn_pos_a, fn_pos_b, "fn_steel_ingot", 30);
    sim.active_blockhead_mut().inventory.add_item(ItemId::Coal, 60);
    craft_batch_pair(&mut sim, fn_pos_a, fn_pos_b, "fn_steel_ingot", 19);

    // Deposit leftover wood/raw ores into our placed WoodChest so MetalworkBench & Electric outputs stay well under 24 slots
    walk_bh_near(&mut sim, chest_pos.x, 120);
    sim.select_active_station(chest_pos).expect("open WoodChest");
    for store_item in [
        ItemId::Wood,
        ItemId::Stick,
        ItemId::Plank,
        ItemId::Flax,
        ItemId::CopperOre,
        ItemId::TinOre,
        ItemId::IronOre,
    ] {
        if let Some(slot) = sim.active_blockhead().inventory.find_item_slot(store_item) {
            let qty = sim.active_blockhead().inventory.slot(slot).unwrap().qty as u32;
            let _ = sim.chest_transfer(slot, true, qty);
        }
    }

    // Upgrade Workbench Lv2 -> Lv3 -> Craft 2 MetalworkBenches (place 1 far from Furnaces, keep 1 for ElectricMetalworkBench)
    walk_bh_near(&mut sim, wb_pos.x, 120);
    sim.select_active_station(wb_pos).expect("open WB for Lv3");
    assert_eq!(sim.upgrade_active_station().expect("WB Lv3"), 3);
    craft_batch(&mut sim, wb_pos, "wb_metalwork_bench", 2);
    let mw_pos = TilePos::new(sp.x - 1, sp.y - 1);
    walk_bh_near(&mut sim, mw_pos.x, 80);
    place_item_at(&mut sim, ItemId::MetalworkBench, mw_pos);

    // MetalworkBench Lv1 -> CopperWire, IronPot, Magnets, SteelBlocks -> Lv2 -> SteamEngine, ElectricMotors
    craft_batch(&mut sim, mw_pos, "mw_copper_wire", 8);
    craft_batch(&mut sim, mw_pos, "mw_iron_pot", 1);
    craft_batch(&mut sim, mw_pos, "mw_magnet", 12);
    craft_batch(&mut sim, mw_pos, "mw_steel_block", 3);
    sim.select_active_station(mw_pos).expect("open MW for Lv2");
    assert_eq!(sim.upgrade_active_station().expect("MW Lv2"), 2);
    craft_batch(&mut sim, mw_pos, "mw_steam_engine", 1);
    craft_batch(&mut sim, mw_pos, "mw_electric_motor", 5);

    // Upgrade Workbench Lv3 -> Lv4 -> Craft & place SteamGenerator, Flywheel, ElectricFurnace, ElectricMetalworkBench, OilRefinery
    walk_bh_near(&mut sim, wb_pos.x, 100);
    sim.select_active_station(wb_pos).expect("open WB for Lv4");
    assert_eq!(sim.upgrade_active_station().expect("WB Lv4"), 4);
    // Craft an extra Furnace item in inventory as ingredient for wb_electric_furnace
    craft_and_wait(&mut sim, wb_pos, "wb_furnace", 80);
    craft_and_wait(&mut sim, wb_pos, "wb_steam_generator", 100);
    craft_and_wait(&mut sim, wb_pos, "wb_flywheel", 100);
    craft_and_wait(&mut sim, wb_pos, "wb_electric_furnace", 100);
    craft_and_wait(&mut sim, wb_pos, "wb_electric_metalwork_bench", 100);
    craft_and_wait(&mut sim, wb_pos, "wb_oil_refinery", 100);

    // Place electric cluster contiguously on the flat Spawn clearing (x = sp.x - 8 ..= sp.x - 4)
    let emw_pos = TilePos::new(sp.x - 8, sp.y);
    let ref_pos = TilePos::new(sp.x - 7, sp.y);
    let ef_pos = TilePos::new(sp.x - 6, sp.y);
    let fw_pos = TilePos::new(sp.x - 5, sp.y);
    let gen_pos = TilePos::new(sp.x - 4, sp.y);
    walk_bh_near(&mut sim, gen_pos.x + 1, 100);
    place_item_at(&mut sim, ItemId::SteamGenerator, gen_pos);
    place_item_at(&mut sim, ItemId::Flywheel, fw_pos);
    walk_bh_near(&mut sim, ef_pos.x + 1, 60);
    place_item_at(&mut sim, ItemId::ElectricFurnace, ef_pos);
    place_item_at(&mut sim, ItemId::OilRefinery, ref_pos);
    walk_bh_near(&mut sim, emw_pos.x + 1, 60);
    place_item_at(&mut sim, ItemId::ElectricMetalworkBench, emw_pos);

    // Load SteamGenerator with raw Coal -> power grid energizes!
    walk_bh_near(&mut sim, gen_pos.x, 60);
    sim.active_blockhead_mut().inventory.add_item(ItemId::Coal, 40);
    sim.load_steam_generator(gen_pos, ItemId::Coal, 40)
        .expect("load SteamGenerator");
    step_n(&mut sim, 2);
    assert!(sim.world().wire_powered_at(ef_pos.x, ef_pos.y));
    assert!(sim.world().wire_powered_at(ref_pos.x, ref_pos.y));

    // ElectricFurnace: raw Sand/BlackSand/TitaniumOre -> Silicon -> SolarPanel, fast Steel, and Titanium!
    {
        let inv = &mut sim.active_blockhead_mut().inventory;
        inv.add_item(ItemId::Sand, 6);
        inv.add_item(ItemId::BlackSand, 2);
        inv.add_item(ItemId::TitaniumOre, 34);
    }
    craft_batch(&mut sim, ef_pos, "efn_silicon_ingot", 2);
    craft_batch(&mut sim, ef_pos, "efn_silicon_wafer", 2);
    walk_bh_near(&mut sim, wb_pos.x, 120);
    craft_and_wait(&mut sim, wb_pos, "wb_solar_panel", 100);
    walk_bh_near(&mut sim, fw_pos.x, 120);
    place_item_at(&mut sim, ItemId::SolarPanel, TilePos::new(fw_pos.x, sp.y - 1));
    step_n(&mut sim, 2);

    sim.active_blockhead_mut().inventory.add_item(ItemId::Coal, 99);
    craft_batch(&mut sim, ef_pos, "efn_steel_ingot_fast", 6);
    craft_batch(&mut sim, ef_pos, "efn_titanium_ingot", 17);

    // OilRefinery: raw Oil + Coal -> Epoxy (24), CarbonFiber (20), Fuel (16)
    sim.active_blockhead_mut().inventory.add_item(ItemId::Coal, 99);
    for _ in 0..3 {
        sim.active_blockhead_mut().inventory.add_item(ItemId::Oil, 40);
        craft_batch(&mut sim, ref_pos, "ref_epoxy", 8);
    }
    for _ in 0..2 {
        sim.active_blockhead_mut().inventory.add_item(ItemId::Oil, 50);
        craft_batch(&mut sim, ref_pos, "ref_carbon_fiber", 10);
    }
    sim.active_blockhead_mut().inventory.add_item(ItemId::Oil, 80);
    craft_batch(&mut sim, ref_pos, "ref_fuel", 8);
    sim.active_blockhead_mut().inventory.add_item(ItemId::Oil, 80);
    craft_batch(&mut sim, ref_pos, "ref_fuel", 8);

    // ElectricMetalworkBench -> 2 JetEngines; Press -> 10 CarbonFiberSheets
    craft_batch(&mut sim, emw_pos, "emw_jet_engine", 2);
    craft_batch(&mut sim, press_pos, "pr_carbon_fiber_sheet", 10);

    // CraftBench Lv1 -> Lv2 -> Lv3 -> Wings & Chassis -> Lv4 -> Jetpack!
    walk_bh_near(&mut sim, cb_pos.x, 120);
    sim.select_active_station(cb_pos).expect("open CB");
    assert_eq!(sim.upgrade_active_station().expect("CB Lv2"), 2);
    assert_eq!(sim.upgrade_active_station().expect("CB Lv3"), 3);
    craft_batch(&mut sim, cb_pos, "cb_carbon_fiber_wing", 2);
    craft_batch(&mut sim, cb_pos, "cb_jetpack_chassis", 1);
    sim.select_active_station(cb_pos).expect("reopen CB for Lv4");
    assert_eq!(sim.upgrade_active_station().expect("CB Lv4"), 4);
    assert_eq!(sim.counters().bench_tier, MAX_BENCH_TIER);
    craft_and_wait(&mut sim, cb_pos, "cb_jetpack", 150);
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::Jetpack), 1);

    // Ensure natural Day 1 -> Day 2 rollover occurred purely through stepping (ZERO set_time_of_day)
    if sim.counters().days_survived < 2 {
        // Put both BHs to sleep or step naturally until midnight rolls over
        let mut ticks = 0_usize;
        while sim.counters().days_survived < 2 && ticks < 3000 {
            sim.step(DT, ManualInput::default());
            ticks += 1;
        }
    }
    assert!(
        sim.counters().days_survived >= 2,
        "multi-day survival must naturally cross into Day 2+, got day {}",
        sim.counters().days_survived
    );

    // -------------------------------------------------------------------------
    // Phase 3: Real Jetpack Ascent to Real Generated Sky Island #0 & GoldChest Loot
    // -------------------------------------------------------------------------
    let Some(sky_chest_pos) = sim
        .world()
        .chests
        .keys()
        .copied()
        .filter(|pos| pos.y < sim.world().sky_island_floor_y)
        .min_by_key(|pos| sim.world().shortest_dx_i32(sp.x, pos.x).abs())
    else {
        panic!("Standard world must have generated Sky Island GoldChest");
    };

    let Some(jp_slot) = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::Jetpack)
    else {
        panic!("missing crafted Jetpack");
    };
    sim.equip_slot(jp_slot).expect("equip Jetpack");
    for _ in 0..6 {
        sim.refuel_jetpack().expect("refuel Jetpack");
    }
    assert!(sim.try_toggle_jetpack_flight().expect("engage flight"));

    // Fly straight up above the Sky Island first, then horizontally over to the landing pad
    let hover_y = (sky_chest_pos.y - 3) as f32;
    for _ in 0..200 {
        if sim.active_blockhead().y <= hover_y {
            break;
        }
        sim.step(
            DT,
            ManualInput {
                fly_up: true,
                ..ManualInput::default()
            },
        );
    }
    let land_x = (sky_chest_pos.x - 1) as f32 + 0.5;
    for _ in 0..240 {
        let dx = sim.world().shortest_dx(sim.active_blockhead().x, land_x);
        if dx.abs() < 0.3 {
            break;
        }
        let dir = if dx > 0.0 { 1.0 } else { -1.0 };
        let need_up = sim.active_blockhead().y > hover_y;
        sim.step(
            DT,
            ManualInput {
                dx: dir,
                fly_up: need_up,
                ..ManualInput::default()
            },
        );
    }
    // Disengage Jetpack and land cleanly on Sky Island grass
    assert!(!sim.try_toggle_jetpack_flight().expect("disengage flight"));
    step_n(&mut sim, 30);

    assert_eq!(
        sim.hud_snapshot().biome,
        Biome::SkyIsland,
        "Blockhead must have landed on real Floating Sky Island"
    );

    // Open and loot the real Sky Island GoldChest TimeCrystals
    sim.select_active_station(sky_chest_pos)
        .expect("open Sky Island GoldChest");
    let tc_slot = sim
        .chest_snapshot()
        .expect("sky chest snapshot")
        .slots
        .iter()
        .find(|s| s.item == ItemId::TimeCrystal)
        .expect("sky chest must contain TimeCrystals")
        .slot;
    sim.chest_transfer(tc_slot, false, 8)
        .expect("withdraw Sky Island TimeCrystals");
    assert!(sim.time_crystals() >= 8);

    // -------------------------------------------------------------------------
    // Phase 4: Save/Load Round-Trip & Verified Ranked evaluate_blockheads_run Score
    // -------------------------------------------------------------------------
    let saved = sim.to_save_json();
    let loaded = Simulation::from_save_json(&saved).expect("reload ranked Tier 4 save");

    let run = loaded.run_input();
    assert!(!run.custom_rules_enabled);
    assert!(loaded.hud_snapshot().ranked_eligible);
    assert!(run.days_survived >= 2);
    assert_eq!(run.bench_tier, 10);
    assert!(run.deepest_depth >= 12);
    assert!(run.blocks_mined >= 15);
    assert!(run.items_crafted >= 20);
    assert!(run.ores_smelted >= 25);
    assert_eq!(loaded.counters(), sim.counters());

    let eval = evaluate_blockheads_run(&run).expect("ranked evaluation must succeed");
    assert_eq!(eval.score, loaded.preview_score());
    assert_eq!(eval.stage_reached, run.days_survived);
    let expected_score = run.days_survived * 250
        + run.blocks_mined * 2
        + run.ores_smelted * 40
        + run.items_crafted * 35
        + run.deepest_depth * 15
        + run.mobs_defeated * 120
        + run.bench_tier * 300;
    assert_eq!(eval.score, expected_score);
    assert!(!contains_hangul(&eval.detail));
    let hud_json = serde_json::to_string(&loaded.hud_snapshot()).expect("serialize loaded HUD");
    assert!(!contains_hangul(&hud_json));
}

#[test]
fn t4_save_archive_v2_roundtrip_and_corruption_reject() {
    let mut sim = Simulation::new(404, CustomRules::standard());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();

    // Perform real actions before serializing
    craft_and_wait(&mut sim, sp, "portal_workbench", 40);
    let dig_pos = TilePos::new(sp.x + 2, sp.y + 1);
    sim.tap_tile(dig_pos.x, dig_pos.y, TapMode::Action);
    assert!(step_until(&mut sim, 100, |s| {
        s.world().tile_at(dig_pos.x, dig_pos.y) == TileId::Air
    }));

    let json = sim.to_save_json();
    assert!(json.len() < MAX_SAVE_JSON_BYTES);
    assert!(
        json.len() < 200_000,
        "RLE+base64 SaveArchive v2 for 384x160 world must stay compact (<200KB), got {} bytes",
        json.len()
    );

    let val: Value = serde_json::from_str(&json).expect("parse SaveArchive v2 JSON");
    assert_eq!(val["version"].as_u64(), Some(SAVE_ARCHIVE_VERSION as u64));
    assert_eq!(val["width"].as_u64(), Some(384));
    assert_eq!(val["height"].as_u64(), Some(160));

    let restored = Simulation::from_save_json(&json).expect("valid SaveArchive v2 roundtrip");
    assert_eq!(restored.world().seed, 404);
    assert_eq!(restored.counters(), sim.counters());
    assert!((restored.time_of_day() - sim.time_of_day()).abs() < 1e-5);
    assert_eq!(restored.preview_score(), sim.preview_score());
    assert_eq!(restored.world().tile_at(dig_pos.x, dig_pos.y), TileId::Air);

    // Exhaustive corruption & tamper rejection matrix
    assert!(matches!(Simulation::from_save_json(""), Err(SaveError::InvalidJson(_))));
    assert!(matches!(
        Simulation::from_save_json("{not json"),
        Err(SaveError::InvalidJson(_))
    ));
    assert!(matches!(
        Simulation::from_save_json(&json[..json.len() / 2]),
        Err(SaveError::InvalidJson(_))
    ));
    assert!(matches!(
        Simulation::from_save_json(&" ".repeat(MAX_SAVE_JSON_BYTES + 1)),
        Err(SaveError::TooLarge)
    ));

    let mut bad_ver = val.clone();
    bad_ver["version"] = serde_json::json!(1);
    assert_eq!(
        expect_save_err(&bad_ver.to_string()),
        SaveError::UnsupportedVersion(1)
    );

    let mut bad_dim = val.clone();
    bad_dim["width"] = serde_json::json!(192);
    bad_dim["height"] = serde_json::json!(128);
    assert!(matches!(
        Simulation::from_save_json(&bad_dim.to_string()),
        Err(SaveError::InvalidDimensions { .. })
    ));

    let mut bad_b64 = val.clone();
    bad_b64["tiles_rle_b64"] = serde_json::json!("AB=C");
    assert_eq!(
        expect_save_err(&bad_b64.to_string()),
        SaveError::InvalidBase64
    );

    let mut bad_rle = val.clone();
    bad_rle["tiles_rle_b64"] = serde_json::json!(base64_encode(&[0, 1]));
    assert_eq!(
        expect_save_err(&bad_rle.to_string()),
        SaveError::InvalidRle
    );

    let mut empty_roster = val.clone();
    empty_roster["blockheads"] = serde_json::json!([]);
    assert_eq!(
        expect_save_err(&empty_roster.to_string()),
        SaveError::InvalidRoster
    );

    let mut bad_active = val.clone();
    bad_active["active_blockhead"] = serde_json::json!(9);
    assert_eq!(
        expect_save_err(&bad_active.to_string()),
        SaveError::InvalidRoster
    );

    let mut over_queue = val.clone();
    let long_q: Vec<Value> = (0..=MAX_ACTION_QUEUE)
        .map(|_| serde_json::json!({ "kind": "move", "pos": { "x": 10, "y": 50 } }))
        .collect();
    over_queue["blockheads"][0]["action_queue"] = Value::Array(long_q);
    assert_eq!(
        expect_save_err(&over_queue.to_string()),
        SaveError::InvalidRoster
    );

    let mut cross_station = val.clone();
    cross_station["stations"] = serde_json::json!([{
        "pos": { "x": sp.x, "y": sp.y },
        "state": {
            "kind": "portal",
            "level": 1,
            "fuel_units": 0.0,
            "active_job": {
                "recipe_id": "cb_jetpack",
                "owner": 0,
                "total_secs": 5.0,
                "remaining_secs": 3.0,
                "paused_no_power": false,
                "paused_no_fuel": false
            },
            "queue": [],
            "completed_outputs": [],
            "sluice_counter": 0
        }
    }]);
    assert_eq!(
        expect_save_err(&cross_station.to_string()),
        SaveError::OutOfBounds("stations")
    );

    // Custom Rules ranked-lock tamper: free_trade=true with custom_rules_enabled=false still latches on load
    let mut latch_tamper = val.clone();
    latch_tamper["rules"]["free_trade"] = serde_json::json!(true);
    latch_tamper["rules"]["custom_rules_enabled"] = serde_json::json!(false);
    let tampered =
        Simulation::from_save_json(&latch_tamper.to_string()).expect("load tampered rules");
    assert!(tampered.rules().is_custom());
    assert!(!tampered.hud_snapshot().ranked_eligible);
    assert!(evaluate_blockheads_run(&tampered.run_input()).is_err());
}

// =============================================================================
// TIER 5: ADVERSARIAL HARDENING REGRESSION TESTS (GAP-1 .. GAP-8)
// =============================================================================

#[test]
fn t5_gap1_vehicle_death_ejects_occupant_and_saves_cleanly() {
    // 1. Handcar occupant killed by Dropbear
    {
        let mut sim = Simulation::new(5101, quarter_rules());
        sim.creatures_mut().clear();
        let sp = sim.world().spawn_portal_pos();
        let fy = sp.y + 1;
        clear_flat_strip(&mut sim, sp.x - 4, sp.x + 10, fy, 8);
        for x in (sp.x + 2)..=(sp.x + 6) {
            grant_and_place(&mut sim, ItemId::Rail, TilePos::new(x, fy - 1));
        }
        walk_bh_near(&mut sim, sp.x + 3, 60);
        sim.active_blockhead_mut()
            .inventory
            .add_item(ItemId::Handcar, 1);
        assert!(matches!(
            sim.try_board_or_exit_vehicle().expect("board handcar"),
            VehicleAction::Boarded {
                kind: VehicleKind::Handcar,
                ..
            }
        ));
        assert!(Simulation::from_save_json(&sim.to_save_json()).is_ok());

        sim.active_blockhead_mut().stats.health = 5.0;
        let bx = sim.active_blockhead().x;
        let by = sim.active_blockhead().y;
        let mut dropbear = Creature::spawn(
            CreatureId(9101),
            CreatureKind::Dropbear,
            bx + 0.3,
            by,
            None,
        );
        dropbear.perched = false;
        dropbear.attack_cooldown = 0.0;
        sim.creatures_mut().push(dropbear);
        let _ = sim.take_events();

        sim.step(DT, ManualInput::default());
        assert_eq!(sim.active_blockhead().activity, ActivityState::Dying);
        assert!(
            sim.transport()
                .vehicles
                .iter()
                .all(|v| v.occupants.is_empty()),
            "Handcar must eject dying occupant immediately"
        );
        let dying_t1 = sim
            .take_events()
            .into_iter()
            .filter(|ev| matches!(ev, DomainEvent::BlockheadDying { .. }))
            .count();
        assert_eq!(dying_t1, 1);

        let saved = sim.to_save_json();
        assert!(
            Simulation::from_save_json(&saved).is_ok(),
            "save after Handcar creature death must reload cleanly"
        );

        sim.step(DT, ManualInput::default());
        let dying_t2 = sim
            .take_events()
            .into_iter()
            .filter(|ev| matches!(ev, DomainEvent::BlockheadDying { .. }))
            .count();
        assert_eq!(
            dying_t2, 0,
            "second tick after Handcar death must emit 0 duplicate BlockheadDying events"
        );
    }

    // 2. WoodenBoat occupant killed by Dropbear
    {
        let mut sim = Simulation::new(5102, quarter_rules());
        sim.creatures_mut().clear();
        let sp = sim.world().spawn_portal_pos();
        let fy = sp.y + 1;
        clear_flat_strip(&mut sim, sp.x - 4, sp.x + 12, fy, 8);
        for x in (sp.x + 4)..=(sp.x + 10) {
            sim.world_mut().edit_tile(x, fy, TileId::Water);
            sim.world_mut().edit_tile(x, fy + 1, TileId::Water);
        }
        walk_bh_near(&mut sim, sp.x + 3, 60);
        sim.active_blockhead_mut()
            .inventory
            .add_item(ItemId::WoodenBoat, 1);
        assert!(matches!(
            sim.try_board_or_exit_vehicle().expect("board boat"),
            VehicleAction::Boarded {
                kind: VehicleKind::WoodenBoat,
                ..
            }
        ));
        assert!(Simulation::from_save_json(&sim.to_save_json()).is_ok());

        sim.active_blockhead_mut().stats.health = 5.0;
        let bx = sim.active_blockhead().x;
        let by = sim.active_blockhead().y;
        let mut dropbear = Creature::spawn(
            CreatureId(9102),
            CreatureKind::Dropbear,
            bx + 0.3,
            by,
            None,
        );
        dropbear.perched = false;
        dropbear.attack_cooldown = 0.0;
        sim.creatures_mut().push(dropbear);
        let _ = sim.take_events();

        sim.step(DT, ManualInput::default());
        assert_eq!(sim.active_blockhead().activity, ActivityState::Dying);
        assert!(
            sim.transport()
                .vehicles
                .iter()
                .all(|v| v.occupants.is_empty()),
            "WoodenBoat must eject dying occupant immediately"
        );
        let dying_t1 = sim
            .take_events()
            .into_iter()
            .filter(|ev| matches!(ev, DomainEvent::BlockheadDying { .. }))
            .count();
        assert_eq!(dying_t1, 1);

        let saved = sim.to_save_json();
        assert!(
            Simulation::from_save_json(&saved).is_ok(),
            "save after WoodenBoat creature death must reload cleanly"
        );

        sim.step(DT, ManualInput::default());
        let dying_t2 = sim
            .take_events()
            .into_iter()
            .filter(|ev| matches!(ev, DomainEvent::BlockheadDying { .. }))
            .count();
        assert_eq!(
            dying_t2, 0,
            "second tick after WoodenBoat death must emit 0 duplicate BlockheadDying events"
        );
    }
}

#[test]
fn t5_gap2_falling_creature_cannot_tunnel_roof_at_6x_sleep() {
    let mut sim = Simulation::new(42, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let base_y = sp.y + 1;
    let room_x = sp.x + 6;
    let roof_top_y = base_y + 8;
    let roof_bot_y = base_y + 9;
    let floor_y = base_y + 15;

    // Carve open air above the roof, seal a 2-block-thick Stone roof, and build an underground room below.
    for x in (room_x - 3)..=(room_x + 3) {
        for y in (roof_top_y - 8)..roof_top_y {
            sim.world_mut().edit_tile(x, y, TileId::Air);
        }
        sim.world_mut().edit_tile(x, roof_top_y, TileId::Stone);
        sim.world_mut().edit_tile(x, roof_bot_y, TileId::Stone);
        for y in (roof_bot_y + 1)..floor_y {
            let tile = if x == room_x - 3 || x == room_x + 3 {
                TileId::Stone
            } else {
                TileId::Air
            };
            sim.world_mut().edit_tile(x, y, tile);
        }
        sim.world_mut().edit_tile(x, floor_y, TileId::Stone);
    }

    {
        let bh = sim.active_blockhead_mut();
        bh.x = room_x as f32 + 0.5;
        bh.y = floor_y as f32;
        bh.vx = 0.0;
        bh.vy = 0.0;
        bh.stats.energy = 20.0;
        bh.clear_queue();
    }
    sim.sleep_active();
    step_n(&mut sim, 2);
    assert!(
        (sim.time_scale() - 6.0).abs() < 1e-4,
        "sole sleeping Blockhead must activate 6x sleep speed"
    );

    let troll_start_y = roof_top_y as f32 - 4.5;
    sim.creatures_mut().push(Creature::spawn(
        CreatureId(9201),
        CreatureKind::CaveTroll,
        room_x as f32 + 0.5,
        troll_start_y,
        None,
    ));

    for tick in 0..20 {
        sim.step(DT, ManualInput::default());
        let troll = sim.creatures().first().expect("CaveTroll alive");
        assert!(
            troll.y <= roof_top_y as f32 + 0.01,
            "tick {tick}: CaveTroll tunneled into 2-block Stone roof (y={}, roof_top_y={roof_top_y})",
            troll.y
        );
    }
    let final_troll = sim.creatures().first().expect("CaveTroll alive");
    assert!(
        (final_troll.y - roof_top_y as f32).abs() < 0.05,
        "CaveTroll must rest cleanly on top of the Stone roof at y={roof_top_y}, got y={}",
        final_troll.y
    );
    assert_eq!(final_troll.vy, 0.0);
}

#[test]
fn t5_gap3_canceled_mining_resets_activity_and_idle_energy_drain() {
    // Path A: WASD manual override during mining + 10s idle energy drain verification
    {
        let mut sim = Simulation::new(5301, quarter_rules());
        sim.creatures_mut().clear();
        let sp = sim.world().spawn_portal_pos();
        let fy = sp.y + 1;
        clear_flat_strip(&mut sim, sp.x - 8, sp.x + 8, fy, 6);
        let stone_pos = TilePos::new(sp.x + 2, fy - 1);
        sim.world_mut()
            .edit_tile(stone_pos.x, stone_pos.y, TileId::Stone);
        walk_bh_near(&mut sim, stone_pos.x - 1, 60);

        sim.tap_tile(stone_pos.x, stone_pos.y, TapMode::Action);
        assert!(step_until(&mut sim, 20, |s| matches!(
            s.active_blockhead().activity,
            ActivityState::Mining { .. }
        )));

        step_input_n(
            &mut sim,
            15,
            ManualInput {
                dx: -1.0,
                ..ManualInput::default()
            },
        );
        assert!(
            !matches!(sim.active_blockhead().activity, ActivityState::Mining { .. }),
            "manual WASD input must exit ActivityState::Mining"
        );

        sim.active_blockhead_mut().stats.energy = 100.0;
        sim.active_blockhead_mut().stats.hunger = 100.0;
        sim.active_blockhead_mut().stats.happiness = 100.0;
        step_n(&mut sim, 200); // 10.0s idle
        assert_eq!(sim.active_blockhead().activity, ActivityState::Idle);
        let energy_after = sim.active_blockhead().stats.energy;
        assert!(
            energy_after > 98.8,
            "idle energy after 10s must drain at ~0.08/s (~99.2), not 0.22/s (~97.8); got {energy_after}"
        );
    }

    // Path B: clear_queue_active mid-mining
    {
        let mut sim = Simulation::new(5302, quarter_rules());
        sim.creatures_mut().clear();
        let sp = sim.world().spawn_portal_pos();
        let fy = sp.y + 1;
        clear_flat_strip(&mut sim, sp.x - 6, sp.x + 6, fy, 6);
        let stone_pos = TilePos::new(sp.x + 2, fy - 1);
        sim.world_mut()
            .edit_tile(stone_pos.x, stone_pos.y, TileId::Stone);
        walk_bh_near(&mut sim, stone_pos.x - 1, 60);

        sim.tap_tile(stone_pos.x, stone_pos.y, TapMode::Action);
        assert!(step_until(&mut sim, 20, |s| matches!(
            s.active_blockhead().activity,
            ActivityState::Mining { .. }
        )));

        sim.clear_queue_active();
        assert_eq!(sim.active_blockhead().activity, ActivityState::Idle);
        step_n(&mut sim, 20);
        assert_eq!(sim.active_blockhead().activity, ActivityState::Idle);
    }

    // Path C: 2-BH concurrent mine where fast picker breaks the block under slow miner
    {
        let mut sim = Simulation::new(5303, quarter_rules());
        sim.creatures_mut().clear();
        let sp = sim.world().spawn_portal_pos();
        let fy = sp.y + 1;
        clear_flat_strip(&mut sim, sp.x - 6, sp.x + 8, fy, 6);

        sim.add_time_crystals(50);
        sim.active_blockhead_mut()
            .inventory
            .add_item(ItemId::Apple, 5);
        let bh1_idx = sim.warp_blockhead("FastMiner".to_owned(), 5304).expect("warp");

        let stone_pos = TilePos::new(sp.x + 3, fy - 1);
        sim.world_mut()
            .edit_tile(stone_pos.x, stone_pos.y, TileId::Stone);

        sim.select_blockhead(0);
        walk_bh_near(&mut sim, stone_pos.x - 1, 60);
        sim.select_blockhead(bh1_idx);
        sim.active_blockhead_mut()
            .inventory
            .add_item(ItemId::DiamondPickaxe, 1);
        walk_bh_near(&mut sim, stone_pos.x + 1, 60);

        sim.select_blockhead(0);
        sim.tap_tile(stone_pos.x, stone_pos.y, TapMode::Action);
        sim.select_blockhead(bh1_idx);
        sim.tap_tile(stone_pos.x, stone_pos.y, TapMode::Action);

        assert!(step_until(&mut sim, 60, |s| {
            s.world().tile_at(stone_pos.x, stone_pos.y) == TileId::Air
        }));
        step_n(&mut sim, 5);
        assert_eq!(
            sim.blockheads()[0].activity,
            ActivityState::Idle,
            "slower miner must return to Idle once target tile is broken by another Blockhead"
        );
        assert_eq!(sim.blockheads()[bh1_idx].activity, ActivityState::Idle);
    }
}

#[test]
fn t5_gap4_crowbar_tap_dismantles_stations_and_preserves_starter_portal() {
    let mut sim = Simulation::new(5401, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    clear_flat_strip(&mut sim, sp.x - 6, sp.x + 10, fy, 8);

    let wb_pos = TilePos::new(sp.x + 2, fy - 1);
    let chest_pos = TilePos::new(sp.x + 4, fy - 1);
    let portal2_pos = TilePos::new(sp.x + 6, fy - 1);
    grant_and_place(&mut sim, ItemId::Workbench, wb_pos);
    grant_and_place(&mut sim, ItemId::WoodChest, chest_pos);
    grant_and_place(&mut sim, ItemId::Portal, portal2_pos);

    // 1. Without Crowbar selected, tapping Workbench opens UseStation (preserving normal interaction)
    walk_bh_near(&mut sim, wb_pos.x - 1, 60);
    sim.active_blockhead_mut().selected_slot = None;
    sim.tap_tile(wb_pos.x, wb_pos.y, TapMode::Action);
    assert!(matches!(
        sim.active_blockhead().action_queue.front(),
        Some(QueuedAction::UseStation {
            station: StationKind::Workbench,
            ..
        })
    ));
    sim.clear_queue_active();

    // 2. With Crowbar selected, tapping Workbench, WoodChest, and secondary Portal enqueues & completes Mine
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::Crowbar, 1);
    let crowbar_slot = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::Crowbar)
        .expect("crowbar slot");
    sim.select_slot(crowbar_slot);

    for (target, expected_item) in [
        (wb_pos, ItemId::Workbench),
        (chest_pos, ItemId::WoodChest),
        (portal2_pos, ItemId::Portal),
    ] {
        let before_qty = sim.active_blockhead().inventory.count(expected_item);
        sim.tap_tile(target.x, target.y, TapMode::Action);
        assert!(
            matches!(
                sim.active_blockhead().action_queue.front(),
                Some(QueuedAction::Mine { pos }) if *pos == target
            ),
            "holding Crowbar must enqueue Mine on {expected_item:?}"
        );
        assert!(
            step_until(&mut sim, 120, |s| {
                s.world().tile_at(target.x, target.y) == TileId::Air
            }),
            "Crowbar tap must dismantle {expected_item:?}"
        );
        assert_eq!(
            sim.active_blockhead().inventory.count(expected_item),
            before_qty + 1
        );
    }

    // 3. Starter Spawn Portal remains irremovable even when tapped while holding Crowbar
    walk_bh_near(&mut sim, sp.x + 1, 60);
    let crowbar_slot = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::Crowbar)
        .expect("crowbar still in inventory");
    sim.select_slot(crowbar_slot);
    sim.tap_tile(sp.x, sp.y, TapMode::Action);
    assert!(
        matches!(
            sim.active_blockhead().action_queue.front(),
            Some(QueuedAction::UseStation {
                station: StationKind::Portal,
                ..
            })
        ),
        "starter Spawn Portal must open UseStation rather than Mine even with Crowbar"
    );
    step_n(&mut sim, 40);
    assert_eq!(sim.world().tile_at(sp.x, sp.y), TileId::Portal);
}

#[test]
fn t5_gap5_clear_queue_halts_concealed_elevator_motion() {
    let mut sim = Simulation::new(5501, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    clear_flat_strip(&mut sim, sp.x - 4, sp.x + 12, fy, 12);

    let ex = sp.x + 6;
    sim.set_time_of_day(0.5);
    for y in 0..(fy - 7) {
        sim.world_mut().edit_tile(ex - 1, y, TileId::Air);
    }
    // 2-tile entrance at fy-1..fy-2, concealed Stone shaft at fy-3..fy-6, ElevatorMotor at fy-7
    for y in (fy - 6)..=(fy - 3) {
        sim.world_mut().edit_tile(ex, y, TileId::Stone);
        sim.world_mut().edit_tile(ex + 1, y, TileId::Stone);
    }
    sim.world_mut()
        .edit_tile(ex, fy - 1, TileId::ElevatorShaft);
    sim.world_mut()
        .edit_tile(ex, fy - 2, TileId::ElevatorShaft);
    sim.world_mut()
        .edit_tile(ex, fy - 7, TileId::ElevatorMotor);
    sim.world_mut()
        .edit_tile(ex - 1, fy - 7, TileId::SolarPanel);
    for y in (fy - 6)..=(fy - 1) {
        sim.world_mut().set_elevator_shaft_at(ex, y, true);
    }
    step_n(&mut sim, 2);

    assert!(sim.world().is_concealed_elevator_shaft_at(ex, fy - 4));
    assert!(sim.world().elevator_powered_at(ex, fy - 4));

    walk_bh_near(&mut sim, ex - 1, 60);
    sim.tap_tile(ex + 1, fy - 7, TapMode::Action);
    assert!(
        step_until(&mut sim, 60, |s| {
            s.active_blockhead().activity == ActivityState::RidingElevator
                && s.active_blockhead().vy.abs() > 1.0
        }),
        "Blockhead must enter active motion inside concealed elevator shaft"
    );

    sim.clear_queue_active();
    assert_eq!(sim.active_blockhead().vy, 0.0);
    let y_at_stop = sim.active_blockhead().y;
    step_n(&mut sim, 10);
    assert_eq!(sim.active_blockhead().vy, 0.0);
    assert!(
        (sim.active_blockhead().y - y_at_stop).abs() < 1e-4,
        "concealed elevator must have zero vertical drift after clear_queue_active (before={y_at_stop}, after={})",
        sim.active_blockhead().y
    );
}

#[test]
fn t5_gap6_dropped_time_crystal_credits_wallet_and_relic_emits_event() {
    let mut sim = Simulation::new(5601, quarter_rules());
    sim.creatures_mut().clear();

    // Locate the North Pole GoldChest (x = 0) placed by world generation.
    let north_chest_y = (2..sim.world().height() as i32 - 2)
        .find(|&y| sim.world().tile_at(0, y) == TileId::GoldChest)
        .expect("North Pole GoldChest exists at x=0");
    let chest_pos = TilePos::new(0, north_chest_y);
    for y in (north_chest_y - 3)..north_chest_y {
        sim.world_mut().edit_tile(0, y, TileId::Air);
        sim.world_mut().edit_tile(1, y, TileId::Air);
    }
    sim.world_mut().edit_tile(1, north_chest_y, TileId::Air);
    sim.world_mut()
        .edit_tile(1, north_chest_y + 1, TileId::Stone);
    sim.world_mut()
        .edit_tile(0, north_chest_y + 1, TileId::Stone);

    {
        let bh = sim.active_blockhead_mut();
        bh.x = 1.5;
        bh.y = (north_chest_y + 1) as f32;
        bh.vx = 0.0;
        bh.vy = 0.0;
        bh.clear_queue();
        bh.inventory.add_item(ItemId::Crowbar, 1);
    }
    let crowbar_slot = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::Crowbar)
        .expect("crowbar slot");
    sim.select_slot(crowbar_slot);

    let tc_before = sim.time_crystals();
    let _ = sim.take_events();

    sim.tap_tile(chest_pos.x, chest_pos.y, TapMode::Action);
    assert!(step_until(&mut sim, 100, |s| {
        s.world().tile_at(chest_pos.x, chest_pos.y) == TileId::Air
    }));

    // Walk onto the broken chest tile to pick up dropped TimeCrystals and NorthPoleHat relic.
    sim.tap_tile(0, north_chest_y, TapMode::Action);
    step_n(&mut sim, 30);

    assert!(
        sim.time_crystals() > tc_before,
        "dropped TimeCrystal must credit sim.time_crystals() wallet (before={tc_before}, after={})",
        sim.time_crystals()
    );
    assert_eq!(
        sim.active_blockhead().inventory.count(ItemId::TimeCrystal),
        0,
        "TimeCrystal must never be trapped in inventory"
    );
    assert_eq!(
        sim.active_blockhead().inventory.count(ItemId::NorthPoleHat),
        1
    );
    assert!(
        sim.take_events()
            .into_iter()
            .any(|ev| matches!(ev, DomainEvent::RelicDiscovered { item: ItemId::NorthPoleHat })),
        "picking up dropped NorthPoleHat must emit DomainEvent::RelicDiscovered"
    );
}

#[test]
fn t5_gap7_full_inventory_creature_kill_drops_overflow_loot() {
    let mut sim = Simulation::new(5701, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    clear_flat_strip(&mut sim, sp.x - 4, sp.x + 8, fy, 8);

    // Fill all 8 base inventory slots with TitaniumSword + 7 distinct non-drop items
    let filler_items = [
        ItemId::TitaniumSword,
        ItemId::Dirt,
        ItemId::Stone,
        ItemId::Wood,
        ItemId::Sand,
        ItemId::Clay,
        ItemId::Flint,
        ItemId::Stick,
    ];
    {
        let bh = sim.active_blockhead_mut();
        for slot_idx in 0..bh.inventory.slots().len() {
            if let Some(st) = bh.inventory.slot(slot_idx) {
                let item = st.item;
                let qty = st.qty as u32;
                bh.inventory.consume_item(item, qty);
            }
        }
        for item in filler_items {
            assert_eq!(bh.inventory.add_item(item, 1), 0);
        }
        assert!(bh.inventory.slots().iter().all(Option::is_some));
        bh.selected_slot = bh.inventory.find_item_slot(ItemId::TitaniumSword);
    }

    let bx = sim.active_blockhead().x;
    let by = sim.active_blockhead().y;
    let mut troll = Creature::spawn(
        CreatureId(9701),
        CreatureKind::CaveTroll,
        bx + 1.0,
        by,
        None,
    );
    troll.hp = 10.0;
    sim.creatures_mut().push(troll);

    let _ = sim.take_events();
    sim.tap_tile((bx + 1.0).floor() as i32, (by - 0.5).floor() as i32, TapMode::Action);
    assert!(step_until(&mut sim, 40, |s| s.creatures().is_empty()));

    let dropped_items: Vec<ItemId> = sim
        .dropped_loot()
        .iter()
        .flat_map(|l| l.stacks.iter().map(|st| st.item))
        .collect();
    assert!(
        dropped_items.contains(&ItemId::Diamond),
        "overflow Diamond from CaveTroll kill must drop to ground, got {dropped_items:?}"
    );
    assert!(
        dropped_items.contains(&ItemId::GoldOre),
        "overflow GoldOre from CaveTroll kill must drop to ground, got {dropped_items:?}"
    );
    assert!(
        sim.take_events()
            .into_iter()
            .any(|ev| matches!(ev, DomainEvent::InventoryFull { .. })),
        "creature loot overflow must emit DomainEvent::InventoryFull"
    );
}

#[test]
fn t5_gap8_save_rejects_non_canonical_blockhead_id_and_warp_unique_ids() {
    let mut sim = Simulation::new(5801, quarter_rules());
    let valid_json = sim.to_save_json();

    // 1. Tamper 1-BH roster id from 0 to 1 -> must reject with SaveError::InvalidRoster
    let mut tampered: Value = serde_json::from_str(&valid_json).expect("valid json");
    tampered["blockheads"][0]["id"] = serde_json::json!(1);
    assert_eq!(
        expect_save_err(&tampered.to_string()),
        SaveError::InvalidRoster
    );

    // 2. Tamper out-of-range id >= MAX_BLOCKHEADS -> must reject with SaveError::InvalidRoster
    let mut oob_id: Value = serde_json::from_str(&valid_json).expect("valid json");
    oob_id["blockheads"][0]["id"] = serde_json::json!(MAX_BLOCKHEADS);
    assert_eq!(
        expect_save_err(&oob_id.to_string()),
        SaveError::InvalidRoster
    );

    // 3. Warping up to MAX_BLOCKHEADS produces unique canonical IDs and round-trips cleanly
    sim.add_time_crystals(2000);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::Apple, 99);
    for idx in 1..MAX_BLOCKHEADS {
        sim.warp_blockhead(format!("Explorer {}", idx + 1), 5801 + idx as u32)
            .expect("warp blockhead");
    }
    let ids: Vec<u8> = sim.blockheads().iter().map(|b| b.id.0).collect();
    assert_eq!(ids, vec![0, 1, 2, 3, 4]);
    let reloaded = Simulation::from_save_json(&sim.to_save_json()).expect("round-trip 5-BH save");
    let reloaded_ids: Vec<u8> = reloaded.blockheads().iter().map(|b| b.id.0).collect();
    assert_eq!(reloaded_ids, vec![0, 1, 2, 3, 4]);
}

// =============================================================================
// TIER 5 ROUND 2: ADVERSARIAL HARDENING REGRESSION TESTS (R2A-GAP-1 .. R2A-GAP-6)
// =============================================================================

#[test]
fn t5_r2_gap1_steam_generator_full_fuel_mine_chunks_dropped_loot_and_roundtrips_save() {
    let mut sim = Simulation::new(5901, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    clear_flat_strip(&mut sim, sp.x - 4, sp.x + 8, fy, 8);

    let gen_pos = TilePos::new(sp.x + 2, fy - 1);
    grant_and_place(&mut sim, ItemId::SteamGenerator, gen_pos);
    walk_bh_near(&mut sim, gen_pos.x - 1, 60);

    // Load the maximum legal fuel for all 3 fuel types: 3 * 999 -> 33 full/partial stacks (>32 cap).
    for fuel in [ItemId::Coal, ItemId::Charcoal, ItemId::Oil] {
        let mut loaded_total = 0_u32;
        while loaded_total < MAX_STEAM_GEN_FUEL_PER_KIND {
            let batch = (MAX_STEAM_GEN_FUEL_PER_KIND - loaded_total).min(MAX_STACK_SIZE as u32);
            assert_eq!(sim.active_blockhead_mut().inventory.add_item(fuel, batch), 0);
            let added = sim
                .load_steam_generator(gen_pos, fuel, batch)
                .expect("load legal fuel batch into SteamGenerator");
            assert_eq!(added, batch);
            loaded_total += added;
        }
    }
    assert!(
        Simulation::from_save_json(&sim.to_save_json()).is_ok(),
        "fully fueled SteamGenerator save must round-trip before mining"
    );

    // Fill all 8 base inventory slots with non-fuel fillers so all 33 fuel stacks remain in dropped_loot.
    let fillers = [
        ItemId::DiamondPickaxe,
        ItemId::Dirt,
        ItemId::Stone,
        ItemId::Wood,
        ItemId::Sand,
        ItemId::Clay,
        ItemId::Flint,
        ItemId::Stick,
    ];
    {
        let bh = sim.active_blockhead_mut();
        for slot_idx in 0..bh.inventory.slots().len() {
            if let Some(st) = bh.inventory.slot(slot_idx) {
                let item = st.item;
                let qty = st.qty as u32;
                bh.inventory.consume_item(item, qty);
            }
        }
        for item in fillers {
            assert_eq!(bh.inventory.add_item(item, 1), 0);
        }
        bh.selected_slot = bh.inventory.find_item_slot(ItemId::DiamondPickaxe);
    }

    sim.tap_tile(gen_pos.x, gen_pos.y, TapMode::Action);
    assert!(
        step_until(&mut sim, 120, |s| {
            s.world().tile_at(gen_pos.x, gen_pos.y) == TileId::Air
        }),
        "SteamGenerator must finish mining cleanly"
    );

    assert!(
        sim.dropped_loot().len() >= 2,
        "33 fuel stacks must be chunked across >= 2 DroppedLoot entries"
    );
    for loot in sim.dropped_loot() {
        assert!(
            loot.stacks.len() <= MAX_DROPPED_LOOT_STACKS,
            "every DroppedLoot must satisfy stacks.len() <= {MAX_DROPPED_LOOT_STACKS}, got {}",
            loot.stacks.len()
        );
        for st in &loot.stacks {
            assert!(st.qty >= 1 && st.qty <= st.item.max_stack().min(MAX_STACK_SIZE));
        }
    }

    for fuel in [ItemId::Coal, ItemId::Charcoal, ItemId::Oil] {
        let dropped_qty: u32 = sim
            .dropped_loot()
            .iter()
            .flat_map(|l| l.stacks.iter())
            .filter(|st| st.item == fuel)
            .map(|st| st.qty as u32)
            .sum();
        let inv_qty = sim.active_blockhead().inventory.count(fuel);
        assert_eq!(
            dropped_qty + inv_qty,
            MAX_STEAM_GEN_FUEL_PER_KIND,
            "zero {fuel:?} may be lost when mining a fully fueled SteamGenerator"
        );
    }

    let saved = sim.to_save_json();
    let reloaded = Simulation::from_save_json(&saved)
        .expect("SaveArchiveV2 must round-trip cleanly after mining a fully fueled SteamGenerator");
    assert_eq!(reloaded.dropped_loot().len(), sim.dropped_loot().len());
}

#[test]
fn t5_r2_gap2_crowbar_station_dismantle_refunds_jobs_and_resets_crafting_activity() {
    let mut sim = Simulation::new(5902, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    clear_flat_strip(&mut sim, sp.x - 6, sp.x + 12, fy, 8);

    // Warp BH 1 first so TC baseline is measured cleanly afterwards.
    sim.add_time_crystals(50);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::Apple, 5);
    let bh1_idx = sim
        .warp_blockhead("Dismantler".to_owned(), 59021)
        .expect("warp BH 1");

    // Place a Lv2 Workbench and queue wb_secondary_portal twice (active + queued) on BH 0.
    sim.select_blockhead(0);
    let wb_pos = TilePos::new(sp.x + 2, fy - 1);
    grant_and_place(&mut sim, ItemId::Workbench, wb_pos);
    sim.world_mut()
        .ensure_station(wb_pos, StationKind::Workbench)
        .level = 2;
    walk_bh_near(&mut sim, wb_pos.x - 1, 60);

    sim.add_time_crystals(500);
    let tc_before = sim.time_crystals();
    let stone_before = sim.active_blockhead().inventory.count(ItemId::Stone);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::Stone, 2);

    sim.select_active_station(wb_pos).expect("open Lv2 Workbench");
    assert!(matches!(
        sim.craft("wb_secondary_portal")
            .expect("queue first secondary portal")
            .status,
        CraftStatus::Queued { .. }
    ));
    assert!(matches!(
        sim.craft("wb_secondary_portal")
            .expect("queue second secondary portal")
            .status,
        CraftStatus::Queued { .. }
    ));
    assert_eq!(sim.time_crystals(), tc_before - 200);
    assert_eq!(
        sim.blockheads()[0].activity,
        ActivityState::Crafting {
            station: StationKind::Workbench
        }
    );

    // Fill BH 0's inventory completely with non-Stone fillers to verify overflow refund drops too.
    let fillers = [
        ItemId::Dirt,
        ItemId::Wood,
        ItemId::Sand,
        ItemId::Clay,
        ItemId::Flint,
        ItemId::Stick,
        ItemId::Coal,
        ItemId::Charcoal,
    ];
    {
        let bh0 = &mut sim.blockheads_mut()[0];
        for slot_idx in 0..bh0.inventory.slots().len() {
            if let Some(st) = bh0.inventory.slot(slot_idx) {
                let item = st.item;
                let qty = st.qty as u32;
                bh0.inventory.consume_item(item, qty);
            }
        }
        for item in fillers {
            assert_eq!(bh0.inventory.add_item(item, 1), 0);
        }
    }

    // BH 1 uses a Crowbar to dismantle the Workbench while BH 0's jobs are active/queued.
    sim.select_blockhead(bh1_idx);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::Crowbar, 1);
    let crowbar_slot = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::Crowbar)
        .expect("crowbar slot");
    sim.select_slot(crowbar_slot);
    walk_bh_near(&mut sim, wb_pos.x + 1, 60);
    sim.tap_tile(wb_pos.x, wb_pos.y, TapMode::Action);

    assert!(
        step_until(&mut sim, 120, |s| {
            s.world().tile_at(wb_pos.x, wb_pos.y) == TileId::Air
        }),
        "Crowbar must dismantle active Workbench"
    );

    // Verify full TC + ingredient refunds and clean ActivityState::Idle reset for BH 0.
    assert_eq!(
        sim.time_crystals(),
        tc_before,
        "all active + queued Time Crystals must be refunded on station dismantle"
    );
    let stone_in_inventories: u32 = sim
        .blockheads()
        .iter()
        .map(|b| b.inventory.count(ItemId::Stone))
        .sum();
    let stone_dropped: u32 = sim
        .dropped_loot()
        .iter()
        .flat_map(|l| l.stacks.iter())
        .filter(|st| st.item == ItemId::Stone)
        .map(|st| st.qty as u32)
        .sum();
    assert!(
        stone_in_inventories + stone_dropped >= stone_before + 2,
        "all active + queued Stone inputs must be refunded (inv={stone_in_inventories}, dropped={stone_dropped})"
    );
    assert!(sim.blockheads()[0].active_station.is_none());
    assert_eq!(
        sim.blockheads()[0].activity,
        ActivityState::Idle,
        "dismantling station must reset crafting Blockhead to Idle"
    );

    // Stepping and walking BH 0 away must never remain stuck in ActivityState::Crafting.
    step_n(&mut sim, 20);
    assert_eq!(sim.blockheads()[0].activity, ActivityState::Idle);
    sim.select_blockhead(0);
    sim.tap_tile(wb_pos.x + 4, fy - 1, TapMode::Action);
    assert!(step_until(&mut sim, 120, |s| {
        s.blockheads()[0].action_queue.is_empty()
    }));
    assert_eq!(sim.blockheads()[0].activity, ActivityState::Idle);
    assert!(Simulation::from_save_json(&sim.to_save_json()).is_ok());
}

#[test]
fn t5_r2_gap3_mining_out_of_reach_unreachable_and_exhaustion_reset_activity() {
    // Sub-case A: Pit-drop displacement -> !within_reach + TargetUnreachable with queued Move behind Mine
    {
        let mut sim = Simulation::new(5903, quarter_rules());
        sim.creatures_mut().clear();
        let sp = sim.world().spawn_portal_pos();
        let fy = sp.y + 1;
        clear_flat_strip(&mut sim, sp.x - 4, sp.x + 8, fy, 8);

        // Carve a 5-deep walled pit beneath sp.x + 1..=sp.x + 2 with a 1-thick Dirt bridge at fy.
        for y in (fy + 1)..=(fy + 5) {
            sim.world_mut().edit_tile(sp.x, y, TileId::Stone);
            sim.world_mut().edit_tile(sp.x + 1, y, TileId::Air);
            sim.world_mut().edit_tile(sp.x + 2, y, TileId::Air);
            sim.world_mut().edit_tile(sp.x + 3, y, TileId::Stone);
        }
        for x in sp.x..=(sp.x + 3) {
            sim.world_mut().edit_tile(x, fy + 6, TileId::Stone);
        }
        sim.world_mut().edit_tile(sp.x + 1, fy, TileId::Dirt);
        sim.world_mut().edit_tile(sp.x + 2, fy, TileId::Dirt);

        let target_stone = TilePos::new(sp.x + 3, fy - 2);
        sim.world_mut()
            .edit_tile(target_stone.x, target_stone.y, TileId::Stone);

        {
            let bh = sim.active_blockhead_mut();
            bh.x = (sp.x + 1) as f32 + 0.5;
            bh.y = fy as f32;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
            bh.selected_slot = None;
        }

        sim.tap_tile(target_stone.x, target_stone.y, TapMode::Action);
        assert!(step_until(&mut sim, 20, |s| {
            matches!(s.active_blockhead().activity, ActivityState::Mining { .. })
                && s.active_blockhead().work_progress > 0.0
        }));

        // Queue a Move on the pit floor behind the Mine action, then remove the bridge underneath BH 0.
        sim.tap_tile(sp.x + 2, fy + 5, TapMode::Action);
        sim.world_mut().edit_tile(sp.x + 1, fy, TileId::Air);
        sim.world_mut().edit_tile(sp.x + 2, fy, TileId::Air);
        let _ = sim.take_events();

        let mut got_unreachable = false;
        for _ in 0..80 {
            sim.step(DT, ManualInput::default());
            if sim
                .take_events()
                .into_iter()
                .any(|ev| matches!(ev, DomainEvent::TargetUnreachable { .. }))
            {
                got_unreachable = true;
                break;
            }
        }
        assert!(
            got_unreachable,
            "falling into unreachable walled pit must emit TargetUnreachable"
        );
        assert!(
            !matches!(sim.active_blockhead().activity, ActivityState::Mining { .. }),
            "TargetUnreachable abort must reset ActivityState::Mining, got {:?}",
            sim.active_blockhead().activity
        );
        assert_eq!(sim.active_blockhead().work_progress, 0.0);
        assert_eq!(sim.active_blockhead().work_target, None);

        assert!(step_until(&mut sim, 60, |s| {
            s.active_blockhead().action_queue.is_empty()
        }));
        assert_eq!(sim.active_blockhead().activity, ActivityState::Idle);
    }

    // Sub-case B: Mid-mine exhaustion (both passive and with held manual input) resets Mining -> Idle
    {
        let mut sim = Simulation::new(5904, quarter_rules());
        sim.creatures_mut().clear();
        let sp = sim.world().spawn_portal_pos();
        let fy = sp.y + 1;
        clear_flat_strip(&mut sim, sp.x - 4, sp.x + 6, fy, 6);

        let stone_pos = TilePos::new(sp.x + 2, fy - 1);
        sim.world_mut()
            .edit_tile(stone_pos.x, stone_pos.y, TileId::Stone);
        walk_bh_near(&mut sim, stone_pos.x - 1, 60);

        sim.tap_tile(stone_pos.x, stone_pos.y, TapMode::Action);
        assert!(step_until(&mut sim, 20, |s| {
            matches!(s.active_blockhead().activity, ActivityState::Mining { .. })
                && s.active_blockhead().work_progress > 0.0
        }));

        let wp_before = sim.active_blockhead().work_progress;
        sim.active_blockhead_mut().stats.energy = 0.0;
        sim.active_blockhead_mut().stats.happiness = 0.0;
        step_n(&mut sim, 10);
        assert_eq!(
            sim.active_blockhead().activity,
            ActivityState::Idle,
            "mid-mine exhaustion must reset ActivityState::Mining to Idle"
        );
        assert!((sim.active_blockhead().work_progress - wp_before).abs() < 1e-6);

        // Also verify held manual input while exhausted resets Mining -> Idle cleanly.
        sim.active_blockhead_mut().activity = ActivityState::Mining {
            tx: stone_pos.x,
            ty: stone_pos.y,
        };
        step_input_n(
            &mut sim,
            5,
            ManualInput {
                dx: 1.0,
                ..ManualInput::default()
            },
        );
        assert_eq!(
            sim.active_blockhead().activity,
            ActivityState::Idle,
            "exhausted Blockhead with manual input must also reset ActivityState::Mining to Idle"
        );
    }
}

#[test]
fn t5_r2_gap4_full_inventory_harvest_overflow_splits_into_valid_stacks_without_loss() {
    let mut sim = Simulation::new(5905, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    clear_flat_strip(&mut sim, sp.x - 4, sp.x + 8, fy, 26);

    let kx = sp.x + 2;
    let kelp_height = 22_i32;
    sim.world_mut().edit_tile(kx, fy, TileId::Sand);
    for dy in 1..=kelp_height {
        sim.world_mut().edit_tile(kx, fy - dy, TileId::Kelp);
    }
    walk_bh_near(&mut sim, kx - 1, 60);

    // Fill all 8 base inventory slots with SteelMachete (5x foliage yield) + 7 non-Kelp fillers.
    let fillers = [
        ItemId::SteelMachete,
        ItemId::Dirt,
        ItemId::Stone,
        ItemId::Wood,
        ItemId::Sand,
        ItemId::Clay,
        ItemId::Flint,
        ItemId::Stick,
    ];
    {
        let bh = sim.active_blockhead_mut();
        for slot_idx in 0..bh.inventory.slots().len() {
            if let Some(st) = bh.inventory.slot(slot_idx) {
                let item = st.item;
                let qty = st.qty as u32;
                bh.inventory.consume_item(item, qty);
            }
        }
        for item in fillers {
            assert_eq!(bh.inventory.add_item(item, 1), 0);
        }
        assert!(bh.inventory.slots().iter().all(Option::is_some));
        bh.selected_slot = bh.inventory.find_item_slot(ItemId::SteelMachete);
    }

    sim.tap_tile(kx, fy - 1, TapMode::Action);
    assert!(
        step_until(&mut sim, 80, |s| {
            s.world().tile_at(kx, fy - 1) != TileId::Kelp
        }),
        "Kelp column harvest must complete"
    );

    let expected_kelp = (kelp_height as u32) * 5; // 22 * 5 = 110 > MAX_STACK_SIZE (99)
    let inv_kelp = sim.active_blockhead().inventory.count(ItemId::Kelp);
    let dropped_kelp: u32 = sim
        .dropped_loot()
        .iter()
        .flat_map(|l| l.stacks.iter())
        .filter(|st| st.item == ItemId::Kelp)
        .map(|st| st.qty as u32)
        .sum();
    assert_eq!(
        inv_kelp + dropped_kelp,
        expected_kelp,
        "full-inventory harvest overflow >99 must split across multiple valid stacks without losing items"
    );
    let kelp_stack_count = sim
        .dropped_loot()
        .iter()
        .flat_map(|l| l.stacks.iter())
        .filter(|st| st.item == ItemId::Kelp)
        .count();
    assert_eq!(kelp_stack_count, 2, "110 Kelp must split into 2 stacks (99 + 11)");
    for loot in sim.dropped_loot() {
        assert!(loot.stacks.len() <= MAX_DROPPED_LOOT_STACKS);
        for st in &loot.stacks {
            assert!(st.qty >= 1 && st.qty <= st.item.max_stack().min(MAX_STACK_SIZE));
        }
    }
    assert!(Simulation::from_save_json(&sim.to_save_json()).is_ok());
}

#[test]
fn t5_r2_gap5_validated_save_extreme_vy_cannot_tunnel_solid_ceiling_or_floor() {
    let mut sim = Simulation::new(5906, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    let room_x = sp.x + 6;
    clear_flat_strip(&mut sim, room_x - 4, room_x + 4, fy, 10);

    // Build a 2-block-thick solid Stone ceiling at rows (fy - 4, fy - 3) with Air above fy - 4.
    for x in (room_x - 3)..=(room_x + 3) {
        sim.world_mut().edit_tile(x, fy - 5, TileId::Air);
        sim.world_mut().edit_tile(x, fy - 4, TileId::Stone);
        sim.world_mut().edit_tile(x, fy - 3, TileId::Stone);
        sim.world_mut().edit_tile(x, fy - 2, TileId::Air);
        sim.world_mut().edit_tile(x, fy - 1, TileId::Air);
        sim.world_mut().edit_tile(x, fy, TileId::Stone);
    }
    {
        let bh = sim.active_blockhead_mut();
        bh.x = room_x as f32 + 0.5;
        bh.y = fy as f32;
        bh.vx = 0.0;
        bh.vy = 0.0;
        bh.clear_queue();
    }

    // 1. Tamper validated save with extreme upward vy = -64.0 -> must clamp and never tunnel ceiling on tick 1.
    let mut save_val: Value = serde_json::from_str(&sim.to_save_json()).expect("valid save json");
    save_val["blockheads"][0]["vy"] = serde_json::json!(-64.0);
    let mut reloaded =
        Simulation::from_save_json(&save_val.to_string()).expect("save with vy=-64.0 reloads");
    assert!(
        reloaded.active_blockhead().vy >= -TERMINAL_VY - 1e-4,
        "loaded blockhead vy must be clamped to >= -TERMINAL_VY, got {}",
        reloaded.active_blockhead().vy
    );
    let min_allowed_y = (fy - 2) as f32 + BLOCKHEAD_HEIGHT - 0.01;
    for tick in 0..10 {
        reloaded.step(DT, ManualInput::default());
        assert!(
            reloaded.active_blockhead().y >= min_allowed_y,
            "tick {tick}: Blockhead tunneled upward into solid Stone ceiling (y={}, min_allowed_y={min_allowed_y})",
            reloaded.active_blockhead().y
        );
    }

    // 2. Direct in-memory extreme upward vy = -64.0 must be clamped & swept in physics without ceiling tunneling.
    {
        let bh = sim.active_blockhead_mut();
        bh.y = fy as f32;
        bh.vy = -64.0;
    }
    sim.step(DT, ManualInput::default());
    assert!(
        sim.active_blockhead().y >= min_allowed_y,
        "direct upward vy=-64.0 must not tunnel through 2-block Stone ceiling (y={}, min_allowed_y={min_allowed_y})",
        sim.active_blockhead().y
    );

    // 3. Direct extreme downward vy = 64.0 above a 1-thick Stone floor with Air below must never tunnel downward.
    for x in (room_x - 2)..=(room_x + 2) {
        sim.world_mut().edit_tile(x, fy + 1, TileId::Air);
        sim.world_mut().edit_tile(x, fy + 2, TileId::Air);
    }
    {
        let bh = sim.active_blockhead_mut();
        bh.y = fy as f32 - 0.1;
        bh.vy = 64.0;
    }
    sim.step(DT, ManualInput::default());
    assert!(
        sim.active_blockhead().y <= fy as f32 + 0.01,
        "extreme downward vy must not tunnel through 1-thick solid Stone floor (y={}, fy={fy})",
        sim.active_blockhead().y
    );
}

#[test]
fn t5_r2_gap6_regenerating_blockhead_cannot_eat_while_dying_can_revive() {
    let mut sim = Simulation::new(5907, quarter_rules());
    sim.creatures_mut().clear();

    // 1. Regenerating (dead) Blockhead must NOT consume food via select_slot / eat_from_slot.
    {
        let bh = sim.active_blockhead_mut();
        bh.activity = ActivityState::Regenerating;
        bh.regen_timer = 10.0;
        bh.inventory.add_item(ItemId::Apple, 8);
    }
    let apple_slot = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::Apple)
        .expect("apple slot");
    let before_regen = sim.active_blockhead().inventory.count(ItemId::Apple);
    let _ = sim.take_events();

    sim.select_slot(apple_slot);
    assert_eq!(
        sim.active_blockhead().inventory.count(ItemId::Apple),
        before_regen,
        "Regenerating Blockhead must not consume food on select_slot"
    );
    assert_eq!(sim.active_blockhead().activity, ActivityState::Regenerating);
    assert!(
        !sim.take_events()
            .into_iter()
            .any(|ev| matches!(ev, DomainEvent::FoodConsumed { .. })),
        "Regenerating Blockhead must not emit DomainEvent::FoodConsumed"
    );

    // 2. Dying Blockhead MUST still be able to consume food and revive cleanly.
    {
        let bh = sim.active_blockhead_mut();
        bh.activity = ActivityState::Dying;
        bh.stats.health = 0.0;
        bh.stats.death_bar = 50.0;
    }
    let apple_slot_dying = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::Apple)
        .expect("apple slot");
    let before_dying = sim.active_blockhead().inventory.count(ItemId::Apple);
    let _ = sim.take_events();

    sim.select_slot(apple_slot_dying);
    assert_eq!(
        sim.active_blockhead().inventory.count(ItemId::Apple),
        before_dying - 1,
        "Dying Blockhead must consume 1 Apple to revive"
    );
    assert_eq!(sim.active_blockhead().activity, ActivityState::Idle);
    assert!(sim.active_blockhead().stats.health > 0.0);
    assert_eq!(sim.active_blockhead().stats.death_bar, 100.0);
    let events = sim.take_events();
    assert!(
        events
            .iter()
            .any(|ev| matches!(ev, DomainEvent::FoodConsumed { .. })),
        "Dying revival must emit DomainEvent::FoodConsumed"
    );
    assert!(
        events
            .iter()
            .any(|ev| matches!(ev, DomainEvent::BlockheadRevived { .. })),
        "Dying revival must emit DomainEvent::BlockheadRevived"
    );
}

#[test]
fn t5_r3_gap1_jetpack_midair_mining_preserves_flight_and_mines_block() {
    let mut sim = Simulation::new(6001, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    clear_flat_strip(&mut sim, sp.x - 4, sp.x + 8, fy, 16);

    let target = TilePos::new(sp.x + 2, fy - 7);
    sim.world_mut().edit_tile(target.x, target.y, TileId::Stone);

    {
        let bh = sim.active_blockhead_mut();
        bh.x = (sp.x + 1) as f32 + 0.5;
        bh.y = fy as f32;
        bh.inventory.add_item(ItemId::Jetpack, 1);
        bh.inventory.add_item(ItemId::Fuel, 3);
        bh.inventory.add_item(ItemId::DiamondPickaxe, 1);
        bh.inventory.add_item(ItemId::Plank, 2);
    }
    let jp_slot = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::Jetpack)
        .expect("jetpack slot");
    sim.equip_slot(jp_slot).expect("equip Jetpack");
    sim.refuel_jetpack().expect("load fuel 1");
    sim.refuel_jetpack().expect("load fuel 2");
    assert!(sim.try_toggle_jetpack_flight().expect("engage flight"));

    // Ascend to hover directly alongside the floating Stone block.
    step_input_n(
        &mut sim,
        20,
        ManualInput {
            fly_up: true,
            ..ManualInput::default()
        },
    );
    let y_midair = sim.active_blockhead().y;
    let fuel_before = sim.active_blockhead().jetpack_fuel;
    assert_eq!(sim.active_blockhead().activity, ActivityState::Flying);
    assert!(
        y_midair < fy as f32 - 5.0,
        "expected mid-air hover well above floor, y={y_midair}, fy={fy}"
    );

    // Tap to mine the floating block while flying: must hover in Flying and finish mining it.
    sim.tap_tile(target.x, target.y, TapMode::Action);
    let mut mined = false;
    for tick in 0..80 {
        sim.step(DT, ManualInput::default());
        assert_eq!(
            sim.active_blockhead().activity,
            ActivityState::Flying,
            "tick {tick}: mid-air mining must preserve ActivityState::Flying"
        );
        assert!(
            (sim.active_blockhead().y - y_midair).abs() < 2.0,
            "tick {tick}: mid-air mining must not drop Blockhead out of sky (y={}, y_midair={y_midair})",
            sim.active_blockhead().y
        );
        if sim.world().tile_at(target.x, target.y) == TileId::Air {
            mined = true;
            break;
        }
    }
    assert!(mined, "floating Stone block must finish mining while hovering");
    assert_eq!(sim.active_blockhead().activity, ActivityState::Flying);
    assert!(
        sim.active_blockhead().jetpack_fuel < fuel_before,
        "hovering while mining must continue burning jetpack fuel"
    );

    // Mid-air placement must also preserve ActivityState::Flying.
    let plank_slot = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::Plank)
        .expect("plank slot");
    assert!(sim.select_slot_for_place(plank_slot));
    sim.tap_tile(target.x, target.y, TapMode::Place);
    assert!(step_until(&mut sim, 20, |s| {
        s.world().tile_at(target.x, target.y) == TileId::WoodPlank
    }));
    assert_eq!(sim.active_blockhead().activity, ActivityState::Flying);

    // Manual flight toggle off still exits Flying cleanly.
    assert_eq!(sim.try_toggle_jetpack_flight(), Ok(false));
    assert_eq!(sim.active_blockhead().activity, ActivityState::Idle);
}

#[test]
fn t5_r3_gap2_concealed_elevator_stop_routes_vertically_out_without_deadlock() {
    let mut sim = Simulation::new(6002, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    let sx = sp.x + 6;
    clear_flat_strip(&mut sim, sp.x - 4, sx + 8, fy, 14);

    // Powered ElevatorShaft column at sx with concealed solid Stone at fy - 4..=fy - 3.
    for y in (fy - 8)..=(fy - 1) {
        sim.world_mut().edit_tile(sx, y, TileId::ElevatorShaft);
        sim.world_mut().set_elevator_shaft_at(sx, y, true);
    }
    sim.world_mut().edit_tile(sx, fy - 8, TileId::ElevatorMotor);
    for y in 0..(fy - 8) {
        sim.world_mut().edit_tile(sx + 1, y, TileId::Air);
    }
    sim.world_mut().edit_tile(sx + 1, fy - 8, TileId::SolarPanel);

    for cy in [fy - 4, fy - 3] {
        sim.world_mut().edit_tile(sx, cy, TileId::Stone);
        sim.world_mut().set_elevator_shaft_at(sx, cy, true);
    }

    // Open top landing on the left at fy - 6 (floor at fy - 5) and open right corridor at fy - 3 (floor at fy - 2).
    for x in (sx - 4)..=(sx - 1) {
        sim.world_mut().edit_tile(x, fy - 5, TileId::Stone);
    }
    for x in (sx + 1)..=(sx + 4) {
        sim.world_mut().edit_tile(x, fy - 2, TileId::Stone);
        sim.world_mut().edit_tile(x, fy - 3, TileId::Air);
        sim.world_mut().edit_tile(x, fy - 4, TileId::Air);
    }
    sim.set_time_of_day(0.5);
    step_n(&mut sim, 4);
    assert!(sim.world().elevator_powered_at(sx, fy - 3));

    // Ride elevator from ground floor toward top landing and stop mid-shaft inside concealed Stone.
    {
        let bh = sim.active_blockhead_mut();
        bh.x = (sx - 2) as f32 + 0.5;
        bh.y = fy as f32;
        bh.clear_queue();
    }
    sim.tap_tile(sx - 2, fy - 6, TapMode::Action);
    assert!(
        step_until(&mut sim, 120, |s| {
            let bh = s.active_blockhead();
            bh.activity == ActivityState::RidingElevator
                && s.world().wrap_x(bh.x.floor() as i32) as i32 == sx
                && (bh.y - 0.1).floor() as i32 == fy - 3
        }),
        "Blockhead must ride powered elevator into concealed Stone cell"
    );

    sim.clear_queue_active();
    assert_eq!(sim.active_blockhead().activity, ActivityState::RidingElevator);

    // Tapping right corridor must route vertically via Elevator to an open exit first (never horizontal Walk out of Stone).
    let path = find_path(
        sim.world(),
        sx,
        fy - 3,
        sx + 3,
        fy - 3,
        0,
        MoveCapabilities::blockhead_default(),
    )
    .expect("path must route vertically out of concealed elevator to corridor");
    assert_eq!(
        path.first().map(|s| s.mode),
        Some(TraversalMode::Elevator),
        "first step out of concealed solid elevator cell must be TraversalMode::Elevator, got {path:?}"
    );

    sim.tap_tile(sx + 3, fy - 3, TapMode::Action);
    assert!(
        step_until(&mut sim, 160, |s| {
            let bh = s.active_blockhead();
            bh.action_queue.is_empty()
                && s.world().shortest_dx(bh.x, (sx + 3) as f32 + 0.5).abs() < 0.4
                && (bh.y - (fy - 2) as f32).abs() < 0.4
        }),
        "Blockhead must exit concealed elevator vertically and reach corridor without deadlock (pos=({:.2},{:.2}), act={:?})",
        sim.active_blockhead().x,
        sim.active_blockhead().y,
        sim.active_blockhead().activity
    );
    assert_ne!(sim.active_blockhead().activity, ActivityState::RidingElevator);

    // Sealed concealed shaft with no open exits must return None (no horizontal sidewalk leak).
    for y in (fy - 8)..=(fy - 1) {
        sim.world_mut().edit_tile(sx, y, TileId::Stone);
        sim.world_mut().set_elevator_shaft_at(sx, y, true);
    }
    sim.world_mut().edit_tile(sx, fy - 9, TileId::Stone);
    step_n(&mut sim, 2);
    assert_eq!(
        find_path(
            sim.world(),
            sx,
            fy - 3,
            sx + 3,
            fy - 3,
            0,
            MoveCapabilities::blockhead_default(),
        ),
        None,
        "sealed concealed elevator shaft with no open exits must return None"
    );
}

#[test]
fn t5_r3_gap3_aquatic_creatures_cannot_tunnel_solid_walls_from_validated_save() {
    let mut rules = quarter_rules();
    rules.time_speed = TimeSpeedPreset::Quad;
    let mut sim = Simulation::new(6003, rules);
    sim.creatures_mut().clear();

    let w = sim.world().width() as i32;
    let tank_y = sim.world().sea_level_y + 2;
    let wall_x = 35_i32;

    // 1. Horizontal 1-thick Stone dam separating two water tanks (plus wrap-seam dam at col 0).
    for x in (wall_x - 4)..=(wall_x + 4) {
        for y in (tank_y - 1)..=(tank_y + 5) {
            sim.world_mut().edit_tile(x, y, TileId::Water);
            if let Some(idx) = sim.world().tile_index(x, y) {
                sim.world_mut().fluid_level[idx] = MAX_FLUID;
                sim.world_mut().frozen_fluid[idx] = 0;
            }
        }
    }
    for y in (tank_y - 1)..=(tank_y + 5) {
        sim.world_mut().edit_tile(wall_x, y, TileId::Stone);
    }
    // Vertical 1-thick Stone floor separating upper & lower water tanks at col wall_x - 2.
    let floor_row = tank_y + 2;
    for x in (wall_x - 4)..=(wall_x - 1) {
        sim.world_mut().edit_tile(x, floor_row, TileId::Stone);
    }
    // Wrap-seam water basin with 1-thick Stone wall at col 0.
    for dx in -3..=3 {
        let wx = sim.world().wrap_x(dx) as i32;
        sim.world_mut().edit_tile(wx, tank_y, TileId::Water);
        if let Some(idx) = sim.world().tile_index(wx, tank_y) {
            sim.world_mut().fluid_level[idx] = MAX_FLUID;
            sim.world_mut().frozen_fluid[idx] = 0;
        }
    }
    sim.world_mut().edit_tile(0, tank_y, TileId::Stone);

    // Put active Blockhead to sleep so time_scale = 24x -> creature dt clamps to 0.25s.
    sim.sleep_active();
    assert!((sim.time_scale() - 24.0).abs() < 1e-3);

    sim.creatures_mut().push(Creature::spawn(
        CreatureId(9001),
        CreatureKind::Shark,
        (wall_x - 1) as f32 + 0.5,
        tank_y as f32 + 0.5,
        None,
    ));
    sim.creatures_mut().push(Creature::spawn(
        CreatureId(9002),
        CreatureKind::Fish,
        (wall_x - 1) as f32 + 0.5,
        tank_y as f32 + 0.5,
        None,
    ));
    sim.creatures_mut().push(Creature::spawn(
        CreatureId(9003),
        CreatureKind::Shark,
        (wall_x - 2) as f32 + 0.5,
        (floor_row - 1) as f32 + 0.5,
        None,
    ));
    sim.creatures_mut().push(Creature::spawn(
        CreatureId(9004),
        CreatureKind::Shark,
        (w - 1) as f32 + 0.8,
        tank_y as f32 + 0.5,
        None,
    ));

    // Tamper validated save with extreme TERMINAL_VY velocities on all aquatic creatures.
    let mut save_val: Value = serde_json::from_str(&sim.to_save_json()).expect("valid save json");
    save_val["creatures"][0]["vx"] = serde_json::json!(TERMINAL_VY);
    save_val["creatures"][1]["vx"] = serde_json::json!(TERMINAL_VY);
    save_val["creatures"][2]["vy"] = serde_json::json!(TERMINAL_VY);
    save_val["creatures"][3]["vx"] = serde_json::json!(TERMINAL_VY);

    let mut loaded =
        Simulation::from_save_json(&save_val.to_string()).expect("aquatic save must load cleanly");
    assert!(loaded.creatures()[0].vx <= 3.1 + 1e-4);
    assert!(loaded.creatures()[1].vx <= 1.3 + 1e-4);
    assert!(loaded.creatures()[2].vy <= 2.4 + 1e-4);
    assert!(loaded.creatures()[3].vx <= 3.1 + 1e-4);

    for tick in 0..10 {
        loaded.step(DT, ManualInput::default());
        assert!(
            loaded.creatures()[0].x < wall_x as f32,
            "tick {tick}: Shark tunneled horizontally through 1-thick Stone dam (x={})",
            loaded.creatures()[0].x
        );
        assert!(
            loaded.creatures()[1].x < wall_x as f32,
            "tick {tick}: Fish tunneled horizontally through 1-thick Stone dam (x={})",
            loaded.creatures()[1].x
        );
        assert!(
            loaded.creatures()[2].y < floor_row as f32,
            "tick {tick}: Shark tunneled vertically through 1-thick Stone floor (y={})",
            loaded.creatures()[2].y
        );
        assert!(
            loaded.creatures()[3].x > (w - 5) as f32,
            "tick {tick}: Shark tunneled across wrap-seam Stone wall at col 0 (x={})",
            loaded.creatures()[3].x
        );
    }

    // Direct in-memory velocity injection must also be clamped and substepped safely.
    loaded.creatures_mut()[0].x = (wall_x - 1) as f32 + 0.85;
    loaded.creatures_mut()[0].vx = 60.0;
    loaded.creatures_mut()[1].x = (wall_x - 1) as f32 + 0.85;
    loaded.creatures_mut()[1].vx = 60.0;
    loaded.creatures_mut()[2].y = (floor_row - 1) as f32 + 0.85;
    loaded.creatures_mut()[2].vy = 60.0;
    loaded.step(DT, ManualInput::default());
    assert!(loaded.creatures()[0].x < wall_x as f32);
    assert!(loaded.creatures()[1].x < wall_x as f32);
    assert!(loaded.creatures()[2].y < floor_row as f32);
}

#[test]
fn t5_r3_gap4_warp_blockhead_never_spawns_inside_solid_wall_beside_portal() {
    let mut sim = Simulation::new(6004, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    clear_flat_strip(&mut sim, sp.x - 5, sp.x + 6, fy, 8);

    // Build a 3-wide, 4-high solid Stone shelter wall directly east of the Spawn Portal.
    for x in (sp.x + 1)..=(sp.x + 3) {
        for y in (fy - 4)..=(fy - 1) {
            sim.world_mut().edit_tile(x, y, TileId::Stone);
        }
    }

    sim.add_time_crystals(1000);
    sim.active_blockhead_mut()
        .inventory
        .add_item(ItemId::Apple, 30);

    let assert_clear_aabb = |sim: &Simulation, idx: usize| {
        let bh = &sim.blockheads()[idx];
        let left_tx = (bh.x - BLOCKHEAD_HALF_W + 0.002).floor() as i32;
        let right_tx = (bh.x + BLOCKHEAD_HALF_W - 0.002).floor() as i32;
        let top_ty = (bh.y - BLOCKHEAD_HEIGHT + 0.002).floor() as i32;
        let bot_ty = (bh.y - 0.002).floor() as i32;
        for row in top_ty..=bot_ty {
            assert!(
                !sim.world().tile_at(left_tx, row).is_solid()
                    && !sim.world().tile_at(right_tx, row).is_solid(),
                "BH #{idx} spawned overlapping solid tile at ({:.2}, {:.2}), cols=({left_tx},{right_tx}), row={row}",
                bh.x,
                bh.y
            );
        }
    };

    for i in 2..=5 {
        let idx = sim
            .warp_blockhead(format!("WallSafe{i}"), 60040 + i)
            .expect("warp blockhead beside east wall");
        assert_clear_aabb(&sim, idx);
    }

    // Stepping BH #5 east into the wall must stop cleanly without zipping up onto the wall roof.
    sim.select_blockhead(4);
    step_input_n(
        &mut sim,
        10,
        ManualInput {
            dx: 1.0,
            ..ManualInput::default()
        },
    );
    assert!(
        (sim.active_blockhead().y - fy as f32).abs() < 0.05,
        "BH #5 must stay on ground floor instead of zipping through solid wall (y={}, fy={fy})",
        sim.active_blockhead().y
    );

    // Walls on BOTH east and west of the Spawn Portal must still spawn cleanly at portal center.
    let mut sim_both = Simulation::new(6005, quarter_rules());
    sim_both.creatures_mut().clear();
    let sp2 = sim_both.world().spawn_portal_pos();
    let fy2 = sp2.y + 1;
    clear_flat_strip(&mut sim_both, sp2.x - 4, sp2.x + 4, fy2, 8);
    for side in [sp2.x - 1, sp2.x + 1] {
        for y in (fy2 - 4)..=(fy2 - 1) {
            sim_both.world_mut().edit_tile(side, y, TileId::Stone);
        }
    }
    sim_both.add_time_crystals(1000);
    sim_both
        .active_blockhead_mut()
        .inventory
        .add_item(ItemId::Apple, 30);
    for i in 2..=5 {
        let idx = sim_both
            .warp_blockhead(format!("Centered{i}"), 60050 + i)
            .expect("warp blockhead between two walls");
        assert_clear_aabb(&sim_both, idx);
        assert!(
            (sim_both.blockheads()[idx].x - (sp2.x as f32 + 0.5)).abs() < 0.05,
            "expected portal center fallback when both sides walled"
        );
    }
}

#[test]
fn t5_r3_gap5_dropped_loot_at_max_cap_portal_chest_conversion_roundtrips_save() {
    let mut sim = Simulation::new(6006, CustomRules::standard());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    clear_flat_strip(&mut sim, sp.x - 4, sp.x + 6, fy, 8);

    // Store Diamond x 5 in shared portal_chest with no PortalChest tile placed in the world.
    assert!(
        sim.world_mut()
            .portal_chest
            .add_stack(ItemStack::new(ItemId::Diamond, 5))
            .is_none()
    );

    // Patch save to MAX_DROPPED_LOOT (4096) distinct valid entries + enable Custom Rules conversion.
    let mut save_val: Value = serde_json::from_str(&sim.to_save_json()).expect("valid save json");
    let w = sim.world().width();
    let h = sim.world().height();
    let mut entries = Vec::with_capacity(MAX_DROPPED_LOOT);
    for i in 0..MAX_DROPPED_LOOT {
        let x = ((i % w) as f32) + 0.5;
        let y = (2 + (i / w) % (h - 4)) as f32;
        entries.push(serde_json::json!({
            "x": x,
            "y": y,
            "stacks": [{ "item": "dirt", "qty": 1, "durability": null }]
        }));
    }
    save_val["dropped_loot"] = Value::Array(entries);
    save_val["rules"]["free_trade"] = serde_json::json!(true);

    let mut loaded = Simulation::from_save_json(&save_val.to_string())
        .expect("custom-rules portal_chest load at MAX_DROPPED_LOOT must succeed");
    assert!(
        loaded.dropped_loot().len() <= MAX_DROPPED_LOOT,
        "dropped_loot.len() must stay <= {MAX_DROPPED_LOOT}, got {}",
        loaded.dropped_loot().len()
    );
    for loot in loaded.dropped_loot() {
        assert!(loot.stacks.len() <= MAX_DROPPED_LOOT_STACKS);
    }
    let diamond_qty: u32 = loaded
        .dropped_loot()
        .iter()
        .flat_map(|l| l.stacks.iter())
        .filter(|st| st.item == ItemId::Diamond)
        .map(|st| st.qty as u32)
        .sum();
    let dirt_qty: u32 = loaded
        .dropped_loot()
        .iter()
        .flat_map(|l| l.stacks.iter())
        .filter(|st| st.item == ItemId::Dirt)
        .map(|st| st.qty as u32)
        .sum();
    assert_eq!(diamond_qty, 5, "portal_chest Diamonds must be preserved");
    assert_eq!(dirt_qty, MAX_DROPPED_LOOT as u32, "existing dropped Dirt must be preserved");

    // Immediate re-save -> re-load MUST succeed cleanly without OutOfBounds("dropped_loot").
    let roundtrip = Simulation::from_save_json(&loaded.to_save_json())
        .expect("save at MAX_DROPPED_LOOT after portal_chest conversion must round-trip cleanly");
    assert!(roundtrip.dropped_loot().len() <= MAX_DROPPED_LOOT);

    // Live simulation mining overflow at MAX_DROPPED_LOOT cap must also preserve cap and round-trip.
    let target = TilePos::new(sp.x + 2, fy - 1);
    loaded.world_mut().edit_tile(target.x, target.y, TileId::Stone);
    let fillers = [
        ItemId::DiamondPickaxe,
        ItemId::Wood,
        ItemId::Sand,
        ItemId::Clay,
        ItemId::Flint,
        ItemId::Stick,
        ItemId::Coal,
        ItemId::Charcoal,
    ];
    {
        let bh = loaded.active_blockhead_mut();
        bh.x = (sp.x + 1) as f32 + 0.5;
        bh.y = fy as f32;
        for slot_idx in 0..bh.inventory.slots().len() {
            if let Some(st) = bh.inventory.slot(slot_idx) {
                let item = st.item;
                let qty = st.qty as u32;
                bh.inventory.consume_item(item, qty);
            }
        }
        for item in fillers {
            assert_eq!(bh.inventory.add_item(item, 1), 0);
        }
        bh.selected_slot = bh.inventory.find_item_slot(ItemId::DiamondPickaxe);
    }
    loaded.tap_tile(target.x, target.y, TapMode::Action);
    assert!(step_until(&mut loaded, 80, |s| {
        s.world().tile_at(target.x, target.y) == TileId::Air
    }));
    assert!(loaded.dropped_loot().len() <= MAX_DROPPED_LOOT);
    for loot in loaded.dropped_loot() {
        assert!(loot.stacks.len() <= MAX_DROPPED_LOOT_STACKS);
    }
    let stone_qty: u32 = loaded
        .dropped_loot()
        .iter()
        .flat_map(|l| l.stacks.iter())
        .filter(|st| st.item == ItemId::Stone)
        .map(|st| st.qty as u32)
        .sum();
    assert!(
        stone_qty >= 1,
        "live overflow Stone drop at MAX_DROPPED_LOOT cap must be preserved"
    );
    let final_rt = Simulation::from_save_json(&loaded.to_save_json())
        .expect("live simulation at MAX_DROPPED_LOOT must round-trip cleanly");
    assert!(final_rt.dropped_loot().len() <= MAX_DROPPED_LOOT);
}

#[test]
fn t5_r4_gap1_concealed_elevator_nodes_transit_only_no_oscillation_or_wall_teleport() {
    let mut sim = Simulation::new(6101, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    let sx = sp.x + 6;
    clear_flat_strip(&mut sim, sp.x - 4, sx + 10, fy, 10);

    // Fill solid Stone underground below the surface corridor around the shaft.
    for x in (sx - 4)..=(sx + 8) {
        for y in fy..=(fy + 18) {
            sim.world_mut().edit_tile(x, y, TileId::Stone);
        }
    }

    // Build powered concealed elevator shaft in column sx through solid Stone (fy..=fy + 14).
    for y in fy..=(fy + 14) {
        sim.world_mut().set_elevator_shaft_at(sx, y, true);
    }
    sim.world_mut().edit_tile(sx, fy - 1, TileId::ElevatorMotor);
    for y in 0..(fy - 1) {
        sim.world_mut().edit_tile(sx - 1, y, TileId::Air);
    }
    sim.world_mut().edit_tile(sx - 1, fy - 1, TileId::SolarPanel);

    // Scenario A1: Buried DiamondOre inside solid rock within reach=2 of concealed shaft.
    let ore_pos = TilePos::new(sx + 2, fy + 10);
    sim.world_mut().edit_tile(ore_pos.x, ore_pos.y, TileId::DiamondOre);
    sim.set_time_of_day(0.5);
    step_n(&mut sim, 4);
    assert!(sim.world().elevator_powered_at(sx, fy + 10));

    // Direct find_path from surface above buried ore must never terminate in concealed rock.
    assert_eq!(
        find_path(
            sim.world(),
            ore_pos.x,
            fy - 1,
            ore_pos.x,
            ore_pos.y,
            2,
            MoveCapabilities::blockhead_default(),
        ),
        None,
        "concealed solid-rock elevator nodes must not satisfy within_reach or best_closest"
    );

    {
        let bh = sim.active_blockhead_mut();
        bh.x = (sx - 2) as f32 + 0.5;
        bh.y = fy as f32;
        bh.clear_queue();
    }
    let _ = sim.take_events();
    sim.tap_tile(ore_pos.x, ore_pos.y, TapMode::Action);

    let mut entered_elevator = false;
    let mut teleports_up = 0_u32;
    let mut saw_unreachable = false;
    for _ in 0..200 {
        let prev_y = sim.active_blockhead().y;
        sim.step(DT, ManualInput::default());
        let bh = sim.active_blockhead();
        if bh.activity == ActivityState::RidingElevator {
            entered_elevator = true;
        }
        if prev_y - bh.y > 2.0 {
            teleports_up += 1;
        }
        if sim
            .take_events()
            .iter()
            .any(|ev| matches!(ev, DomainEvent::TargetUnreachable { .. }))
        {
            saw_unreachable = true;
            break;
        }
    }
    assert!(saw_unreachable, "buried ore beside concealed shaft must emit TargetUnreachable");
    assert!(!entered_elevator, "Blockhead must not ride into concealed shaft for unreachable buried ore");
    assert_eq!(teleports_up, 0, "must have zero ride-down/teleport-up oscillations");
    assert!(sim.active_blockhead().action_queue.is_empty());
    assert_eq!(sim.world().tile_at(ore_pos.x, ore_pos.y), TileId::DiamondOre);

    // Scenario A2: Sealed underground vault beside concealed shaft must also emit TargetUnreachable without oscillation.
    for x in (sx + 2)..=(sx + 5) {
        for y in (fy + 14)..=(fy + 15) {
            sim.world_mut().edit_tile(x, y, TileId::Air);
        }
    }
    {
        let bh = sim.active_blockhead_mut();
        bh.x = (sx - 2) as f32 + 0.5;
        bh.y = fy as f32;
        bh.clear_queue();
    }
    let _ = sim.take_events();
    sim.tap_tile(sx + 3, fy + 15, TapMode::Action);
    let mut vault_unreachable = false;
    let mut vault_entered_elev = false;
    for _ in 0..200 {
        sim.step(DT, ManualInput::default());
        if sim.active_blockhead().activity == ActivityState::RidingElevator {
            vault_entered_elev = true;
        }
        if sim
            .take_events()
            .iter()
            .any(|ev| matches!(ev, DomainEvent::TargetUnreachable { .. }))
        {
            vault_unreachable = true;
            break;
        }
    }
    assert!(vault_unreachable, "sealed underground vault must emit TargetUnreachable");
    assert!(!vault_entered_elev, "sealed vault must not trigger concealed elevator oscillation");
    assert!(sim.active_blockhead().action_queue.is_empty());

    // Scenario C: Normal concealed-shaft transit to an open bottom landing & back up STILL works seamlessly.
    for x in sx..=(sx + 3) {
        sim.world_mut().edit_tile(x, fy + 13, TileId::Air);
        sim.world_mut().edit_tile(x, fy + 14, TileId::Air);
    }
    sim.world_mut().edit_tile(sx, fy + 13, TileId::ElevatorShaft);
    sim.world_mut().set_elevator_shaft_at(sx, fy + 13, true);
    sim.world_mut().edit_tile(sx, fy + 14, TileId::ElevatorShaft);
    sim.world_mut().set_elevator_shaft_at(sx, fy + 14, true);
    step_n(&mut sim, 2);

    {
        let bh = sim.active_blockhead_mut();
        bh.x = (sx - 2) as f32 + 0.5;
        bh.y = fy as f32;
        bh.clear_queue();
    }
    sim.tap_tile(sx + 2, fy + 14, TapMode::Action);
    assert!(
        step_until(&mut sim, 200, |s| {
            let bh = s.active_blockhead();
            bh.action_queue.is_empty()
                && s.world().shortest_dx(bh.x, (sx + 2) as f32 + 0.5).abs() < 0.4
                && (bh.y - (fy + 15) as f32).abs() < 0.4
        }),
        "Blockhead must ride DOWN through concealed rock to open bottom landing (pos=({:.2},{:.2}), act={:?})",
        sim.active_blockhead().x,
        sim.active_blockhead().y,
        sim.active_blockhead().activity
    );

    sim.tap_tile(sx - 2, fy - 1, TapMode::Action);
    assert!(
        step_until(&mut sim, 200, |s| {
            let bh = s.active_blockhead();
            bh.action_queue.is_empty()
                && s.world().shortest_dx(bh.x, (sx - 2) as f32 + 0.5).abs() < 0.4
                && (bh.y - fy as f32).abs() < 0.4
        }),
        "Blockhead must ride UP through concealed rock back to open surface (pos=({:.2},{:.2}), act={:?})",
        sim.active_blockhead().x,
        sim.active_blockhead().y,
        sim.active_blockhead().activity
    );

    // Scenario B: Completely sealed concealed shaft must emit TargetUnreachable without wall-teleportation.
    let mut sim_sealed = Simulation::new(6102, quarter_rules());
    sim_sealed.creatures_mut().clear();
    let sp2 = sim_sealed.world().spawn_portal_pos();
    let fy2 = sp2.y + 1;
    let sx2 = sp2.x + 6;
    let h2 = sim_sealed.world().height() as i32;
    clear_flat_strip(&mut sim_sealed, sp2.x - 4, sx2 + 8, fy2, 10);

    // Seal entire column sx2 and both side walls sx2 - 1, sx2 + 1.
    for x in (sx2 - 1)..=(sx2 + 1) {
        for y in 1..(h2 - 1) {
            sim_sealed.world_mut().edit_tile(x, y, TileId::Stone);
        }
    }
    // Power concealed shaft via concealed wire through sx2 - 1 from SolarPanel at sx2 - 2.
    for y in 0..(fy2 - 1) {
        sim_sealed.world_mut().edit_tile(sx2 - 2, y, TileId::Air);
    }
    sim_sealed.world_mut().edit_tile(sx2 - 2, fy2 - 1, TileId::SolarPanel);
    sim_sealed.world_mut().set_wire_at(sx2 - 1, fy2 - 1, true);
    sim_sealed.world_mut().edit_tile(sx2, fy2 - 1, TileId::ElevatorMotor);
    for y in fy2..=(fy2 + 10) {
        sim_sealed.world_mut().edit_tile(sx2, y, TileId::Stone);
        sim_sealed.world_mut().set_elevator_shaft_at(sx2, y, true);
    }
    // Re-seal ElevatorMotor row above with Stone so no open top landing exists.
    sim_sealed.world_mut().edit_tile(sx2, fy2 - 2, TileId::Stone);
    // Sealed room across the stone wall on another row.
    for x in (sx2 + 2)..=(sx2 + 4) {
        sim_sealed.world_mut().edit_tile(x, fy2 + 4, TileId::Air);
        sim_sealed.world_mut().edit_tile(x, fy2 + 5, TileId::Air);
        sim_sealed.world_mut().edit_tile(x, fy2 + 6, TileId::Stone);
    }
    sim_sealed.set_time_of_day(0.5);
    step_n(&mut sim_sealed, 4);
    assert!(sim_sealed.world().elevator_powered_at(sx2, fy2 + 2));

    assert_eq!(
        find_path(
            sim_sealed.world(),
            sx2,
            fy2 + 2,
            sx2 + 3,
            fy2 + 5,
            2,
            MoveCapabilities::blockhead_default(),
        ),
        None,
        "sealed concealed shaft must return None instead of best_closest solid cell"
    );

    {
        let bh = sim_sealed.active_blockhead_mut();
        bh.x = sx2 as f32 + 0.5;
        bh.y = (fy2 + 3) as f32;
        bh.vx = 0.0;
        bh.vy = 0.0;
        bh.activity = ActivityState::RidingElevator;
        bh.clear_queue();
    }
    let _ = sim_sealed.take_events();
    sim_sealed.tap_tile(sx2 + 3, fy2 + 5, TapMode::Action);
    let mut sealed_unreachable = false;
    for _ in 0..40 {
        sim_sealed.step(DT, ManualInput::default());
        if sim_sealed
            .take_events()
            .iter()
            .any(|ev| matches!(ev, DomainEvent::TargetUnreachable { .. }))
        {
            sealed_unreachable = true;
            break;
        }
    }
    assert!(sealed_unreachable, "sealed concealed shaft tap must emit TargetUnreachable");
    assert_eq!(
        sim_sealed.world().wrap_x(sim_sealed.active_blockhead().x.floor() as i32) as i32,
        sx2,
        "Blockhead must NOT teleport through solid Stone wall out of sealed shaft (pos=({:.2},{:.2}))",
        sim_sealed.active_blockhead().x,
        sim_sealed.active_blockhead().y
    );
    assert!(
        (sim_sealed.active_blockhead().y - (fy2 + 3) as f32).abs() < 0.1,
        "Blockhead must remain at sealed shaft row instead of wall-teleporting"
    );
}

#[test]
fn t5_r4_gap2_portal_teleport_regen_respawn_and_rail_vehicle_never_softlock_under_roof() {
    let assert_clear_aabb = |sim: &Simulation, idx: usize, context: &str| {
        let bh = &sim.blockheads()[idx];
        let left_tx = sim.world().wrap_x((bh.x - BLOCKHEAD_HALF_W + 0.002).floor() as i32) as i32;
        let right_tx = sim.world().wrap_x((bh.x + BLOCKHEAD_HALF_W - 0.002).floor() as i32) as i32;
        let top_ty = (bh.y - BLOCKHEAD_HEIGHT + 0.002).floor() as i32;
        let bot_ty = (bh.y - 0.002).floor() as i32;
        for row in top_ty..=bot_ty {
            assert!(
                !sim.world().tile_at(left_tx, row).is_solid()
                    && !sim.world().tile_at(right_tx, row).is_solid(),
                "{context}: BH #{idx} overlaps solid at ({:.2}, {:.2}), cols=({left_tx},{right_tx}), row={row}",
                bh.x,
                bh.y
            );
        }
    };

    // 1. Secondary Portal teleport under 1-block solid roof (plus wrap-seam portal and fully boxed portal).
    let mut sim = Simulation::new(6103, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    let dest = TilePos::new(sp.x + 8, sp.y);
    clear_flat_strip(&mut sim, sp.x - 4, dest.x + 6, fy, 8);
    sim.world_mut().edit_tile(dest.x, dest.y, TileId::Portal);
    sim.world_mut().edit_tile(dest.x, dest.y - 1, TileId::Stone);

    sim.select_active_station(sp).expect("open Spawn Portal");
    sim.teleport_active_to_portal(dest)
        .expect("teleport to roofed secondary portal");
    assert_clear_aabb(&sim, 0, "secondary portal teleport under 1-block roof");

    let _ = sim.take_events();
    sim.tap_tile(dest.x + 3, sp.y, TapMode::Action);
    assert!(
        step_until(&mut sim, 80, |s| {
            s.active_blockhead().action_queue.is_empty()
                && s.world()
                    .shortest_dx(s.active_blockhead().x, (dest.x + 3) as f32 + 0.5)
                    .abs()
                    < 0.4
        }),
        "Blockhead must walk unobstructed after teleporting to roofed secondary portal"
    );
    assert!(
        !sim.take_events()
            .iter()
            .any(|ev| matches!(ev, DomainEvent::TargetUnreachable { .. })),
        "roofed secondary portal arrival must not emit TargetUnreachable"
    );

    // Wrap-seam secondary portal at x = 0 with solid roof and east wall -> wraps cleanly to w - 1.
    let w = sim.world().width() as i32;
    let seam_portal = TilePos::new(0, sp.y);
    for dx in -3..=3 {
        let wx = sim.world().wrap_x(dx) as i32;
        sim.world_mut().edit_tile(wx, fy, TileId::Stone);
        for dy in 1..=5 {
            sim.world_mut().edit_tile(wx, fy - dy, TileId::Air);
        }
    }
    sim.world_mut().edit_tile(0, sp.y, TileId::Portal);
    sim.world_mut().edit_tile(0, sp.y - 1, TileId::Stone);
    sim.world_mut().edit_tile(1, sp.y, TileId::Stone);
    sim.world_mut().edit_tile(1, sp.y - 1, TileId::Stone);

    {
        let bh = sim.active_blockhead_mut();
        bh.x = sp.x as f32 + 0.5;
        bh.y = fy as f32;
        bh.clear_queue();
    }
    sim.select_active_station(sp).expect("reopen Spawn Portal");
    sim.teleport_active_to_portal(seam_portal)
        .expect("teleport to wrap-seam roofed portal");
    assert_clear_aabb(&sim, 0, "wrap-seam roofed portal teleport");
    assert!(
        sim.active_blockhead().x > (w - 3) as f32,
        "east-walled roofed seam portal must wrap west to w-1, got x={}",
        sim.active_blockhead().x
    );
    sim.tap_tile(w - 3, sp.y, TapMode::Action);
    assert!(
        step_until(&mut sim, 60, |s| {
            s.active_blockhead().action_queue.is_empty()
                && s.world()
                    .shortest_dx(s.active_blockhead().x, (w - 3) as f32 + 0.5)
                    .abs()
                    < 0.4
        }),
        "Blockhead must walk west unobstructed after wrap-seam roofed portal teleport"
    );

    // Fully boxed-in roof + both side walls secondary portal falls back via eject_from_solid_slab.
    for dx in [-1_i32, 1] {
        sim.world_mut().edit_tile(dest.x + dx, dest.y, TileId::Stone);
        sim.world_mut().edit_tile(dest.x + dx, dest.y - 1, TileId::Stone);
    }
    {
        let bh = sim.active_blockhead_mut();
        bh.x = sp.x as f32 + 0.5;
        bh.y = fy as f32;
        bh.clear_queue();
    }
    sim.select_active_station(sp).expect("reopen Spawn Portal for boxed test");
    sim.teleport_active_to_portal(dest)
        .expect("teleport to fully boxed portal");
    assert_clear_aabb(&sim, 0, "fully boxed portal eject_from_solid_slab fallback");

    // 2. Regenerating -> Idle respawn under 1-block solid roof at Spawn Portal.
    sim.world_mut().edit_tile(sp.x, sp.y - 1, TileId::Stone);
    {
        let bh = sim.active_blockhead_mut();
        bh.activity = ActivityState::Regenerating;
        bh.regen_timer = 0.04;
        bh.clear_queue();
    }
    let _ = sim.take_events();
    step_n(&mut sim, 4);
    assert_eq!(sim.active_blockhead().activity, ActivityState::Idle);
    assert!(
        sim.take_events()
            .iter()
            .any(|ev| matches!(ev, DomainEvent::BlockheadRegenerated { .. })),
        "expected BlockheadRegenerated event"
    );
    assert_clear_aabb(&sim, 0, "Regenerating -> Idle respawn under 1-block roof");

    sim.tap_tile(sp.x + 3, sp.y, TapMode::Action);
    assert!(
        step_until(&mut sim, 80, |s| {
            s.active_blockhead().action_queue.is_empty()
                && s.world()
                    .shortest_dx(s.active_blockhead().x, (sp.x + 3) as f32 + 0.5)
                    .abs()
                    < 0.4
        }),
        "Blockhead must walk unobstructed after regenerating at roofed Spawn Portal"
    );
    assert!(
        !sim.take_events()
            .iter()
            .any(|ev| matches!(ev, DomainEvent::TargetUnreachable { .. })),
        "regenerating at roofed Spawn Portal must not soft-lock movement"
    );

    // 3. Rail vehicle deploy, execute_place, parked boarding, and dismount under 1-block solid roof.
    let mut sim_rail = Simulation::new(6104, quarter_rules());
    sim_rail.creatures_mut().clear();
    let rsp = sim_rail.world().spawn_portal_pos();
    let rfy = rsp.y + 1;
    clear_flat_strip(&mut sim_rail, rsp.x - 4, rsp.x + 8, rfy, 8);

    let rail_x = rsp.x + 1;
    let rail_y = rfy - 1;
    sim_rail.world_mut().edit_tile(rail_x, rail_y, TileId::Rail);
    sim_rail.world_mut().edit_tile(rail_x, rail_y - 1, TileId::Stone);
    {
        let bh = sim_rail.active_blockhead_mut();
        bh.x = rsp.x as f32 + 0.5;
        bh.y = rfy as f32;
        bh.inventory.add_item(ItemId::Handcar, 1);
        bh.inventory.add_item(ItemId::SteamLocomotive, 1);
        bh.selected_slot = bh.inventory.find_item_slot(ItemId::Handcar);
    }

    // Direct deploy via try_board_or_exit_vehicle must reject low-ceiling rail without consuming Handcar.
    assert_eq!(
        sim_rail.try_board_or_exit_vehicle(),
        Err(TransportError::RailRequiredForTrain)
    );
    assert_eq!(sim_rail.active_blockhead().inventory.count(ItemId::Handcar), 1);
    assert!(sim_rail.transport().vehicles.is_empty());

    // Place mode deploy via execute_place must also reject low-ceiling rail without consuming Handcar.
    let hc_slot = sim_rail
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::Handcar)
        .expect("Handcar slot");
    assert!(sim_rail.select_slot_for_place(hc_slot));
    sim_rail.tap_tile(rail_x, rail_y, TapMode::Place);
    step_n(&mut sim_rail, 10);
    assert_eq!(sim_rail.active_blockhead().inventory.count(ItemId::Handcar), 1);
    assert!(sim_rail.transport().vehicles.is_empty());

    // SteamLocomotive must also be rejected under low-ceiling rail.
    let loco_slot = sim_rail
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::SteamLocomotive)
        .expect("SteamLocomotive slot");
    sim_rail.active_blockhead_mut().selected_slot = Some(loco_slot);
    assert_eq!(
        sim_rail.try_board_or_exit_vehicle(),
        Err(TransportError::RailRequiredForTrain)
    );
    assert_eq!(
        sim_rail.active_blockhead().inventory.count(ItemId::SteamLocomotive),
        1
    );

    // Removing the ceiling allows clean deploy + exit; re-placing the ceiling blocks boarding the parked vehicle.
    sim_rail.world_mut().edit_tile(rail_x, rail_y - 1, TileId::Air);
    sim_rail.active_blockhead_mut().selected_slot = Some(hc_slot);
    assert!(matches!(
        sim_rail.try_board_or_exit_vehicle(),
        Ok(VehicleAction::Boarded {
            kind: VehicleKind::Handcar,
            ..
        })
    ));
    assert!(matches!(
        sim_rail.try_board_or_exit_vehicle(),
        Ok(VehicleAction::Exited {
            kind: VehicleKind::Handcar,
            ..
        })
    ));
    assert_clear_aabb(&sim_rail, 0, "clean rail dismount");

    // Move aside, place solid ceiling over the parked Handcar, and verify boarding it is rejected.
    sim_rail.active_blockhead_mut().x = rsp.x as f32 + 0.5;
    sim_rail.world_mut().edit_tile(rail_x, rail_y - 1, TileId::Stone);
    assert_eq!(
        sim_rail.try_board_or_exit_vehicle(),
        Err(TransportError::RailRequiredForTrain)
    );

    // Defensive dismount ejection: if a solid roof appears above a mounted rider, exiting ejects cleanly.
    sim_rail.world_mut().edit_tile(rail_x, rail_y - 1, TileId::Air);
    assert!(matches!(
        sim_rail.try_board_or_exit_vehicle(),
        Ok(VehicleAction::Boarded {
            kind: VehicleKind::Handcar,
            ..
        })
    ));
    sim_rail.world_mut().edit_tile(rail_x, rail_y - 1, TileId::Stone);
    assert!(matches!(
        sim_rail.try_board_or_exit_vehicle(),
        Ok(VehicleAction::Exited {
            kind: VehicleKind::Handcar,
            ..
        })
    ));
    assert_clear_aabb(&sim_rail, 0, "defensive dismount ejection under solid ceiling");
    let _ = sim_rail.take_events();
    sim_rail.tap_tile(rsp.x + 4, rail_y, TapMode::Action);
    assert!(
        step_until(&mut sim_rail, 80, |s| {
            s.active_blockhead().action_queue.is_empty()
                && s.world()
                    .shortest_dx(s.active_blockhead().x, (rsp.x + 4) as f32 + 0.5)
                    .abs()
                    < 0.4
        }),
        "Blockhead must walk unobstructed after defensive vehicle dismount ejection"
    );
}

#[test]
fn t5_r4_gap3_jetpack_flight_queued_sleep_exits_cleanly_without_fuel_burn_or_idle_overwrite() {
    let mut sim = Simulation::new(6105, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    clear_flat_strip(&mut sim, sp.x - 4, sp.x + 6, fy, 8);

    let bed_pos = TilePos::new(sp.x + 1, fy - 1);
    sim.world_mut().edit_tile(bed_pos.x, bed_pos.y, TileId::WoodBed);

    {
        let bh = sim.active_blockhead_mut();
        bh.x = sp.x as f32 + 0.5;
        bh.y = fy as f32;
        bh.stats.energy = 40.0;
        bh.inventory.add_item(ItemId::Jetpack, 1);
        bh.jetpack_fuel = 0.01;
        bh.jetpack_wear_accum = 0.0;
    }
    let jp_slot = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::Jetpack)
        .expect("Jetpack slot");
    sim.equip_slot(jp_slot).expect("equip Jetpack");
    assert_eq!(sim.try_toggle_jetpack_flight(), Ok(true));
    assert_eq!(sim.active_blockhead().activity, ActivityState::Flying);

    // Queue Bed Sleep via tap_tile while flying with low fuel (0.01) and step 1 tick.
    sim.tap_tile(bed_pos.x, bed_pos.y, TapMode::Action);
    sim.step(DT, ManualInput::default());

    assert_eq!(
        sim.active_blockhead().activity,
        ActivityState::Sleeping { on_bed: true },
        "queued bed sleep during jetpack flight must stay Sleeping without Idle overwrite"
    );
    assert!(
        (sim.active_blockhead().jetpack_fuel - 0.01).abs() < 1e-6,
        "transitioning out of Flying into Sleeping must not burn jetpack fuel, got {}",
        sim.active_blockhead().jetpack_fuel
    );
    assert!(
        sim.active_blockhead().jetpack_wear_accum.abs() < 1e-6,
        "transitioning out of Flying into Sleeping must not accumulate jetpack wear"
    );
    assert!(
        sim.active_blockhead().stats.energy > 40.0,
        "bed sleep must recover energy on the same tick"
    );

    // Also verify queued Meditate during low-fuel flight stays Meditating with zero fuel burn.
    assert_eq!(sim.try_toggle_jetpack_flight(), Ok(true));
    assert_eq!(sim.active_blockhead().activity, ActivityState::Flying);
    sim.active_blockhead_mut()
        .action_queue
        .push_back(QueuedAction::Meditate);
    sim.step(DT, ManualInput::default());

    assert_eq!(
        sim.active_blockhead().activity,
        ActivityState::Meditating,
        "queued meditate during jetpack flight must stay Meditating without Idle overwrite"
    );
    assert!(
        (sim.active_blockhead().jetpack_fuel - 0.01).abs() < 1e-6,
        "transitioning out of Flying into Meditating must not burn jetpack fuel, got {}",
        sim.active_blockhead().jetpack_fuel
    );
}

#[test]
fn t5_r5_gap1_concealed_elevator_transit_only_blocks_midrock_interactions_and_teleports() {
    let aabb_overlaps_solid = |sim: &Simulation, x: f32, y: f32| -> bool {
        let left_tx = sim.world().wrap_x((x - BLOCKHEAD_HALF_W + 0.002).floor() as i32) as i32;
        let right_tx = sim.world().wrap_x((x + BLOCKHEAD_HALF_W - 0.002).floor() as i32) as i32;
        let top_ty = (y - BLOCKHEAD_HEIGHT + 0.002).floor() as i32;
        let bot_ty = (y - 0.002).floor() as i32;
        (top_ty..=bot_ty).any(|row| {
            sim.world().tile_at(left_tx, row).is_solid()
                || sim.world().tile_at(right_tx, row).is_solid()
        })
    };

    // Part 1 & 2: Legal powered concealed elevator shaft with open top surface, open bottom landing,
    // and sealed vault behind solid Stone wall at sx + 1.
    let mut sim = Simulation::new(8401, quarter_rules());
    sim.creatures_mut().clear();
    let sp = sim.world().spawn_portal_pos();
    let fy = sp.y + 1;
    let sx = sp.x + 6;
    clear_flat_strip(&mut sim, sp.x - 4, sx + 10, fy, 10);

    for x in (sx - 4)..=(sx + 8) {
        for y in fy..=(fy + 18) {
            sim.world_mut().edit_tile(x, y, TileId::Stone);
        }
    }
    for y in fy..=(fy + 14) {
        sim.world_mut().set_elevator_shaft_at(sx, y, true);
    }
    sim.world_mut().edit_tile(sx, fy - 1, TileId::ElevatorMotor);
    for y in 0..(fy - 1) {
        sim.world_mut().edit_tile(sx - 1, y, TileId::Air);
    }
    sim.world_mut().edit_tile(sx - 1, fy - 1, TileId::SolarPanel);

    // Open bottom landing at (sx..=sx + 3, fy + 13..=fy + 14)
    for x in sx..=(sx + 3) {
        sim.world_mut().edit_tile(x, fy + 13, TileId::Air);
        sim.world_mut().edit_tile(x, fy + 14, TileId::Air);
    }
    sim.world_mut().edit_tile(sx, fy + 13, TileId::ElevatorShaft);
    sim.world_mut().set_elevator_shaft_at(sx, fy + 13, true);
    sim.world_mut().edit_tile(sx, fy + 14, TileId::ElevatorShaft);
    sim.world_mut().set_elevator_shaft_at(sx, fy + 14, true);

    // Sealed vault behind solid Stone wall at sx + 1:
    // - TreasureChest with 5 Diamonds at (sx + 2, fy + 6)
    // - Air + Dodo at (sx + 2, fy + 5)
    // - Buried AppleLeaves at (sx + 2, fy + 7)
    // - Workbench at (sx + 2, fy + 4), WoodDoor at (sx + 2, fy + 8), SteamGenerator at (sx - 2, fy + 6),
    //   TradePortal at (sx - 2, fy + 5), Portal at (sx - 2, fy + 7), WoodBed at (sx - 2, fy + 4)
    let chest_pos = TilePos::new(sx + 2, fy + 6);
    let vault_air = TilePos::new(sx + 2, fy + 5);
    let leaves_pos = TilePos::new(sx + 2, fy + 7);
    let wb_pos = TilePos::new(sx + 2, fy + 4);
    let door_pos = TilePos::new(sx + 2, fy + 8);
    let gen_pos = TilePos::new(sx - 2, fy + 6);
    let tp_pos = TilePos::new(sx - 2, fy + 5);
    let portal_pos = TilePos::new(sx - 2, fy + 7);
    let bed_pos = TilePos::new(sx - 2, fy + 4);

    sim.world_mut()
        .edit_tile(chest_pos.x, chest_pos.y, TileId::TreasureChest);
    let mut vault_chest = ChestState::new(ChestKind::Treasure);
    assert!(vault_chest.add_stack(ItemStack::new(ItemId::Diamond, 5)).is_none());
    sim.world_mut().chests.insert(chest_pos, vault_chest);
    sim.world_mut().edit_tile(vault_air.x, vault_air.y, TileId::Air);
    sim.world_mut().edit_tile(leaves_pos.x, leaves_pos.y, TileId::AppleLeaves);
    sim.world_mut().edit_tile(wb_pos.x, wb_pos.y, TileId::Workbench);
    sim.world_mut().edit_tile(door_pos.x, door_pos.y, TileId::WoodDoor);
    sim.world_mut().edit_tile(gen_pos.x, gen_pos.y, TileId::SteamGenerator);
    sim.world_mut().edit_tile(tp_pos.x, tp_pos.y, TileId::TradePortal);
    sim.world_mut().edit_tile(portal_pos.x, portal_pos.y, TileId::Portal);
    sim.world_mut().edit_tile(bed_pos.x, bed_pos.y, TileId::WoodBed);

    sim.creatures_mut().push(Creature::spawn(
        CreatureId(9501),
        CreatureKind::Dodo,
        vault_air.x as f32 + 0.5,
        (vault_air.y + 1) as f32,
        None,
    ));

    sim.set_time_of_day(0.5);
    step_n(&mut sim, 4);
    assert!(sim.world().elevator_powered_at(sx, fy + 6));

    // 1. Direct find_path from concealed solid cell (sx, fy + 6) to sealed (sx + 2, fy + 6) with reach = 2
    //    must NOT return Some([]) — it must return None.
    assert_eq!(
        find_path(
            sim.world(),
            sx,
            fy + 6,
            chest_pos.x,
            chest_pos.y,
            2,
            MoveCapabilities::blockhead_default(),
        ),
        None,
        "find_path from concealed solid cell must never shortcut to Some([])"
    );

    // 2. Ride legally from the surface toward the open bottom landing, then pause mid-shaft in solid Stone.
    {
        let bh = sim.active_blockhead_mut();
        bh.x = (sx - 2) as f32 + 0.5;
        bh.y = fy as f32;
        bh.clear_queue();
        bh.inventory.add_item(ItemId::Torch, 2);
        bh.inventory.add_item(ItemId::Coal, 2);
        bh.inventory.add_item(ItemId::Wood, 8);
        bh.inventory.add_item(ItemId::Handcar, 1);
        bh.inventory.add_item(ItemId::PassengerCar, 1);
    }
    sim.tap_tile(sx + 2, fy + 14, TapMode::Action);
    assert!(
        step_until(&mut sim, 120, |s| {
            let bh = s.active_blockhead();
            bh.activity == ActivityState::RidingElevator
                && s.world().wrap_x(bh.x.floor() as i32) as i32 == sx
                && (bh.y - 0.1).floor() as i32 == fy + 6
                && aabb_overlaps_solid(s, bh.x, bh.y)
        }),
        "Blockhead must legally ride into concealed solid Stone at row fy + 6"
    );
    sim.clear_queue_active();
    let mid_x = sim.active_blockhead().x;
    let mid_y = sim.active_blockhead().y;
    assert_eq!(sim.active_blockhead().activity, ActivityState::RidingElevator);
    assert!(aabb_overlaps_solid(&sim, mid_x, mid_y));

    // 2a. Cannot loot sealed TreasureChest via tap_tile or chest_transfer.
    let _ = sim.take_events();
    sim.tap_tile(chest_pos.x, chest_pos.y, TapMode::Action);
    step_n(&mut sim, 6);
    assert!(
        sim.take_events()
            .iter()
            .any(|ev| matches!(ev, DomainEvent::TargetUnreachable { .. })),
        "tapping sealed TreasureChest mid-elevator must emit TargetUnreachable"
    );
    assert_eq!(sim.active_blockhead().active_station, None);
    // Even if active_station was pre-populated to chest_pos, chest_transfer must still reject while embedded.
    sim.active_blockhead_mut().active_station = Some(ActiveStation {
        kind: StationKind::Chest,
        pos: chest_pos,
    });
    assert_eq!(
        sim.chest_transfer(0, false, 5),
        Err(StorageError::OutOfReach)
    );
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::Diamond), 0);
    sim.close_station_active();

    // 2b. Cannot place Torch through solid Stone wall.
    let torches_before = sim.active_blockhead().inventory.count(ItemId::Torch);
    let torch_slot = sim
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::Torch)
        .expect("Torch slot");
    assert!(sim.select_slot_for_place(torch_slot));
    let _ = sim.take_events();
    sim.tap_tile(vault_air.x, vault_air.y, TapMode::Place);
    step_n(&mut sim, 6);
    assert!(
        sim.take_events()
            .iter()
            .any(|ev| matches!(ev, DomainEvent::TargetUnreachable { .. })),
        "placing Torch through solid Stone mid-elevator must emit TargetUnreachable"
    );
    assert_eq!(sim.world().tile_at(vault_air.x, vault_air.y), TileId::Air);
    assert_eq!(
        sim.active_blockhead().inventory.count(ItemId::Torch),
        torches_before
    );

    // 2c. Cannot attack/kill Dodo through solid Stone wall.
    let _ = sim.take_events();
    sim.tap_tile(vault_air.x, vault_air.y, TapMode::Action);
    step_n(&mut sim, 20);
    assert!(
        sim.take_events()
            .iter()
            .any(|ev| matches!(ev, DomainEvent::TargetUnreachable { .. })),
        "attacking Dodo through solid Stone mid-elevator must emit TargetUnreachable"
    );
    assert_eq!(sim.creatures().len(), 1, "Dodo behind Stone wall must survive");
    assert_eq!(sim.active_blockhead().inventory.count(ItemId::RawMeat), 0);

    // 2d. Direct station/door/generator/trade/portal/vehicle APIs all reject while embedded in solid rock.
    assert_eq!(
        sim.select_active_station(wb_pos),
        Err(CraftError::StationOutOfRange)
    );
    assert!(!sim.toggle_door_at(door_pos));
    assert_eq!(
        sim.load_steam_generator(gen_pos, ItemId::Coal, 1),
        Err(PowerError::OutOfReach)
    );
    assert_eq!(
        sim.try_board_or_exit_vehicle(),
        Err(TransportError::BlockheadUnavailable)
    );
    assert_eq!(
        sim.couple_train_car(VehicleId(1), ItemId::PassengerCar),
        Err(TransportError::BlockheadUnavailable)
    );
    assert_eq!(
        sim.refuel_vehicle(VehicleId(1), ItemId::Coal, 1),
        Err(TransportError::OutOfReach)
    );
    assert_eq!(
        sim.train_cargo_transfer(VehicleId(1), 0, true, 1),
        Err(StorageError::OutOfReach)
    );
    // Pre-populated station/portal/trade handles must also reject while embedded.
    sim.active_blockhead_mut().active_station = Some(ActiveStation {
        kind: StationKind::Workbench,
        pos: wb_pos,
    });
    assert_eq!(
        sim.craft("wb_woodwork_bench"),
        Err(CraftError::StationOutOfRange)
    );
    assert_eq!(
        sim.upgrade_active_station(),
        Err(CraftError::StationOutOfRange)
    );
    sim.active_blockhead_mut().active_station = Some(ActiveStation {
        kind: StationKind::TradePortal,
        pos: tp_pos,
    });
    assert_eq!(
        sim.trade_buy(ItemId::Stone, 1),
        Err(TradeError::PortalOutOfRange)
    );
    assert_eq!(
        sim.trade_sell(ItemId::Wood, 1),
        Err(TradeError::PortalOutOfRange)
    );
    sim.active_blockhead_mut().active_station = Some(ActiveStation {
        kind: StationKind::Portal,
        pos: portal_pos,
    });
    assert_eq!(
        sim.teleport_active_to_portal(sp),
        Err(CraftError::StationOutOfRange)
    );
    sim.close_station_active();

    // 2e. Tapping buried AppleLeaves within reach = 2 emits TargetUnreachable with ZERO surface teleport
    //     and never enters ActivityState::Mining.
    let _ = sim.take_events();
    sim.tap_tile(leaves_pos.x, leaves_pos.y, TapMode::Action);
    step_n(&mut sim, 6);
    assert!(
        sim.take_events()
            .iter()
            .any(|ev| matches!(ev, DomainEvent::TargetUnreachable { .. })),
        "tapping buried AppleLeaves mid-elevator must emit TargetUnreachable"
    );
    assert!(
        (sim.active_blockhead().y - mid_y).abs() < 1e-4,
        "tapping buried tile must NOT teleport to surface: expected y={mid_y:.2}, got {:.2}",
        sim.active_blockhead().y
    );
    assert_eq!(sim.active_blockhead().activity, ActivityState::RidingElevator);
    assert_eq!(
        sim.world().tile_at(leaves_pos.x, leaves_pos.y),
        TileId::AppleLeaves
    );

    // 2f. Tapping sealed WoodBed behind Stone wall emits TargetUnreachable without entering Sleeping.
    let _ = sim.take_events();
    sim.tap_tile(bed_pos.x, bed_pos.y, TapMode::Action);
    step_n(&mut sim, 6);
    assert!(
        sim.take_events()
            .iter()
            .any(|ev| matches!(ev, DomainEvent::TargetUnreachable { .. })),
        "tapping sealed WoodBed behind Stone mid-elevator must emit TargetUnreachable"
    );
    assert_eq!(sim.active_blockhead().activity, ActivityState::RidingElevator);
    assert!((sim.active_blockhead().y - mid_y).abs() < 1e-4);

    // 4. Positive control: tapping the open bottom landing from mid-shaft rides vertically out cleanly,
    //    allows normal interaction once out of solid rock, and rides cleanly back to the surface.
    let bottom_wb = TilePos::new(sx + 3, fy + 14);
    sim.world_mut()
        .edit_tile(bottom_wb.x, bottom_wb.y, TileId::Workbench);
    sim.tap_tile(sx + 2, fy + 14, TapMode::Action);
    assert!(
        step_until(&mut sim, 160, |s| {
            let bh = s.active_blockhead();
            bh.action_queue.is_empty()
                && s.world().shortest_dx(bh.x, (sx + 2) as f32 + 0.5).abs() < 0.4
                && (bh.y - (fy + 15) as f32).abs() < 0.4
                && !aabb_overlaps_solid(s, bh.x, bh.y)
        }),
        "positive control: Blockhead must ride vertically out to open bottom landing (pos=({:.2},{:.2}), act={:?})",
        sim.active_blockhead().x,
        sim.active_blockhead().y,
        sim.active_blockhead().activity
    );
    assert_eq!(
        sim.select_active_station(bottom_wb),
        Ok(StationKind::Workbench),
        "positive control: station interaction must succeed once out of concealed rock"
    );
    sim.close_station_active();
    sim.tap_tile(sx - 2, fy - 1, TapMode::Action);
    assert!(
        step_until(&mut sim, 220, |s| {
            let bh = s.active_blockhead();
            bh.action_queue.is_empty()
                && s.world().shortest_dx(bh.x, (sx - 2) as f32 + 0.5).abs() < 0.4
                && (bh.y - fy as f32).abs() < 0.4
                && !aabb_overlaps_solid(s, bh.x, bh.y)
        }),
        "positive control: Blockhead must ride vertically back up to surface"
    );

    // Part 3: Completely sealed concealed shaft (Scenario B) — tapping reach = 2 tile AND voluntary
    // sleep_active/meditate_active/try_toggle_jetpack_flight must reject with ZERO wall-teleport escape.
    let mut sim_sealed = Simulation::new(6102, quarter_rules());
    sim_sealed.creatures_mut().clear();
    let sp2 = sim_sealed.world().spawn_portal_pos();
    let fy2 = sp2.y + 1;
    let sx2 = sp2.x + 6;
    let h2 = sim_sealed.world().height() as i32;
    clear_flat_strip(&mut sim_sealed, sp2.x - 4, sx2 + 8, fy2, 10);

    for x in (sx2 - 1)..=(sx2 + 1) {
        for y in 1..(h2 - 1) {
            sim_sealed.world_mut().edit_tile(x, y, TileId::Stone);
        }
    }
    for y in 0..(fy2 - 1) {
        sim_sealed.world_mut().edit_tile(sx2 - 2, y, TileId::Air);
    }
    sim_sealed
        .world_mut()
        .edit_tile(sx2 - 2, fy2 - 1, TileId::SolarPanel);
    sim_sealed.world_mut().set_wire_at(sx2 - 1, fy2 - 1, true);
    sim_sealed
        .world_mut()
        .edit_tile(sx2, fy2 - 1, TileId::ElevatorMotor);
    for y in fy2..=(fy2 + 10) {
        sim_sealed.world_mut().edit_tile(sx2, y, TileId::Stone);
        sim_sealed.world_mut().set_elevator_shaft_at(sx2, y, true);
    }
    sim_sealed.world_mut().edit_tile(sx2, fy2 - 2, TileId::Stone);
    sim_sealed
        .world_mut()
        .edit_tile(sx2 + 2, fy2 + 2, TileId::Dirt);
    sim_sealed.set_time_of_day(0.5);
    step_n(&mut sim_sealed, 4);
    assert!(sim_sealed.world().elevator_powered_at(sx2, fy2 + 2));

    let sealed_x = sx2 as f32 + 0.5;
    let sealed_y = (fy2 + 3) as f32;
    {
        let bh = sim_sealed.active_blockhead_mut();
        bh.x = sealed_x;
        bh.y = sealed_y;
        bh.vx = 0.0;
        bh.vy = 0.0;
        bh.activity = ActivityState::RidingElevator;
        bh.equipment.torso = Some(ItemStack::new(ItemId::Jetpack, 1));
        bh.jetpack_fuel = 5.0;
        bh.clear_queue();
    }
    assert!(aabb_overlaps_solid(&sim_sealed, sealed_x, sealed_y));

    // Tapping reach = 2 Dirt tile at (sx2 + 2, fy2 + 2) must emit TargetUnreachable with ZERO wall-teleport.
    let _ = sim_sealed.take_events();
    sim_sealed.tap_tile(sx2 + 2, fy2 + 2, TapMode::Action);
    step_n(&mut sim_sealed, 4);
    assert!(
        sim_sealed
            .take_events()
            .iter()
            .any(|ev| matches!(ev, DomainEvent::TargetUnreachable { .. })),
        "sealed shaft reach=2 mine tap must emit TargetUnreachable"
    );
    assert!((sim_sealed.active_blockhead().x - sealed_x).abs() < 1e-4);
    assert!((sim_sealed.active_blockhead().y - sealed_y).abs() < 1e-4);
    assert_eq!(
        sim_sealed.active_blockhead().activity,
        ActivityState::RidingElevator
    );
    assert_eq!(sim_sealed.world().tile_at(sx2 + 2, fy2 + 2), TileId::Dirt);

    // Voluntary sleep_active, meditate_active, queued Sleep/Meditate, and try_toggle_jetpack_flight
    // in a completely sealed shaft must all reject cleanly with ZERO lateral wall-teleport escape.
    sim_sealed.sleep_active();
    assert_eq!(
        sim_sealed.active_blockhead().activity,
        ActivityState::RidingElevator
    );
    assert!((sim_sealed.active_blockhead().x - sealed_x).abs() < 1e-4);
    assert!((sim_sealed.active_blockhead().y - sealed_y).abs() < 1e-4);

    sim_sealed.meditate_active();
    assert_eq!(
        sim_sealed.active_blockhead().activity,
        ActivityState::RidingElevator
    );
    assert!((sim_sealed.active_blockhead().x - sealed_x).abs() < 1e-4);
    assert!((sim_sealed.active_blockhead().y - sealed_y).abs() < 1e-4);

    assert_eq!(
        sim_sealed.try_toggle_jetpack_flight(),
        Err(TransportError::BlockheadUnavailable)
    );
    assert_eq!(
        sim_sealed.active_blockhead().activity,
        ActivityState::RidingElevator
    );
    assert!((sim_sealed.active_blockhead().x - sealed_x).abs() < 1e-4);
    assert!((sim_sealed.active_blockhead().y - sealed_y).abs() < 1e-4);
    assert!((sim_sealed.active_blockhead().jetpack_fuel - 5.0).abs() < 1e-6);

    let _ = sim_sealed.take_events();
    sim_sealed
        .active_blockhead_mut()
        .action_queue
        .push_back(QueuedAction::Sleep { bed_pos: None });
    sim_sealed
        .active_blockhead_mut()
        .action_queue
        .push_back(QueuedAction::Meditate);
    step_n(&mut sim_sealed, 4);
    assert_eq!(
        sim_sealed.active_blockhead().activity,
        ActivityState::RidingElevator
    );
    assert!((sim_sealed.active_blockhead().x - sealed_x).abs() < 1e-4);
    assert!((sim_sealed.active_blockhead().y - sealed_y).abs() < 1e-4);
    assert!(sim_sealed.active_blockhead().action_queue.is_empty());
    let sealed_events = sim_sealed.take_events();
    let unreachable_count = sealed_events
        .iter()
        .filter(|ev| matches!(ev, DomainEvent::TargetUnreachable { .. }))
        .count();
    assert!(
        unreachable_count >= 2,
        "queued ground Sleep and Meditate in sealed shaft must emit TargetUnreachable, got {unreachable_count}"
    );

    // R6A-GAP-1a: Voluntary horizontal ManualInput (dx = +1.0 and dx = -1.0) inside Scenario B
    // completely sealed shaft must stay in ActivityState::RidingElevator at (sealed_x, sealed_y)
    // with ZERO lateral wall-teleport escape.
    for dx in [1.0_f32, -1.0_f32] {
        for _ in 0..4 {
            sim_sealed.step(
                0.05,
                ManualInput {
                    dx,
                    ..ManualInput::default()
                },
            );
        }
        assert_eq!(
            sim_sealed.active_blockhead().activity,
            ActivityState::RidingElevator,
            "sealed concealed shaft ManualInput dx={dx} must stay RidingElevator"
        );
        assert!(
            (sim_sealed.active_blockhead().x - sealed_x).abs() < 1e-4
                && (sim_sealed.active_blockhead().y - sealed_y).abs() < 1e-4,
            "sealed concealed shaft ManualInput dx={dx} must never wall-teleport: expected ({sealed_x:.2}, {sealed_y:.2}), got ({:.2}, {:.2})",
            sim_sealed.active_blockhead().x,
            sim_sealed.active_blockhead().y
        );
    }

    // R6A-GAP-1b: Open-landing concealed shaft above a sealed treasure vault separated by an
    // unpowered solid Stone barrier — ManualInput { dx: 1.0 } must clear ONLY upward along the
    // contiguous powered shaft onto the legal surface landing, NEVER teleporting downward through
    // unpowered solid Stone into the sealed vault.
    let mut sim_vault = Simulation::new(8401, quarter_rules());
    sim_vault.creatures_mut().clear();
    let sp3 = sim_vault.world().spawn_portal_pos();
    let fy3 = sp3.y + 1;
    let sx3 = sp3.x + 6;
    clear_flat_strip(&mut sim_vault, sp3.x - 4, sx3 + 6, fy3, 10);

    // Solid Stone slab from fy3..=(fy3 + 14) with powered concealed shaft on fy3..=(fy3 + 10)
    // and an UNPOWERED solid Stone barrier at (sx3, fy3 + 11) separating a sealed vault below.
    for x in (sx3 - 2)..=(sx3 + 3) {
        for y in fy3..=(fy3 + 14) {
            sim_vault.world_mut().edit_tile(x, y, TileId::Stone);
            sim_vault.world_mut().set_elevator_shaft_at(x, y, false);
            sim_vault.world_mut().set_wire_at(x, y, false);
        }
    }
    sim_vault
        .world_mut()
        .edit_tile(sx3 - 1, fy3 - 1, TileId::SolarPanel);
    sim_vault
        .world_mut()
        .edit_tile(sx3, fy3 - 1, TileId::ElevatorMotor);
    sim_vault.world_mut().set_wire_at(sx3 - 1, fy3 - 1, true);
    sim_vault.world_mut().set_wire_at(sx3, fy3 - 1, true);
    sim_vault
        .world_mut()
        .set_elevator_shaft_at(sx3, fy3 - 1, true);
    for y in fy3..=(fy3 + 10) {
        sim_vault.world_mut().set_elevator_shaft_at(sx3, y, true);
    }

    // Sealed underground vault below unpowered Stone barrier at fy3 + 11.
    let vault_chest_pos = TilePos::new(sx3 + 1, fy3 + 13);
    for x in sx3..=(sx3 + 1) {
        for y in (fy3 + 12)..=(fy3 + 13) {
            sim_vault.world_mut().edit_tile(x, y, TileId::Air);
        }
    }
    sim_vault
        .world_mut()
        .edit_tile(vault_chest_pos.x, vault_chest_pos.y, TileId::TreasureChest);
    let mut vault_chest = ChestState::new(ChestKind::Treasure);
    vault_chest.add_stack(ItemStack::new(ItemId::Diamond, 10));
    sim_vault
        .world_mut()
        .chests
        .insert(vault_chest_pos, vault_chest);

    sim_vault.set_time_of_day(0.5);
    step_n(&mut sim_vault, 4);
    assert!(sim_vault.world().elevator_powered_at(sx3, fy3 + 9));
    assert!(!sim_vault.world().elevator_powered_at(sx3, fy3 + 11));

    {
        let bh = sim_vault.active_blockhead_mut();
        bh.x = sx3 as f32 + 0.5;
        bh.y = (fy3 + 10) as f32;
        bh.vx = 0.0;
        bh.vy = 0.0;
        bh.activity = ActivityState::RidingElevator;
        bh.clear_queue();
    }
    assert!(aabb_overlaps_solid(
        &sim_vault,
        sim_vault.active_blockhead().x,
        sim_vault.active_blockhead().y
    ));

    sim_vault.step(
        0.05,
        ManualInput {
            dx: 1.0,
            ..ManualInput::default()
        },
    );
    assert_eq!(sim_vault.active_blockhead().activity, ActivityState::Idle);
    assert!(
        !aabb_overlaps_solid(
            &sim_vault,
            sim_vault.active_blockhead().x,
            sim_vault.active_blockhead().y
        ),
        "open-landing concealed shaft ManualInput dx must clear onto an open landing"
    );
    assert!(
        sim_vault.active_blockhead().y <= fy3 as f32 + 0.1,
        "ManualInput dx above an unpowered Stone barrier must clear UP to the legal surface landing (y <= {fy3}), never DOWN into sealed vault (got y={:.2})",
        sim_vault.active_blockhead().y
    );
    assert_eq!(
        sim_vault.select_active_station(vault_chest_pos),
        Err(CraftError::StationOutOfRange),
        "sealed underground vault chest must remain unreachable after clearing concealed shaft"
    );
    assert_eq!(sim_vault.active_blockhead().inventory.count(ItemId::Diamond), 0);
}

#[test]
fn t5_r7_gap1_midride_sealed_elevator_landing_no_vault_clip_or_wall_teleport() {
    let aabb_overlaps_solid = |sim: &Simulation, x: f32, y: f32| -> bool {
        let left_tx = sim.world().wrap_x((x - BLOCKHEAD_HALF_W + 0.002).floor() as i32) as i32;
        let right_tx = sim.world().wrap_x((x + BLOCKHEAD_HALF_W - 0.002).floor() as i32) as i32;
        let top_ty = (y - BLOCKHEAD_HEIGHT + 0.002).floor() as i32;
        let bot_ty = (y - 0.002).floor() as i32;
        (top_ty..=bot_ty).any(|row| {
            sim.world().tile_at(left_tx, row).is_solid()
                || sim.world().tile_at(right_tx, row).is_solid()
        })
    };

    // Part A (Probe 8a): 2-BH pure-API mid-ride lower landing sealed above an unpowered Stone
    // barrier guarding a 10-Diamond vault -> clears strictly upward along the contiguous powered
    // shaft to the legal open surface, never penetrating unpowered Stone into the sealed vault.
    let mut sim_a = Simulation::new(8420, quarter_rules());
    sim_a.creatures_mut().clear();
    let sp = sim_a.world().spawn_portal_pos();
    let fy = sp.y + 1;
    let sx = sp.x + 6;
    clear_flat_strip(&mut sim_a, sp.x - 4, sx + 6, fy, 10);

    for x in (sx - 3)..=(sx + 3) {
        for y in fy..=(fy + 14) {
            sim_a.world_mut().edit_tile(x, y, TileId::Stone);
            sim_a.world_mut().set_elevator_shaft_at(x, y, false);
            sim_a.world_mut().set_wire_at(x, y, false);
        }
    }
    sim_a.world_mut().edit_tile(sx - 1, fy - 1, TileId::SolarPanel);
    sim_a.world_mut().edit_tile(sx, fy - 1, TileId::ElevatorMotor);
    sim_a.world_mut().set_wire_at(sx - 1, fy - 1, true);
    sim_a.world_mut().set_wire_at(sx, fy - 1, true);
    sim_a.world_mut().set_elevator_shaft_at(sx, fy - 1, true);
    for y in fy..=(fy + 10) {
        sim_a.world_mut().set_elevator_shaft_at(sx, y, true);
    }
    // Open 2-high lower landing at (sx - 2..=sx, fy + 9..=fy + 10); (sx, fy + 11) stays unpowered Stone.
    for x in (sx - 2)..=sx {
        for y in (fy + 9)..=(fy + 10) {
            sim_a.world_mut().edit_tile(x, y, TileId::Air);
        }
    }
    // Sealed 10-Diamond treasure vault below the unpowered Stone barrier at fy + 11.
    let vault_chest_pos = TilePos::new(sx + 1, fy + 13);
    for x in sx..=(sx + 1) {
        for y in (fy + 12)..=(fy + 13) {
            sim_a.world_mut().edit_tile(x, y, TileId::Air);
        }
    }
    sim_a
        .world_mut()
        .edit_tile(vault_chest_pos.x, vault_chest_pos.y, TileId::TreasureChest);
    let mut vault_chest = ChestState::new(ChestKind::Treasure);
    vault_chest.add_stack(ItemStack::new(ItemId::Diamond, 10));
    sim_a.world_mut().chests.insert(vault_chest_pos, vault_chest);

    sim_a.set_time_of_day(0.5);
    step_n(&mut sim_a, 4);
    assert!(sim_a.world().elevator_powered_at(sx, fy + 10));
    assert!(!sim_a.world().elevator_powered_at(sx, fy + 11));

    // Warp BH1 and position BH1 on the lower landing holding Stone.
    sim_a.active_blockhead_mut().inventory.add_item(ItemId::Apple, 5);
    let bh1_idx = sim_a.warp_blockhead("Sealer".to_owned(), 701).expect("warp BH1");
    {
        let bh1 = &mut sim_a.blockheads_mut()[bh1_idx];
        bh1.x = (sx - 2) as f32 + 0.5;
        bh1.y = (fy + 11) as f32;
        bh1.vx = 0.0;
        bh1.vy = 0.0;
        bh1.clear_queue();
        bh1.inventory.add_item(ItemId::Stone, 6);
    }
    {
        let bh0 = &mut sim_a.blockheads_mut()[0];
        bh0.x = sx as f32 + 0.5;
        bh0.y = fy as f32;
        bh0.vx = 0.0;
        bh0.vy = 0.0;
        bh0.clear_queue();
    }

    // BH0 taps open lower landing air -> pure-API elevator descent.
    assert!(sim_a.select_blockhead(0));
    sim_a.tap_tile(sx - 1, fy + 10, TapMode::Action);
    assert!(
        step_until(&mut sim_a, 80, |s| {
            let bh0 = &s.blockheads()[0];
            bh0.activity == ActivityState::RidingElevator
                && bh0.y >= (fy + 5) as f32
                && bh0.y <= (fy + 8) as f32
                && aabb_overlaps_solid(s, bh0.x, bh0.y)
        }),
        "BH0 must descend into concealed solid Stone mid-ride"
    );

    // BH1 seals the destination landing (sx, fy + 10) and (sx, fy + 9) with Stone mid-ride.
    assert!(sim_a.select_blockhead(bh1_idx));
    let stone_slot = sim_a
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::Stone)
        .expect("BH1 Stone slot");
    assert!(sim_a.select_slot_for_place(stone_slot));
    sim_a.tap_tile(sx, fy + 10, TapMode::Place);
    sim_a.tap_tile(sx, fy + 9, TapMode::Place);
    step_n(&mut sim_a, 30);

    assert_eq!(sim_a.world().tile_at(sx, fy + 10), TileId::Stone);
    assert_eq!(sim_a.world().tile_at(sx, fy + 9), TileId::Stone);

    assert!(sim_a.select_blockhead(0));
    let bh0_after = sim_a.active_blockhead();
    assert_eq!(bh0_after.activity, ActivityState::Idle);
    assert!(
        !aabb_overlaps_solid(&sim_a, bh0_after.x, bh0_after.y),
        "Probe 8a BH0 must clear onto open surface"
    );
    assert!(
        bh0_after.y <= fy as f32 + 0.1,
        "Probe 8a BH0 must clear UP to open surface (y <= {fy}), never DOWN through unpowered Stone into vault (got y={:.2})",
        bh0_after.y
    );
    assert_eq!(
        sim_a.select_active_station(vault_chest_pos),
        Err(CraftError::StationOutOfRange),
        "Probe 8a vault TreasureChest must remain unreachable"
    );
    assert_eq!(sim_a.active_blockhead().inventory.count(ItemId::Diamond), 0);

    // Part B (Probe 8b): 2-BH completely sealed shaft mid-ride -> stays in shaft column (dx == 0)
    // in ActivityState::RidingElevator with zero lateral wall-teleport and emits TargetUnreachable.
    let mut sim_b = Simulation::new(8421, quarter_rules());
    sim_b.creatures_mut().clear();
    let sp_b = sim_b.world().spawn_portal_pos();
    let fy_b = sp_b.y + 1;
    let sx_b = sp_b.x + 6;
    let h_b = sim_b.world().height() as i32;
    clear_flat_strip(&mut sim_b, sp_b.x - 4, sx_b + 6, fy_b, 10);

    for x in (sx_b - 1)..=(sx_b + 1) {
        for y in 1..(h_b - 1) {
            sim_b.world_mut().edit_tile(x, y, TileId::Stone);
            sim_b.world_mut().set_elevator_shaft_at(x, y, false);
            sim_b.world_mut().set_wire_at(x, y, false);
        }
    }
    for y in 0..(fy_b - 1) {
        sim_b.world_mut().edit_tile(sx_b - 2, y, TileId::Air);
    }
    sim_b.world_mut().edit_tile(sx_b - 2, fy_b - 1, TileId::SolarPanel);
    sim_b.world_mut().set_wire_at(sx_b - 2, fy_b - 1, true);
    sim_b.world_mut().set_wire_at(sx_b - 1, fy_b - 1, true);
    sim_b.world_mut().edit_tile(sx_b, fy_b - 1, TileId::ElevatorMotor);
    sim_b.world_mut().set_wire_at(sx_b, fy_b - 1, true);
    sim_b.world_mut().set_elevator_shaft_at(sx_b, fy_b - 1, true);
    sim_b.world_mut().edit_tile(sx_b, fy_b - 2, TileId::Air);
    for y in fy_b..=(fy_b + 10) {
        sim_b.world_mut().set_elevator_shaft_at(sx_b, y, true);
    }
    for x in (sx_b - 2)..=sx_b {
        for y in (fy_b + 9)..=(fy_b + 10) {
            sim_b.world_mut().edit_tile(x, y, TileId::Air);
        }
    }
    sim_b.set_time_of_day(0.5);
    step_n(&mut sim_b, 4);
    assert!(sim_b.world().elevator_powered_at(sx_b, fy_b + 10));

    sim_b.active_blockhead_mut().inventory.add_item(ItemId::Apple, 5);
    let bh1_b = sim_b.warp_blockhead("SealerB".to_owned(), 702).expect("warp BH1 B");
    {
        let bh1 = &mut sim_b.blockheads_mut()[bh1_b];
        bh1.x = (sx_b - 2) as f32 + 0.5;
        bh1.y = (fy_b + 11) as f32;
        bh1.vx = 0.0;
        bh1.vy = 0.0;
        bh1.clear_queue();
        bh1.inventory.add_item(ItemId::Stone, 6);
    }
    let start_col_x = sx_b as f32 + 0.5;
    {
        let bh0 = &mut sim_b.blockheads_mut()[0];
        bh0.x = start_col_x;
        bh0.y = fy_b as f32;
        bh0.vx = 0.0;
        bh0.vy = 0.0;
        bh0.clear_queue();
    }

    assert!(sim_b.select_blockhead(0));
    sim_b.tap_tile(sx_b - 1, fy_b + 10, TapMode::Action);
    assert!(
        step_until(&mut sim_b, 80, |s| {
            let bh0 = &s.blockheads()[0];
            bh0.activity == ActivityState::RidingElevator
                && bh0.y >= (fy_b + 5) as f32
                && bh0.y <= (fy_b + 8) as f32
                && aabb_overlaps_solid(s, bh0.x, bh0.y)
        }),
        "Probe 8b BH0 must descend into concealed solid Stone mid-ride"
    );

    // Seal top entry and have BH1 seal lower landing mid-ride.
    sim_b.world_mut().edit_tile(sx_b, fy_b - 2, TileId::Stone);
    let _ = sim_b.take_events();
    assert!(sim_b.select_blockhead(bh1_b));
    let stone_slot_b = sim_b
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::Stone)
        .expect("BH1 B Stone slot");
    assert!(sim_b.select_slot_for_place(stone_slot_b));
    sim_b.tap_tile(sx_b, fy_b + 10, TapMode::Place);
    sim_b.tap_tile(sx_b, fy_b + 9, TapMode::Place);
    step_n(&mut sim_b, 35);

    let events_b = sim_b.take_events();
    assert!(
        events_b
            .iter()
            .any(|ev| matches!(ev, DomainEvent::TargetUnreachable { blockhead_id } if *blockhead_id == BlockheadId(0))),
        "Probe 8b completely sealed mid-ride elevator must emit TargetUnreachable for BH0"
    );
    let bh0_b = &sim_b.blockheads()[0];
    assert_eq!(
        bh0_b.activity,
        ActivityState::RidingElevator,
        "Probe 8b BH0 must remain in ActivityState::RidingElevator inside completely sealed shaft"
    );
    assert!(
        sim_b.world().shortest_dx(bh0_b.x, start_col_x).abs() < 1e-4,
        "Probe 8b BH0 must stay at shaft column x={start_col_x:.2} with zero lateral wall-teleport (got x={:.2})",
        bh0_b.x
    );
    assert!(aabb_overlaps_solid(&sim_b, bh0_b.x, bh0_b.y));

    // Part C (R7B-GAP-1 HUD contract): HudSnapshot::nearby_vehicle populates for parked boardable
    // vehicles within 2.2 wrapped tiles and clears when seated, out of reach, or unavailable.
    let mut sim_v = Simulation::new(8422, quarter_rules());
    sim_v.creatures_mut().clear();
    let sp_v = sim_v.world().spawn_portal_pos();
    let fy_v = sp_v.y + 1;
    clear_flat_strip(&mut sim_v, sp_v.x - 4, sp_v.x + 12, fy_v, 6);
    for x in sp_v.x..=(sp_v.x + 10) {
        sim_v.world_mut().edit_tile(x, fy_v - 1, TileId::Rail);
    }
    sim_v.world_mut().flush_dirty_lighting();
    {
        let bh = sim_v.active_blockhead_mut();
        bh.x = (sp_v.x + 2) as f32 + 0.5;
        bh.y = fy_v as f32;
        bh.vx = 0.0;
        bh.vy = 0.0;
        bh.inventory.add_item(ItemId::SteamLocomotive, 1);
    }

    assert!(sim_v.hud_snapshot().active_vehicle.is_none());
    assert!(sim_v.hud_snapshot().nearby_vehicle.is_none());

    // Deploy & board SteamLocomotive -> active_vehicle is Some, nearby_vehicle is None.
    assert!(matches!(
        sim_v.try_board_or_exit_vehicle(),
        Ok(VehicleAction::Boarded {
            kind: VehicleKind::SteamLocomotive,
            ..
        })
    ));
    let hud_aboard = sim_v.hud_snapshot();
    assert_eq!(
        hud_aboard.active_vehicle.as_ref().map(|v| v.kind),
        Some(VehicleKind::SteamLocomotive)
    );
    assert!(hud_aboard.nearby_vehicle.is_none());

    // Exit -> active_vehicle is None, nearby_vehicle populates with parked SteamLocomotive.
    assert!(matches!(
        sim_v.try_board_or_exit_vehicle(),
        Ok(VehicleAction::Exited {
            kind: VehicleKind::SteamLocomotive,
            ..
        })
    ));
    let hud_parked = sim_v.hud_snapshot();
    assert!(hud_parked.active_vehicle.is_none());
    let nearby = hud_parked
        .nearby_vehicle
        .expect("parked SteamLocomotive within 2.2 tiles must populate nearby_vehicle");
    assert_eq!(nearby.kind, VehicleKind::SteamLocomotive);
    assert!((nearby.fuel - 0.0).abs() < 1e-4);
    assert!((nearby.max_fuel - 100.0).abs() < 1e-4);

    // Move out of 2.2-tile reach -> nearby_vehicle clears.
    sim_v.active_blockhead_mut().x = (sp_v.x + 6) as f32 + 0.5;
    assert!(
        sim_v.hud_snapshot().nearby_vehicle.is_none(),
        "parked vehicle beyond 2.2 tiles must not populate nearby_vehicle"
    );

    // Move back within 2.2 tiles while Dying -> nearby_vehicle clears; Idle restores it.
    sim_v.active_blockhead_mut().x = (sp_v.x + 3) as f32 + 0.5;
    sim_v.active_blockhead_mut().activity = ActivityState::Dying;
    assert!(
        sim_v.hud_snapshot().nearby_vehicle.is_none(),
        "Dying Blockhead must not see boardable nearby_vehicle"
    );
    sim_v.active_blockhead_mut().activity = ActivityState::Idle;
    assert_eq!(
        sim_v.hud_snapshot().nearby_vehicle.as_ref().map(|v| v.kind),
        Some(VehicleKind::SteamLocomotive)
    );
}

#[test]
fn t5_r8_gap1_midride_blocked_elevator_step_no_softlock_or_audio_spam() {
    let aabb_overlaps_solid = |sim: &Simulation, x: f32, y: f32| -> bool {
        let left_tx = sim.world().wrap_x((x - BLOCKHEAD_HALF_W + 0.002).floor() as i32) as i32;
        let right_tx = sim.world().wrap_x((x + BLOCKHEAD_HALF_W - 0.002).floor() as i32) as i32;
        let top_ty = (y - BLOCKHEAD_HEIGHT + 0.002).floor() as i32;
        let bot_ty = (y - 0.002).floor() as i32;
        (top_ty..=bot_ty).any(|row| {
            sim.world().tile_at(left_tx, row).is_solid()
                || sim.world().tile_at(right_tx, row).is_solid()
        })
    };

    // Case 1 (Probes 1A & 4B, 100% pure public API): Upward ride through concealed shaft while BH1
    // seals top unpowered head tile (sx, fy - 2) with Stone mid-ride -> BH0 clears cleanly out of
    // solid rock, emits TargetUnreachable, produces zero continuous Elevator audio spam, and
    // executes a queued follow-up tap to the reachable lower-room GoldChest.
    let mut sim_1 = Simulation::new(9041, quarter_rules());
    sim_1.creatures_mut().clear();
    let sp1 = sim_1.world().spawn_portal_pos();
    let fy1 = sp1.y + 1;
    let sx1 = sp1.x + 6;
    clear_flat_strip(&mut sim_1, sp1.x - 4, sx1 + 6, fy1, 10);

    for x in (sx1 - 3)..=(sx1 + 3) {
        for y in fy1..=(fy1 + 12) {
            sim_1.world_mut().edit_tile(x, y, TileId::Stone);
            sim_1.world_mut().set_elevator_shaft_at(x, y, false);
            sim_1.world_mut().set_wire_at(x, y, false);
        }
    }
    sim_1.world_mut().edit_tile(sx1 - 1, fy1 - 1, TileId::SolarPanel);
    sim_1.world_mut().edit_tile(sx1, fy1 - 1, TileId::ElevatorMotor);
    sim_1.world_mut().set_wire_at(sx1 - 1, fy1 - 1, true);
    sim_1.world_mut().set_wire_at(sx1, fy1 - 1, true);
    sim_1.world_mut().set_elevator_shaft_at(sx1, fy1 - 1, true);
    for y in fy1..=(fy1 + 10) {
        sim_1.world_mut().set_elevator_shaft_at(sx1, y, true);
    }
    let lower_chest_1 = TilePos::new(sx1 - 2, fy1 + 10);
    for x in (sx1 - 2)..=sx1 {
        for y in (fy1 + 9)..=(fy1 + 10) {
            sim_1.world_mut().edit_tile(x, y, TileId::Air);
        }
    }
    sim_1
        .world_mut()
        .edit_tile(lower_chest_1.x, lower_chest_1.y, TileId::GoldChest);
    sim_1
        .world_mut()
        .chests
        .insert(lower_chest_1, ChestState::new(ChestKind::Gold));

    sim_1.set_time_of_day(0.5);
    step_n(&mut sim_1, 4);
    assert!(sim_1.world().elevator_powered_at(sx1, fy1 + 10));

    sim_1.active_blockhead_mut().inventory.add_item(ItemId::Apple, 5);
    let bh1_1 = sim_1.warp_blockhead("TopSealer".to_owned(), 801).expect("warp BH1");
    {
        let bh1 = &mut sim_1.blockheads_mut()[bh1_1];
        bh1.x = (sx1 + 2) as f32 + 0.5;
        bh1.y = fy1 as f32;
        bh1.vx = 0.0;
        bh1.vy = 0.0;
        bh1.clear_queue();
        bh1.inventory.add_item(ItemId::Stone, 6);
    }
    {
        let bh0 = &mut sim_1.blockheads_mut()[0];
        bh0.x = (sx1 - 1) as f32 + 0.5;
        bh0.y = (fy1 + 11) as f32;
        bh0.vx = 0.0;
        bh0.vy = 0.0;
        bh0.clear_queue();
    }

    assert!(sim_1.select_blockhead(0));
    sim_1.tap_tile(sx1 + 1, fy1 - 1, TapMode::Action);
    assert!(
        step_until(&mut sim_1, 80, |s| {
            let bh0 = &s.blockheads()[0];
            bh0.activity == ActivityState::RidingElevator
                && bh0.y <= (fy1 + 7) as f32
                && bh0.y >= (fy1 + 3) as f32
                && aabb_overlaps_solid(s, bh0.x, bh0.y)
        }),
        "Case 1 BH0 must ascend into concealed solid Stone mid-ride"
    );

    // BH1 seals top unpowered head tile (sx1, fy1 - 2) mid-ride via TapMode::Place;
    // BH0 queues a follow-up tap to the reachable lower-room GoldChest.
    let _ = sim_1.take_events();
    assert!(sim_1.select_blockhead(bh1_1));
    let stone_slot_1 = sim_1
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::Stone)
        .expect("Case 1 BH1 Stone slot");
    assert!(sim_1.select_slot_for_place(stone_slot_1));
    sim_1.tap_tile(sx1, fy1 - 2, TapMode::Place);

    assert!(sim_1.select_blockhead(0));
    sim_1.tap_tile(lower_chest_1.x, lower_chest_1.y, TapMode::Action);
    step_n(&mut sim_1, 80);

    assert_eq!(sim_1.world().tile_at(sx1, fy1 - 2), TileId::Stone);
    let events_1 = sim_1.take_events();
    assert!(
        events_1
            .iter()
            .any(|ev| matches!(ev, DomainEvent::TargetUnreachable { blockhead_id } if *blockhead_id == BlockheadId(0))),
        "Case 1 blocked upward elevator step must emit TargetUnreachable for BH0"
    );
    assert!(
        events_1.iter().any(|ev| matches!(
            ev,
            DomainEvent::StationOpened {
                blockhead_id,
                station: StationKind::Chest,
            } if *blockhead_id == BlockheadId(0)
        )),
        "Case 1 queued follow-up GoldChest tap must execute after blocked elevator action pops"
    );
    let bh0_1 = &sim_1.blockheads()[0];
    assert_eq!(bh0_1.activity, ActivityState::Idle);
    assert!(bh0_1.action_queue.is_empty());
    assert!(
        !aabb_overlaps_solid(&sim_1, bh0_1.x, bh0_1.y),
        "Case 1 BH0 must exit solid rock cleanly (pos=({:.2},{:.2}))",
        bh0_1.x,
        bh0_1.y
    );
    assert!(
        bh0_1.y >= (fy1 + 10) as f32,
        "Case 1 BH0 must clear back to lower room (got y={:.2})",
        bh0_1.y
    );
    assert_eq!(
        sim_1.select_active_station(lower_chest_1),
        Ok(StationKind::Chest),
        "Case 1 lower-room GoldChest must be reachable after clearing"
    );

    let _ = sim_1.take_sounds();
    step_n(&mut sim_1, 60);
    let spam_1 = sim_1
        .take_sounds()
        .into_iter()
        .filter(|cue| *cue == SoundCue::Elevator)
        .count();
    assert_eq!(spam_1, 0, "Case 1 must emit zero Elevator audio spam after clearing");

    // Case 2 (Probe 1B): Downward ride where next step loses shaft and becomes unpowered Stone
    // mid-ride -> BH0 stops without soft-lock or Elevator audio spam, clears cleanly out of solid
    // rock, and emits TargetUnreachable.
    let mut sim_2 = Simulation::new(9002, quarter_rules());
    sim_2.creatures_mut().clear();
    let sp2 = sim_2.world().spawn_portal_pos();
    let fy2 = sp2.y + 1;
    let sx2 = sp2.x + 6;
    clear_flat_strip(&mut sim_2, sp2.x - 4, sx2 + 6, fy2, 10);

    for x in (sx2 - 3)..=(sx2 + 3) {
        for y in fy2..=(fy2 + 12) {
            sim_2.world_mut().edit_tile(x, y, TileId::Stone);
            sim_2.world_mut().set_elevator_shaft_at(x, y, false);
            sim_2.world_mut().set_wire_at(x, y, false);
        }
    }
    sim_2.world_mut().edit_tile(sx2 - 1, fy2 - 1, TileId::SolarPanel);
    sim_2.world_mut().edit_tile(sx2, fy2 - 1, TileId::ElevatorMotor);
    sim_2.world_mut().set_wire_at(sx2 - 1, fy2 - 1, true);
    sim_2.world_mut().set_wire_at(sx2, fy2 - 1, true);
    sim_2.world_mut().set_elevator_shaft_at(sx2, fy2 - 1, true);
    for y in fy2..=(fy2 + 10) {
        sim_2.world_mut().set_elevator_shaft_at(sx2, y, true);
    }
    for x in (sx2 - 2)..=sx2 {
        for y in (fy2 + 9)..=(fy2 + 10) {
            sim_2.world_mut().edit_tile(x, y, TileId::Air);
        }
    }
    sim_2.set_time_of_day(0.5);
    step_n(&mut sim_2, 4);
    assert!(sim_2.world().elevator_powered_at(sx2, fy2 + 10));

    {
        let bh0 = sim_2.active_blockhead_mut();
        bh0.x = sx2 as f32 + 0.5;
        bh0.y = fy2 as f32;
        bh0.vx = 0.0;
        bh0.vy = 0.0;
        bh0.clear_queue();
    }
    sim_2.tap_tile(sx2 - 1, fy2 + 10, TapMode::Action);
    assert!(
        step_until(&mut sim_2, 80, |s| {
            let bh0 = s.active_blockhead();
            bh0.activity == ActivityState::RidingElevator
                && bh0.y >= (fy2 + 4) as f32
                && bh0.y <= (fy2 + 7) as f32
                && aabb_overlaps_solid(s, bh0.x, bh0.y)
        }),
        "Case 2 BH0 must descend into concealed solid Stone mid-ride"
    );

    // Strip shaft and place unpowered Stone at (sx2, fy2 + 9..=fy2 + 10) while (sx2, fy2 + 8) remains powered.
    for y in (fy2 + 9)..=(fy2 + 10) {
        sim_2.world_mut().set_elevator_shaft_at(sx2, y, false);
        sim_2.world_mut().edit_tile(sx2, y, TileId::Stone);
    }
    let _ = sim_2.take_events();
    step_n(&mut sim_2, 60);

    assert!(sim_2.world().elevator_powered_at(sx2, fy2 + 8));
    assert!(!sim_2.world().elevator_powered_at(sx2, fy2 + 9));
    let events_2 = sim_2.take_events();
    assert!(
        events_2
            .iter()
            .any(|ev| matches!(ev, DomainEvent::TargetUnreachable { blockhead_id } if *blockhead_id == BlockheadId(0))),
        "Case 2 downward unpowered Stone block must emit TargetUnreachable"
    );
    let bh0_2 = sim_2.active_blockhead();
    assert_eq!(bh0_2.activity, ActivityState::Idle);
    assert!(bh0_2.action_queue.is_empty());
    assert!(!aabb_overlaps_solid(&sim_2, bh0_2.x, bh0_2.y));
    assert!(
        bh0_2.y <= fy2 as f32 + 0.1,
        "Case 2 BH0 must clear upward to open surface (got y={:.2})",
        bh0_2.y
    );

    let _ = sim_2.take_sounds();
    step_n(&mut sim_2, 60);
    let spam_2 = sim_2
        .take_sounds()
        .into_iter()
        .filter(|cue| *cue == SoundCue::Elevator)
        .count();
    assert_eq!(spam_2, 0, "Case 2 must emit zero Elevator audio spam after clearing");

    // Case 3 (Probe 1C): Upward ride with motor at bottom & sealed 10-Diamond upper vault above
    // unpowered Stone barrier (fy - 3) -> sealing (sx, fy - 1) & (sx, fy - 2) clears strictly
    // downward to open lower room, preserves vault containment (StationOutOfRange, 0 Diamonds),
    // produces zero audio spam, and executes follow-up tap cleanly.
    let mut sim_3 = Simulation::new(9003, quarter_rules());
    sim_3.creatures_mut().clear();
    let sp3 = sim_3.world().spawn_portal_pos();
    let fy3 = sp3.y + 1;
    let sx3 = sp3.x + 8;
    clear_flat_strip(&mut sim_3, sp3.x - 4, sx3 + 6, fy3, 12);

    // Solid Stone envelope spanning upper vault (fy3 - 6..=fy3 - 3) and lower shaft (fy3..=fy3 + 12).
    for x in (sx3 - 3)..=(sx3 + 3) {
        for y in (fy3 - 6)..=(fy3 + 12) {
            sim_3.world_mut().edit_tile(x, y, TileId::Stone);
            sim_3.world_mut().set_elevator_shaft_at(x, y, false);
            sim_3.world_mut().set_wire_at(x, y, false);
        }
    }
    // Open sky column at (sx3 - 4) for SolarPanel feeding bottom ElevatorMotor at (sx3, fy3 + 10).
    for y in 0..(fy3 - 1) {
        sim_3.world_mut().edit_tile(sx3 - 4, y, TileId::Air);
    }
    sim_3.world_mut().edit_tile(sx3 - 4, fy3 - 1, TileId::SolarPanel);
    sim_3.world_mut().set_wire_at(sx3 - 4, fy3 - 1, true);
    for y in (fy3 - 1)..=(fy3 + 10) {
        sim_3.world_mut().set_wire_at(sx3 - 4, y, true);
    }
    for x in (sx3 - 4)..=sx3 {
        sim_3.world_mut().set_wire_at(x, fy3 + 10, true);
    }
    sim_3.world_mut().edit_tile(sx3, fy3 + 10, TileId::ElevatorMotor);
    for y in (fy3 - 1)..=(fy3 + 10) {
        sim_3.world_mut().set_elevator_shaft_at(sx3, y, true);
    }
    // Open upper landing (sx3..=sx3 + 2, fy3 - 2..=fy3 - 1); (sx3, fy3 - 3) stays unpowered Stone.
    for x in sx3..=(sx3 + 2) {
        for y in (fy3 - 2)..=(fy3 - 1) {
            sim_3.world_mut().edit_tile(x, y, TileId::Air);
        }
    }
    sim_3
        .world_mut()
        .edit_tile(sx3, fy3 - 1, TileId::ElevatorShaft);
    sim_3.world_mut().set_elevator_shaft_at(sx3, fy3 - 1, true);

    // Sealed upper vault above unpowered Stone barrier at fy3 - 3.
    let upper_vault_chest = TilePos::new(sx3 + 1, fy3 - 4);
    for x in sx3..=(sx3 + 1) {
        for y in (fy3 - 5)..=(fy3 - 4) {
            sim_3.world_mut().edit_tile(x, y, TileId::Air);
        }
    }
    sim_3
        .world_mut()
        .edit_tile(upper_vault_chest.x, upper_vault_chest.y, TileId::TreasureChest);
    let mut upper_vault = ChestState::new(ChestKind::Treasure);
    upper_vault.add_stack(ItemStack::new(ItemId::Diamond, 10));
    sim_3.world_mut().chests.insert(upper_vault_chest, upper_vault);

    // Open lower room (sx3 - 2..=sx3, fy3 + 9..=fy3 + 10) with GoldChest at (sx3 - 2, fy3 + 10).
    let lower_chest_3 = TilePos::new(sx3 - 2, fy3 + 10);
    for x in (sx3 - 2)..=(sx3 - 1) {
        for y in (fy3 + 9)..=(fy3 + 10) {
            sim_3.world_mut().edit_tile(x, y, TileId::Air);
        }
    }
    sim_3.world_mut().edit_tile(sx3, fy3 + 9, TileId::Air);
    sim_3
        .world_mut()
        .edit_tile(lower_chest_3.x, lower_chest_3.y, TileId::GoldChest);
    sim_3
        .world_mut()
        .chests
        .insert(lower_chest_3, ChestState::new(ChestKind::Gold));

    sim_3.set_time_of_day(0.5);
    step_n(&mut sim_3, 4);
    assert!(sim_3.world().elevator_powered_at(sx3, fy3 - 1));
    assert!(!sim_3.world().elevator_powered_at(sx3, fy3 - 2));
    assert!(!sim_3.world().elevator_powered_at(sx3, fy3 - 3));

    sim_3.active_blockhead_mut().inventory.add_item(ItemId::Apple, 5);
    let bh1_3 = sim_3.warp_blockhead("VaultSealer".to_owned(), 803).expect("warp BH1 3");
    {
        let bh1 = &mut sim_3.blockheads_mut()[bh1_3];
        bh1.x = (sx3 + 2) as f32 + 0.5;
        bh1.y = fy3 as f32;
        bh1.vx = 0.0;
        bh1.vy = 0.0;
        bh1.clear_queue();
        bh1.inventory.add_item(ItemId::Stone, 6);
    }
    {
        let bh0 = &mut sim_3.blockheads_mut()[0];
        bh0.x = (sx3 - 1) as f32 + 0.5;
        bh0.y = (fy3 + 11) as f32;
        bh0.vx = 0.0;
        bh0.vy = 0.0;
        bh0.clear_queue();
    }

    assert!(sim_3.select_blockhead(0));
    sim_3.tap_tile(sx3 + 1, fy3 - 1, TapMode::Action);
    assert!(
        step_until(&mut sim_3, 80, |s| {
            let bh0 = &s.blockheads()[0];
            bh0.activity == ActivityState::RidingElevator
                && bh0.y <= (fy3 + 7) as f32
                && bh0.y >= (fy3 + 3) as f32
                && aabb_overlaps_solid(s, bh0.x, bh0.y)
        }),
        "Case 3 BH0 must ascend into concealed solid Stone mid-ride"
    );

    let _ = sim_3.take_events();
    assert!(sim_3.select_blockhead(bh1_3));
    let stone_slot_3 = sim_3
        .active_blockhead()
        .inventory
        .find_item_slot(ItemId::Stone)
        .expect("Case 3 BH1 Stone slot");
    assert!(sim_3.select_slot_for_place(stone_slot_3));
    sim_3.tap_tile(sx3, fy3 - 1, TapMode::Place);
    sim_3.tap_tile(sx3, fy3 - 2, TapMode::Place);

    assert!(sim_3.select_blockhead(0));
    sim_3.tap_tile(lower_chest_3.x, lower_chest_3.y, TapMode::Action);
    step_n(&mut sim_3, 80);

    assert_eq!(sim_3.world().tile_at(sx3, fy3 - 1), TileId::Stone);
    assert_eq!(sim_3.world().tile_at(sx3, fy3 - 2), TileId::Stone);
    let events_3 = sim_3.take_events();
    assert!(
        events_3
            .iter()
            .any(|ev| matches!(ev, DomainEvent::TargetUnreachable { blockhead_id } if *blockhead_id == BlockheadId(0))),
        "Case 3 blocked upper landing must emit TargetUnreachable for BH0"
    );
    let bh0_3 = &sim_3.blockheads()[0];
    assert_eq!(bh0_3.activity, ActivityState::Idle);
    assert!(bh0_3.action_queue.is_empty());
    assert!(!aabb_overlaps_solid(&sim_3, bh0_3.x, bh0_3.y));
    assert!(
        bh0_3.y >= (fy3 + 10) as f32,
        "Case 3 BH0 must clear strictly downward to lower room (got y={:.2})",
        bh0_3.y
    );
    assert_eq!(
        sim_3.select_active_station(upper_vault_chest),
        Err(CraftError::StationOutOfRange),
        "Case 3 upper sealed vault chest must remain unreachable"
    );
    assert_eq!(sim_3.active_blockhead().inventory.count(ItemId::Diamond), 0);
    assert_eq!(
        sim_3.select_active_station(lower_chest_3),
        Ok(StationKind::Chest),
        "Case 3 follow-up lower-room GoldChest must be reachable"
    );

    let _ = sim_3.take_sounds();
    step_n(&mut sim_3, 60);
    let spam_3 = sim_3
        .take_sounds()
        .into_iter()
        .filter(|cue| *cue == SoundCue::Elevator)
        .count();
    assert_eq!(spam_3, 0, "Case 3 must emit zero Elevator audio spam after clearing");

    // Case 4: Completely sealed shaft upward ride -> sealing top unpowered exit when no open
    // landing exists anywhere along the shaft keeps BH0 in ActivityState::RidingElevator at
    // dx == 0 (zero lateral wall-teleportation), emits TargetUnreachable, and produces zero
    // Elevator audio spam.
    let mut sim_4 = Simulation::new(9004, quarter_rules());
    sim_4.creatures_mut().clear();
    let sp4 = sim_4.world().spawn_portal_pos();
    let fy4 = sp4.y + 1;
    let sx4 = sp4.x + 6;
    let h4 = sim_4.world().height() as i32;
    clear_flat_strip(&mut sim_4, sp4.x - 4, sx4 + 6, fy4, 10);

    for x in (sx4 - 1)..=(sx4 + 1) {
        for y in 1..(h4 - 1) {
            sim_4.world_mut().edit_tile(x, y, TileId::Stone);
            sim_4.world_mut().set_elevator_shaft_at(x, y, false);
            sim_4.world_mut().set_wire_at(x, y, false);
        }
    }
    for y in 0..(fy4 - 1) {
        sim_4.world_mut().edit_tile(sx4 - 2, y, TileId::Air);
    }
    sim_4.world_mut().edit_tile(sx4 - 2, fy4 - 1, TileId::SolarPanel);
    sim_4.world_mut().set_wire_at(sx4 - 2, fy4 - 1, true);
    sim_4.world_mut().set_wire_at(sx4 - 1, fy4 - 1, true);
    sim_4.world_mut().edit_tile(sx4, fy4 - 1, TileId::ElevatorMotor);
    sim_4.world_mut().set_wire_at(sx4, fy4 - 1, true);
    sim_4.world_mut().set_elevator_shaft_at(sx4, fy4 - 1, true);
    for y in fy4..=(fy4 + 10) {
        sim_4.world_mut().set_elevator_shaft_at(sx4, y, true);
    }
    // Initially open top exit and lower room so BH0 begins a genuine upward ride.
    sim_4.world_mut().edit_tile(sx4, fy4 - 2, TileId::Air);
    sim_4.world_mut().edit_tile(sx4 + 1, fy4 - 1, TileId::Air);
    sim_4.world_mut().edit_tile(sx4 + 1, fy4 - 2, TileId::Air);
    for x in (sx4 - 2)..=sx4 {
        for y in (fy4 + 9)..=(fy4 + 10) {
            sim_4.world_mut().edit_tile(x, y, TileId::Air);
        }
    }
    sim_4.set_time_of_day(0.5);
    step_n(&mut sim_4, 4);
    assert!(sim_4.world().elevator_powered_at(sx4, fy4 + 10));

    let col_x_4 = sx4 as f32 + 0.5;
    {
        let bh0 = sim_4.active_blockhead_mut();
        bh0.x = (sx4 - 1) as f32 + 0.5;
        bh0.y = (fy4 + 11) as f32;
        bh0.vx = 0.0;
        bh0.vy = 0.0;
        bh0.clear_queue();
    }
    sim_4.tap_tile(sx4 + 1, fy4 - 1, TapMode::Action);
    assert!(
        step_until(&mut sim_4, 80, |s| {
            let bh0 = s.active_blockhead();
            bh0.activity == ActivityState::RidingElevator
                && bh0.y <= (fy4 + 7) as f32
                && bh0.y >= (fy4 + 3) as f32
                && aabb_overlaps_solid(s, bh0.x, bh0.y)
        }),
        "Case 4 BH0 must ascend into concealed solid Stone mid-ride"
    );

    // Seal both the lower landing and the top unpowered exit mid-ride -> zero open landings anywhere.
    sim_4.world_mut().edit_tile(sx4, fy4 + 9, TileId::Stone);
    sim_4.world_mut().edit_tile(sx4, fy4 + 10, TileId::Stone);
    sim_4.world_mut().edit_tile(sx4, fy4 - 2, TileId::Stone);
    let _ = sim_4.take_events();
    step_n(&mut sim_4, 60);

    let events_4 = sim_4.take_events();
    assert!(
        events_4
            .iter()
            .any(|ev| matches!(ev, DomainEvent::TargetUnreachable { blockhead_id } if *blockhead_id == BlockheadId(0))),
        "Case 4 completely sealed upward shaft must emit TargetUnreachable for BH0"
    );
    let bh0_4 = sim_4.active_blockhead();
    assert!(bh0_4.action_queue.is_empty());
    assert_eq!(
        bh0_4.activity,
        ActivityState::RidingElevator,
        "Case 4 BH0 must stay in ActivityState::RidingElevator inside completely sealed shaft"
    );
    assert!(
        sim_4.world().shortest_dx(bh0_4.x, col_x_4).abs() < 1e-4,
        "Case 4 BH0 must remain at shaft column x={col_x_4:.2} with zero lateral wall-teleport (got x={:.2})",
        bh0_4.x
    );
    assert!(aabb_overlaps_solid(&sim_4, bh0_4.x, bh0_4.y));

    let _ = sim_4.take_sounds();
    step_n(&mut sim_4, 60);
    let spam_4 = sim_4
        .take_sounds()
        .into_iter()
        .filter(|cue| *cue == SoundCue::Elevator)
        .count();
    assert_eq!(
        spam_4, 0,
        "Case 4 must emit zero Elevator audio spam in completely sealed shaft"
    );
    let bh0_4_after = sim_4.active_blockhead();
    assert_eq!(bh0_4_after.activity, ActivityState::RidingElevator);
    assert!(sim_4.world().shortest_dx(bh0_4_after.x, col_x_4).abs() < 1e-4);
}

#[test]
fn t5_r9_gap1_concealed_elevator_exhaustion_power_loss_and_dying_never_clip_vaults_or_walls() {
    let aabb_overlaps_solid = |sim: &Simulation, x: f32, y: f32| -> bool {
        let left_tx = sim.world().wrap_x((x - BLOCKHEAD_HALF_W + 0.002).floor() as i32) as i32;
        let right_tx = sim.world().wrap_x((x + BLOCKHEAD_HALF_W - 0.002).floor() as i32) as i32;
        let top_ty = (y - BLOCKHEAD_HEIGHT + 0.002).floor() as i32;
        let bot_ty = (y - 0.002).floor() as i32;
        (top_ty..=bot_ty).any(|row| {
            sim.world().tile_at(left_tx, row).is_solid()
                || sim.world().tile_at(right_tx, row).is_solid()
        })
    };

    // Helper building the vertical vault-barrier world: powered concealed shaft fy..=(fy + 10)
    // with open surface at fy, open lower landing (sx - 2..=sx, fy + 9..=fy + 10), unpowered
    // solid Stone barrier at (sx, fy + 11), and a sealed 10-Diamond vault at (sx..=sx + 1,
    // fy + 12..=fy + 13). BH0 descends into concealed Stone at fy + 7..=fy + 8 (closer to the
    // vault than to the surface) while BH1 seals (sx, fy + 10) and (sx, fy + 9) via TapMode::Place.
    let build_midride_vault_sim = |seed: u32| -> (Simulation, i32, i32, TilePos) {
        let mut sim = Simulation::new(seed, quarter_rules());
        sim.creatures_mut().clear();
        let sp = sim.world().spawn_portal_pos();
        let fy = sp.y + 1;
        let sx = sp.x + 6;
        clear_flat_strip(&mut sim, sp.x - 4, sx + 6, fy, 10);

        for x in (sx - 3)..=(sx + 3) {
            for y in fy..=(fy + 15) {
                sim.world_mut().edit_tile(x, y, TileId::Stone);
                sim.world_mut().set_elevator_shaft_at(x, y, false);
                sim.world_mut().set_wire_at(x, y, false);
            }
        }
        for y in 0..(fy - 1) {
            sim.world_mut().edit_tile(sx - 1, y, TileId::Air);
        }
        sim.world_mut().edit_tile(sx - 1, fy - 1, TileId::SolarPanel);
        sim.world_mut().edit_tile(sx, fy - 1, TileId::ElevatorMotor);
        sim.world_mut().set_wire_at(sx - 1, fy - 1, true);
        sim.world_mut().set_wire_at(sx, fy - 1, true);
        sim.world_mut().set_elevator_shaft_at(sx, fy - 1, true);
        for y in fy..=(fy + 10) {
            sim.world_mut().set_elevator_shaft_at(sx, y, true);
        }

        for x in (sx - 2)..=sx {
            for y in (fy + 9)..=(fy + 10) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
        let vault_chest = TilePos::new(sx + 1, fy + 13);
        for x in sx..=(sx + 1) {
            for y in (fy + 12)..=(fy + 13) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
        sim.world_mut()
            .edit_tile(vault_chest.x, vault_chest.y, TileId::TreasureChest);
        let mut chest = ChestState::new(ChestKind::Treasure);
        chest.add_stack(ItemStack::new(ItemId::Diamond, 10));
        sim.world_mut().chests.insert(vault_chest, chest);

        sim.set_time_of_day(0.5);
        step_n(&mut sim, 4);
        assert!(sim.world().elevator_powered_at(sx, fy + 10));
        assert!(!sim.world().elevator_powered_at(sx, fy + 11));
        assert!(!sim.world().has_elevator_shaft_at(sx, fy + 11));

        sim.active_blockhead_mut()
            .inventory
            .add_item(ItemId::Apple, 5);
        let bh1_idx = sim
            .warp_blockhead("VaultSealer".to_owned(), seed + 100)
            .expect("warp BH1");
        {
            let bh1 = &mut sim.blockheads_mut()[bh1_idx];
            bh1.x = (sx - 2) as f32 + 0.5;
            bh1.y = (fy + 11) as f32;
            bh1.vx = 0.0;
            bh1.vy = 0.0;
            bh1.clear_queue();
            bh1.inventory.add_item(ItemId::Stone, 6);
        }
        {
            let bh0 = &mut sim.blockheads_mut()[0];
            bh0.x = sx as f32 + 0.5;
            bh0.y = fy as f32;
            bh0.vx = 0.0;
            bh0.vy = 0.0;
            bh0.clear_queue();
            bh0.inventory.add_item(ItemId::Apple, 3);
        }

        // BH1 seals the lower landing (sx, fy + 10) and (sx, fy + 9) once BH0 is closer to the
        // sealed vault than to the open surface, ensuring radial ejection would have clipped down.
        assert!(sim.select_blockhead(0));
        sim.tap_tile(sx - 1, fy + 10, TapMode::Action);
        assert!(
            step_until(&mut sim, 80, |s| {
                let bh0 = &s.blockheads()[0];
                bh0.activity == ActivityState::RidingElevator
                    && bh0.y >= fy as f32 + 7.2
                    && aabb_overlaps_solid(s, bh0.x, bh0.y)
            }),
            "BH0 must descend past midpoint into concealed solid Stone mid-ride"
        );
        assert!(sim.select_blockhead(bh1_idx));
        let stone_slot = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::Stone)
            .expect("BH1 Stone slot");
        assert!(sim.select_slot_for_place(stone_slot));
        sim.tap_tile(sx, fy + 10, TapMode::Place);
        sim.tap_tile(sx, fy + 9, TapMode::Place);
        assert!(
            step_until(&mut sim, 10, |s| {
                s.world().tile_at(sx, fy + 10) == TileId::Stone
                    && s.world().tile_at(sx, fy + 9) == TileId::Stone
            }),
            "BH1 must seal lower landing while BH0 is still mid-ride inside concealed Stone"
        );
        assert!(sim.select_blockhead(0));
        let bh0_mid = sim.active_blockhead();
        assert_eq!(bh0_mid.activity, ActivityState::RidingElevator);
        assert!(aabb_overlaps_solid(&sim, bh0_mid.x, bh0_mid.y));
        let mid_base_y = (bh0_mid.y - 0.1).floor() as i32;
        assert!(
            mid_base_y >= fy + 7,
            "BH0 must be strictly closer to vault (fy+13) than surface (fy-1) before trigger (base_y={mid_base_y}, fy={fy})"
        );

        (sim, sx, fy, vault_chest)
    };

    // Helper building the completely sealed concealed shaft at sx with a solid Stone wall at
    // sx + 1 separating a sealed 10-Diamond vault at (sx + 2..=sx + 3, fy + 5..=fy + 6).
    let build_sealed_lateral_vault_sim = |seed: u32| -> (Simulation, i32, i32, TilePos) {
        let mut sim = Simulation::new(seed, quarter_rules());
        sim.creatures_mut().clear();
        let sp = sim.world().spawn_portal_pos();
        let fy = sp.y + 1;
        let sx = sp.x + 6;
        let h = sim.world().height() as i32;
        clear_flat_strip(&mut sim, sp.x - 4, sx + 8, fy, 10);

        for x in (sx - 1)..=(sx + 4) {
            for y in 1..(h - 1) {
                sim.world_mut().edit_tile(x, y, TileId::Stone);
                sim.world_mut().set_elevator_shaft_at(x, y, false);
                sim.world_mut().set_wire_at(x, y, false);
            }
        }
        for y in 0..(fy - 1) {
            sim.world_mut().edit_tile(sx - 2, y, TileId::Air);
        }
        sim.world_mut().edit_tile(sx - 2, fy - 1, TileId::SolarPanel);
        sim.world_mut().set_wire_at(sx - 2, fy - 1, true);
        sim.world_mut().set_wire_at(sx - 1, fy - 1, true);
        sim.world_mut().edit_tile(sx, fy - 1, TileId::ElevatorMotor);
        sim.world_mut().set_wire_at(sx, fy - 1, true);
        sim.world_mut().set_elevator_shaft_at(sx, fy - 1, true);
        for y in fy..=(fy + 10) {
            sim.world_mut().set_elevator_shaft_at(sx, y, true);
        }
        // Temporarily open top and lower landings so BH0 enters RidingElevator via pure API.
        sim.world_mut().edit_tile(sx, fy - 2, TileId::Air);
        for x in (sx - 2)..=sx {
            for y in (fy + 9)..=(fy + 10) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }

        // Sealed lateral 10-Diamond vault behind solid wall at sx + 1.
        let lat_vault = TilePos::new(sx + 3, fy + 6);
        for x in (sx + 2)..=(sx + 3) {
            for y in (fy + 5)..=(fy + 6) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
        sim.world_mut()
            .edit_tile(lat_vault.x, lat_vault.y, TileId::TreasureChest);
        let mut chest = ChestState::new(ChestKind::Treasure);
        chest.add_stack(ItemStack::new(ItemId::Diamond, 10));
        sim.world_mut().chests.insert(lat_vault, chest);

        sim.set_time_of_day(0.5);
        step_n(&mut sim, 4);
        assert!(sim.world().elevator_powered_at(sx, fy + 10));

        {
            let bh0 = sim.active_blockhead_mut();
            bh0.x = sx as f32 + 0.5;
            bh0.y = fy as f32;
            bh0.vx = 0.0;
            bh0.vy = 0.0;
            bh0.clear_queue();
            bh0.inventory.add_item(ItemId::Apple, 3);
        }
        sim.tap_tile(sx - 1, fy + 10, TapMode::Action);
        assert!(
            step_until(&mut sim, 60, |s| {
                let bh0 = s.active_blockhead();
                bh0.activity == ActivityState::RidingElevator
                    && bh0.y >= (fy + 5) as f32
                    && bh0.y <= (fy + 7) as f32
                    && aabb_overlaps_solid(s, bh0.x, bh0.y)
            }),
            "BH0 must enter concealed Stone mid-ride before shaft is completely sealed"
        );

        // Completely seal both top exit and lower landing.
        sim.world_mut().edit_tile(sx, fy - 2, TileId::Stone);
        sim.world_mut().edit_tile(sx, fy + 9, TileId::Stone);
        sim.world_mut().edit_tile(sx, fy + 10, TileId::Stone);
        step_n(&mut sim, 20);
        assert_eq!(sim.active_blockhead().activity, ActivityState::RidingElevator);
        assert!(sim.world().shortest_dx(sim.active_blockhead().x, sx as f32 + 0.5).abs() < 1e-4);

        (sim, sx, fy, lat_vault)
    };

    // V1: Exhaustion mid-ride on powered concealed shaft above unpowered Stone barrier + vault
    // clears strictly upward to open surface (never downward into sealed 10-Diamond vault).
    {
        let (mut sim, sx, fy, vault_chest) = build_midride_vault_sim(9211);
        sim.active_blockhead_mut().stats.energy = 0.0;
        sim.active_blockhead_mut().stats.happiness = 0.0;
        step_n(&mut sim, 10);

        assert!(sim.world().elevator_powered_at(sx, fy + 10));
        let bh0 = sim.active_blockhead();
        assert_eq!(bh0.activity, ActivityState::Idle);
        assert!(!aabb_overlaps_solid(&sim, bh0.x, bh0.y));
        assert!(
            bh0.y <= fy as f32 + 0.1,
            "V1 exhaustion must clear strictly UP to open surface (y <= {fy}), got y={:.2}",
            bh0.y
        );
        assert_eq!(
            sim.select_active_station(vault_chest),
            Err(CraftError::StationOutOfRange)
        );
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::Diamond), 0);
    }

    // V2: Sunset power loss mid-ride above unpowered Stone barrier + vault clears strictly upward
    // along contiguous unpowered shaft to open surface (never downward into vault).
    {
        let (mut sim, sx, fy, vault_chest) = build_midride_vault_sim(9212);
        sim.set_time_of_day(0.0);
        step_n(&mut sim, 10);

        assert!(sim.world().has_elevator_shaft_at(sx, fy + 10));
        assert!(!sim.world().elevator_powered_at(sx, fy + 10));
        let bh0 = sim.active_blockhead();
        assert_eq!(bh0.activity, ActivityState::Idle);
        assert!(!aabb_overlaps_solid(&sim, bh0.x, bh0.y));
        assert!(
            bh0.y <= fy as f32 + 0.1,
            "V2 sunset power loss must clear strictly UP to open surface (y <= {fy}), got y={:.2}",
            bh0.y
        );
        assert_eq!(
            sim.select_active_station(vault_chest),
            Err(CraftError::StationOutOfRange)
        );
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::Diamond), 0);
    }

    // V3: Completely sealed shaft with 10-Diamond vault behind solid wall at sx + 1 — BOTH
    // exhaustion AND sunset power loss stay at dx == 0 in ActivityState::RidingElevator with zero
    // lateral wall-teleport, zero vault access, zero Elevator audio spam, and recover immediately
    // when a landing is reopened.
    {
        // V3a: Exhaustion while powered in completely sealed shaft.
        let (mut sim_ex, sx_ex, _fy_ex, lat_vault_ex) = build_sealed_lateral_vault_sim(9213);
        let col_x_ex = sx_ex as f32 + 0.5;
        let _ = sim_ex.take_sounds();
        sim_ex.active_blockhead_mut().stats.energy = 0.0;
        sim_ex.active_blockhead_mut().stats.happiness = 0.0;
        step_n(&mut sim_ex, 40);

        let spam_ex = sim_ex
            .take_sounds()
            .into_iter()
            .filter(|cue| *cue == SoundCue::Elevator)
            .count();
        assert_eq!(spam_ex, 0, "V3a exhaustion in sealed shaft must emit zero Elevator spam");
        let bh0_ex = sim_ex.active_blockhead();
        assert_eq!(bh0_ex.activity, ActivityState::RidingElevator);
        assert!(
            sim_ex.world().shortest_dx(bh0_ex.x, col_x_ex).abs() < 1e-4,
            "V3a exhaustion must keep BH0 at shaft column x={col_x_ex:.2} (got x={:.2})",
            bh0_ex.x
        );
        assert!(aabb_overlaps_solid(&sim_ex, bh0_ex.x, bh0_ex.y));
        assert_eq!(
            sim_ex.select_active_station(lat_vault_ex),
            Err(CraftError::StationOutOfRange)
        );
        assert_eq!(sim_ex.active_blockhead().inventory.count(ItemId::Diamond), 0);

        // V3b: Sunset power loss in completely sealed shaft + immediate recovery on reopening.
        let (mut sim_pwr, sx_pwr, fy_pwr, lat_vault_pwr) = build_sealed_lateral_vault_sim(9214);
        let col_x_pwr = sx_pwr as f32 + 0.5;
        let _ = sim_pwr.take_sounds();
        sim_pwr.set_time_of_day(0.0);
        step_n(&mut sim_pwr, 40);

        assert!(!sim_pwr.world().elevator_powered_at(sx_pwr, fy_pwr + 5));
        let spam_pwr = sim_pwr
            .take_sounds()
            .into_iter()
            .filter(|cue| *cue == SoundCue::Elevator)
            .count();
        assert_eq!(spam_pwr, 0, "V3b sunset power loss in sealed shaft must emit zero Elevator spam");
        let bh0_pwr = sim_pwr.active_blockhead();
        assert_eq!(bh0_pwr.activity, ActivityState::RidingElevator);
        assert!(
            sim_pwr.world().shortest_dx(bh0_pwr.x, col_x_pwr).abs() < 1e-4,
            "V3b sunset power loss must keep BH0 at shaft column x={col_x_pwr:.2} (got x={:.2})",
            bh0_pwr.x
        );
        assert!(aabb_overlaps_solid(&sim_pwr, bh0_pwr.x, bh0_pwr.y));
        assert_eq!(
            sim_pwr.select_active_station(lat_vault_pwr),
            Err(CraftError::StationOutOfRange)
        );
        assert_eq!(sim_pwr.active_blockhead().inventory.count(ItemId::Diamond), 0);

        // Reopening top exit while still unpowered must immediately clear BH0 to the landing.
        sim_pwr.world_mut().edit_tile(sx_pwr, fy_pwr - 2, TileId::Air);
        step_n(&mut sim_pwr, 5);
        let bh0_rec = sim_pwr.active_blockhead();
        assert_eq!(bh0_rec.activity, ActivityState::Idle);
        assert!(!aabb_overlaps_solid(&sim_pwr, bh0_rec.x, bh0_rec.y));
        assert!(bh0_rec.y <= fy_pwr as f32 + 0.1);
    }

    // V4: Dying mid-ride above unpowered Stone barrier + Apple revive clears strictly upward to
    // open surface; Dying + Apple revive inside completely sealed shaft stays at dx == 0 with zero
    // lateral wall-teleport and zero upward solid-rock floating.
    {
        // V4a: Open-surface shaft above sealed 10-Diamond vault.
        let (mut sim_a, _sx_a, fy_a, vault_chest_a) = build_midride_vault_sim(9215);
        sim_a.active_blockhead_mut().stats.health = 0.05;
        sim_a.active_blockhead_mut().stats.hunger = 0.0;
        assert!(
            step_until(&mut sim_a, 30, |s| {
                s.active_blockhead().activity == ActivityState::Dying
            }),
            "V4a BH0 must enter Dying mid-ride"
        );
        assert!(!aabb_overlaps_solid(
            &sim_a,
            sim_a.active_blockhead().x,
            sim_a.active_blockhead().y
        ));
        assert!(
            sim_a.active_blockhead().y <= fy_a as f32 + 0.1,
            "V4a Dying must clear strictly UP to open surface (y <= {fy_a}), got y={:.2}",
            sim_a.active_blockhead().y
        );

        let apple_slot = sim_a
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::Apple)
            .expect("V4a Apple slot");
        sim_a.select_slot(apple_slot);
        step_n(&mut sim_a, 5);
        assert_eq!(sim_a.active_blockhead().activity, ActivityState::Idle);
        assert!(sim_a.active_blockhead().y <= fy_a as f32 + 0.1);
        assert_eq!(
            sim_a.select_active_station(vault_chest_a),
            Err(CraftError::StationOutOfRange)
        );
        assert_eq!(sim_a.active_blockhead().inventory.count(ItemId::Diamond), 0);

        // V4b: Completely sealed shaft with lateral 10-Diamond vault -> Dying stays at dx == 0
        // without floating upward through solid rock, and Apple revive restores RidingElevator
        // at dx == 0 with zero vault access or Elevator audio spam.
        let (mut sim_b, sx_b, _fy_b, lat_vault_b) = build_sealed_lateral_vault_sim(9216);
        let col_x_b = sx_b as f32 + 0.5;
        sim_b.active_blockhead_mut().stats.health = 0.05;
        sim_b.active_blockhead_mut().stats.hunger = 0.0;
        assert!(
            step_until(&mut sim_b, 30, |s| {
                s.active_blockhead().activity == ActivityState::Dying
            }),
            "V4b BH0 must enter Dying inside completely sealed shaft"
        );
        let dying_y = sim_b.active_blockhead().y;
        step_n(&mut sim_b, 20);
        let bh0_dying = sim_b.active_blockhead();
        assert_eq!(bh0_dying.activity, ActivityState::Dying);
        assert!(
            sim_b.world().shortest_dx(bh0_dying.x, col_x_b).abs() < 1e-4,
            "V4b Dying in sealed shaft must keep dx == 0 (got x={:.2})",
            bh0_dying.x
        );
        assert!(
            (bh0_dying.y - dying_y).abs() < 1e-4,
            "V4b Dying in sealed shaft must not float upward through solid Stone (was {dying_y:.2}, got {:.2})",
            bh0_dying.y
        );

        let apple_slot_b = sim_b
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::Apple)
            .expect("V4b Apple slot");
        let _ = sim_b.take_sounds();
        sim_b.select_slot(apple_slot_b);
        assert_eq!(
            sim_b.active_blockhead().activity,
            ActivityState::RidingElevator,
            "V4b Apple revive inside completely sealed shaft must restore RidingElevator"
        );
        step_n(&mut sim_b, 20);
        let spam_b = sim_b
            .take_sounds()
            .into_iter()
            .filter(|cue| *cue == SoundCue::Elevator)
            .count();
        assert_eq!(spam_b, 0, "V4b Apple revive in sealed shaft must emit zero Elevator spam");
        let bh0_revived = sim_b.active_blockhead();
        assert_eq!(bh0_revived.activity, ActivityState::RidingElevator);
        assert!(
            sim_b.world().shortest_dx(bh0_revived.x, col_x_b).abs() < 1e-4,
            "V4b Apple revive must keep dx == 0 (got x={:.2})",
            bh0_revived.x
        );
        assert!(
            (bh0_revived.y - dying_y).abs() < 1e-4,
            "V4b Apple revive must not float through solid Stone (was {dying_y:.2}, got {:.2})",
            bh0_revived.y
        );
        assert_eq!(
            sim_b.select_active_station(lat_vault_b),
            Err(CraftError::StationOutOfRange)
        );
        assert_eq!(sim_b.active_blockhead().inventory.count(ItemId::Diamond), 0);
    }
}

#[test]
fn t5_r10_gap1_aabb_row_span_elevator_shaft_detection_120hz_and_midtorso() {
    let aabb_overlaps_solid = |sim: &Simulation, x: f32, y: f32| -> bool {
        let left_tx = sim.world().wrap_x((x - BLOCKHEAD_HALF_W + 0.002).floor() as i32) as i32;
        let right_tx = sim.world().wrap_x((x + BLOCKHEAD_HALF_W - 0.002).floor() as i32) as i32;
        let top_ty = (y - BLOCKHEAD_HEIGHT + 0.002).floor() as i32;
        let bot_ty = (y - 0.002).floor() as i32;
        (top_ty..=bot_ty).any(|row| {
            sim.world().tile_at(left_tx, row).is_solid()
                || sim.world().tile_at(right_tx, row).is_solid()
        })
    };

    // Helper: 2-tile-high underground tunnel (fy-2..=fy-1, ceiling fy-3) above a powered
    // bottom-motor concealed elevator shaft (fy..=fy+5, motor at fy+5), with a sealed
    // 10-Diamond TreasureChest vault strictly out of reach above (fy-8..=fy-7).
    let build_bottom_motor_upper_vault_sim = |seed: u32| -> (Simulation, i32, i32, TilePos) {
        let mut sim = Simulation::new(seed, quarter_rules());
        sim.creatures_mut().clear();
        let sp = sim.world().spawn_portal_pos();
        let sx = sp.x + 6;
        let fy = sp.y + 12;

        for x in (sx - 5)..=(sx + 3) {
            for y in (fy - 10)..=(fy + 8) {
                sim.world_mut().edit_tile(x, y, TileId::Stone);
                sim.world_mut().set_elevator_shaft_at(x, y, false);
                sim.world_mut().set_wire_at(x, y, false);
            }
        }
        // Upper 2-high tunnel (fy-2..=fy-1) at sx-2..=sx.
        for x in (sx - 2)..=sx {
            for y in (fy - 2)..=(fy - 1) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
        // Lower 2-high landing (fy+4..=fy+5) at sx-2..=sx (with ElevatorMotor at (sx, fy+5)).
        for x in (sx - 2)..=sx {
            for y in (fy + 4)..=(fy + 5) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
        // SolarPanel with open skylight at (sx-4, fy+5) wired into bottom ElevatorMotor at (sx, fy+5).
        for y in 0..(fy + 5) {
            sim.world_mut().edit_tile(sx - 4, y, TileId::Air);
        }
        sim.world_mut().edit_tile(sx - 4, fy + 5, TileId::SolarPanel);
        for x in (sx - 4)..=sx {
            sim.world_mut().set_wire_at(x, fy + 5, true);
        }
        sim.world_mut().edit_tile(sx, fy + 5, TileId::ElevatorMotor);
        for y in fy..=(fy + 5) {
            sim.world_mut().set_elevator_shaft_at(sx, y, true);
        }

        // Sealed 10-Diamond upper vault at (sx..=sx+1, fy-8..=fy-7), behind 4 Stone blocks (fy-6..=fy-3).
        let vault = TilePos::new(sx + 1, fy - 7);
        for x in sx..=(sx + 1) {
            for y in (fy - 8)..=(fy - 7) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
        sim.world_mut().edit_tile(vault.x, vault.y, TileId::TreasureChest);
        let mut chest = ChestState::new(ChestKind::Treasure);
        chest.add_stack(ItemStack::new(ItemId::Diamond, 10));
        sim.world_mut().chests.insert(vault, chest);

        sim.set_time_of_day(0.5);
        step_n(&mut sim, 4);
        assert!(sim.world().elevator_powered_at(sx, fy));
        assert!(!sim.world().has_elevator_shaft_at(sx, fy - 1));

        {
            let bh = sim.active_blockhead_mut();
            bh.x = sx as f32 + 0.5;
            bh.y = fy as f32;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
            bh.inventory.add_item(ItemId::Apple, 3);
        }
        assert_eq!(
            sim.select_active_station(vault),
            Err(CraftError::StationOutOfRange),
            "upper vault must be strictly out of reach from upper tunnel"
        );
        (sim, sx, fy, vault)
    };

    // (a) Hole 1: 120Hz (dt=0.0080) and 144Hz (dt=0.0069) pure-API Dying on frame 1 of bottom-motor
    //     concealed shaft descent clears cleanly back to (sx+0.5, fy), never into upper vault.
    for (seed, dt) in [(10501_u32, 0.0080_f32), (10502_u32, 0.0069_f32)] {
        let (mut sim, sx, fy, vault) = build_bottom_motor_upper_vault_sim(seed);
        sim.active_blockhead_mut().stats.hunger = 0.0;
        sim.active_blockhead_mut().stats.health = 0.0005;
        sim.tap_tile(sx - 1, fy + 5, TapMode::Action);
        sim.step(dt, ManualInput::default());

        let bh = sim.active_blockhead();
        assert_eq!(bh.activity, ActivityState::Dying);
        assert!(!aabb_overlaps_solid(&sim, bh.x, bh.y));
        assert!(
            sim.world().shortest_dx(bh.x, sx as f32 + 0.5).abs() < 1e-3,
            "Hole 1 (dt={dt}) must center at shaft column sx+0.5, got x={:.3}",
            bh.x
        );
        assert!(
            (bh.y - fy as f32).abs() < 1e-3,
            "Hole 1 (dt={dt}) must clear cleanly to upper tunnel y={fy}, got y={:.3}",
            bh.y
        );
        let apple_slot = bh
            .inventory
            .find_item_slot(ItemId::Apple)
            .expect("Apple slot");
        sim.select_slot(apple_slot);
        step_n(&mut sim, 4);
        assert_eq!(sim.select_active_station(vault), Err(CraftError::StationOutOfRange));
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::Diamond), 0);
    }

    // (b) Hole 2: Middle-torso 1-tile concealed slab at y = fy + 1.4 (only middle row fy has shaft)
    //     keeps Dying BH0 contained at dx == 0 with zero upward clip into sealed upper vault.
    {
        let mut sim = Simulation::new(10505, quarter_rules());
        sim.creatures_mut().clear();
        let sp = sim.world().spawn_portal_pos();
        let sx = sp.x + 6;
        let fy = sp.y + 12;

        for x in (sx - 3)..=(sx + 3) {
            for y in (fy - 10)..=(fy + 4) {
                sim.world_mut().edit_tile(x, y, TileId::Stone);
                sim.world_mut().set_elevator_shaft_at(x, y, false);
            }
        }
        // Only middle row fy has Stone + ElevatorShaft; fy - 1 and fy + 1 are Air without shaft.
        sim.world_mut().edit_tile(sx, fy - 1, TileId::Air);
        sim.world_mut().edit_tile(sx, fy + 1, TileId::Air);
        sim.world_mut().set_elevator_shaft_at(sx, fy, true);

        let vault = TilePos::new(sx + 1, fy - 7);
        for x in sx..=(sx + 1) {
            for y in (fy - 8)..=(fy - 7) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
        sim.world_mut().edit_tile(vault.x, vault.y, TileId::TreasureChest);
        let mut chest = ChestState::new(ChestKind::Treasure);
        chest.add_stack(ItemStack::new(ItemId::Diamond, 10));
        sim.world_mut().chests.insert(vault, chest);

        let start_y = fy as f32 + 1.4;
        {
            let bh = sim.active_blockhead_mut();
            bh.x = sx as f32 + 0.5;
            bh.y = start_y;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.activity = ActivityState::RidingElevator;
            bh.stats.hunger = 0.0;
            bh.stats.health = 0.0005;
            bh.inventory.add_item(ItemId::Apple, 2);
        }
        step_n(&mut sim, 5);
        let bh = sim.active_blockhead();
        assert_eq!(bh.activity, ActivityState::Dying);
        assert!(sim.world().shortest_dx(bh.x, sx as f32 + 0.5).abs() < 1e-4);
        assert!(
            (bh.y - start_y).abs() < 1e-4,
            "Hole 2 middle-torso Dying must stay contained at y={start_y:.2}, got y={:.2}",
            bh.y
        );
        assert_eq!(sim.select_active_station(vault), Err(CraftError::BlockheadUnavailable));
        let apple_slot = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::Apple)
            .expect("Hole 2 Apple slot");
        sim.select_slot(apple_slot);
        step_n(&mut sim, 5);
        assert_eq!(sim.active_blockhead().activity, ActivityState::RidingElevator);
        assert!(sim.world().shortest_dx(sim.active_blockhead().x, sx as f32 + 0.5).abs() < 1e-4);
        assert!((sim.active_blockhead().y - start_y).abs() < 1e-4);
        assert_eq!(sim.select_active_station(vault), Err(CraftError::StationOutOfRange));
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::Diamond), 0);
    }

    // (c) Hole 3: select_slot Apple revive inside completely sealed shaft at y = fy + 0.08 restores
    //     RidingElevator at dx == 0 with zero upward rock-floating across 20 ticks and 0 Diamonds.
    {
        let mut sim = Simulation::new(10601, quarter_rules());
        sim.creatures_mut().clear();
        let sp = sim.world().spawn_portal_pos();
        let sx = sp.x + 6;
        let fy = sp.y + 12;

        for x in (sx - 3)..=(sx + 3) {
            for y in (fy - 10)..=(fy + 8) {
                sim.world_mut().edit_tile(x, y, TileId::Stone);
                sim.world_mut().set_elevator_shaft_at(x, y, false);
            }
        }
        for y in fy..=(fy + 6) {
            sim.world_mut().set_elevator_shaft_at(sx, y, true);
        }
        let vault = TilePos::new(sx + 1, fy - 7);
        for x in sx..=(sx + 1) {
            for y in (fy - 8)..=(fy - 7) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
        sim.world_mut().edit_tile(vault.x, vault.y, TileId::TreasureChest);
        let mut chest = ChestState::new(ChestKind::Treasure);
        chest.add_stack(ItemStack::new(ItemId::Diamond, 10));
        sim.world_mut().chests.insert(vault, chest);

        let start_y = fy as f32 + 0.08;
        {
            let bh = sim.active_blockhead_mut();
            bh.x = sx as f32 + 0.5;
            bh.y = start_y;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.activity = ActivityState::Dying;
            bh.stats.health = 0.0;
            bh.stats.death_bar = 80.0;
            bh.inventory.add_item(ItemId::Apple, 2);
        }
        let apple_slot = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::Apple)
            .expect("Hole 3 Apple slot");
        sim.select_slot(apple_slot);
        assert_eq!(
            sim.active_blockhead().activity,
            ActivityState::RidingElevator,
            "Hole 3 Apple revive at fy+0.08 must restore RidingElevator"
        );
        step_n(&mut sim, 20);
        let bh = sim.active_blockhead();
        assert_eq!(bh.activity, ActivityState::RidingElevator);
        assert!(sim.world().shortest_dx(bh.x, sx as f32 + 0.5).abs() < 1e-4);
        assert!(
            (bh.y - start_y).abs() < 1e-4,
            "Hole 3 must not float upward through solid Stone over 20 ticks (was {start_y:.2}, got {:.2})",
            bh.y
        );
        assert_eq!(sim.select_active_station(vault), Err(CraftError::StationOutOfRange));
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::Diamond), 0);
    }

    // (d) Hole 4: 120Hz manual dy = 1.0 right after entry at y = fy + 0.096 sees still_powered == true
    //     and continues descending smoothly in RidingElevator without false power-loss kick-out.
    {
        let (mut sim, sx, fy, _vault) = build_bottom_motor_upper_vault_sim(10602);
        let dt_120hz = 0.008_f32;
        sim.tap_tile(sx - 1, fy + 5, TapMode::Action);
        sim.step(dt_120hz, ManualInput::default());
        let y_after_entry = sim.active_blockhead().y;
        assert_eq!(sim.active_blockhead().activity, ActivityState::RidingElevator);
        assert!(
            y_after_entry > fy as f32 + 0.002 && y_after_entry < fy as f32 + 0.10,
            "precondition: 120Hz entry must place y in (fy+0.002, fy+0.10), got {y_after_entry:.4} (fy={fy})"
        );

        sim.step(
            dt_120hz,
            ManualInput {
                dy: 1.0,
                ..ManualInput::default()
            },
        );
        assert_eq!(
            sim.active_blockhead().activity,
            ActivityState::RidingElevator,
            "Hole 4 manual dy=1.0 at fy+0.096 must remain RidingElevator"
        );
        assert!(
            sim.active_blockhead().y > y_after_entry + 0.01,
            "Hole 4 manual dy=1.0 must continue descending (was {y_after_entry:.4}, got {:.4})",
            sim.active_blockhead().y
        );
    }

    // (e) HudSnapshot::nearby_steam_generator & VehicleHudView::{cargo_slots, cargo_capacity} contracts.
    {
        let mut sim = Simulation::new(10603, quarter_rules());
        sim.creatures_mut().clear();
        let sp = sim.world().spawn_portal_pos();
        let fy = sp.y + 1;
        clear_flat_strip(&mut sim, sp.x - 4, sp.x + 14, fy, 6);

        let gen_pos = TilePos::new(sp.x + 2, sp.y);
        let ef_pos = TilePos::new(sp.x + 3, sp.y);
        sim.world_mut().edit_tile(gen_pos.x, gen_pos.y, TileId::SteamGenerator);
        sim.world_mut().edit_tile(ef_pos.x, ef_pos.y, TileId::ElectricFurnace);
        sim.world_mut().set_wire_at(gen_pos.x, gen_pos.y, true);
        sim.world_mut().set_wire_at(ef_pos.x, ef_pos.y, true);
        sim.set_time_of_day(0.0);

        {
            let bh = sim.active_blockhead_mut();
            bh.x = (sp.x + 1) as f32 + 0.5;
            bh.y = fy as f32;
            bh.inventory.add_item(ItemId::Coal, 3);
        }
        step_n(&mut sim, 2);

        let snap_near = sim.hud_snapshot();
        let gen_view = snap_near
            .nearby_steam_generator
            .expect("nearby_steam_generator must populate within reach");
        assert_eq!((gen_view.x, gen_view.y), (gen_pos.x, gen_pos.y));
        assert_eq!((gen_view.coal, gen_view.charcoal, gen_view.oil), (0, 0, 0));
        assert!(!gen_view.is_running);

        sim.load_steam_generator(gen_pos, ItemId::Coal, 2)
            .expect("load Coal into SteamGenerator");
        let snap_loaded = sim.hud_snapshot();
        let gen_loaded = snap_loaded
            .nearby_steam_generator
            .expect("loaded generator still in reach");
        assert_eq!(gen_loaded.coal, 2);

        // Moving out of reach clears nearby_steam_generator.
        sim.active_blockhead_mut().x = (sp.x + 10) as f32 + 0.5;
        assert!(sim.hud_snapshot().nearby_steam_generator.is_none());

        // Embedded inside concealed solid-rock elevator shaft also clears nearby_steam_generator.
        let emb_x = sp.x + 1;
        sim.world_mut().edit_tile(emb_x, fy - 1, TileId::Stone);
        sim.world_mut().set_elevator_shaft_at(emb_x, fy - 1, true);
        {
            let bh = sim.active_blockhead_mut();
            bh.x = emb_x as f32 + 0.5;
            bh.y = fy as f32;
            bh.activity = ActivityState::RidingElevator;
        }
        assert!(
            sim.hud_snapshot().nearby_steam_generator.is_none(),
            "embedded concealed elevator rider must not see nearby_steam_generator"
        );
        sim.world_mut().edit_tile(emb_x, fy - 1, TileId::Air);
        sim.world_mut().set_elevator_shaft_at(emb_x, fy - 1, false);
        sim.active_blockhead_mut().activity = ActivityState::Idle;

        // VehicleHudView::{cargo_slots, cargo_capacity} before/after FreightCar coupling & transfer.
        let rail_x = sp.x + 6;
        for dx in -1..=4 {
            sim.world_mut().edit_tile(rail_x + dx, fy - 1, TileId::Rail);
        }
        {
            let bh = sim.active_blockhead_mut();
            bh.x = rail_x as f32 + 0.5;
            bh.y = fy as f32;
            bh.inventory.add_item(ItemId::SteamLocomotive, 1);
            bh.inventory.add_item(ItemId::FreightCar, 1);
            bh.inventory.add_item(ItemId::Diamond, 5);
        }
        assert!(sim.board_or_exit_vehicle());
        let loco_v0 = sim
            .hud_snapshot()
            .active_vehicle
            .expect("active SteamLocomotive");
        assert_eq!(loco_v0.cargo_capacity, 0);
        assert!(loco_v0.cargo_slots.is_empty());

        sim.couple_train_car(loco_v0.id, ItemId::FreightCar)
            .expect("couple FreightCar");
        let loco_v1 = sim
            .hud_snapshot()
            .active_vehicle
            .expect("coupled SteamLocomotive");
        assert_eq!(loco_v1.freight_cars, 1);
        assert_eq!(loco_v1.cargo_capacity, 8);
        assert_eq!(loco_v1.cargo_slots.len(), 8);
        assert!(loco_v1.cargo_slots.iter().all(Option::is_none));

        let dia_slot = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::Diamond)
            .expect("Diamond slot");
        sim.train_cargo_transfer(loco_v1.id, dia_slot, true, 3)
            .expect("deposit 3 Diamonds into FreightCar");
        let loco_v2 = sim
            .hud_snapshot()
            .active_vehicle
            .expect("SteamLocomotive with cargo");
        assert_eq!(
            loco_v2.cargo_slots[0],
            Some(ItemStack::new(ItemId::Diamond, 3))
        );

        // Dismounting preserves cargo_slots & cargo_capacity on nearby_vehicle.
        assert!(sim.board_or_exit_vehicle());
        let nearby_v = sim
            .hud_snapshot()
            .nearby_vehicle
            .expect("nearby SteamLocomotive after dismount");
        assert_eq!(nearby_v.cargo_capacity, 8);
        assert_eq!(
            nearby_v.cargo_slots[0],
            Some(ItemStack::new(ItemId::Diamond, 3))
        );

        sim.train_cargo_transfer(nearby_v.id, 0, false, 2)
            .expect("withdraw 2 Diamonds from nearby FreightCar");
        let nearby_v2 = sim
            .hud_snapshot()
            .nearby_vehicle
            .expect("nearby SteamLocomotive after withdraw");
        assert_eq!(
            nearby_v2.cargo_slots[0],
            Some(ItemStack::new(ItemId::Diamond, 1))
        );
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::Diamond), 4);
    }
}

#[test]
fn t5_r11_gap1_to_3_bottom_exit_offcenter_elevator_and_save_cargo_resize() {
    let aabb_overlaps_solid = |sim: &Simulation, x: f32, y: f32| -> bool {
        let left_tx = sim.world().wrap_x((x - BLOCKHEAD_HALF_W + 0.002).floor() as i32) as i32;
        let right_tx = sim.world().wrap_x((x + BLOCKHEAD_HALF_W - 0.002).floor() as i32) as i32;
        let top_ty = (y - BLOCKHEAD_HEIGHT + 0.002).floor() as i32;
        let bot_ty = (y - 0.002).floor() as i32;
        (top_ty..=bot_ty).any(|row| {
            sim.world().tile_at(left_tx, row).is_solid()
                || sim.world().tile_at(right_tx, row).is_solid()
        })
    };

    // 1a. R11A-GAP-1 (P4a): Sealed top + sunset/night at y = fy + 2.40 above open floor fy + 3.0
    //     must clear 0.60 tiles down to open floor fy + 3.0 (Idle, !aabb_overlaps_solid).
    {
        let mut sim = Simulation::new(11101, quarter_rules());
        sim.creatures_mut().clear();
        let sx = 32_i32;
        let fy = 67_i32;
        for x in (sx - 5)..=(sx + 5) {
            for y in (fy - 9)..=(fy + 5) {
                sim.world_mut().edit_tile(x, y, TileId::Stone);
                sim.world_mut().set_elevator_shaft_at(x, y, false);
                sim.world_mut().set_wire_at(x, y, false);
            }
        }
        for x in (sx - 2)..=(sx + 2) {
            for y in (fy + 1)..=(fy + 2) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
            for y in (fy - 7)..=(fy - 6) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
        for y in 0..(fy - 5) {
            sim.world_mut().edit_tile(sx - 4, y, TileId::Air);
        }
        sim.world_mut().edit_tile(sx - 4, fy - 5, TileId::SolarPanel);
        for x in (sx - 4)..=sx {
            sim.world_mut().set_wire_at(x, fy - 5, true);
        }
        sim.world_mut().edit_tile(sx, fy - 5, TileId::ElevatorMotor);
        for y in (fy - 5)..=(fy + 1) {
            sim.world_mut().set_elevator_shaft_at(sx, y, true);
        }
        sim.set_time_of_day(0.5);
        step_n(&mut sim, 4);
        assert!(sim.world().elevator_powered_at(sx, fy + 1));
        assert!(!sim.world().has_elevator_shaft_at(sx, fy + 2));

        {
            let bh = sim.active_blockhead_mut();
            bh.x = sx as f32 + 0.5;
            bh.y = (fy + 3) as f32;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
        }
        sim.tap_tile(sx + 1, fy - 6, TapMode::Action);
        sim.step(DT, ManualInput::default());
        assert_eq!(sim.active_blockhead().activity, ActivityState::RidingElevator);
        assert!(
            (sim.active_blockhead().y - (fy as f32 + 2.40)).abs() < 1e-2,
            "P4a precondition: expected y ~= {:.2}, got {:.3}",
            fy as f32 + 2.40,
            sim.active_blockhead().y
        );

        for x in (sx - 2)..=(sx + 2) {
            for y in (fy - 7)..=(fy - 6) {
                sim.world_mut().edit_tile(x, y, TileId::Stone);
            }
        }
        sim.set_time_of_day(0.0);
        step_n(&mut sim, 2);

        let bh = sim.active_blockhead();
        assert_eq!(bh.activity, ActivityState::Idle, "P4a must exit RidingElevator cleanly");
        assert!(
            (bh.y - (fy + 3) as f32).abs() < 1e-3,
            "P4a must clear 0.60 tiles down to open floor {}, got {:.3}",
            fy + 3,
            bh.y
        );
        assert!(!aabb_overlaps_solid(&sim, bh.x, bh.y));
    }

    // 1b. R11A-GAP-1 (P4b): 22-tile shaft + manual dx = 1.0 at y = 85.40 above lower floor 86.0
    //     must drop 0.60 tiles to 86.0 with zero upward rock-teleport.
    {
        let mut sim = Simulation::new(11102, quarter_rules());
        sim.creatures_mut().clear();
        let sx = 32_i32;
        let fy = 83_i32;
        for x in (sx - 5)..=(sx + 5) {
            for y in (fy - 24)..=(fy + 5) {
                sim.world_mut().edit_tile(x, y, TileId::Stone);
                sim.world_mut().set_elevator_shaft_at(x, y, false);
                sim.world_mut().set_wire_at(x, y, false);
            }
        }
        for x in (sx - 2)..=(sx + 2) {
            for y in (fy + 1)..=(fy + 2) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
            for y in (fy - 22)..=(fy - 21) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
        for y in 0..(fy - 20) {
            sim.world_mut().edit_tile(sx - 4, y, TileId::Air);
        }
        sim.world_mut()
            .edit_tile(sx - 4, fy - 20, TileId::SolarPanel);
        for x in (sx - 4)..=sx {
            sim.world_mut().set_wire_at(x, fy - 20, true);
        }
        sim.world_mut()
            .edit_tile(sx, fy - 20, TileId::ElevatorMotor);
        for y in (fy - 20)..=(fy + 1) {
            sim.world_mut().set_elevator_shaft_at(sx, y, true);
        }
        sim.set_time_of_day(0.5);
        step_n(&mut sim, 4);

        {
            let bh = sim.active_blockhead_mut();
            bh.x = sx as f32 + 0.5;
            bh.y = (fy + 3) as f32;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
        }
        sim.tap_tile(sx + 1, fy - 21, TapMode::Action);
        sim.step(DT, ManualInput::default());
        assert_eq!(sim.active_blockhead().activity, ActivityState::RidingElevator);
        assert!((sim.active_blockhead().y - 85.40).abs() < 1e-2);

        sim.step(
            DT,
            ManualInput {
                dx: 1.0,
                ..ManualInput::default()
            },
        );
        let bh = sim.active_blockhead();
        assert_eq!(bh.activity, ActivityState::Idle);
        assert!(
            (bh.y - 86.0).abs() < 1e-3,
            "P4b must drop 0.60 tiles to lower floor 86.0 (no upward teleport), got {:.3}",
            bh.y
        );
        assert!(!aabb_overlaps_solid(&sim, bh.x, bh.y));
    }

    // 1c. R11A-GAP-1 (P4c): Manual dy = 1.0 descent out of ceiling shaft into open 2-high room
    //     (no shaft in fy+1..=fy+2) + manual dx = 1.0 drops 0.80 tiles to y = 70.0.
    {
        let mut sim = Simulation::new(11103, quarter_rules());
        sim.creatures_mut().clear();
        let sx = 32_i32;
        let fy = 67_i32;
        for x in (sx - 5)..=(sx + 5) {
            for y in (fy - 8)..=(fy + 5) {
                sim.world_mut().edit_tile(x, y, TileId::Stone);
                sim.world_mut().set_elevator_shaft_at(x, y, false);
                sim.world_mut().set_wire_at(x, y, false);
            }
        }
        for x in (sx - 2)..=(sx + 2) {
            for y in (fy + 1)..=(fy + 2) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
            for y in (fy - 3)..=(fy - 2) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
            for y in (fy - 7)..=(fy - 6) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
        for y in 0..(fy - 5) {
            sim.world_mut().edit_tile(sx - 4, y, TileId::Air);
        }
        sim.world_mut().edit_tile(sx - 4, fy - 5, TileId::SolarPanel);
        for x in (sx - 4)..=sx {
            sim.world_mut().set_wire_at(x, fy - 5, true);
        }
        sim.world_mut().edit_tile(sx, fy - 5, TileId::ElevatorMotor);
        for y in (fy - 5)..=fy {
            sim.world_mut().set_elevator_shaft_at(sx, y, true);
        }
        sim.set_time_of_day(0.5);
        step_n(&mut sim, 4);
        assert!(sim.world().elevator_powered_at(sx, fy));
        assert!(!sim.world().has_elevator_shaft_at(sx, fy + 1));
        assert!(!sim.world().has_elevator_shaft_at(sx, fy + 2));

        {
            let bh = sim.active_blockhead_mut();
            bh.x = sx as f32 + 0.5;
            bh.y = (fy - 1) as f32;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
        }
        sim.tap_tile(sx + 1, fy - 6, TapMode::Action);
        sim.step(1.0 / 30.0, ManualInput::default());
        assert_eq!(sim.active_blockhead().activity, ActivityState::RidingElevator);
        for _ in 0..6 {
            sim.step(
                DT,
                ManualInput {
                    dy: 1.0,
                    ..ManualInput::default()
                },
            );
        }
        assert_eq!(sim.active_blockhead().activity, ActivityState::RidingElevator);
        assert!(
            (sim.active_blockhead().y - 69.20).abs() < 0.02,
            "P4c precondition: expected y ~= 69.20, got {:.3}",
            sim.active_blockhead().y
        );

        sim.step(
            DT,
            ManualInput {
                dx: 1.0,
                ..ManualInput::default()
            },
        );
        let bh = sim.active_blockhead();
        assert_eq!(bh.activity, ActivityState::Idle);
        assert!(
            (bh.y - 70.0).abs() < 1e-3,
            "P4c must drop 0.80 tiles to lower room floor 70.0, got {:.3}",
            bh.y
        );
        assert!(!aabb_overlaps_solid(&sim, bh.x, bh.y));
    }

    // 1d. R11A-GAP-1 security guard: 1-tile solid unpowered Stone barrier directly below shaft
    //     must still block downward clearing completely (0 vault penetration).
    {
        let mut sim = Simulation::new(11104, quarter_rules());
        sim.creatures_mut().clear();
        let sx = 24_i32;
        for x in (sx - 3)..=(sx + 3) {
            for y in 60..=73 {
                sim.world_mut().edit_tile(x, y, TileId::Stone);
                sim.world_mut().set_elevator_shaft_at(x, y, false);
            }
        }
        for y in 65..=67 {
            sim.world_mut().set_elevator_shaft_at(sx, y, true);
        }
        // Open lower vault at 69..=70 separated by 1-tile unpowered solid Stone barrier at y = 68.
        let lower_vault = TilePos::new(sx + 1, 70);
        for x in sx..=(sx + 1) {
            for y in 69..=70 {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
        sim.world_mut()
            .edit_tile(lower_vault.x, lower_vault.y, TileId::TreasureChest);
        let mut chest = ChestState::new(ChestKind::Treasure);
        chest.add_stack(ItemStack::new(ItemId::Diamond, 10));
        sim.world_mut().chests.insert(lower_vault, chest);

        let start_y = 67.8_f32;
        {
            let bh = sim.active_blockhead_mut();
            bh.x = sx as f32 + 0.5;
            bh.y = start_y;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.activity = ActivityState::RidingElevator;
        }
        step_n(&mut sim, 5);
        let bh = sim.active_blockhead();
        assert_eq!(bh.activity, ActivityState::RidingElevator);
        assert!(
            (bh.y - start_y).abs() < 1e-4,
            "1-tile unpowered Stone barrier below shaft must hold y={start_y:.2}, got {:.3}",
            bh.y
        );
        assert_eq!(
            sim.select_active_station(lower_vault),
            Err(CraftError::StationOutOfRange)
        );
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::Diamond), 0);
    }

    // 2. R11A-GAP-2 (P5b): Legal off-center (sx + 0.05, fy) + 120Hz tap frame (dt = 0.008)
    //    + hold manual dy = -1.0 UP past shaft top beside solid Stone wall at sx - 1
    //    must center cleanly in open Air (x = sx + 0.5, Idle, !aabb_overlaps_solid, zero softlock).
    {
        let mut sim = Simulation::new(11202, quarter_rules());
        sim.creatures_mut().clear();
        let sx = 32_i32;
        let fy = 67_i32;
        for x in (sx - 5)..=(sx + 5) {
            for y in (fy - 7)..=(fy + 7) {
                sim.world_mut().edit_tile(x, y, TileId::Stone);
                sim.world_mut().set_elevator_shaft_at(x, y, false);
                sim.world_mut().set_wire_at(x, y, false);
            }
        }
        for x in (sx - 2)..=sx {
            for y in (fy - 2)..=(fy - 1) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
            for y in (fy + 4)..=(fy + 5) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
        for y in (fy - 5)..=(fy - 3) {
            sim.world_mut().edit_tile(sx, y, TileId::Air);
        }
        for y in 0..(fy + 5) {
            sim.world_mut().edit_tile(sx - 4, y, TileId::Air);
        }
        sim.world_mut().edit_tile(sx - 4, fy + 5, TileId::SolarPanel);
        for x in (sx - 4)..=sx {
            sim.world_mut().set_wire_at(x, fy + 5, true);
        }
        sim.world_mut().edit_tile(sx, fy + 5, TileId::ElevatorMotor);
        for y in fy..=(fy + 5) {
            sim.world_mut().set_elevator_shaft_at(sx, y, true);
        }
        sim.set_time_of_day(0.5);
        step_n(&mut sim, 4);

        {
            let bh = sim.active_blockhead_mut();
            bh.x = sx as f32 + 0.05;
            bh.y = fy as f32;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
        }
        assert!(!aabb_overlaps_solid(
            &sim,
            sim.active_blockhead().x,
            sim.active_blockhead().y
        ));

        sim.tap_tile(sx - 1, fy + 5, TapMode::Action);
        sim.step(0.008, ManualInput::default());
        assert_eq!(sim.active_blockhead().activity, ActivityState::RidingElevator);

        for _ in 0..30 {
            sim.step(
                DT,
                ManualInput {
                    dy: -1.0,
                    ..ManualInput::default()
                },
            );
        }
        let bh = sim.active_blockhead();
        assert_eq!(bh.activity, ActivityState::Idle, "P5b must exit cleanly in open Air");
        assert!(
            sim.world().shortest_dx(bh.x, sx as f32 + 0.5).abs() < 1e-3,
            "P5b must center to sx + 0.5, got x={:.3}",
            bh.x
        );
        assert!(!aabb_overlaps_solid(&sim, bh.x, bh.y));

        // Direct guard check: even an off-center RidingElevator state already in open Air beside
        // solid wall sx - 1 with zero overlapping shaft rows centers cleanly to sx + 0.5 and Idle.
        {
            let bh = sim.active_blockhead_mut();
            bh.x = sx as f32 + 0.098;
            bh.y = (fy - 2) as f32 - 0.5;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.activity = ActivityState::RidingElevator;
        }
        assert!(aabb_overlaps_solid(
            &sim,
            sim.active_blockhead().x,
            sim.active_blockhead().y
        ));
        sim.step(DT, ManualInput::default());
        let bh = sim.active_blockhead();
        assert_eq!(bh.activity, ActivityState::Idle);
        assert!(sim.world().shortest_dx(bh.x, sx as f32 + 0.5).abs() < 1e-3);
        assert!(!aabb_overlaps_solid(&sim, bh.x, bh.y));
    }

    // 3. R11A-GAP-3: Loaded SteamLocomotive with freight_cars = 4 and truncated cargo = []
    //    must resize cargo to 32 slots so cargo_capacity == cargo_slots.len() and deposits succeed.
    {
        let mut sim = Simulation::new(11301, quarter_rules());
        sim.creatures_mut().clear();
        let sp = sim.world().spawn_portal_pos();
        let fy = sp.y + 1;
        clear_flat_strip(&mut sim, sp.x - 4, sp.x + 12, fy, 6);
        let rail_x = sp.x + 4;
        for dx in -1..=4 {
            sim.world_mut().edit_tile(rail_x + dx, fy - 1, TileId::Rail);
        }
        {
            let bh = sim.active_blockhead_mut();
            bh.x = rail_x as f32 + 0.5;
            bh.y = fy as f32;
            bh.inventory.add_item(ItemId::SteamLocomotive, 1);
            bh.inventory.add_item(ItemId::Diamond, 5);
        }
        assert!(sim.board_or_exit_vehicle());
        let vid = sim
            .hud_snapshot()
            .active_vehicle
            .expect("active SteamLocomotive")
            .id;
        for _ in 0..4 {
            assert_eq!(
                sim.active_blockhead_mut()
                    .inventory
                    .add_item(ItemId::FreightCar, 1),
                0
            );
            sim.couple_train_car(vid, ItemId::FreightCar)
                .expect("couple FreightCar");
        }
        assert_eq!(
            sim.hud_snapshot()
                .active_vehicle
                .expect("4-car SteamLocomotive")
                .cargo_capacity,
            32
        );

        let raw = sim.to_save_json();
        let mut parsed: Value = serde_json::from_str(&raw).expect("valid save JSON");
        assert_eq!(
            parsed["vehicles"][0]["spec"]["cargo"]
                .as_array()
                .expect("spec.cargo array")
                .len(),
            32
        );
        parsed["vehicles"][0]["spec"]["cargo"] = Value::Array(Vec::new());
        assert!(
            parsed["vehicles"][0]["spec"]["cargo"]
                .as_array()
                .expect("mutated spec.cargo array")
                .is_empty()
        );
        let mutated = serde_json::to_string(&parsed).expect("reserialize mutated save JSON");

        let mut loaded =
            Simulation::from_save_json(&mutated).expect("truncated cargo save must load cleanly");
        let v_before = loaded
            .hud_snapshot()
            .active_vehicle
            .expect("loaded SteamLocomotive");
        assert_eq!(v_before.freight_cars, 4);
        assert_eq!(v_before.cargo_capacity, 32);
        assert_eq!(v_before.cargo_slots.len(), 32);
        assert!(v_before.cargo_slots.iter().all(Option::is_none));

        let dia_slot = loaded
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::Diamond)
            .expect("Diamond slot");
        loaded
            .train_cargo_transfer(v_before.id, dia_slot, true, 1)
            .expect("deposit into resized locomotive cargo must succeed");
        let v_after = loaded
            .hud_snapshot()
            .active_vehicle
            .expect("loaded SteamLocomotive after deposit");
        assert_eq!(
            v_after.cargo_slots[0],
            Some(ItemStack::new(ItemId::Diamond, 1))
        );

        let partial_raw = loaded.to_save_json();
        let mut partial_parsed: Value =
            serde_json::from_str(&partial_raw).expect("valid save JSON after deposit");
        {
            let cargo_arr = partial_parsed["vehicles"][0]["spec"]["cargo"]
                .as_array_mut()
                .expect("partial spec.cargo array");
            assert_eq!(cargo_arr.len(), 32);
            cargo_arr.truncate(1);
            assert_eq!(cargo_arr.len(), 1);
        }
        let partial_mutated =
            serde_json::to_string(&partial_parsed).expect("reserialize partially truncated save");
        let partial_loaded = Simulation::from_save_json(&partial_mutated)
            .expect("partially truncated cargo save must load cleanly");
        let v_partial = partial_loaded
            .hud_snapshot()
            .active_vehicle
            .expect("partially truncated SteamLocomotive");
        assert_eq!(v_partial.freight_cars, 4);
        assert_eq!(v_partial.cargo_capacity, 32);
        assert_eq!(v_partial.cargo_slots.len(), 32);
        assert_eq!(
            v_partial.cargo_slots[0],
            Some(ItemStack::new(ItemId::Diamond, 1))
        );
        assert!(v_partial.cargo_slots[1..].iter().all(Option::is_none));
    }
}

#[test]
fn t5_r12_gap1_to_2_symmetric_elevator_down_and_bedrock_floor_settle() {
    let aabb_overlaps_solid = |sim: &Simulation, x: f32, y: f32| -> bool {
        let left_tx = sim.world().wrap_x((x - BLOCKHEAD_HALF_W + 0.002).floor() as i32) as i32;
        let right_tx = sim.world().wrap_x((x + BLOCKHEAD_HALF_W - 0.002).floor() as i32) as i32;
        let top_ty = (y - BLOCKHEAD_HEIGHT + 0.002).floor() as i32;
        let bot_ty = (y - 0.002).floor() as i32;
        (top_ty..=bot_ty).any(|row| {
            sim.world().tile_at(left_tx, row).is_solid()
                || sim.world().tile_at(right_tx, row).is_solid()
        })
    };

    // 1. R12A-GAP-1: Concealed electric elevator shaft ending at head row fy + 1 above
    //    lower tunnel floor row (sx, fy + 2) holding Air, Rail, Workbench, WoodChest, or WoodDoor
    //    must support symmetric UP and DOWN tap-to-ride, while a 1-tile solid unpowered
    //    Stone barrier below the shaft still blocks downward routing.
    for (idx, floor_tile) in [
        TileId::Air,
        TileId::Rail,
        TileId::Workbench,
        TileId::WoodChest,
        TileId::WoodDoor,
    ]
    .into_iter()
    .enumerate()
    {
        let mut sim = Simulation::new(12501 + idx as u32, quarter_rules());
        sim.creatures_mut().clear();
        let sx = 32_i32;
        let fy = 67_i32;

        for x in (sx - 5)..=(sx + 5) {
            for y in (fy - 9)..=(fy + 5) {
                sim.world_mut().edit_tile(x, y, TileId::Stone);
                sim.world_mut().set_elevator_shaft_at(x, y, false);
                sim.world_mut().set_wire_at(x, y, false);
            }
        }
        for x in (sx - 2)..=(sx + 2) {
            for y in (fy + 1)..=(fy + 2) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
            for y in (fy - 7)..=(fy - 6) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
        for y in 0..(fy - 5) {
            sim.world_mut().edit_tile(sx - 4, y, TileId::Air);
        }
        sim.world_mut().edit_tile(sx - 4, fy - 5, TileId::SolarPanel);
        for x in (sx - 4)..=sx {
            sim.world_mut().set_wire_at(x, fy - 5, true);
        }
        sim.world_mut().edit_tile(sx, fy - 5, TileId::ElevatorMotor);
        for y in (fy - 5)..=(fy + 1) {
            sim.world_mut().set_elevator_shaft_at(sx, y, true);
        }
        sim.world_mut().edit_tile(sx, fy + 2, floor_tile);
        sim.world_mut().set_elevator_shaft_at(sx, fy + 2, false);
        sim.set_time_of_day(0.5);
        step_n(&mut sim, 4);

        {
            let bh = sim.active_blockhead_mut();
            bh.x = (sx - 1) as f32 + 0.5;
            bh.y = (fy + 3) as f32;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
        }
        sim.tap_tile(sx + 1, fy - 6, TapMode::Action);
        step_n(&mut sim, 80);
        {
            let bh = sim.active_blockhead();
            assert_eq!(
                bh.activity,
                ActivityState::Idle,
                "UP elevator arrival must settle to Idle for floor_tile={floor_tile:?}"
            );
            assert!(
                (bh.y - (fy - 5) as f32).abs() < 0.05
                    && sim.world().shortest_dx(bh.x, (sx + 1) as f32 + 0.5).abs() < 0.45,
                "UP tap must reach upper tunnel for floor_tile={floor_tile:?}, got ({:.2}, {:.2})",
                bh.x,
                bh.y
            );
            assert!(!aabb_overlaps_solid(&sim, bh.x, bh.y));
        }

        sim.tap_tile(sx - 1, fy + 2, TapMode::Action);
        step_n(&mut sim, 80);
        {
            let bh = sim.active_blockhead();
            assert_eq!(
                bh.activity,
                ActivityState::Idle,
                "DOWN elevator arrival must settle to Idle for floor_tile={floor_tile:?}"
            );
            assert!(
                (bh.y - (fy + 3) as f32).abs() < 0.05
                    && sim.world().shortest_dx(bh.x, (sx - 1) as f32 + 0.5).abs() < 0.45,
                "DOWN tap must return to lower tunnel for floor_tile={floor_tile:?}, got ({:.2}, {:.2})",
                bh.x,
                bh.y
            );
            assert!(!aabb_overlaps_solid(&sim, bh.x, bh.y));
        }
    }

    // 1-tile solid unpowered Stone barrier below shaft must still block downward routing.
    {
        let mut sim = Simulation::new(12510, quarter_rules());
        sim.creatures_mut().clear();
        let sx = 32_i32;
        let fy = 67_i32;
        for x in (sx - 5)..=(sx + 5) {
            for y in (fy - 9)..=(fy + 6) {
                sim.world_mut().edit_tile(x, y, TileId::Stone);
                sim.world_mut().set_elevator_shaft_at(x, y, false);
                sim.world_mut().set_wire_at(x, y, false);
            }
        }
        for x in (sx - 2)..=(sx + 2) {
            for y in (fy - 7)..=(fy - 6) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
            for y in (fy + 3)..=(fy + 4) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
        for y in 0..(fy - 5) {
            sim.world_mut().edit_tile(sx - 4, y, TileId::Air);
        }
        sim.world_mut().edit_tile(sx - 4, fy - 5, TileId::SolarPanel);
        for x in (sx - 4)..=sx {
            sim.world_mut().set_wire_at(x, fy - 5, true);
        }
        sim.world_mut().edit_tile(sx, fy - 5, TileId::ElevatorMotor);
        for y in (fy - 5)..=(fy + 1) {
            sim.world_mut().set_elevator_shaft_at(sx, y, true);
        }
        // Row fy + 2 remains unpowered solid Stone separating shaft bottom fy + 1 from room fy + 3..=fy + 4.
        sim.set_time_of_day(0.5);
        step_n(&mut sim, 4);

        {
            let bh = sim.active_blockhead_mut();
            bh.x = (sx + 1) as f32 + 0.5;
            bh.y = (fy - 5) as f32;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
        }
        sim.tap_tile(sx - 1, fy + 4, TapMode::Action);
        step_n(&mut sim, 80);
        let bh = sim.active_blockhead();
        assert!(
            bh.y <= (fy + 2) as f32,
            "1-tile solid unpowered Stone barrier below shaft must block downward routing, got y={:.2}",
            bh.y
        );
        assert!(!aabb_overlaps_solid(&sim, bh.x, bh.y));
    }

    // 2. R12A-GAP-2: Standing idle or sleeping on natural Bedrock (y = h - 2) in both
    //    Quarter (h = 128) and Standard (h = 160) worlds must settle with vy == 0.0,
    //    preserve Idle / Sleeping activity, and drain idle energy identically to Stone.
    for (world_size, expected_h) in [
        (WorldSize::Quarter, 128_i32),
        (WorldSize::Standard, 160_i32),
    ] {
        let mut rules = CustomRules::standard();
        rules.world_size = world_size;

        let mut sim_bedrock = Simulation::new(12520, rules);
        let mut sim_stone = Simulation::new(12520, rules);
        sim_bedrock.creatures_mut().clear();
        sim_stone.creatures_mut().clear();
        assert_eq!(sim_bedrock.world().height() as i32, expected_h);

        let bx = 32_i32;
        let bedrock_y = expected_h - 2;
        assert_eq!(
            sim_bedrock.world().tile_at(bx, bedrock_y),
            TileId::Bedrock,
            "natural Bedrock must occupy row h - 2 ({bedrock_y})"
        );

        for x in (bx - 2)..=(bx + 2) {
            sim_bedrock.world_mut().edit_tile(x, bedrock_y - 1, TileId::Air);
            sim_bedrock.world_mut().edit_tile(x, bedrock_y - 2, TileId::Air);

            sim_stone.world_mut().edit_tile(x, bedrock_y - 1, TileId::Stone);
            sim_stone.world_mut().edit_tile(x, bedrock_y - 2, TileId::Air);
            sim_stone.world_mut().edit_tile(x, bedrock_y - 3, TileId::Air);
        }
        sim_bedrock.set_time_of_day(0.5);
        sim_stone.set_time_of_day(0.5);

        {
            let bh = sim_bedrock.active_blockhead_mut();
            bh.x = bx as f32 + 0.5;
            bh.y = bedrock_y as f32;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.activity = ActivityState::Idle;
            bh.stats.energy = 100.0;
            bh.clear_queue();
        }
        {
            let bh = sim_stone.active_blockhead_mut();
            bh.x = bx as f32 + 0.5;
            bh.y = (bedrock_y - 1) as f32;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.activity = ActivityState::Idle;
            bh.stats.energy = 100.0;
            bh.clear_queue();
        }

        step_n(&mut sim_bedrock, 100);
        step_n(&mut sim_stone, 100);

        let bh_bed = sim_bedrock.active_blockhead();
        let bh_stone = sim_stone.active_blockhead();
        let bedrock_drain = 100.0 - bh_bed.stats.energy;
        let stone_drain = 100.0 - bh_stone.stats.energy;

        assert_eq!(
            bh_bed.vy, 0.0,
            "idle Blockhead on Bedrock ({world_size:?}) must keep vy == 0.0"
        );
        assert_eq!(
            bh_bed.activity,
            ActivityState::Idle,
            "idle Blockhead on Bedrock ({world_size:?}) must remain Idle"
        );
        assert!((bh_bed.y - bedrock_y as f32).abs() < 1e-4);
        assert!(
            (bedrock_drain - stone_drain).abs() <= 1e-3,
            "Bedrock idle energy drain ({bedrock_drain:.4}) must match Stone ({stone_drain:.4}) for {world_size:?}"
        );

        sim_bedrock.active_blockhead_mut().stats.energy = 50.0;
        sim_bedrock.sleep_active();
        step_n(&mut sim_bedrock, 20);
        let bh_sleep = sim_bedrock.active_blockhead();
        assert!(
            matches!(bh_sleep.activity, ActivityState::Sleeping { .. }),
            "sleep_active() on natural Bedrock ({world_size:?}) must stay Sleeping, got {:?}",
            bh_sleep.activity
        );
        assert_eq!(
            bh_sleep.vy, 0.0,
            "sleeping Blockhead on natural Bedrock ({world_size:?}) must keep vy == 0.0"
        );
        assert!((bh_sleep.y - bedrock_y as f32).abs() < 1e-4);
        assert!(bh_sleep.stats.energy > 50.0);
    }
}

#[test]
fn t5_r13_gap1_to_2_high_hz_idle_floor_settle_and_hanging_shaft_chasm_guard() {
    // 1. R13A-GAP-1: High-refresh-rate idle floor landing must settle cleanly without
    //    sub-EPS micro-sink, Idle<->Moving oscillation, or inflated energy drain across
    //    default Spawn StoneBrick, Stone, Grass, WoodPlatform, Trapdoor, and natural Bedrock.
    for fps in [20_usize, 60, 120, 144, 240, 360] {
        let mut sim = Simulation::new(42, CustomRules::standard());
        sim.creatures_mut().clear();
        sim.set_time_of_day(0.5);
        for _ in 0..10 {
            sim.step(1.0 / 60.0, ManualInput::default());
        }
        let base_y = sim.active_blockhead().y;
        sim.active_blockhead_mut().stats.energy = 100.0;

        let dt = 1.0_f32 / fps as f32;
        let ticks = fps * 5;
        let mut moving_frames = 0_usize;
        let mut max_vy = 0.0_f32;
        let mut max_sink = 0.0_f32;
        for _ in 0..ticks {
            sim.step(dt, ManualInput::default());
            let bh = sim.active_blockhead();
            if bh.activity == ActivityState::Moving {
                moving_frames += 1;
            }
            max_vy = max_vy.max(bh.vy.abs());
            max_sink = max_sink.max((bh.y - base_y).max(0.0));
        }

        let bh = sim.active_blockhead();
        let drain = 100.0 - bh.stats.energy;
        assert_eq!(
            moving_frames, 0,
            "idle on Spawn StoneBrick at {fps}Hz must have 0 Moving frames"
        );
        assert_eq!(
            max_vy, 0.0,
            "idle on Spawn StoneBrick at {fps}Hz must keep max_vy == 0.0"
        );
        assert!(
            max_sink <= 1e-5,
            "idle on Spawn StoneBrick at {fps}Hz must not micro-sink, got {max_sink:.6}"
        );
        assert_eq!(
            bh.activity,
            ActivityState::Idle,
            "idle on Spawn StoneBrick at {fps}Hz must remain Idle"
        );
        assert!(
            (drain - 0.400).abs() <= 1e-2,
            "idle on Spawn StoneBrick at {fps}Hz must drain ~0.400 energy over 5s, got {drain:.4}"
        );
    }

    // 120Hz verification on Stone, Grass, WoodPlatform, Trapdoor, and natural Bedrock (Quarter h=128)
    // including Bedrock-vs-Stone energy drain parity.
    let mut stone_drain_120 = 0.0_f32;
    let mut bedrock_drain_120 = 0.0_f32;
    for floor_tile in [
        TileId::Stone,
        TileId::Grass,
        TileId::WoodPlatform,
        TileId::Trapdoor,
        TileId::Bedrock,
    ] {
        let mut sim = Simulation::new(13501, quarter_rules());
        sim.creatures_mut().clear();
        sim.set_time_of_day(0.5);
        let h = sim.world().height() as i32;
        assert_eq!(h, 128);
        let bx = 32_i32;
        let floor_y = if floor_tile == TileId::Bedrock {
            h - 2
        } else {
            h - 3
        };
        if floor_tile == TileId::Bedrock {
            assert_eq!(sim.world().tile_at(bx, floor_y), TileId::Bedrock);
        }
        for x in (bx - 2)..=(bx + 2) {
            if floor_tile != TileId::Bedrock {
                sim.world_mut().edit_tile(x, floor_y, floor_tile);
            }
            sim.world_mut().edit_tile(x, floor_y - 1, TileId::Air);
            sim.world_mut().edit_tile(x, floor_y - 2, TileId::Air);
            sim.world_mut().edit_tile(x, floor_y - 3, TileId::Air);
        }
        {
            let bh = sim.active_blockhead_mut();
            bh.x = bx as f32 + 0.5;
            bh.y = floor_y as f32;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.activity = ActivityState::Idle;
            bh.stats.energy = 100.0;
            bh.clear_queue();
        }

        let dt = 1.0_f32 / 120.0;
        let mut moving_frames = 0_usize;
        let mut max_vy = 0.0_f32;
        let mut max_sink = 0.0_f32;
        for _ in 0..600 {
            sim.step(dt, ManualInput::default());
            let bh = sim.active_blockhead();
            if bh.activity == ActivityState::Moving {
                moving_frames += 1;
            }
            max_vy = max_vy.max(bh.vy.abs());
            max_sink = max_sink.max((bh.y - floor_y as f32).max(0.0));
        }
        let bh = sim.active_blockhead();
        let drain = 100.0 - bh.stats.energy;
        assert_eq!(
            moving_frames, 0,
            "120Hz idle on {floor_tile:?} must have 0 Moving frames"
        );
        assert_eq!(
            max_vy, 0.0,
            "120Hz idle on {floor_tile:?} must keep max_vy == 0.0"
        );
        assert!(
            max_sink <= 1e-5,
            "120Hz idle on {floor_tile:?} must not sink, got {max_sink:.6}"
        );
        assert_eq!(bh.activity, ActivityState::Idle);
        assert!(
            (drain - 0.400).abs() <= 1e-2,
            "120Hz idle on {floor_tile:?} must drain ~0.400 energy over 5s, got {drain:.4}"
        );
        if floor_tile == TileId::Stone {
            stone_drain_120 = drain;
        } else if floor_tile == TileId::Bedrock {
            bedrock_drain_120 = drain;
        }

        // Verify one-way descent still works cleanly on WoodPlatform and Trapdoor.
        if matches!(floor_tile, TileId::WoodPlatform | TileId::Trapdoor) {
            for x in (bx - 2)..=(bx + 2) {
                sim.world_mut().edit_tile(x, floor_y + 1, TileId::Air);
            }
            let drop_input = ManualInput {
                dy: 1.0,
                ..ManualInput::default()
            };
            for _ in 0..24 {
                sim.step(dt, drop_input);
            }
            assert!(
                sim.active_blockhead().y > floor_y as f32 + 0.1,
                "manual descent through {floor_tile:?} must still pass through at 120Hz, got y={:.3}",
                sim.active_blockhead().y
            );
        }
    }
    assert!(
        (bedrock_drain_120 - stone_drain_120).abs() <= 1e-2,
        "120Hz Bedrock ({bedrock_drain_120:.4}) vs Stone ({stone_drain_120:.4}) idle drain must match"
    );

    // Verify free-fall just above a floor row F does not prematurely snap, and jumping up still works.
    {
        let mut sim = Simulation::new(13502, quarter_rules());
        sim.creatures_mut().clear();
        let bx = 32_i32;
        let floor_y = 60_i32;
        for x in (bx - 2)..=(bx + 2) {
            sim.world_mut().edit_tile(x, floor_y, TileId::Stone);
            for y in (floor_y - 5)..floor_y {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
        {
            let bh = sim.active_blockhead_mut();
            bh.x = bx as f32 + 0.5;
            bh.y = floor_y as f32 - 0.01;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
        }
        sim.step(1.0 / 120.0, ManualInput::default());
        let bh_mid = sim.active_blockhead();
        assert!(
            bh_mid.y < floor_y as f32 && bh_mid.vy > 0.0,
            "free-fall at raw_next_y < F must not prematurely snap to F, got y={:.5}, vy={:.4}",
            bh_mid.y,
            bh_mid.vy
        );
        for _ in 0..20 {
            sim.step(1.0 / 120.0, ManualInput::default());
        }
        assert_eq!(sim.active_blockhead().y, floor_y as f32);
        assert_eq!(sim.active_blockhead().vy, 0.0);

        sim.step(
            1.0 / 120.0,
            ManualInput {
                jump: true,
                ..ManualInput::default()
            },
        );
        assert!(
            sim.active_blockhead().vy < 0.0 && sim.active_blockhead().y < floor_y as f32,
            "jump UP from grounded floor must ascend cleanly at 120Hz"
        );
    }

    // 2. R13A-GAP-2: Hanging shafts above a 12-tile open chasm (open powered ElevatorShaft,
    //    open unpowered ElevatorShaft, and hanging Ladder) must NEVER emit or traverse a
    //    downward edge into unsupported mid-air (32, 69), while supported descents and
    //    Trapdoor-to-Ladder descents continue working cleanly.
    #[derive(Clone, Copy, Debug)]
    enum HangingShaftKind {
        OpenPoweredElevator,
        OpenUnpoweredElevator,
        HangingLadder,
    }

    let bh_caps = MoveCapabilities::blockhead_default();
    for kind in [
        HangingShaftKind::OpenPoweredElevator,
        HangingShaftKind::OpenUnpoweredElevator,
        HangingShaftKind::HangingLadder,
    ] {
        let mut sim = Simulation::new(13600, quarter_rules());
        sim.creatures_mut().clear();
        let sx = 32_i32;
        let fy = 67_i32; // shaft spans y=63..=68; open chasm spans y=69..=79; floor at y=80.

        for x in (sx - 5)..=(sx + 5) {
            for y in (fy - 9)..=(fy + 14) {
                sim.world_mut().edit_tile(x, y, TileId::Stone);
                sim.world_mut().set_elevator_shaft_at(x, y, false);
                sim.world_mut().set_wire_at(x, y, false);
            }
        }
        // Upper room (y = 60..=61) standing on floor y = 62, and 12-tile open chasm y = 68..=79.
        for x in (sx - 2)..=(sx + 2) {
            for y in (fy - 7)..=(fy - 6) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
            for y in (fy + 1)..=(fy + 12) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
        // Carve shaft column y = 62..=68 open (unconcealed).
        for y in (fy - 5)..=(fy + 1) {
            sim.world_mut().edit_tile(sx, y, TileId::Air);
        }

        match kind {
            HangingShaftKind::OpenPoweredElevator => {
                for y in 0..(fy - 5) {
                    sim.world_mut().edit_tile(sx - 4, y, TileId::Air);
                }
                sim.world_mut().edit_tile(sx - 4, fy - 5, TileId::SolarPanel);
                for x in (sx - 4)..=sx {
                    sim.world_mut().set_wire_at(x, fy - 5, true);
                }
                sim.world_mut().edit_tile(sx, fy - 5, TileId::ElevatorMotor);
                sim.world_mut().set_elevator_shaft_at(sx, fy - 5, true);
                for y in (fy - 4)..=(fy + 1) {
                    sim.world_mut().edit_tile(sx, y, TileId::ElevatorShaft);
                    sim.world_mut().set_elevator_shaft_at(sx, y, true);
                }
            }
            HangingShaftKind::OpenUnpoweredElevator => {
                for y in (fy - 4)..=(fy + 1) {
                    sim.world_mut().edit_tile(sx, y, TileId::ElevatorShaft);
                    sim.world_mut().set_elevator_shaft_at(sx, y, true);
                }
            }
            HangingShaftKind::HangingLadder => {
                for y in (fy - 4)..=(fy + 1) {
                    sim.world_mut().edit_tile(sx, y, TileId::Ladder);
                }
            }
        }

        sim.set_time_of_day(0.5);
        step_n(&mut sim, 4);

        if let Some(steps) = find_path(sim.world(), sx, fy + 1, sx, fy + 2, 0, bh_caps) {
            assert!(
                steps.iter().all(|s| s.y <= fy + 1),
                "{kind:?}: find_path must not emit downward edge into mid-air (32, 69): {steps:?}"
            );
        }

        {
            let bh = sim.active_blockhead_mut();
            bh.x = (sx + 1) as f32 + 0.5;
            bh.y = (fy - 5) as f32;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
        }
        sim.tap_tile(sx, fy + 12, TapMode::Action);
        step_n(&mut sim, 120);

        let bh = sim.active_blockhead();
        let feet_row = (bh.y - 0.002).floor() as i32;
        assert!(
            feet_row <= fy + 1,
            "{kind:?}: tap_tile(32, 79) must NEVER step downward into unsupported mid-air (32, 69), got pos=({:.2}, {:.2}), feet_row={feet_row}",
            bh.x,
            bh.y
        );
        assert!(
            !(sim.world().tile_at(sx, feet_row) == TileId::Air
                && sim.world().tile_at(sx, feet_row + 1) == TileId::Air),
            "{kind:?}: Blockhead must not end up suspended in mid-air above chasm at ({:.2}, {:.2})",
            bh.x,
            bh.y
        );

        // Now add a solid floor directly beneath the shaft (y = 70, leaving Air at y = 69)
        // and confirm normal supported descent out of the shaft succeeds cleanly.
        for x in (sx - 2)..=(sx + 2) {
            sim.world_mut().edit_tile(x, fy + 3, TileId::Stone);
        }
        {
            let bh = sim.active_blockhead_mut();
            bh.x = (sx + 1) as f32 + 0.5;
            bh.y = (fy - 5) as f32;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
        }
        sim.tap_tile(sx - 1, fy + 2, TapMode::Action);
        step_n(&mut sim, 120);
        let bh_floor = sim.active_blockhead();
        assert_eq!(
            bh_floor.activity,
            ActivityState::Idle,
            "{kind:?}: supported descent onto floor must settle to Idle"
        );
        assert!(
            (bh_floor.y - (fy + 3) as f32).abs() < 0.05,
            "{kind:?}: supported descent must reach floor y={}, got ({:.2}, {:.2})",
            fy + 3,
            bh_floor.x,
            bh_floor.y
        );
    }

    // Confirm descending through a Trapdoor cap onto a Ladder and exiting onto a supported floor still works.
    {
        let mut sim = Simulation::new(13601, quarter_rules());
        sim.creatures_mut().clear();
        let sx = 32_i32;
        let cap_y = 62_i32;
        let floor_y = 68_i32;

        for x in (sx - 4)..=(sx + 4) {
            for y in (cap_y - 4)..=(floor_y + 2) {
                sim.world_mut().edit_tile(x, y, TileId::Stone);
            }
        }
        for x in (sx - 2)..=(sx + 2) {
            for y in (cap_y - 2)..cap_y {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
            for y in (floor_y - 2)..floor_y {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
        sim.world_mut().edit_tile(sx, cap_y, TileId::Trapdoor);
        for y in (cap_y + 1)..floor_y {
            sim.world_mut().edit_tile(sx, y, TileId::Ladder);
        }

        {
            let bh = sim.active_blockhead_mut();
            bh.x = sx as f32 + 0.5;
            bh.y = cap_y as f32;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
        }
        sim.tap_tile(sx - 1, floor_y - 1, TapMode::Action);
        step_n(&mut sim, 100);
        let bh = sim.active_blockhead();
        let left_tx = sim
            .world()
            .wrap_x((bh.x - BLOCKHEAD_HALF_W + 0.002).floor() as i32) as i32;
        let right_tx = sim
            .world()
            .wrap_x((bh.x + BLOCKHEAD_HALF_W - 0.002).floor() as i32) as i32;
        let top_ty = (bh.y - BLOCKHEAD_HEIGHT + 0.002).floor() as i32;
        let bot_ty = (bh.y - 0.002).floor() as i32;
        let overlaps_solid = (top_ty..=bot_ty).any(|row| {
            sim.world().tile_at(left_tx, row).is_solid()
                || sim.world().tile_at(right_tx, row).is_solid()
        });
        assert_eq!(
            bh.activity,
            ActivityState::Idle,
            "Trapdoor->Ladder descent must settle to Idle"
        );
        assert!(
            (bh.y - floor_y as f32).abs() < 0.05
                && sim.world().shortest_dx(bh.x, (sx - 1) as f32 + 0.5).abs() < 0.45,
            "Trapdoor->Ladder descent must arrive at ({}, {}), got ({:.2}, {:.2})",
            sx - 1,
            floor_y,
            bh.x,
            bh.y
        );
        assert!(!overlaps_solid);
    }
}

#[test]
fn t5_r14_gap1_diagonal_stairs_never_exit_into_unsupported_midair_or_phantom_bridge() {
    let bh_caps = MoveCapabilities::blockhead_default();
    let troll_caps = MoveCapabilities::cave_troll();

    let clear_dry_rect = |sim: &mut Simulation, x0: i32, x1: i32, y0: i32, y1: i32| {
        for x in x0..=x1 {
            for y in y0..=y1 {
                sim.world_mut().set_elevator_shaft_at(x, y, false);
                sim.world_mut().set_wire_at(x, y, false);
                sim.world_mut().edit_tile(x, y, TileId::Stone);
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
    };

    // Case 1: Chasm edge across interior (sx=32) and cylindrical wrap seams (sx=0, sx=191).
    for sx in [32_i32, 0_i32, 191_i32] {
        let mut sim = Simulation::new(14400, quarter_rules());
        sim.creatures_mut().clear();
        clear_dry_rect(&mut sim, sx - 4, sx + 6, 54, 74);

        for x in (sx - 4)..=(sx + 6) {
            sim.world_mut().edit_tile(x, 73, TileId::Stone);
        }
        for x in (sx - 4)..=sx {
            sim.world_mut().edit_tile(x, 61, TileId::Stone);
        }
        sim.world_mut().edit_tile(sx, 60, TileId::Stairs);

        let nx = sim.world().wrap_x(sx + 1) as i32;
        for (label, caps) in [("blockhead", bh_caps), ("cave_troll", troll_caps)] {
            for (target_name, ty) in [("midair_down", 61), ("chasm_floor", 72)] {
                let path = find_path(sim.world(), sx, 60, nx, ty, 0, caps);
                assert!(
                    path.is_none(),
                    "Case 1 sx={sx} {label} {target_name}: expected None over chasm, got {path:?}"
                );
            }
            if let Some(steps) = find_path(sim.world(), sx, 60, nx, 59, 0, caps) {
                assert!(
                    steps.iter().all(|s| {
                        s.x != nx
                            && s.mode != TraversalMode::Stairs
                            && is_standable_for(sim.world(), s.x, s.y, caps)
                    }),
                    "Case 1 sx={sx} {label} midair_up: must never step into unsupported mid-air ({nx}, 59): {steps:?}"
                );
            }
        }

        {
            let bh = sim.active_blockhead_mut();
            bh.x = sx as f32 + 0.5;
            bh.y = 61.0;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
        }
        sim.tap_tile(nx, 72, TapMode::Action);
        step_n(&mut sim, 120);

        let bh = sim.active_blockhead();
        let feet_row = (bh.y - 0.002).floor() as i32;
        assert!(
            feet_row <= 60 && (bh.y - 61.0).abs() < 0.05,
            "Case 1 sx={sx}: tap_tile({nx}, 72) must keep BH0 safely on ledge, got ({:.2}, {:.2}) feet_row={feet_row}",
            bh.x,
            bh.y
        );
    }

    // Case 2: Phantom air-bridge across 1-tile chasm onto a 1-block-higher opposite ledge.
    for sx in [32_i32, 0_i32, 191_i32] {
        let mut sim = Simulation::new(14401, quarter_rules());
        sim.creatures_mut().clear();
        clear_dry_rect(&mut sim, sx - 4, sx + 6, 54, 74);

        for x in (sx - 4)..=(sx + 6) {
            sim.world_mut().edit_tile(x, 73, TileId::Stone);
        }
        for x in (sx - 4)..=sx {
            sim.world_mut().edit_tile(x, 61, TileId::Stone);
        }
        sim.world_mut().edit_tile(sx, 60, TileId::Stairs);
        for x in (sx + 2)..=(sx + 6) {
            sim.world_mut().edit_tile(x, 60, TileId::Stone);
        }

        let prev_x = sim.world().wrap_x(sx - 1) as i32;
        let nx = sim.world().wrap_x(sx + 1) as i32;
        let far_edge_x = sim.world().wrap_x(sx + 2) as i32;
        let far_goal_x = sim.world().wrap_x(sx + 3) as i32;

        for (label, caps) in [("blockhead", bh_caps), ("cave_troll", troll_caps)] {
            for (origin_name, ox) in [("stair_edge", sx), ("near_ledge", prev_x)] {
                if let Some(steps) = find_path(sim.world(), ox, 60, far_goal_x, 59, 0, caps) {
                    assert!(
                        steps.iter().all(|s| {
                            s.x != nx
                                && s.x != far_edge_x
                                && s.x != far_goal_x
                                && s.mode != TraversalMode::Stairs
                                && is_standable_for(sim.world(), s.x, s.y, caps)
                        }),
                        "Case 2 sx={sx} {label} {origin_name}: must never emit phantom air-bridge across chasm: {steps:?}"
                    );
                }
            }
        }

        {
            let bh = sim.active_blockhead_mut();
            bh.x = prev_x as f32 + 0.5;
            bh.y = 61.0;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
        }
        sim.tap_tile(far_goal_x, 59, TapMode::Action);
        step_n(&mut sim, 160);

        let bh = sim.active_blockhead();
        let cur_col = sim.world().wrap_x(bh.x.floor() as i32) as i32;
        let feet_row = (bh.y - 0.002).floor() as i32;
        assert!(
            feet_row <= 60
                && (bh.y - 61.0).abs() < 1.05
                && cur_col != nx
                && cur_col != far_edge_x
                && cur_col != far_goal_x,
            "Case 2 sx={sx}: BH0 must stay safely on near ledge without crossing or falling into chasm, got ({:.2}, {:.2}) col={cur_col}",
            bh.x,
            bh.y
        );
    }

    // Case 3: Positive non-regression for both solid-backed and floating diagonal staircases
    // symmetrically UP and DOWN onto supported upper/lower landings (interior & wrap seam).
    for floating in [false, true] {
        for sx in [32_i32, 190_i32] {
            let mut sim = Simulation::new(14402, quarter_rules());
            sim.creatures_mut().clear();
            clear_dry_rect(&mut sim, sx - 2, sx + 7, 50, 74);

            for x in (sx - 2)..=(sx + 7) {
                sim.world_mut().edit_tile(x, 73, TileId::Stone);
            }
            // Lower supported landing at feet_row=60 (Stone at y=61).
            for x in (sx - 1)..=sx {
                sim.world_mut().edit_tile(x, 61, TileId::Stone);
            }
            // Diagonal 3-step staircase: (sx+1, 59), (sx+2, 58), (sx+3, 57).
            for step in 1..=3_i32 {
                let stair_x = sx + step;
                let stair_y = 60 - step;
                sim.world_mut().edit_tile(stair_x, stair_y, TileId::Stairs);
                if !floating {
                    sim.world_mut().edit_tile(stair_x, stair_y + 1, TileId::Stone);
                }
            }
            // Upper supported landing at feet_row=56 (Stone at y=57).
            for x in (sx + 4)..=(sx + 5) {
                sim.world_mut().edit_tile(x, 57, TileId::Stone);
            }

            let lower_x = sim.world().wrap_x(sx) as i32;
            let upper_x = sim.world().wrap_x(sx + 5) as i32;

            let up_path = find_path(sim.world(), lower_x, 60, upper_x, 56, 0, bh_caps)
                .expect("diagonal staircase UP path must exist");
            assert!(
                up_path.iter().any(|s| s.mode == TraversalMode::Stairs)
                    && up_path.last().map(|s| (s.x, s.y)) == Some((upper_x, 56)),
                "Case 3 floating={floating} sx={sx}: invalid UP path {up_path:?}"
            );

            let down_path = find_path(sim.world(), upper_x, 56, lower_x, 60, 0, bh_caps)
                .expect("diagonal staircase DOWN path must exist");
            assert!(
                down_path.iter().any(|s| s.mode == TraversalMode::Stairs)
                    && down_path.last().map(|s| (s.x, s.y)) == Some((lower_x, 60)),
                "Case 3 floating={floating} sx={sx}: invalid DOWN path {down_path:?}"
            );

            // Walk UP via tap_tile onto upper landing.
            {
                let bh = sim.active_blockhead_mut();
                bh.x = lower_x as f32 + 0.5;
                bh.y = 61.0;
                bh.vx = 0.0;
                bh.vy = 0.0;
                bh.clear_queue();
            }
            sim.tap_tile(upper_x, 56, TapMode::Action);
            step_n(&mut sim, 140);
            let bh_top = sim.active_blockhead();
            let top_col = sim.world().wrap_x(bh_top.x.floor() as i32) as i32;
            assert_eq!(
                bh_top.activity,
                ActivityState::Idle,
                "Case 3 floating={floating} sx={sx}: UP traversal must settle to Idle"
            );
            assert!(
                (bh_top.y - 57.0).abs() < 0.05 && top_col == upper_x,
                "Case 3 floating={floating} sx={sx}: UP traversal must reach upper landing col={upper_x}, y=57.0, got ({:.2}, {:.2}) col={top_col}",
                bh_top.x,
                bh_top.y
            );

            // Walk DOWN via tap_tile back onto lower landing.
            sim.tap_tile(lower_x, 60, TapMode::Action);
            step_n(&mut sim, 140);
            let bh_bot = sim.active_blockhead();
            let bot_col = sim.world().wrap_x(bh_bot.x.floor() as i32) as i32;
            assert_eq!(
                bh_bot.activity,
                ActivityState::Idle,
                "Case 3 floating={floating} sx={sx}: DOWN traversal must settle to Idle"
            );
            assert!(
                (bh_bot.y - 61.0).abs() < 0.05 && bot_col == lower_x,
                "Case 3 floating={floating} sx={sx}: DOWN traversal must reach lower landing col={lower_x}, y=61.0, got ({:.2}, {:.2}) col={bot_col}",
                bh_bot.x,
                bh_bot.y
            );
        }
    }
}

#[test]
fn t5_r15_gap1_to_3_stair_tunnel_shore_overhang_and_floating_stair_support() {
    let bh_caps = MoveCapabilities::blockhead_default();
    let troll_caps = MoveCapabilities::cave_troll();

    let clear_dry_rect = |sim: &mut Simulation, x0: i32, x1: i32, y0: i32, y1: i32| {
        for x in x0..=x1 {
            for y in y0..=y1 {
                sim.world_mut().set_elevator_shaft_at(x, y, false);
                sim.world_mut().set_wire_at(x, y, false);
                sim.world_mut().edit_tile(x, y, TileId::Stone);
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
    };

    // =========================================================================
    // 1. R15A-GAP-1: 2-high stepped-ceiling staircase tunnel (DOWN) must reject
    //    blocked edge without softlock; 3-high stepped-ceiling tunnel works UP & DOWN.
    // =========================================================================
    for sx in [32_i32, 0_i32, 190_i32, 191_i32] {
        for dir in [1_i32, -1_i32] {
            let mut sim = Simulation::new(15101, quarter_rules());
            sim.creatures_mut().clear();

            for k in -3..=8_i32 {
                let x = sx + dir * k;
                for y in 51..=64 {
                    sim.world_mut().set_elevator_shaft_at(x, y, false);
                    sim.world_mut().set_wire_at(x, y, false);
                    sim.world_mut().edit_tile(x, y, TileId::Stone);
                }
            }
            for k in [-1_i32, 0_i32] {
                let x = sx + dir * k;
                sim.world_mut().edit_tile(x, 59, TileId::Air);
                sim.world_mut().edit_tile(x, 60, TileId::Air);
            }
            for step in 1..=3_i32 {
                let x = sx + dir * step;
                sim.world_mut().edit_tile(x, 60 - step, TileId::Stairs);
                sim.world_mut().edit_tile(x, 59 - step, TileId::Air);
            }
            for k in [4_i32, 5_i32] {
                let x = sx + dir * k;
                sim.world_mut().edit_tile(x, 55, TileId::Air);
                sim.world_mut().edit_tile(x, 56, TileId::Air);
            }

            let lower_x = sim.world().wrap_x(sx) as i32;
            let upper_x = sim.world().wrap_x(sx + dir * 5) as i32;
            let upper_edge_x = sim.world().wrap_x(sx + dir * 4) as i32;

            for (label, caps) in [("blockhead", bh_caps), ("cave_troll", troll_caps)] {
                let up = find_path(sim.world(), lower_x, 60, upper_x, 56, 0, caps);
                assert!(
                    up.is_none(),
                    "R15A-GAP-1 2-high sx={sx} dir={dir} {label}: UP must reject blocked ceiling, got {up:?}"
                );
                let dn = find_path(sim.world(), upper_x, 56, lower_x, 60, 0, caps);
                if let Some(steps) = dn {
                    assert!(
                        steps.iter().all(|s| {
                            s.y == 56 && (s.x == upper_x || s.x == upper_edge_x)
                        }),
                        "R15A-GAP-1 2-high sx={sx} dir={dir} {label}: DOWN must not enter blocked 2-high stair tunnel, got {steps:?}"
                    );
                }
            }

            {
                let bh = sim.active_blockhead_mut();
                bh.x = upper_x as f32 + 0.5;
                bh.y = 57.0;
                bh.vx = 0.0;
                bh.vy = 0.0;
                bh.clear_queue();
            }
            let _ = sim.take_events();
            sim.tap_tile(lower_x, 60, TapMode::Action);
            step_n(&mut sim, 120);
            let bh = sim.active_blockhead();
            assert!(
                bh.action_queue.is_empty() && bh.active_path.is_empty(),
                "R15A-GAP-1 2-high sx={sx} dir={dir}: must clear cleanly without softlock (q={}, path_rem={})",
                bh.action_queue.len(),
                bh.active_path.len()
            );
            assert!(
                (bh.y - 57.0).abs() < 0.05,
                "R15A-GAP-1 2-high sx={sx} dir={dir}: BH0 must stay on upper landing y=57.0, got ({:.2}, {:.2})",
                bh.x,
                bh.y
            );

            // Carve 1 extra ceiling row above each stair step (3-high stepped ceiling)
            // and verify UP and DOWN both succeed symmetrically.
            for step in 1..=3_i32 {
                let x = sx + dir * step;
                sim.world_mut().edit_tile(x, 58 - step, TileId::Air);
            }
            sim.world_mut().edit_tile(sx, 58, TileId::Air);
            sim.world_mut().edit_tile(sx + dir * 4, 54, TileId::Air);

            for (label, caps) in [("blockhead", bh_caps), ("cave_troll", troll_caps)] {
                let up = find_path(sim.world(), lower_x, 60, upper_x, 56, 0, caps)
                    .unwrap_or_else(|| {
                        panic!("R15A-GAP-1 3-high sx={sx} dir={dir} {label}: UP path must exist")
                    });
                assert_eq!(
                    up.last().map(|s| (s.x, s.y)),
                    Some((upper_x, 56)),
                    "R15A-GAP-1 3-high sx={sx} dir={dir} {label}: UP must reach upper landing"
                );
                let dn = find_path(sim.world(), upper_x, 56, lower_x, 60, 0, caps)
                    .unwrap_or_else(|| {
                        panic!("R15A-GAP-1 3-high sx={sx} dir={dir} {label}: DOWN path must exist")
                    });
                assert_eq!(
                    dn.last().map(|s| (s.x, s.y)),
                    Some((lower_x, 60)),
                    "R15A-GAP-1 3-high sx={sx} dir={dir} {label}: DOWN must reach lower landing"
                );
            }

            if sx == 32 || sx == 190 {
                sim.tap_tile(lower_x, 60, TapMode::Action);
                step_n(&mut sim, 140);
                let bh_dn = sim.active_blockhead();
                assert!(
                    bh_dn.action_queue.is_empty()
                        && (bh_dn.y - 61.0).abs() < 0.05
                        && sim.world().wrap_x(bh_dn.x.floor() as i32) as i32 == lower_x,
                    "R15A-GAP-1 3-high sx={sx} dir={dir}: DOWN walk failed, pos=({:.2}, {:.2})",
                    bh_dn.x,
                    bh_dn.y
                );

                sim.tap_tile(upper_x, 56, TapMode::Action);
                step_n(&mut sim, 140);
                let bh_up = sim.active_blockhead();
                assert!(
                    bh_up.action_queue.is_empty()
                        && (bh_up.y - 57.0).abs() < 0.05
                        && sim.world().wrap_x(bh_up.x.floor() as i32) as i32 == upper_x,
                    "R15A-GAP-1 3-high sx={sx} dir={dir}: UP walk failed, pos=({:.2}, {:.2})",
                    bh_up.x,
                    bh_up.y
                );
            }
        }
    }

    // =========================================================================
    // 2. R15A-GAP-2: Shore climb-out under a 1-air-row Stone overhang at (x, y - 2)
    //    must reject cleanly and emit TargetUnreachable; open-sky climb-out still works.
    // =========================================================================
    for sx in [32_i32, 0_i32, 191_i32] {
        for dir in [1_i32, -1_i32] {
            let mut sim = Simulation::new(15102, quarter_rules());
            sim.creatures_mut().clear();

            for k in -4..=4_i32 {
                let x = sx + dir * k;
                for y in 54..=66 {
                    sim.world_mut().set_elevator_shaft_at(x, y, false);
                    sim.world_mut().set_wire_at(x, y, false);
                    sim.world_mut().edit_tile(x, y, TileId::Stone);
                    sim.world_mut().edit_tile(x, y, TileId::Air);
                }
            }
            for k in -4..=4_i32 {
                sim.world_mut().edit_tile(sx + dir * k, 65, TileId::Stone);
            }
            // Water basin at k in -3..=0, y in 60..=64 with solid overhang at y = 58 (1 air row at y = 59)
            for k in -3..=0_i32 {
                let x = sx + dir * k;
                sim.world_mut().edit_tile(x, 58, TileId::Stone);
                for y in 60..=64 {
                    sim.world_mut().edit_tile(x, y, TileId::Water);
                }
            }
            // Solid shore at k in 1..=3, y in 60..=64 (open air at y = 58, 59)
            for k in 1..=3_i32 {
                let x = sx + dir * k;
                for y in 60..=64 {
                    sim.world_mut().edit_tile(x, y, TileId::Stone);
                }
            }

            let start_x = sim.world().wrap_x(sx) as i32;
            let goal_x = sim.world().wrap_x(sx + dir * 2) as i32;

            for (label, caps) in [("blockhead", bh_caps), ("cave_troll", troll_caps)] {
                let path = find_path(sim.world(), start_x, 60, goal_x, 59, 0, caps);
                assert!(
                    path.is_none(),
                    "R15A-GAP-2 overhang sx={sx} dir={dir} {label}: must reject shore climb-out under (x, y-2) overhang, got {path:?}"
                );
            }

            {
                let bh = sim.active_blockhead_mut();
                bh.x = start_x as f32 + 0.5;
                bh.y = 61.0;
                bh.vx = 0.0;
                bh.vy = 0.0;
                bh.clear_queue();
            }
            let _ = sim.take_events();
            sim.tap_tile(goal_x, 59, TapMode::Action);
            step_n(&mut sim, 40);
            let events = sim.take_events();
            let bh = sim.active_blockhead();
            assert!(
                bh.action_queue.is_empty() && bh.active_path.is_empty(),
                "R15A-GAP-2 overhang sx={sx} dir={dir}: must not softlock in water (q={}, path_rem={})",
                bh.action_queue.len(),
                bh.active_path.len()
            );
            assert!(
                events.contains(&DomainEvent::TargetUnreachable {
                    blockhead_id: BlockheadId(0),
                }),
                "R15A-GAP-2 overhang sx={sx} dir={dir}: expected TargetUnreachable, got {events:?}"
            );

            // Remove the overhang -> open-sky shore climb-out must succeed cleanly.
            for k in -3..=0_i32 {
                sim.world_mut().edit_tile(sx + dir * k, 58, TileId::Air);
            }
            for (label, caps) in [("blockhead", bh_caps), ("cave_troll", troll_caps)] {
                let path = find_path(sim.world(), start_x, 60, goal_x, 59, 0, caps)
                    .unwrap_or_else(|| {
                        panic!("R15A-GAP-2 open-sky sx={sx} dir={dir} {label}: expected shore climb-out path")
                    });
                assert_eq!(
                    path.last().map(|s| (s.x, s.y)),
                    Some((goal_x, 59)),
                    "R15A-GAP-2 open-sky sx={sx} dir={dir} {label}: must reach shore"
                );
            }

            {
                let bh = sim.active_blockhead_mut();
                bh.x = start_x as f32 + 0.5;
                bh.y = 61.0;
                bh.vx = 0.0;
                bh.vy = 0.0;
                bh.clear_queue();
            }
            sim.tap_tile(goal_x, 59, TapMode::Action);
            step_n(&mut sim, 120);
            let bh_shore = sim.active_blockhead();
            assert!(
                bh_shore.action_queue.is_empty()
                    && (bh_shore.y - 60.0).abs() < 0.05
                    && sim.world().wrap_x(bh_shore.x.floor() as i32) as i32 == goal_x,
                "R15A-GAP-2 open-sky sx={sx} dir={dir}: BH0 must climb onto shore col={goal_x} y=60.0, got ({:.2}, {:.2})",
                bh_shore.x,
                bh_shore.y
            );
        }
    }

    // =========================================================================
    // 3. R15A-GAP-3: Floating TileId::Stairs physical standing support
    //    (Mine, Place, unfinished stair, ClearQueue/Sleep/Meditate/Exhaustion,
    //    120Hz/240Hz/360Hz idle stability, manual dy=1.0 drop-through, CaveTroll).
    // =========================================================================

    // 3A. Downward Mine (Dirt) and Place (Torch) from the middle of a complete 7-step floating staircase
    for sx in [32_i32, 190_i32] {
        for (hz, tick_dt, ticks) in [(20_u32, 0.05_f32, 200_usize), (120_u32, 1.0 / 120.0, 1200)] {
            // Downward Mine
            {
                let mut sim = Simulation::new(15201, quarter_rules());
                sim.creatures_mut().clear();
                clear_dry_rect(&mut sim, sx - 2, sx + 11, 46, 74);

                for x in (sx - 2)..=(sx + 11) {
                    sim.world_mut().edit_tile(x, 73, TileId::Stone);
                }
                for x in (sx - 1)..=sx {
                    sim.world_mut().edit_tile(x, 61, TileId::Stone);
                }
                for step in 1..=7_i32 {
                    sim.world_mut()
                        .edit_tile(sx + step, 60 - step, TileId::Stairs);
                }
                for x in (sx + 8)..=(sx + 9) {
                    sim.world_mut().edit_tile(x, 53, TileId::Stone);
                }
                let dirt_x = sim.world().wrap_x(sx + 4) as i32;
                sim.world_mut().edit_tile(dirt_x, 58, TileId::Dirt);

                let upper_x = sim.world().wrap_x(sx + 8) as i32;
                {
                    let bh = sim.active_blockhead_mut();
                    bh.x = upper_x as f32 + 0.5;
                    bh.y = 53.0;
                    bh.vx = 0.0;
                    bh.vy = 0.0;
                    bh.clear_queue();
                }
                sim.tap_tile(dirt_x, 58, TapMode::Action);
                for _ in 0..ticks {
                    sim.step(tick_dt, ManualInput::default());
                }
                let bh = sim.active_blockhead();
                assert!(
                    bh.y < 60.0,
                    "R15A-GAP-3 Downward Mine sx={sx} {hz}Hz: BH0 fell off floating stair to ({:.2}, {:.2})",
                    bh.x,
                    bh.y
                );
                assert_eq!(
                    sim.world().tile_at(dirt_x, 58),
                    TileId::Air,
                    "R15A-GAP-3 Downward Mine sx={sx} {hz}Hz: Dirt at ({dirt_x}, 58) must be mined cleanly"
                );
            }

            // Downward Place
            {
                let mut sim = Simulation::new(15201, quarter_rules());
                sim.creatures_mut().clear();
                clear_dry_rect(&mut sim, sx - 2, sx + 11, 46, 74);

                for x in (sx - 2)..=(sx + 11) {
                    sim.world_mut().edit_tile(x, 73, TileId::Stone);
                }
                for x in (sx - 1)..=sx {
                    sim.world_mut().edit_tile(x, 61, TileId::Stone);
                }
                for step in 1..=7_i32 {
                    sim.world_mut()
                        .edit_tile(sx + step, 60 - step, TileId::Stairs);
                }
                for x in (sx + 8)..=(sx + 9) {
                    sim.world_mut().edit_tile(x, 53, TileId::Stone);
                }
                let torch_x = sim.world().wrap_x(sx + 4) as i32;
                sim.world_mut()
                    .set_backwall(torch_x, 54, BackwallId::WoodWall);

                let upper_x = sim.world().wrap_x(sx + 8) as i32;
                {
                    let bh = sim.active_blockhead_mut();
                    bh.x = upper_x as f32 + 0.5;
                    bh.y = 53.0;
                    bh.vx = 0.0;
                    bh.vy = 0.0;
                    bh.clear_queue();
                    bh.inventory.add_item(ItemId::Torch, 5);
                }
                let torch_slot = sim
                    .active_blockhead()
                    .inventory
                    .find_item_slot(ItemId::Torch)
                    .expect("Torch slot");
                assert!(sim.select_slot_for_place(torch_slot));

                sim.tap_tile(torch_x, 54, TapMode::Place);
                for _ in 0..ticks {
                    sim.step(tick_dt, ManualInput::default());
                }
                let bh = sim.active_blockhead();
                assert!(
                    bh.y < 60.0,
                    "R15A-GAP-3 Downward Place sx={sx} {hz}Hz: BH0 fell off floating stair to ({:.2}, {:.2})",
                    bh.x,
                    bh.y
                );
                assert_eq!(
                    sim.world().tile_at(torch_x, 54),
                    TileId::Torch,
                    "R15A-GAP-3 Downward Place sx={sx} {hz}Hz: Torch at ({torch_x}, 54) must be placed"
                );
            }
        }
    }

    // 3B. Downward unfinished floating staircase across sx in {32, 0, 191}
    for sx in [32_i32, 0_i32, 191_i32] {
        let mut sim = Simulation::new(15103, quarter_rules());
        sim.creatures_mut().clear();
        clear_dry_rect(&mut sim, sx - 6, sx + 8, 52, 74);

        for x in (sx - 6)..=(sx + 8) {
            sim.world_mut().edit_tile(x, 73, TileId::Stone);
        }
        for x in (sx + 3)..=(sx + 6) {
            sim.world_mut().edit_tile(x, 58, TileId::Stone);
        }
        sim.world_mut().edit_tile(sx + 2, 58, TileId::Stairs);
        sim.world_mut().edit_tile(sx + 1, 59, TileId::Stairs);
        for x in (sx - 4)..=(sx - 2) {
            sim.world_mut().edit_tile(x, 61, TileId::Stone);
        }

        let start_x = sim.world().wrap_x(sx + 3) as i32;
        let goal_x = sim.world().wrap_x(sx - 3) as i32;
        {
            let bh = sim.active_blockhead_mut();
            bh.x = start_x as f32 + 0.5;
            bh.y = 58.0;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
        }
        sim.tap_tile(goal_x, 60, TapMode::Action);
        step_n(&mut sim, 180);

        let bh = sim.active_blockhead();
        assert_eq!(
            bh.activity,
            ActivityState::Idle,
            "R15A-GAP-3 unfinished stair sx={sx}: BH0 must settle to Idle on bottom floating stair"
        );
        assert!(
            (bh.y - 60.0).abs() < 0.05,
            "R15A-GAP-3 unfinished stair sx={sx}: expected y=60.0 on bottom stair, got ({:.2}, {:.2})",
            bh.x,
            bh.y
        );
    }

    // 3C. Mid-climb & mid-descent clear_queue_active(), sleep_active(), meditate_active(),
    //     exhaustion, high-Hz idle stability (120Hz/240Hz/360Hz), and manual dy=1.0 drop-through
    for action_kind in [
        "climb_clear",
        "climb_sleep",
        "climb_meditate",
        "descend_clear",
        "descend_exhaust",
    ] {
        let mut sim = Simulation::new(15105, quarter_rules());
        sim.creatures_mut().clear();
        let sx = 32_i32;
        clear_dry_rect(&mut sim, sx - 2, sx + 9, 48, 74);

        for x in (sx - 2)..=(sx + 9) {
            sim.world_mut().edit_tile(x, 73, TileId::Stone);
        }
        for x in (sx - 1)..=sx {
            sim.world_mut().edit_tile(x, 61, TileId::Stone);
        }
        for step in 1..=5_i32 {
            sim.world_mut()
                .edit_tile(sx + step, 60 - step, TileId::Stairs);
        }
        for x in (sx + 6)..=(sx + 7) {
            sim.world_mut().edit_tile(x, 55, TileId::Stone);
        }

        let descending = action_kind.starts_with("descend");
        {
            let bh = sim.active_blockhead_mut();
            if descending {
                bh.x = (sx + 6) as f32 + 0.5;
                bh.y = 55.0;
            } else {
                bh.x = sx as f32 + 0.5;
                bh.y = 61.0;
            }
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
        }
        if descending {
            sim.tap_tile(sx, 60, TapMode::Action);
            assert!(
                step_until(&mut sim, 80, |s| s.active_blockhead().x <= (sx + 4) as f32 + 0.45),
                "R15A-GAP-3 {action_kind}: failed to reach mid-descent"
            );
        } else {
            sim.tap_tile(sx + 6, 54, TapMode::Action);
            assert!(
                step_until(&mut sim, 80, |s| s.active_blockhead().x >= (sx + 2) as f32 + 0.45),
                "R15A-GAP-3 {action_kind}: failed to reach mid-climb"
            );
        }

        match action_kind {
            "climb_clear" | "descend_clear" => sim.clear_queue_active(),
            "climb_sleep" => {
                sim.active_blockhead_mut().stats.energy = 20.0;
                sim.sleep_active();
            }
            "climb_meditate" => sim.meditate_active(),
            "descend_exhaust" => {
                let bh = sim.active_blockhead_mut();
                bh.stats.energy = 0.0;
                bh.stats.happiness = 0.0;
                assert!(sim.active_blockhead().is_exhausted(sim.rules()));
            }
            _ => unreachable!(),
        }
        step_n(&mut sim, 20);
        if action_kind == "climb_sleep" {
            let mid_bh = sim.active_blockhead();
            assert!(
                matches!(mid_bh.activity, ActivityState::Sleeping { .. }) && mid_bh.y < 61.0,
                "R15A-GAP-3 climb_sleep: expected Sleeping on floating stair after 20 ticks, got {:?} at ({:.2}, {:.2})",
                mid_bh.activity,
                mid_bh.x,
                mid_bh.y
            );
        }
        step_n(&mut sim, 80);

        let bh = sim.active_blockhead();
        assert!(
            bh.y < 61.0,
            "R15A-GAP-3 {action_kind}: BH0 must stay on floating staircase (y < 61.0), got ({:.2}, {:.2})",
            bh.x,
            bh.y
        );
        match action_kind {
            "climb_sleep" => assert!(matches!(
                bh.activity,
                ActivityState::Sleeping { .. } | ActivityState::Idle
            )),
            "climb_meditate" => assert_eq!(bh.activity, ActivityState::Meditating),
            _ => assert_eq!(bh.activity, ActivityState::Idle),
        }
    }

    // 3D. High-Hz (120Hz/240Hz/360Hz) idle on floating stair: 0 Moving flicker, max_vy == 0.0,
    //     1.00x idle energy drain parity with solid Stone, plus manual dy = 1.0 drops through cleanly.
    for hz in [120_u32, 240_u32, 360_u32] {
        let tick_dt = 1.0 / hz as f32;
        let ticks = (hz * 2) as usize;

        let make_idle_sim = |on_floating_stair: bool| {
            let mut sim = Simulation::new(15106, quarter_rules());
            sim.creatures_mut().clear();
            let sx = 32_i32;
            clear_dry_rect(&mut sim, sx - 2, sx + 2, 54, 74);
            for x in (sx - 2)..=(sx + 2) {
                sim.world_mut().edit_tile(x, 73, TileId::Stone);
            }
            if on_floating_stair {
                sim.world_mut().edit_tile(sx, 59, TileId::Stairs);
            } else {
                sim.world_mut().edit_tile(sx, 60, TileId::Stone);
            }
            {
                let bh = sim.active_blockhead_mut();
                bh.x = sx as f32 + 0.5;
                bh.y = 60.0;
                bh.vx = 0.0;
                bh.vy = 0.0;
                bh.clear_queue();
                bh.stats.energy = 80.0;
                bh.stats.hunger = 80.0;
            }
            sim
        };

        let mut sim_stair = make_idle_sim(true);
        let mut sim_stone = make_idle_sim(false);
        let mut moving_flickers = 0_usize;
        let mut max_vy = 0.0_f32;
        for _ in 0..ticks {
            sim_stair.step(tick_dt, ManualInput::default());
            sim_stone.step(tick_dt, ManualInput::default());
            let bh = sim_stair.active_blockhead();
            if bh.activity == ActivityState::Moving {
                moving_flickers += 1;
            }
            max_vy = max_vy.max(bh.vy.abs());
        }
        let bh_stair = sim_stair.active_blockhead();
        let bh_stone = sim_stone.active_blockhead();
        assert_eq!(
            moving_flickers, 0,
            "R15A-GAP-3 {hz}Hz idle on floating stair must have 0 Moving flicker"
        );
        assert_eq!(
            max_vy, 0.0,
            "R15A-GAP-3 {hz}Hz idle on floating stair must have max_vy == 0.0"
        );
        assert!(
            (bh_stair.y - 60.0).abs() < 1e-4,
            "R15A-GAP-3 {hz}Hz idle on floating stair must remain at y=60.0, got {}",
            bh_stair.y
        );
        let drain_stair = 80.0 - bh_stair.stats.energy;
        let drain_stone = 80.0 - bh_stone.stats.energy;
        assert!(
            (drain_stair - drain_stone).abs() < 1e-4,
            "R15A-GAP-3 {hz}Hz idle energy drain parity failed: stair={drain_stair} stone={drain_stone}"
        );

        if hz == 120 {
            // Manual dy = 1.0 must drop cleanly through the floating stair to chasm floor y = 73.0.
            sim_stair.step(
                DT,
                ManualInput {
                    dy: 1.0,
                    ..ManualInput::default()
                },
            );
            step_n(&mut sim_stair, 60);
            assert!(
                (sim_stair.active_blockhead().y - 73.0).abs() < 0.05,
                "R15A-GAP-3 manual dy=1.0 must drop through floating stair to y=73.0, got {}",
                sim_stair.active_blockhead().y
            );
        }
    }

    // 3E. CaveTroll in walled dark cavern with 3-step solid-backed AND floating staircase
    for floating in [false, true] {
        let mut sim = Simulation::new(15204, quarter_rules());
        sim.creatures_mut().clear();
        let sx = 32_i32;

        // Enclosed dark Stone cavern
        for x in (sx - 2)..=(sx + 10) {
            for y in 52..=74 {
                sim.world_mut().set_elevator_shaft_at(x, y, false);
                sim.world_mut().set_wire_at(x, y, false);
                sim.world_mut().edit_tile(x, y, TileId::Stone);
            }
        }
        for x in (sx - 1)..=(sx + 9) {
            for y in 54..=72 {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
        // Lower ledge at x in sx-1..=sx, y = 61
        for x in (sx - 1)..=sx {
            sim.world_mut().edit_tile(x, 61, TileId::Stone);
        }
        // 3-step staircase: (sx+1, 59), (sx+2, 58), (sx+3, 57)
        for step in 1..=3_i32 {
            let stx = sx + step;
            let sty = 60 - step;
            sim.world_mut().edit_tile(stx, sty, TileId::Stairs);
            if !floating {
                sim.world_mut().edit_tile(stx, sty + 1, TileId::Stone);
            }
        }
        // Upper ledge at x in sx+4..=sx+9, y = 57
        for x in (sx + 4)..=(sx + 9) {
            sim.world_mut().edit_tile(x, 57, TileId::Stone);
        }
        sim.world_mut().flush_dirty_lighting();

        {
            let bh = sim.active_blockhead_mut();
            bh.x = (sx + 6) as f32 + 0.5;
            bh.y = 57.0;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
            bh.stats.health = 100.0;
        }
        let troll = Creature::spawn(
            CreatureId(99001),
            CreatureKind::CaveTroll,
            sx as f32 + 0.5,
            61.0,
            Some(TilePos::new(sx, 60)),
        );
        sim.creatures_mut().push(troll);

        let mut reached_top = false;
        let mut fell = false;
        for _ in 0..200 {
            sim.step(DT, ManualInput::default());
            if let Some(c) = sim.creatures().iter().find(|c| c.id == CreatureId(99001)) {
                if c.x >= (sx + 4) as f32 && c.y <= 57.2 {
                    reached_top = true;
                }
                if c.y > 63.0 {
                    fell = true;
                }
            }
        }
        assert!(
            reached_top && !fell,
            "R15A-GAP-3 CaveTroll floating={floating}: expected reached_top=true, fell=false, got reached_top={reached_top}, fell={fell}, final={:?}",
            sim.creatures()
                .iter()
                .find(|c| c.id == CreatureId(99001))
                .map(|c| (c.x, c.y))
        );
    }
}

#[test]
fn t5_r16_gap1_to_3_creature_platform_shore_and_all_stair_stop_transitions() {
    let clear_dry_rect = |sim: &mut Simulation, x0: i32, x1: i32, y0: i32, y1: i32| {
        for x in x0..=x1 {
            for y in y0..=y1 {
                sim.world_mut().set_elevator_shaft_at(x, y, false);
                sim.world_mut().set_wire_at(x, y, false);
                sim.world_mut().edit_tile(x, y, TileId::Stone);
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
    };

    // =========================================================================
    // 1. R16A-GAP-1: Land creatures stand and walk cleanly across WoodPlatform
    //    floors/bridges over chasms, while CaveTroll still executes intentional
    //    TraversalMode::Drop downward through WoodPlatform.
    // =========================================================================

    // 1A. CaveTroll crossing WoodPlatform bridge over 12-tile chasm across sx in {32, 0, 190}
    for sx in [32_i32, 0_i32, 190_i32] {
        let mut sim = Simulation::new(16401, quarter_rules());
        sim.creatures_mut().clear();

        // Enclosed dark Stone cavern (sx - 2..=sx + 10, 54..=74) hollowed (sx - 1..=sx + 9, 56..=72)
        for x in (sx - 2)..=(sx + 10) {
            for y in 54..=74 {
                sim.world_mut().set_elevator_shaft_at(x, y, false);
                sim.world_mut().set_wire_at(x, y, false);
                sim.world_mut().edit_tile(x, y, TileId::Stone);
            }
        }
        for x in (sx - 1)..=(sx + 9) {
            for y in 56..=72 {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
        // Left ledge (sx - 1..=sx, 61), WoodPlatform bridge (sx + 1..=sx + 4, 61), right ledge (sx + 5..=sx + 9, 61)
        for x in (sx - 1)..=sx {
            sim.world_mut().edit_tile(x, 61, TileId::Stone);
        }
        for x in (sx + 1)..=(sx + 4) {
            sim.world_mut().edit_tile(x, 61, TileId::WoodPlatform);
        }
        for x in (sx + 5)..=(sx + 9) {
            sim.world_mut().edit_tile(x, 61, TileId::Stone);
        }
        sim.world_mut().flush_dirty_lighting();

        let bh_col = sim.world().wrap_x(sx + 6) as i32;
        let troll_col = sim.world().wrap_x(sx) as i32;
        {
            let bh = sim.active_blockhead_mut();
            bh.x = bh_col as f32 + 0.5;
            bh.y = 61.0;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
            bh.stats.health = 100.0;
        }
        sim.creatures_mut().push(Creature::spawn(
            CreatureId(96101),
            CreatureKind::CaveTroll,
            troll_col as f32 + 0.5,
            61.0,
            Some(TilePos::new(troll_col, 60)),
        ));

        let mut reached_right_ledge = false;
        for tick in 0..120 {
            sim.step(DT, ManualInput::default());
            let c = sim
                .creatures()
                .iter()
                .find(|c| c.id == CreatureId(96101))
                .expect("CaveTroll alive");
            assert!(
                (c.y - 61.0).abs() < 0.05,
                "R16A-GAP-1 CaveTroll sx={sx} tick={tick}: fell through WoodPlatform bridge to ({:.2}, {:.2})",
                c.x,
                c.y
            );
            let rel_dx = sim.world().shortest_dx(troll_col as f32 + 0.5, c.x);
            if rel_dx >= 4.5 {
                reached_right_ledge = true;
            }
        }
        assert!(
            reached_right_ledge,
            "R16A-GAP-1 CaveTroll sx={sx}: expected to cross WoodPlatform bridge onto right ledge, final={:?}",
            sim.creatures()
                .iter()
                .find(|c| c.id == CreatureId(96101))
                .map(|c| (c.x, c.y))
        );
    }

    // 1B. CaveTroll intentional TraversalMode::Drop through WoodPlatform to reachable platform 2 tiles below
    {
        let mut sim = Simulation::new(16403, quarter_rules());
        sim.creatures_mut().clear();
        let sx = 32_i32;

        for x in (sx - 2)..=(sx + 8) {
            for y in 54..=74 {
                sim.world_mut().set_elevator_shaft_at(x, y, false);
                sim.world_mut().set_wire_at(x, y, false);
                sim.world_mut().edit_tile(x, y, TileId::Stone);
            }
        }
        for x in (sx - 1)..=(sx + 7) {
            for y in 56..=72 {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
        // Upper deck: WoodPlatform across (sx - 1..=sx + 7, 61); lower deck 2 tiles below at y = 63
        for x in (sx - 1)..=(sx + 7) {
            sim.world_mut().edit_tile(x, 61, TileId::WoodPlatform);
            sim.world_mut().edit_tile(x, 63, TileId::WoodPlatform);
        }
        sim.world_mut().flush_dirty_lighting();

        let path = find_path(
            sim.world(),
            sx,
            60,
            sx + 3,
            62,
            1,
            MoveCapabilities::cave_troll(),
        )
        .expect("CaveTroll must find downward Drop path through WoodPlatform");
        assert!(
            path.iter().any(|s| s.mode == TraversalMode::Drop),
            "R16A-GAP-1 drop: expected TraversalMode::Drop in path, got {path:?}"
        );

        {
            let bh = sim.active_blockhead_mut();
            bh.x = (sx + 3) as f32 + 0.5;
            bh.y = 63.0;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
            bh.stats.health = 100.0;
        }
        sim.creatures_mut().push(Creature::spawn(
            CreatureId(96102),
            CreatureKind::CaveTroll,
            sx as f32 + 0.5,
            61.0,
            Some(TilePos::new(sx, 60)),
        ));

        let mut reached_lower_platform = false;
        for tick in 0..140 {
            sim.step(DT, ManualInput::default());
            let c = sim
                .creatures()
                .iter()
                .find(|c| c.id == CreatureId(96102))
                .expect("CaveTroll alive");
            assert!(
                c.y <= 63.05,
                "R16A-GAP-1 drop tick={tick}: CaveTroll must land on lower WoodPlatform y=63.0, not fall to chasm (y={:.2})",
                c.y
            );
            if (c.y - 63.0).abs() < 0.05 {
                reached_lower_platform = true;
            }
        }
        assert!(
            reached_lower_platform,
            "R16A-GAP-1 drop: CaveTroll must execute intentional TraversalMode::Drop through WoodPlatform onto y=63.0, final={:?}",
            sim.creatures()
                .iter()
                .find(|c| c.id == CreatureId(96102))
                .map(|c| (c.x, c.y))
        );
    }

    // 1C. Dodo, Dropbear (perched=false), and Scorpion standing on WoodPlatform floor over chasm for 60 ticks
    for (idx, kind) in [
        CreatureKind::Dodo,
        CreatureKind::Dropbear,
        CreatureKind::Scorpion,
    ]
    .into_iter()
    .enumerate()
    {
        let mut sim = Simulation::new(16402, quarter_rules());
        sim.creatures_mut().clear();
        let sx = 32_i32;
        clear_dry_rect(&mut sim, sx - 12, sx + 12, 54, 74);
        for x in (sx - 12)..=(sx + 12) {
            sim.world_mut().edit_tile(x, 73, TileId::Stone);
            sim.world_mut().edit_tile(x, 61, TileId::WoodPlatform);
        }
        // Keep BH0 far away so Dropbear/Scorpion stay on the platform floor
        let far_y = sim.world().origin_surface_y_at(sx + 40) as f32;
        {
            let bh = sim.active_blockhead_mut();
            bh.x = (sx + 40) as f32 + 0.5;
            bh.y = far_y;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
        }
        let cid = CreatureId(96200 + idx as u32);
        let mut creature = Creature::spawn(cid, kind, sx as f32 + 0.5, 61.0, None);
        creature.perched = false;
        sim.creatures_mut().push(creature);

        for tick in 0..60 {
            sim.step(DT, ManualInput::default());
            let c = sim
                .creatures()
                .iter()
                .find(|c| c.id == cid)
                .expect("creature alive");
            assert!(
                (c.y - 61.0).abs() < 0.05,
                "R16A-GAP-1 {kind:?} tick={tick}: fell through WoodPlatform floor to ({:.2}, {:.2})",
                c.x,
                c.y
            );
        }
    }

    // =========================================================================
    // 2. R16A-GAP-2: All remaining active_path-clear & Dying transitions settle
    //    cleanly onto floating TileId::Stairs instead of falling to chasm floor.
    // =========================================================================
    let build_floating_stair_sim = |seed: u32| -> Simulation {
        let mut sim = Simulation::new(seed, quarter_rules());
        sim.creatures_mut().clear();
        let sx = 32_i32;
        clear_dry_rect(&mut sim, sx - 2, sx + 9, 48, 74);
        for x in (sx - 2)..=(sx + 9) {
            sim.world_mut().edit_tile(x, 73, TileId::Stone);
        }
        for x in (sx - 1)..=sx {
            sim.world_mut().edit_tile(x, 61, TileId::Stone);
        }
        for step in 1..=5_i32 {
            sim.world_mut()
                .edit_tile(sx + step, 60 - step, TileId::Stairs);
        }
        for x in (sx + 6)..=(sx + 7) {
            sim.world_mut().edit_tile(x, 55, TileId::Stone);
        }
        sim
    };

    let dt60 = 1.0_f32 / 60.0;
    let sx = 32_i32;

    // 2A. Manual non-drop inputs (dy=-0.5, dx=0.1) across ascent & descent + manual dy=1.0 drop-through
    for descending in [false, true] {
        for (label, input, should_drop) in [
            (
                "manual_up",
                ManualInput {
                    dy: -0.5,
                    ..ManualInput::default()
                },
                false,
            ),
            (
                "manual_small_dx",
                ManualInput {
                    dx: 0.1,
                    ..ManualInput::default()
                },
                false,
            ),
            (
                "manual_drop",
                ManualInput {
                    dy: 1.0,
                    ..ManualInput::default()
                },
                true,
            ),
        ] {
            let stop_ticks: &[usize] = if should_drop {
                if descending { &[38] } else { &[15] }
            } else if descending {
                &[34, 36, 38, 40, 42]
            } else {
                &[12, 14, 15, 16, 18]
            };

            for &stop_tick in stop_ticks {
                let mut sim = build_floating_stair_sim(16501);
                {
                    let bh = sim.active_blockhead_mut();
                    if descending {
                        bh.x = (sx + 6) as f32 + 0.5;
                        bh.y = 55.0;
                    } else {
                        bh.x = sx as f32 + 0.5;
                        bh.y = 61.0;
                    }
                    bh.vx = 0.0;
                    bh.vy = 0.0;
                    bh.clear_queue();
                }
                if descending {
                    sim.tap_tile(sx, 60, TapMode::Action);
                } else {
                    sim.tap_tile(sx + 6, 54, TapMode::Action);
                }
                for _ in 0..stop_tick {
                    sim.step(dt60, ManualInput::default());
                }
                sim.step(dt60, input);
                step_n(&mut sim, 80);

                let bh = sim.active_blockhead();
                if should_drop {
                    assert!(
                        (bh.y - 73.0).abs() < 0.05,
                        "R16A-GAP-2 {label} desc={descending} tick={stop_tick}: manual dy=1.0 must still drop through to chasm y=73.0, got ({:.2}, {:.2})",
                        bh.x,
                        bh.y
                    );
                } else {
                    assert!(
                        bh.y < 62.0,
                        "R16A-GAP-2 {label} desc={descending} tick={stop_tick}: BH0 fell off floating stair to ({:.2}, {:.2})",
                        bh.x,
                        bh.y
                    );
                }
            }
        }
    }

    // 2B. QueuedAction::Attack target Dodo removed/killed mid-ascent & mid-descent
    for descending in [false, true] {
        let stop_ticks: &[usize] = if descending {
            &[34, 36, 38, 40, 42]
        } else {
            &[12, 14, 15, 16, 18]
        };
        for &stop_tick in stop_ticks {
            let mut sim = build_floating_stair_sim(16502);
            let dodo_pos = if descending {
                (sx as f32 + 0.5, 61.0_f32)
            } else {
                ((sx + 6) as f32 + 0.5, 55.0_f32)
            };
            {
                let bh = sim.active_blockhead_mut();
                if descending {
                    bh.x = (sx + 6) as f32 + 0.5;
                    bh.y = 55.0;
                } else {
                    bh.x = sx as f32 + 0.5;
                    bh.y = 61.0;
                }
                bh.vx = 0.0;
                bh.vy = 0.0;
                bh.clear_queue();
            }
            let mut dodo = Creature::spawn(
                CreatureId(96301),
                CreatureKind::Dodo,
                dodo_pos.0,
                dodo_pos.1,
                None,
            );
            dodo.wander_timer = 999.0;
            sim.creatures_mut().push(dodo);

            sim.tap_tile(
                dodo_pos.0.floor() as i32,
                (dodo_pos.1 - 0.5).floor() as i32,
                TapMode::Action,
            );
            assert!(
                matches!(
                    sim.active_blockhead().action_queue.front(),
                    Some(QueuedAction::Attack {
                        creature_id: CreatureId(96301)
                    })
                ),
                "R16A-GAP-2 Attack desc={descending}: expected QueuedAction::Attack front"
            );

            for _ in 0..stop_tick {
                sim.step(dt60, ManualInput::default());
            }
            sim.creatures_mut().clear();
            step_n(&mut sim, 80);

            let bh = sim.active_blockhead();
            assert!(
                bh.y < 62.0,
                "R16A-GAP-2 Attack target gone desc={descending} tick={stop_tick}: BH0 fell off floating stair to ({:.2}, {:.2})",
                bh.x,
                bh.y
            );
        }
    }

    // 2C. Real starvation Dying mid-ascent & mid-descent + loot drops on staircase (not chasm)
    for descending in [false, true] {
        let stop_ticks: &[usize] = if descending {
            &[35, 37, 39]
        } else {
            &[11, 13, 15]
        };
        for &stop_tick in stop_ticks {
            let mut sim = build_floating_stair_sim(16503);
            {
                let bh = sim.active_blockhead_mut();
                if descending {
                    bh.x = (sx + 6) as f32 + 0.5;
                    bh.y = 55.0;
                } else {
                    bh.x = sx as f32 + 0.5;
                    bh.y = 61.0;
                }
                bh.vx = 0.0;
                bh.vy = 0.0;
                bh.clear_queue();
                bh.stats.health = 100.0;
                bh.stats.hunger = 100.0;
                bh.inventory.add_item(ItemId::Diamond, 1);
            }
            if descending {
                sim.tap_tile(sx, 60, TapMode::Action);
            } else {
                sim.tap_tile(sx + 6, 54, TapMode::Action);
            }
            for _ in 0..stop_tick {
                sim.step(dt60, ManualInput::default());
            }
            {
                let bh = sim.active_blockhead_mut();
                bh.stats.hunger = 0.0;
                bh.stats.health = 0.01;
            }
            step_n(&mut sim, 80);

            let bh = sim.active_blockhead();
            assert_eq!(
                bh.activity,
                ActivityState::Dying,
                "R16A-GAP-2 starvation desc={descending} tick={stop_tick}: expected ActivityState::Dying"
            );
            assert!(
                bh.y < 62.0,
                "R16A-GAP-2 starvation desc={descending} tick={stop_tick}: Dying BH0 fell off floating stair to ({:.2}, {:.2})",
                bh.x,
                bh.y
            );

            // On one representative tick per direction, verify death_bar expiry drops loot on staircase
            if (descending && stop_tick == 37) || (!descending && stop_tick == 13) {
                sim.active_blockhead_mut().stats.death_bar = 0.05;
                step_n(&mut sim, 5);
                assert_eq!(sim.active_blockhead().activity, ActivityState::Regenerating);
                let loot = sim
                    .dropped_loot()
                    .iter()
                    .find(|l| l.stacks.iter().any(|s| s.item == ItemId::Diamond))
                    .expect("R16A-GAP-2 starvation: Diamond loot must drop on death_bar expiry");
                assert!(
                    loot.y < 62.0,
                    "R16A-GAP-2 starvation desc={descending}: dropped loot must land on staircase (y < 62.0), got ({:.2}, {:.2})",
                    loot.x,
                    loot.y
                );
            }
        }
    }

    // 2D. Creature melee damage Dying mid-ascent & mid-descent on floating staircase (sim.rs:2805)
    for descending in [false, true] {
        let stop_tick = if descending { 37 } else { 13 };
        let mut sim = build_floating_stair_sim(16504);
        {
            let bh = sim.active_blockhead_mut();
            if descending {
                bh.x = (sx + 6) as f32 + 0.5;
                bh.y = 55.0;
            } else {
                bh.x = sx as f32 + 0.5;
                bh.y = 61.0;
            }
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
            bh.stats.health = 100.0;
        }
        if descending {
            sim.tap_tile(sx, 60, TapMode::Action);
        } else {
            sim.tap_tile(sx + 6, 54, TapMode::Action);
        }
        for _ in 0..stop_tick {
            sim.step(dt60, ManualInput::default());
        }
        let (bx, by) = (sim.active_blockhead().x, sim.active_blockhead().y);
        sim.active_blockhead_mut().stats.health = 1.0;
        let mut attacker = Creature::spawn(CreatureId(96350), CreatureKind::Dropbear, bx, by, None);
        attacker.perched = false;
        attacker.attack_cooldown = 0.0;
        sim.creatures_mut().push(attacker);
        sim.step(dt60, ManualInput::default());
        sim.creatures_mut().clear();
        step_n(&mut sim, 80);

        let bh = sim.active_blockhead();
        assert_eq!(
            bh.activity,
            ActivityState::Dying,
            "R16A-GAP-2 creature death desc={descending}: expected ActivityState::Dying"
        );
        assert!(
            bh.y < 62.0,
            "R16A-GAP-2 creature death desc={descending}: Dying BH0 fell off floating stair to ({:.2}, {:.2})",
            bh.x,
            bh.y
        );
    }

    // =========================================================================
    // 3. R16A-GAP-3: CaveTroll open-sky 1-block shore climb-out across ALL 8
    //    (sx in {32, 0, 190, 191}) x (dir in {+1, -1}) cases, while 1-air-row
    //    Stone overhang at (x, y - 2) still blocks CaveTroll cleanly.
    // =========================================================================
    for sx in [32_i32, 0_i32, 190_i32, 191_i32] {
        for dir in [1_i32, -1_i32] {
            let mut sim = Simulation::new(16604, quarter_rules());
            sim.creatures_mut().clear();

            for k in -4..=4_i32 {
                let x = sx + dir * k;
                for y in 54..=66 {
                    sim.world_mut().set_elevator_shaft_at(x, y, false);
                    sim.world_mut().set_wire_at(x, y, false);
                    sim.world_mut().edit_tile(x, y, TileId::Stone);
                    sim.world_mut().edit_tile(x, y, TileId::Air);
                }
                sim.world_mut().edit_tile(x, 65, TileId::Stone);
            }
            // Open-sky water basin at k in -3..=0, y in 60..=64
            for k in -3..=0_i32 {
                let x = sx + dir * k;
                for y in 60..=64 {
                    sim.world_mut().edit_tile(x, y, TileId::Water);
                }
            }
            // 1-block-above-water Stone shore at k in 1..=3, y in 60..=64
            for k in 1..=3_i32 {
                let x = sx + dir * k;
                for y in 60..=64 {
                    sim.world_mut().edit_tile(x, y, TileId::Stone);
                }
            }
            sim.world_mut().flush_dirty_lighting();

            let start_x = sim.world().wrap_x(sx) as i32;
            let shore_bh_x = sim.world().wrap_x(sx + dir * 2) as i32;

            {
                let bh = sim.active_blockhead_mut();
                bh.x = shore_bh_x as f32 + 0.5;
                bh.y = 60.0;
                bh.vx = 0.0;
                bh.vy = 0.0;
                bh.clear_queue();
                bh.stats.health = 100.0;
            }
            sim.creatures_mut().push(Creature::spawn(
                CreatureId(96401),
                CreatureKind::CaveTroll,
                start_x as f32 + 0.5,
                61.0,
                Some(TilePos::new(start_x, 60)),
            ));

            let mut climbed = false;
            for _ in 0..180 {
                sim.step(DT, ManualInput::default());
                let c = sim
                    .creatures()
                    .iter()
                    .find(|c| c.id == CreatureId(96401))
                    .expect("CaveTroll alive");
                let rel_dx = sim.world().shortest_dx(start_x as f32 + 0.5, c.x) * dir as f32;
                if rel_dx >= 0.55 && c.y <= 60.05 {
                    climbed = true;
                    break;
                }
            }
            assert!(
                climbed,
                "R16A-GAP-3 open-sky shore sx={sx} dir={dir}: CaveTroll must climb onto 1-block shore, final={:?}",
                sim.creatures()
                    .iter()
                    .find(|c| c.id == CreatureId(96401))
                    .map(|c| (c.x, c.y))
            );

            // Add 1-air-row Stone overhang at y = 58 above water basin -> CaveTroll must be blocked
            for k in -3..=0_i32 {
                sim.world_mut().edit_tile(sx + dir * k, 58, TileId::Stone);
            }
            sim.world_mut().flush_dirty_lighting();
            sim.creatures_mut().clear();
            {
                let bh = sim.active_blockhead_mut();
                bh.x = shore_bh_x as f32 + 0.5;
                bh.y = 60.0;
                bh.vx = 0.0;
                bh.vy = 0.0;
                bh.stats.health = 100.0;
                bh.activity = ActivityState::Idle;
                bh.clear_queue();
            }
            sim.creatures_mut().push(Creature::spawn(
                CreatureId(96402),
                CreatureKind::CaveTroll,
                start_x as f32 + 0.5,
                61.0,
                Some(TilePos::new(start_x, 60)),
            ));
            for tick in 0..120 {
                sim.step(DT, ManualInput::default());
                let c = sim
                    .creatures()
                    .iter()
                    .find(|c| c.id == CreatureId(96402))
                    .expect("CaveTroll alive");
                let rel_dx = sim.world().shortest_dx(start_x as f32 + 0.5, c.x) * dir as f32;
                assert!(
                    !(rel_dx >= 0.55 && c.y <= 60.05),
                    "R16A-GAP-3 overhang sx={sx} dir={dir} tick={tick}: CaveTroll must be blocked by 1-air-row Stone overhang, got ({:.2}, {:.2})",
                    c.x,
                    c.y
                );
            }
        }
    }
}

#[test]
fn t5_r17_gap1_to_3_creature_ladder_vine_save_reload_stairs_and_offcenter_settle() {
    let dt60 = 1.0 / 60.0;

    // =========================================================================
    // 1. R17A-GAP-1: Land creatures stand & walk across Ladder and Vine tops
    //    over chasms without falling, while CaveTroll retains intentional
    //    downward TraversalMode::Ladder descent.
    // =========================================================================
    for &bridge_tile in &[TileId::Ladder, TileId::Vine] {
        for sx in [32_i32, 0_i32, 190_i32] {
            let mut sim = Simulation::new(17403, quarter_rules());
            sim.creatures_mut().clear();

            for dx in -2..=10_i32 {
                for y in 54..=74 {
                    sim.world_mut().set_elevator_shaft_at(sx + dx, y, false);
                    sim.world_mut().set_wire_at(sx + dx, y, false);
                    sim.world_mut().edit_tile(sx + dx, y, TileId::Stone);
                }
            }
            for dx in -1..=9_i32 {
                for y in 56..=72 {
                    sim.world_mut().edit_tile(sx + dx, y, TileId::Air);
                }
            }
            for dx in -1..=0_i32 {
                sim.world_mut().edit_tile(sx + dx, 61, TileId::Stone);
            }
            for dx in 1..=4_i32 {
                sim.world_mut().edit_tile(sx + dx, 61, bridge_tile);
            }
            for dx in 5..=9_i32 {
                sim.world_mut().edit_tile(sx + dx, 61, TileId::Stone);
            }
            sim.world_mut().flush_dirty_lighting();

            let bh_tx = sim.world().wrap_x(sx + 3) as i32;
            let troll_tx = sim.world().wrap_x(sx) as i32;
            {
                let bh = sim.active_blockhead_mut();
                bh.x = bh_tx as f32 + 0.5;
                bh.y = 61.0;
                bh.vx = 0.0;
                bh.vy = 0.0;
                bh.clear_queue();
                bh.stats.health = 100.0;
            }
            sim.creatures_mut().push(Creature::spawn(
                CreatureId(97101),
                CreatureKind::CaveTroll,
                troll_tx as f32 + 0.5,
                61.0,
                Some(TilePos::new(troll_tx, 60)),
            ));

            for tick in 0..80 {
                sim.step(DT, ManualInput::default());
                let c = sim
                    .creatures()
                    .iter()
                    .find(|c| c.id == CreatureId(97101))
                    .expect("CaveTroll alive");
                assert!(
                    (c.y - 61.0).abs() <= 0.01,
                    "R17A-GAP-1 chase tile={bridge_tile:?} sx={sx} tick={tick}: CaveTroll fell through bridge to ({:.2}, {:.2})",
                    c.x,
                    c.y
                );
            }
            let c = sim
                .creatures()
                .iter()
                .find(|c| c.id == CreatureId(97101))
                .expect("CaveTroll alive");
            let progressed = sim.world().shortest_dx(troll_tx as f32 + 0.5, c.x);
            assert!(
                progressed > 1.5,
                "R17A-GAP-1 chase tile={bridge_tile:?} sx={sx}: CaveTroll should advance across bridge, dx={progressed:.2}"
            );
        }

        for kind in [
            CreatureKind::CaveTroll,
            CreatureKind::Dodo,
            CreatureKind::Dropbear,
            CreatureKind::Scorpion,
        ] {
            let mut sim = Simulation::new(17404, quarter_rules());
            sim.creatures_mut().clear();

            for x in 28..=37_i32 {
                for y in 55..=74 {
                    sim.world_mut().set_elevator_shaft_at(x, y, false);
                    sim.world_mut().set_wire_at(x, y, false);
                    sim.world_mut().edit_tile(x, y, TileId::Stone);
                }
            }
            for x in 29..=36_i32 {
                for y in 57..=72 {
                    sim.world_mut().edit_tile(x, y, TileId::Air);
                }
                sim.world_mut().edit_tile(x, 61, bridge_tile);
            }
            sim.world_mut().flush_dirty_lighting();

            let mut creature = Creature::spawn(
                CreatureId(97102),
                kind,
                32.5,
                61.0,
                (kind == CreatureKind::CaveTroll).then_some(TilePos::new(32, 60)),
            );
            creature.perched = false;
            sim.creatures_mut().push(creature);
            {
                let bh = sim.active_blockhead_mut();
                bh.x = 60.5;
                bh.y = 60.0;
                bh.clear_queue();
            }

            for tick in 0..60 {
                sim.step(DT, ManualInput::default());
                let c = sim
                    .creatures()
                    .iter()
                    .find(|c| c.id == CreatureId(97102))
                    .expect("creature alive");
                assert!(
                    (c.y - 61.0).abs() <= 0.01,
                    "R17A-GAP-1 idle kind={kind:?} tile={bridge_tile:?} tick={tick}: fell through top to ({:.2}, {:.2})",
                    c.x,
                    c.y
                );
            }
        }
    }

    // Positive non-regression: CaveTroll still climbs DOWN a vertical Ladder column.
    {
        let mut sim = Simulation::new(17405, quarter_rules());
        sim.creatures_mut().clear();
        for x in 28..=38_i32 {
            for y in 55..=67 {
                sim.world_mut().set_elevator_shaft_at(x, y, false);
                sim.world_mut().set_wire_at(x, y, false);
                sim.world_mut().edit_tile(x, y, TileId::Stone);
            }
        }
        for x in 29..=37_i32 {
            for y in 57..=65 {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
            sim.world_mut().edit_tile(x, 61, TileId::Stone);
        }
        // Vertical ladder column through floor at x = 33, y = 61..=65
        for y in 61..=65 {
            sim.world_mut().edit_tile(33, y, TileId::Ladder);
        }
        sim.world_mut().flush_dirty_lighting();

        {
            let bh = sim.active_blockhead_mut();
            bh.x = 35.5;
            bh.y = 66.0;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
            bh.stats.health = 100.0;
        }
        sim.creatures_mut().push(Creature::spawn(
            CreatureId(97103),
            CreatureKind::CaveTroll,
            31.5,
            61.0,
            Some(TilePos::new(33, 60)),
        ));

        let mut descended = false;
        for _ in 0..240 {
            sim.step(DT, ManualInput::default());
            let c = sim
                .creatures()
                .iter()
                .find(|c| c.id == CreatureId(97103))
                .expect("CaveTroll alive");
            if c.y >= 65.5 {
                descended = true;
                break;
            }
        }
        assert!(
            descended,
            "R17A-GAP-1 non-regression: CaveTroll must intentionally climb DOWN vertical Ladder column"
        );
    }

    // =========================================================================
    // 2. R17A-GAP-2 == R17B-GAP-1: Save/Load mid-floating-staircase (normal
    //    continuation, immediate stops, Mine continuation, CaveTroll reload,
    //    and open-air vy preservation).
    // =========================================================================
    let build_floating_stairs = |seed: u32, sx: i32, dir: i32, steps: i32| -> Simulation {
        let mut sim = Simulation::new(seed, quarter_rules());
        sim.creatures_mut().clear();
        for k in -2..=(steps + 3) {
            let x = sx + dir * k;
            let wx = sim.world().wrap_x(x) as i32;
            for y in 48..=74 {
                let pos = TilePos::new(wx, y);
                sim.world_mut().chests.remove(&pos);
                sim.world_mut().stations.remove(&pos);
                sim.world_mut().plants.remove(&pos);
                sim.world_mut().set_elevator_shaft_at(x, y, false);
                sim.world_mut().set_wire_at(x, y, false);
                sim.world_mut().edit_tile(x, y, TileId::Stone);
            }
        }
        for k in -1..=(steps + 2) {
            let x = sx + dir * k;
            for y in 50..=72 {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
        }
        sim.world_mut().edit_tile(sx, 61, TileId::Stone);
        sim.world_mut().edit_tile(sx - dir, 61, TileId::Stone);
        for step in 1..=steps {
            sim.world_mut()
                .edit_tile(sx + dir * step, 60 - step, TileId::Stairs);
        }
        let upper_y = 60 - steps;
        sim.world_mut()
            .edit_tile(sx + dir * (steps + 1), upper_y, TileId::Stone);
        sim.world_mut()
            .edit_tile(sx + dir * (steps + 2), upper_y, TileId::Stone);
        sim.world_mut().flush_dirty_lighting();
        sim
    };

    for sx in [48_i32, 0_i32, 190_i32, 191_i32] {
        for dir in [1_i32, -1_i32] {
            let start_wx = Simulation::new(17602, quarter_rules()).world().wrap_x(sx) as i32;
            let upper_wx = Simulation::new(17602, quarter_rules())
                .world()
                .wrap_x(sx + dir * 6) as i32;

            // 2A. Mid-ascent save/reload with ZERO further user input (asc_cont, tick 28)
            {
                let mut sim = build_floating_stairs(17602, sx, dir, 5);
                {
                    let bh = sim.active_blockhead_mut();
                    bh.x = start_wx as f32 + 0.5;
                    bh.y = 61.0;
                    bh.vx = 0.0;
                    bh.vy = 0.0;
                    bh.clear_queue();
                }
                sim.tap_tile(upper_wx, 54, TapMode::Action);
                for _ in 0..28 {
                    sim.step(dt60, ManualInput::default());
                }
                let saved = sim.to_save_json();
                let mut reloaded =
                    Simulation::from_save_json(&saved).expect("from_save_json asc_cont");
                for _ in 0..80 {
                    reloaded.step(DT, ManualInput::default());
                }
                let bh = reloaded.active_blockhead();
                assert!(
                    (bh.y - 55.0).abs() <= 0.01,
                    "R17A-GAP-2 asc_cont sx={sx} dir={dir}: expected BH0 to complete climb at y=55.0, got ({:.2}, {:.2})",
                    bh.x,
                    bh.y
                );
            }

            // 2B. Mid-ascent (tick 15) & mid-descent (tick 38) save/reload followed by stop actions
            for &(is_desc, save_tick) in &[(false, 15_usize), (true, 38_usize)] {
                for stop_kind in ["clear", "manual_up", "sleep"] {
                    let mut sim = build_floating_stairs(17602, sx, dir, 5);
                    {
                        let bh = sim.active_blockhead_mut();
                        if is_desc {
                            bh.x = upper_wx as f32 + 0.5;
                            bh.y = 55.0;
                        } else {
                            bh.x = start_wx as f32 + 0.5;
                            bh.y = 61.0;
                        }
                        bh.vx = 0.0;
                        bh.vy = 0.0;
                        bh.clear_queue();
                    }
                    if is_desc {
                        sim.tap_tile(start_wx, 60, TapMode::Action);
                    } else {
                        sim.tap_tile(upper_wx, 54, TapMode::Action);
                    }
                    for _ in 0..save_tick {
                        sim.step(dt60, ManualInput::default());
                    }
                    let saved = sim.to_save_json();
                    let mut reloaded =
                        Simulation::from_save_json(&saved).expect("from_save_json stop");
                    match stop_kind {
                        "clear" => reloaded.clear_queue_active(),
                        "manual_up" => {
                            reloaded.step(
                                dt60,
                                ManualInput {
                                    dy: -0.5,
                                    ..ManualInput::default()
                                },
                            );
                        }
                        "sleep" => reloaded.sleep_active(),
                        _ => unreachable!(),
                    }
                    for _ in 0..80 {
                        reloaded.step(DT, ManualInput::default());
                    }
                    let bh = reloaded.active_blockhead();
                    assert!(
                        bh.y < 62.0,
                        "R17A-GAP-2 post-reload stop={stop_kind} desc={is_desc} sx={sx} dir={dir}: BH0 fell to ({:.2}, {:.2})",
                        bh.x,
                        bh.y
                    );
                }
            }
        }
    }

    // 2C. Zero-user-input live-equivalent Mine save/reload (seed 17930, 6-step staircase + Dirt at (37, 56))
    {
        let mut sim = build_floating_stairs(17930, 32, 1, 6);
        sim.world_mut().edit_tile(37, 56, TileId::Dirt);
        sim.world_mut().flush_dirty_lighting();
        {
            let bh = sim.active_blockhead_mut();
            bh.x = 32.5;
            bh.y = 61.0;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
        }
        sim.tap_tile(37, 56, TapMode::Action);
        for _ in 0..32 {
            sim.step(dt60, ManualInput::default());
        }
        let saved = sim.to_save_json();
        let mut reloaded = Simulation::from_save_json(&saved).expect("from_save_json mine");
        for _ in 0..240 {
            reloaded.step(dt60, ManualInput::default());
        }
        let bh = reloaded.active_blockhead();
        assert!(
            bh.y < 62.0,
            "R17B-GAP-1 mine zero-input reload: BH0 fell off staircase to ({:.2}, {:.2})",
            bh.x,
            bh.y
        );
        assert_eq!(
            reloaded.world().tile_at(37, 56),
            TileId::Air,
            "R17B-GAP-1 mine zero-input reload: BH0 should finish mining Dirt at (37, 56)"
        );
    }

    // 2D. CaveTroll mid-floating-stair climb (seed 17911) save/reload with peaceful_creatures = true
    {
        let mut sim = build_floating_stairs(17911, 32, 1, 5);
        {
            let bh = sim.active_blockhead_mut();
            bh.x = 38.5;
            bh.y = 55.0;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
            bh.stats.health = 100.0;
        }
        sim.creatures_mut().push(Creature::spawn(
            CreatureId(97201),
            CreatureKind::CaveTroll,
            32.5,
            61.0,
            Some(TilePos::new(32, 60)),
        ));
        for _ in 0..35 {
            sim.step(dt60, ManualInput::default());
        }
        let mut peaceful_rules = quarter_rules();
        peaceful_rules.peaceful_creatures = true;
        sim.apply_custom_rules(peaceful_rules);
        let saved = sim.to_save_json();
        let mut reloaded =
            Simulation::from_save_json(&saved).expect("from_save_json CaveTroll stairs");
        for _ in 0..80 {
            reloaded.step(DT, ManualInput::default());
        }
        let c = reloaded
            .creatures()
            .iter()
            .find(|c| c.id == CreatureId(97201))
            .expect("CaveTroll alive");
        assert!(
            c.y < 62.0,
            "R17B-GAP-1 CaveTroll stair reload: CaveTroll fell through staircase to ({:.2}, {:.2})",
            c.x,
            c.y
        );
    }

    // 2E. Positive non-regression: open-air jumping/falling Blockhead preserves vy on save/reload
    {
        let mut sim = Simulation::new(17605, quarter_rules());
        sim.creatures_mut().clear();
        for x in 30..=36_i32 {
            for y in 52..=66 {
                let pos = TilePos::new(x, y);
                sim.world_mut().chests.remove(&pos);
                sim.world_mut().stations.remove(&pos);
                sim.world_mut().plants.remove(&pos);
                sim.world_mut().set_elevator_shaft_at(x, y, false);
                sim.world_mut().set_wire_at(x, y, false);
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
            sim.world_mut().edit_tile(x, 66, TileId::Stone);
        }
        sim.world_mut().flush_dirty_lighting();
        {
            let bh = sim.active_blockhead_mut();
            bh.x = 33.5;
            bh.y = 66.0;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
        }
        sim.step(
            dt60,
            ManualInput {
                jump: true,
                ..ManualInput::default()
            },
        );
        let vy_before = sim.active_blockhead().vy;
        assert!(
            vy_before < -5.0,
            "expected open-air jump vy < -5.0, got {vy_before:.3}"
        );
        let saved = sim.to_save_json();
        let reloaded = Simulation::from_save_json(&saved).expect("from_save_json open-air jump");
        assert!(
            (reloaded.active_blockhead().vy - vy_before).abs() < 1e-4,
            "from_save_json must preserve open-air vy={vy_before:.3}, got {:.3}",
            reloaded.active_blockhead().vy
        );
    }

    // =========================================================================
    // 3. R17A-GAP-3: Off-center floating stair descent stop (pure public API)
    //    across ALL 4 stop actions {clear_queue, manual_up, sleep, meditate}.
    // =========================================================================
    for stop_action in ["clear_queue", "manual_up", "sleep", "meditate"] {
        let mut sim = build_floating_stairs(17701, 32, 1, 5);
        {
            let bh = sim.active_blockhead_mut();
            bh.x = 32.5;
            bh.y = 61.0;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.clear_queue();
        }
        sim.tap_tile(38, 54, TapMode::Action);
        let mut reached_mid = false;
        for _ in 0..240 {
            sim.step(dt60, ManualInput::default());
            let x = sim.active_blockhead().x;
            if (35.4..=35.7).contains(&x) {
                sim.clear_queue_active();
                reached_mid = true;
                break;
            }
        }
        assert!(reached_mid, "R17A-GAP-3 {stop_action}: failed to reach stair (35, 57)");
        for _ in 0..5 {
            sim.step(
                dt60,
                ManualInput {
                    dx: 1.0,
                    ..ManualInput::default()
                },
            );
        }
        sim.step(dt60, ManualInput::default());
        assert!(
            sim.active_blockhead().x > 35.78 && (sim.active_blockhead().y - 58.0).abs() <= 0.01,
            "R17A-GAP-3 {stop_action}: expected nudged off-center stair pos, got ({:.3}, {:.3})",
            sim.active_blockhead().x,
            sim.active_blockhead().y
        );

        sim.tap_tile(32, 60, TapMode::Action);
        for _ in 0..8 {
            sim.step(dt60, ManualInput::default());
        }
        assert!(
            sim.active_blockhead().x > 35.30 && sim.active_blockhead().y > 58.35,
            "R17A-GAP-3 {stop_action}: expected unsupported pre-stop x > 35.30 and y > 58.35 to exercise widened 0.65 threshold, got ({:.3}, {:.3})",
            sim.active_blockhead().x,
            sim.active_blockhead().y
        );

        match stop_action {
            "clear_queue" => sim.clear_queue_active(),
            "manual_up" => {
                sim.step(
                    dt60,
                    ManualInput {
                        dy: -0.5,
                        ..ManualInput::default()
                    },
                );
            }
            "sleep" => sim.sleep_active(),
            "meditate" => sim.meditate_active(),
            _ => unreachable!(),
        }
        for _ in 0..80 {
            sim.step(DT, ManualInput::default());
        }
        let bh = sim.active_blockhead();
        assert!(
            (bh.y - 58.0).abs() <= 0.01,
            "R17A-GAP-3 {stop_action}: expected BH0 settled at y=58.0, got ({:.3}, {:.3})",
            bh.x,
            bh.y
        );
    }
}


