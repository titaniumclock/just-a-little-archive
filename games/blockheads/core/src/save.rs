use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::TAU;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::crafting::stations::MAX_STATION_FUEL_UNITS;
use crate::crafting::{
    CHEST_SLOTS, ChestKind, ChestState, GOLD_CHEST_SLOTS, MAX_PRICE_MULT, MAX_STATION_OUTPUT_SLOTS,
    MAX_STATION_QUEUE, MIN_PRICE_MULT, StationState, TradeEconomy, TradePortalMarket, find_recipe,
};
use crate::entities::creature::{FISH_MAX_SPEED_X, SHARK_MAX_SPEED_X, SHARK_MAX_SPEED_Y};
use crate::entities::{
    ActivityState, Blockhead, Creature, MAX_ACTION_QUEUE, MAX_BLOCKHEADS, MAX_INVENTORY_SLOTS,
    MAX_SPEED_BUFF_SECS, MEDITATION_CYCLE_SECS, QueuedAction, REGEN_DURATION_SECS,
};
use crate::ids::{
    BackwallId, Biome, BlockheadId, CreatureKind, ItemId, TileId, TilePos, VehicleId,
};
use crate::power::{
    FLYWHEEL_CAPACITY, FREIGHT_SLOTS_PER_CAR, LOCOMOTIVE_MAX_FUEL, MAX_FREIGHT_CARS,
    MAX_JETPACK_FUEL, MAX_PASSENGER_CARS, MAX_STEAM_GEN_FUEL_PER_KIND, MAX_VEHICLES, PowerGrid,
    STEAM_LOCOMOTIVE_SPEED, TransportSystem, VehicleKind, VehicleSpec,
};
use crate::rules::CustomRules;
use crate::sim::{DroppedLoot, TERMINAL_VY};
use crate::types::{DoorState, ItemStack, MAX_STACK_SIZE, RunCounters};
use crate::world::flora::PlantState;
use crate::world::fluid::MAX_FLUID;
use crate::world::{OVERLAY_ELEVATOR_POWERED, WIRE_FLAGS_VALID_MASK, WIRE_POWERED, World};

pub const SAVE_ARCHIVE_VERSION: u32 = 2;
pub const MAX_SAVE_JSON_BYTES: usize = 4 * 1024 * 1024;
pub const MIN_WORLD_DIM: usize = 64;
pub const MAX_WORLD_WIDTH: usize = 1024;
pub const MAX_WORLD_HEIGHT: usize = 256;
pub const MAX_CREATURES: usize = 512;
pub const MAX_PERSISTED_STATIONS: usize = 4_096;
pub const MAX_PERSISTED_CHESTS: usize = 4_096;
pub const MAX_PERSISTED_DOORS: usize = 4_096;
pub const MAX_TRADE_PORTALS: usize = 128;
pub const MAX_TRADE_PRICE_ENTRIES: usize = 256;
pub const MAX_POWER_NODES: usize = 4_096;
pub const MAX_TRAIN_STATIONS: usize = 256;
pub const MAX_DROPPED_LOOT: usize = 4_096;
pub const MAX_DROPPED_LOOT_STACKS: usize = 32;
pub const MAX_PERSISTED_PLANTS: usize = 4_096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveError {
    TooLarge,
    InvalidJson(String),
    UnsupportedVersion(u32),
    InvalidDimensions { width: usize, height: usize },
    InvalidBase64,
    InvalidRle,
    LengthMismatch { field: &'static str, expected: usize, got: usize },
    InvalidTileTag(u8),
    InvalidBackwallTag(u8),
    InvalidFluidInvariant(usize),
    InvalidRoster,
    TooManyCreatures(usize),
    NonFiniteFloat(&'static str),
    OutOfBounds(&'static str),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "save payload exceeds maximum size"),
            Self::InvalidJson(msg) => write!(f, "invalid save json: {msg}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported save version {v}"),
            Self::InvalidDimensions { width, height } => {
                write!(f, "invalid world dimensions {width}x{height}")
            }
            Self::InvalidBase64 => write!(f, "invalid base64 payload"),
            Self::InvalidRle => write!(f, "invalid or out-of-bounds RLE stream"),
            Self::LengthMismatch {
                field,
                expected,
                got,
            } => write!(f, "field {field} length mismatch: expected {expected}, got {got}"),
            Self::InvalidTileTag(tag) => write!(f, "invalid tile tag {tag}"),
            Self::InvalidBackwallTag(tag) => write!(f, "invalid backwall tag {tag}"),
            Self::InvalidFluidInvariant(idx) => write!(f, "fluid/ice invariant violated at {idx}"),
            Self::InvalidRoster => write!(f, "invalid blockhead roster"),
            Self::TooManyCreatures(n) => write!(f, "creature count {n} exceeds limit"),
            Self::NonFiniteFloat(field) => write!(f, "non-finite floating-point value in {field}"),
            Self::OutOfBounds(field) => write!(f, "out-of-bounds value in {field}"),
        }
    }
}

impl std::error::Error for SaveError {}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct KeyedPlant {
    pos: TilePos,
    state: PlantState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct KeyedChest {
    pos: TilePos,
    #[serde(default)]
    items: Vec<ItemStack>,
    #[serde(default)]
    kind: Option<ChestKind>,
    #[serde(default)]
    slots: Vec<Option<ItemStack>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct KeyedStationLevel {
    pos: TilePos,
    level: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct KeyedStationState {
    pos: TilePos,
    state: StationState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct KeyedDoorState {
    pos: TilePos,
    state: DoorState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct KeyedTradePortal {
    pos: TilePos,
    market: TradePortalMarket,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct KeyedFlywheel {
    pos: TilePos,
    state: crate::power::FlywheelState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct KeyedSteamGenerator {
    pos: TilePos,
    state: crate::power::SteamGeneratorState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct KeyedTrainStation {
    pos: TilePos,
    meta: crate::power::TrainStationMeta,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SaveArchiveV2 {
    version: u32,
    seed: u32,
    rules: CustomRules,
    width: usize,
    height: usize,
    spawn_x: i32,
    surface_base_y: i32,
    sea_level_y: i32,
    space_altitude_y: i32,
    sky_island_floor_y: i32,
    origin_surface_y: Vec<i32>,
    column_biome: Vec<Biome>,
    tiles_rle_b64: String,
    backwalls_rle_b64: String,
    fluid_rle_b64: String,
    frozen_fluid_rle_b64: String,
    wire_flags_rle_b64: String,
    explored_rle_b64: String,
    plants: Vec<KeyedPlant>,
    chests: Vec<KeyedChest>,
    troll_lairs: Vec<TilePos>,
    station_levels: Vec<KeyedStationLevel>,
    blockheads: Vec<Blockhead>,
    active_blockhead: usize,
    creatures: Vec<Creature>,
    dropped_loot: Vec<DroppedLoot>,
    time_crystals: u32,
    time_of_day: f32,
    counters: RunCounters,
    next_creature_id: u32,
    respawn_timer: f32,
    respawn_epoch: u32,
    camera_x: f32,
    camera_y: f32,
    zoom: f32,
    // M3 extensions (all backwards-compatible with #[serde(default)])
    #[serde(default)]
    stations: Vec<KeyedStationState>,
    #[serde(default)]
    portal_chest: ChestState,
    #[serde(default)]
    door_states: Vec<KeyedDoorState>,
    #[serde(default)]
    wallet_copper: u64,
    #[serde(default)]
    trade_portals: Vec<KeyedTradePortal>,
    #[serde(default)]
    flywheels: Vec<KeyedFlywheel>,
    #[serde(default)]
    steam_generators: Vec<KeyedSteamGenerator>,
    #[serde(default)]
    vehicles: Vec<crate::power::Vehicle>,
    #[serde(default)]
    next_vehicle_id: u32,
    #[serde(default)]
    train_stations: Vec<KeyedTrainStation>,
}

pub struct ArchivePayload<'a> {
    pub world: &'a World,
    pub rules: &'a CustomRules,
    pub blockheads: &'a [Blockhead],
    pub active_blockhead: usize,
    pub creatures: &'a [Creature],
    pub dropped_loot: &'a [DroppedLoot],
    pub trade_economy: &'a TradeEconomy,
    pub power_grid: &'a PowerGrid,
    pub transport: &'a TransportSystem,
    pub time_crystals: u32,
    pub time_of_day: f32,
    pub counters: RunCounters,
    pub next_creature_id: u32,
    pub respawn_timer: f32,
    pub respawn_epoch: u32,
    pub camera_x: f32,
    pub camera_y: f32,
    pub zoom: f32,
}

pub struct ValidatedArchive {
    pub world: World,
    pub rules: CustomRules,
    pub blockheads: Vec<Blockhead>,
    pub active_blockhead: usize,
    pub creatures: Vec<Creature>,
    pub dropped_loot: Vec<DroppedLoot>,
    pub trade_economy: TradeEconomy,
    pub power_grid: PowerGrid,
    pub transport: TransportSystem,
    pub time_crystals: u32,
    pub time_of_day: f32,
    pub counters: RunCounters,
    pub next_creature_id: u32,
    pub respawn_timer: f32,
    pub respawn_epoch: u32,
    pub camera_x: f32,
    pub camera_y: f32,
    pub zoom: f32,
}

pub fn serialize_archive(payload: &ArchivePayload<'_>) -> String {
    let w = payload.world;
    let plants = w
        .plants
        .iter()
        .map(|(&pos, &state)| KeyedPlant { pos, state })
        .collect();
    let chests = w
        .chests
        .iter()
        .map(|(&pos, chest)| KeyedChest {
            pos,
            items: chest.iter().copied().collect(),
            kind: Some(chest.kind),
            slots: chest.slots.clone(),
        })
        .collect();
    let station_levels = w
        .stations
        .iter()
        .map(|(&pos, st)| KeyedStationLevel {
            pos,
            level: st.level,
        })
        .collect();
    let stations = w
        .stations
        .iter()
        .map(|(&pos, st)| KeyedStationState {
            pos,
            state: st.clone(),
        })
        .collect();
    let door_states = w
        .door_states
        .iter()
        .map(|(&pos, &state)| KeyedDoorState { pos, state })
        .collect();
    let trade_portals = payload
        .trade_economy
        .portals
        .iter()
        .map(|(&pos, market)| KeyedTradePortal {
            pos,
            market: market.clone(),
        })
        .collect();
    let flywheels = payload
        .power_grid
        .flywheels
        .iter()
        .map(|(&pos, &state)| KeyedFlywheel { pos, state })
        .collect();
    let steam_generators = payload
        .power_grid
        .steam_generators
        .iter()
        .map(|(&pos, state)| KeyedSteamGenerator {
            pos,
            state: state.clone(),
        })
        .collect();
    let train_stations = payload
        .transport
        .train_stations
        .iter()
        .map(|(&pos, meta)| KeyedTrainStation {
            pos,
            meta: meta.clone(),
        })
        .collect();

    let archive = SaveArchiveV2 {
        version: SAVE_ARCHIVE_VERSION,
        seed: w.seed,
        rules: *payload.rules,
        width: w.width,
        height: w.height,
        spawn_x: w.spawn_x,
        surface_base_y: w.surface_base_y,
        sea_level_y: w.sea_level_y,
        space_altitude_y: w.space_altitude_y,
        sky_island_floor_y: w.sky_island_floor_y,
        origin_surface_y: w.origin_surface_y.clone(),
        column_biome: w.column_biome.clone(),
        tiles_rle_b64: base64_encode(&rle_encode(&w.tiles)),
        backwalls_rle_b64: base64_encode(&rle_encode(&w.backwalls)),
        fluid_rle_b64: base64_encode(&rle_encode(&w.fluid_level)),
        frozen_fluid_rle_b64: base64_encode(&rle_encode(&w.frozen_fluid)),
        wire_flags_rle_b64: base64_encode(&rle_encode(&w.wire_flags)),
        explored_rle_b64: base64_encode(&rle_encode(&w.explored)),
        plants,
        chests,
        troll_lairs: w.troll_lairs.clone(),
        station_levels,
        blockheads: payload.blockheads.to_vec(),
        active_blockhead: payload.active_blockhead,
        creatures: payload.creatures.to_vec(),
        dropped_loot: payload.dropped_loot.to_vec(),
        time_crystals: payload.time_crystals,
        time_of_day: payload.time_of_day,
        counters: payload.counters,
        next_creature_id: payload.next_creature_id,
        respawn_timer: payload.respawn_timer,
        respawn_epoch: payload.respawn_epoch,
        camera_x: payload.camera_x,
        camera_y: payload.camera_y,
        zoom: payload.zoom,
        stations,
        portal_chest: w.portal_chest.clone(),
        door_states,
        wallet_copper: payload.trade_economy.wallet_copper,
        trade_portals,
        flywheels,
        steam_generators,
        vehicles: payload.transport.vehicles.clone(),
        next_vehicle_id: payload.transport.next_vehicle_id,
        train_stations,
    };

    serde_json::to_string(&archive).unwrap_or_default()
}

pub fn deserialize_archive(raw: &str) -> Result<ValidatedArchive, SaveError> {
    if raw.len() > MAX_SAVE_JSON_BYTES {
        return Err(SaveError::TooLarge);
    }

    let mut archive: SaveArchiveV2 =
        serde_json::from_str(raw).map_err(|err| SaveError::InvalidJson(err.to_string()))?;

    if archive.version != SAVE_ARCHIVE_VERSION {
        return Err(SaveError::UnsupportedVersion(archive.version));
    }

    if archive.width < MIN_WORLD_DIM
        || archive.width > MAX_WORLD_WIDTH
        || archive.height < MIN_WORLD_DIM
        || archive.height > MAX_WORLD_HEIGHT
        || !archive.width.is_multiple_of(64)
    {
        return Err(SaveError::InvalidDimensions {
            width: archive.width,
            height: archive.height,
        });
    }

    let expected_dims = archive.rules.world_size.dimensions();
    if archive.width != expected_dims.width || archive.height != expected_dims.height {
        return Err(SaveError::InvalidDimensions {
            width: archive.width,
            height: archive.height,
        });
    }

    let total = archive
        .width
        .checked_mul(archive.height)
        .ok_or(SaveError::InvalidDimensions {
            width: archive.width,
            height: archive.height,
        })?;

    let w_i32 = archive.width as i32;
    let h_i32 = archive.height as i32;
    let width_f = archive.width as f32;
    let height_f = archive.height as f32;

    if archive.space_altitude_y < 0
        || archive.space_altitude_y >= archive.sky_island_floor_y
        || archive.sky_island_floor_y >= archive.surface_base_y
        || archive.surface_base_y >= h_i32
    {
        return Err(SaveError::OutOfBounds("world_vertical_bands"));
    }
    if !(1..=(h_i32 - 5)).contains(&archive.sea_level_y) {
        return Err(SaveError::OutOfBounds("sea_level_y"));
    }

    if archive.origin_surface_y.len() != archive.width {
        return Err(SaveError::LengthMismatch {
            field: "origin_surface_y",
            expected: archive.width,
            got: archive.origin_surface_y.len(),
        });
    }
    if archive.column_biome.len() != archive.width {
        return Err(SaveError::LengthMismatch {
            field: "column_biome",
            expected: archive.width,
            got: archive.column_biome.len(),
        });
    }
    for &sy in &archive.origin_surface_y {
        if sy < 2 || sy >= h_i32 {
            return Err(SaveError::InvalidDimensions {
                width: archive.width,
                height: archive.height,
            });
        }
    }

    let mut tiles = decode_rle_b64(&archive.tiles_rle_b64, total)?;
    let backwalls = decode_rle_b64(&archive.backwalls_rle_b64, total)?;
    let fluid_level = decode_rle_b64(&archive.fluid_rle_b64, total)?;
    let frozen_fluid = decode_rle_b64(&archive.frozen_fluid_rle_b64, total)?;
    let mut wire_flags = decode_rle_b64(&archive.wire_flags_rle_b64, total)?;
    let explored = decode_rle_b64(&archive.explored_rle_b64, total.div_ceil(8))?;

    for &tag in &tiles {
        if TileId::try_from_u8(tag).is_none() {
            return Err(SaveError::InvalidTileTag(tag));
        }
    }
    for &tag in &backwalls {
        if BackwallId::try_from_u8(tag).is_none() {
            return Err(SaveError::InvalidBackwallTag(tag));
        }
    }
    for flag in &mut wire_flags {
        if (*flag & !WIRE_FLAGS_VALID_MASK) != 0 {
            return Err(SaveError::OutOfBounds("wire_flags"));
        }
        *flag &= !(WIRE_POWERED | OVERLAY_ELEVATOR_POWERED);
    }
    for i in 0..total {
        let tile = TileId::from_u8(tiles[i]);
        let liq = fluid_level[i];
        let ice = frozen_fluid[i];
        if liq > MAX_FLUID
            || ice > MAX_FLUID
            || (liq > 0 && ice > 0)
            || (liq > 0 && !tile.can_contain_fluid())
            || (tile == TileId::Air && liq > 0)
            || (tile == TileId::Water && liq == 0)
            || (ice > 0 && tile != TileId::Ice)
        {
            return Err(SaveError::InvalidFluidInvariant(i));
        }
    }

    if archive.blockheads.is_empty()
        || archive.blockheads.len() > MAX_BLOCKHEADS
        || archive.active_blockhead >= archive.blockheads.len()
    {
        return Err(SaveError::InvalidRoster);
    }
    if archive.creatures.len() > MAX_CREATURES {
        return Err(SaveError::TooManyCreatures(archive.creatures.len()));
    }
    if archive.troll_lairs.len() > MAX_CREATURES {
        return Err(SaveError::OutOfBounds("troll_lairs"));
    }
    if archive.chests.len() > MAX_PERSISTED_CHESTS {
        return Err(SaveError::OutOfBounds("chests"));
    }
    if archive.station_levels.len() > MAX_PERSISTED_STATIONS {
        return Err(SaveError::OutOfBounds("station_levels"));
    }
    if archive.stations.len() > MAX_PERSISTED_STATIONS {
        return Err(SaveError::OutOfBounds("stations"));
    }
    if archive.door_states.len() > MAX_PERSISTED_DOORS {
        return Err(SaveError::OutOfBounds("door_states"));
    }
    if archive.trade_portals.len() > MAX_TRADE_PORTALS {
        return Err(SaveError::OutOfBounds("trade_portals"));
    }
    if archive.flywheels.len() > MAX_POWER_NODES {
        return Err(SaveError::OutOfBounds("flywheels"));
    }
    if archive.steam_generators.len() > MAX_POWER_NODES {
        return Err(SaveError::OutOfBounds("steam_generators"));
    }
    if archive.vehicles.len() > MAX_VEHICLES {
        return Err(SaveError::OutOfBounds("vehicles"));
    }
    if archive.train_stations.len() > MAX_TRAIN_STATIONS {
        return Err(SaveError::OutOfBounds("train_stations"));
    }
    if archive.dropped_loot.len() > MAX_DROPPED_LOOT {
        return Err(SaveError::OutOfBounds("dropped_loot"));
    }
    if archive.plants.len() > MAX_PERSISTED_PLANTS.min(total) {
        return Err(SaveError::OutOfBounds("plants"));
    }

    check_finite(archive.time_of_day, "time_of_day")?;
    check_finite(archive.respawn_timer, "respawn_timer")?;
    check_finite(archive.camera_x, "camera_x")?;
    check_finite(archive.camera_y, "camera_y")?;
    check_finite(archive.zoom, "zoom")?;
    if archive.camera_x.abs() > width_f * 4.0 {
        return Err(SaveError::OutOfBounds("camera_x"));
    }
    if !(-16.0..=height_f + 16.0).contains(&archive.camera_y) {
        return Err(SaveError::OutOfBounds("camera_y"));
    }

    let mut valid_bh_ids: BTreeSet<BlockheadId> = BTreeSet::new();
    for (idx, bh) in archive.blockheads.iter().enumerate() {
        if (bh.id.0 as usize) != idx || (bh.id.0 as usize) >= MAX_BLOCKHEADS {
            return Err(SaveError::InvalidRoster);
        }
        valid_bh_ids.insert(bh.id);
    }

    for bh in &mut archive.blockheads {
        if bh.action_queue.len() > MAX_ACTION_QUEUE
            || bh.inventory.slots().len() > MAX_INVENTORY_SLOTS
        {
            return Err(SaveError::InvalidRoster);
        }
        validate_blockhead(bh, w_i32, h_i32, width_f, height_f)?;
        bh.inventory.sync_capacity();
        bh.sanitize_selected_slot();
    }

    for c in &mut archive.creatures {
        validate_creature(c, w_i32, h_i32, width_f, height_f)?;
    }

    for loot in &mut archive.dropped_loot {
        if loot.stacks.len() > MAX_DROPPED_LOOT_STACKS {
            return Err(SaveError::OutOfBounds("dropped_loot.stacks"));
        }
        validate_entity_coords(
            &mut loot.x,
            loot.y,
            width_f,
            height_f,
            "dropped_loot.x",
            "dropped_loot.y",
        )?;
        for stack in &mut loot.stacks {
            validate_item_stack(stack, "dropped_loot.stacks")?;
        }
    }

    archive.rules.enforce_latch();

    let mut plants = BTreeMap::new();
    for entry in archive.plants {
        check_finite(entry.state.growth, "plant.growth")?;
        let pos = validate_tile_pos(entry.pos, w_i32, h_i32, "plants")?;
        let mut state = entry.state;
        state.growth = state.growth.clamp(0.0, 10.0);
        plants.insert(pos, state);
    }

    let mut chests = BTreeMap::new();
    for entry in archive.chests {
        let pos = validate_tile_pos(entry.pos, w_i32, h_i32, "chests")?;
        let tile = TileId::from_u8(tiles[pos.y as usize * archive.width + pos.x as usize]);
        let Some(tile_kind) = ChestKind::from_tile(tile) else {
            return Err(SaveError::OutOfBounds("chests"));
        };
        if let Some(claimed_kind) = entry.kind
            && claimed_kind != tile_kind
        {
            return Err(SaveError::OutOfBounds("chests"));
        }
        let kind = tile_kind;
        let cap = kind.capacity();
        if entry.slots.len() > cap || entry.items.len() > cap {
            return Err(SaveError::OutOfBounds("chests"));
        }
        let state = if !entry.slots.is_empty() {
            let mut slots = entry.slots;
            for stack in slots.iter_mut().flatten() {
                validate_item_stack(stack, "chests.slots")?;
            }
            slots.resize(cap, None);
            ChestState { kind, slots }
        } else {
            let mut items = entry.items;
            for stack in &mut items {
                validate_item_stack(stack, "chests.items")?;
            }
            ChestState::from_stacks(kind, items)
        };
        chests.insert(pos, state);
    }

    let mut portal_chest = archive.portal_chest;
    if portal_chest.slots.len() > CHEST_SLOTS {
        return Err(SaveError::OutOfBounds("portal_chest"));
    }
    for stack in portal_chest.slots.iter_mut().flatten() {
        validate_item_stack(stack, "portal_chest")?;
    }
    portal_chest.kind = ChestKind::Portal;
    portal_chest.slots.resize(CHEST_SLOTS, None);

    let mut troll_lairs = Vec::with_capacity(archive.troll_lairs.len());
    for lair in archive.troll_lairs {
        troll_lairs.push(validate_tile_pos(lair, w_i32, h_i32, "troll_lairs")?);
    }

    let mut stations = BTreeMap::new();
    for entry in archive.stations {
        let pos = validate_tile_pos(entry.pos, w_i32, h_i32, "stations")?;
        let tile = TileId::from_u8(tiles[pos.y as usize * archive.width + pos.x as usize]);
        let mut st = entry.state;
        if tile.station_kind() != Some(st.kind) {
            return Err(SaveError::OutOfBounds("stations"));
        }
        st.level = st.level.clamp(1, st.kind.max_level());
        check_finite(st.fuel_units, "station.fuel_units")?;
        st.fuel_units = st.fuel_units.clamp(0.0, MAX_STATION_FUEL_UNITS);
        if st.queue.len() > MAX_STATION_QUEUE {
            return Err(SaveError::OutOfBounds("stations.queue"));
        }
        if st.completed_outputs.len() > MAX_STATION_OUTPUT_SLOTS {
            return Err(SaveError::OutOfBounds("stations.completed_outputs"));
        }
        if let Some(job) = &mut st.active_job {
            let Some(recipe) = find_recipe(&job.recipe_id) else {
                return Err(SaveError::OutOfBounds("stations"));
            };
            if !valid_bh_ids.contains(&job.owner)
                || recipe.station != st.kind
                || st.level < recipe.min_station_level
                || (recipe.disabled_under_custom_rules && archive.rules.is_custom())
            {
                return Err(SaveError::OutOfBounds("stations"));
            }
            check_finite(job.total_secs, "station.active_job.total_secs")?;
            check_finite(job.remaining_secs, "station.active_job.remaining_secs")?;
            job.total_secs = job.total_secs.clamp(0.0, 3600.0);
            job.remaining_secs = job.remaining_secs.clamp(0.0, 3600.0);
        }
        for queued in &st.queue {
            let Some(recipe) = find_recipe(&queued.recipe_id) else {
                return Err(SaveError::OutOfBounds("stations"));
            };
            if !valid_bh_ids.contains(&queued.owner)
                || recipe.station != st.kind
                || st.level < recipe.min_station_level
                || (recipe.disabled_under_custom_rules && archive.rules.is_custom())
            {
                return Err(SaveError::OutOfBounds("stations"));
            }
        }
        for stack in &mut st.completed_outputs {
            validate_item_stack(stack, "stations.completed_outputs")?;
        }
        stations.insert(pos, st);
    }

    for entry in archive.station_levels {
        let pos = validate_tile_pos(entry.pos, w_i32, h_i32, "station_levels")?;
        let tile = TileId::from_u8(tiles[pos.y as usize * archive.width + pos.x as usize]);
        if let Some(kind) = tile.station_kind() {
            stations
                .entry(pos)
                .or_insert_with(|| StationState::with_level(kind, entry.level));
        }
    }

    let mut door_states = BTreeMap::new();
    for entry in archive.door_states {
        let pos = validate_tile_pos(entry.pos, w_i32, h_i32, "door_states")?;
        check_finite(entry.state.auto_close_timer, "door.auto_close_timer")?;
        let tile = TileId::from_u8(tiles[pos.y as usize * archive.width + pos.x as usize]);
        if tile.is_door_or_trapdoor() {
            let mut ds = entry.state;
            ds.auto_close_timer = ds.auto_close_timer.clamp(0.0, 5.0);
            door_states.insert(pos, ds);
        }
    }

    let mut trade_portals = BTreeMap::new();
    for entry in archive.trade_portals {
        let pos = validate_tile_pos(entry.pos, w_i32, h_i32, "trade_portals")?;
        if entry.market.price_multipliers.len() > MAX_TRADE_PRICE_ENTRIES {
            return Err(SaveError::OutOfBounds("trade_portals.price_multipliers"));
        }
        let mut market = entry.market;
        for mult in market.price_multipliers.values_mut() {
            check_finite(*mult, "trade.price_multiplier")?;
            *mult = mult.clamp(MIN_PRICE_MULT, MAX_PRICE_MULT);
        }
        trade_portals.insert(pos, market);
    }
    let trade_economy = TradeEconomy {
        wallet_copper: archive.wallet_copper,
        portals: trade_portals,
    };

    let mut flywheels = BTreeMap::new();
    for entry in archive.flywheels {
        let pos = validate_tile_pos(entry.pos, w_i32, h_i32, "flywheels")?;
        check_finite(entry.state.charge, "flywheel.charge")?;
        check_finite(entry.state.capacity, "flywheel.capacity")?;
        let mut state = entry.state;
        state.capacity = FLYWHEEL_CAPACITY;
        state.charge = state.charge.clamp(0.0, state.capacity);
        flywheels.insert(pos, state);
    }

    let mut steam_generators = BTreeMap::new();
    for entry in archive.steam_generators {
        let pos = validate_tile_pos(entry.pos, w_i32, h_i32, "steam_generators")?;
        check_finite(entry.state.burn_remaining, "steam_generator.burn_remaining")?;
        let mut state = entry.state;
        state.burn_remaining = state.burn_remaining.clamp(0.0, 200.0);
        state.coal = state.coal.min(MAX_STEAM_GEN_FUEL_PER_KIND);
        state.charcoal = state.charcoal.min(MAX_STEAM_GEN_FUEL_PER_KIND);
        state.oil = state.oil.min(MAX_STEAM_GEN_FUEL_PER_KIND);
        steam_generators.insert(pos, state);
    }
    let power_grid = PowerGrid::from_persisted(flywheels, steam_generators);

    let mut seen_occupants: BTreeSet<BlockheadId> = BTreeSet::new();
    let mut seen_vehicle_ids: BTreeSet<VehicleId> = BTreeSet::new();
    let mut vehicles = archive.vehicles;
    let mut max_vid = archive.next_vehicle_id;
    for v in &mut vehicles {
        if v.id.0 == 0 || !seen_vehicle_ids.insert(v.id) {
            return Err(SaveError::OutOfBounds("vehicles"));
        }
        max_vid = max_vid.max(v.id.0);
        validate_entity_coords(&mut v.x, v.y, width_f, height_f, "vehicle.x", "vehicle.y")?;
        check_finite(v.vx, "vehicle.vx")?;
        check_finite(v.facing, "vehicle.facing")?;
        v.vx = v.vx.clamp(-STEAM_LOCOMOTIVE_SPEED, STEAM_LOCOMOTIVE_SPEED);
        v.facing = if v.facing < 0.0 { -1.0 } else { 1.0 };

        if let VehicleSpec::SteamLocomotive {
            fuel,
            max_fuel,
            passenger_cars,
            freight_cars,
            cargo,
            target_station,
        } = &mut v.spec
        {
            check_finite(*fuel, "vehicle.fuel")?;
            check_finite(*max_fuel, "vehicle.max_fuel")?;
            *max_fuel = LOCOMOTIVE_MAX_FUEL;
            *fuel = fuel.clamp(0.0, *max_fuel);
            *passenger_cars = (*passenger_cars).min(MAX_PASSENGER_CARS);
            *freight_cars = (*freight_cars).min(MAX_FREIGHT_CARS);
            let max_cargo = (*freight_cars as usize) * FREIGHT_SLOTS_PER_CAR;
            if cargo.len() > max_cargo {
                return Err(SaveError::OutOfBounds("vehicle.cargo"));
            }
            for stack in cargo.iter_mut().flatten() {
                validate_item_stack(stack, "vehicle.cargo")?;
            }
            cargo.resize(max_cargo, None);
            if let Some(target) = target_station {
                *target = validate_tile_pos(*target, w_i32, h_i32, "vehicle.target_station")?;
            }
        }

        if v.occupants.len() > v.seat_capacity() {
            return Err(SaveError::InvalidRoster);
        }
        for &occ in &v.occupants {
            if !valid_bh_ids.contains(&occ) || !seen_occupants.insert(occ) {
                return Err(SaveError::InvalidRoster);
            }
            if let Some(bh) = archive.blockheads.iter().find(|b| b.id == occ)
                && matches!(
                    bh.activity,
                    ActivityState::Dying | ActivityState::Regenerating
                )
            {
                return Err(SaveError::InvalidRoster);
            }
        }
    }

    for bh in &mut archive.blockheads {
        let mounted_kind = vehicles
            .iter()
            .find(|v| v.occupants.contains(&bh.id))
            .map(crate::power::Vehicle::kind);
        match mounted_kind {
            Some(VehicleKind::WoodenBoat) => {
                bh.activity = ActivityState::Boating;
            }
            Some(VehicleKind::Handcar | VehicleKind::SteamLocomotive) => {
                bh.activity = ActivityState::RidingTrain;
            }
            None => {
                if matches!(
                    bh.activity,
                    ActivityState::Boating | ActivityState::RidingTrain
                ) {
                    bh.activity = ActivityState::Idle;
                }
            }
        }
    }

    let mut train_stations = BTreeMap::new();
    for entry in archive.train_stations {
        let pos = validate_tile_pos(entry.pos, w_i32, h_i32, "train_stations")?;
        let trimmed = entry.meta.name.trim();
        if trimmed.is_empty() || trimmed.chars().count() > 48 {
            return Err(SaveError::OutOfBounds("train_stations.name"));
        }
        train_stations.insert(
            pos,
            crate::power::TrainStationMeta {
                name: trimmed.to_owned(),
            },
        );
    }

    let mut transport = TransportSystem {
        vehicles,
        next_vehicle_id: max_vid,
        train_stations,
    };

    // Enforce Custom Rules Portal Chest conversion on load so zero items are lost.
    if archive.rules.is_custom() {
        let mut portal_items = portal_chest.drain_all();
        let mut first_converted: Option<TilePos> = None;
        for y in 0..archive.height {
            for x in 0..archive.width {
                let idx = y * archive.width + x;
                if TileId::from_u8(tiles[idx]) == TileId::PortalChest {
                    tiles[idx] = TileId::GoldChest as u8;
                    let pos = TilePos::new(x as i32, y as i32);
                    let chest = chests
                        .entry(pos)
                        .or_insert_with(|| ChestState::new(ChestKind::Gold));
                    chest.kind = ChestKind::Gold;
                    if chest.slots.len() < GOLD_CHEST_SLOTS {
                        chest.slots.resize(GOLD_CHEST_SLOTS, None);
                    }
                    if first_converted.is_none() {
                        first_converted = Some(pos);
                    }
                }
            }
        }
        if !portal_items.is_empty() {
            let mut leftover = Vec::new();
            if let Some(pos) = first_converted
                && let Some(chest) = chests.get_mut(&pos)
            {
                for stack in portal_items.drain(..) {
                    if let Some(rem) = chest.add_stack(stack) {
                        leftover.push(rem);
                    }
                }
            } else {
                leftover = portal_items;
            }
            if !leftover.is_empty() {
                for stack in &mut leftover {
                    if stack.item == ItemId::PortalChest {
                        stack.item = ItemId::GoldChest;
                    }
                }
                let sp_x = archive.spawn_x.rem_euclid(w_i32) as usize;
                let sp_y = archive.origin_surface_y[sp_x];
                push_dropped_loot_bounded(
                    &mut archive.dropped_loot,
                    sp_x as f32 + 0.5,
                    sp_y as f32,
                    width_f,
                    height_f,
                    leftover,
                );
            }
        }
        for bh in &mut archive.blockheads {
            for idx in 0..bh.inventory.slots().len() {
                if let Some(slot) = bh.inventory.slot_mut(idx)
                    && let Some(stack) = slot.as_mut()
                    && stack.item == ItemId::PortalChest
                {
                    stack.item = ItemId::GoldChest;
                }
            }
        }
        for chest in chests.values_mut() {
            for stack in chest.slots.iter_mut().flatten() {
                if stack.item == ItemId::PortalChest {
                    stack.item = ItemId::GoldChest;
                }
            }
        }
        for st in stations.values_mut() {
            for stack in &mut st.completed_outputs {
                if stack.item == ItemId::PortalChest {
                    stack.item = ItemId::GoldChest;
                }
            }
        }
        for v in &mut transport.vehicles {
            if let VehicleSpec::SteamLocomotive { cargo, .. } = &mut v.spec {
                for stack in cargo.iter_mut().flatten() {
                    if stack.item == ItemId::PortalChest {
                        stack.item = ItemId::GoldChest;
                    }
                }
            }
        }
        for loot in &mut archive.dropped_loot {
            for stack in &mut loot.stacks {
                if stack.item == ItemId::PortalChest {
                    stack.item = ItemId::GoldChest;
                }
            }
        }
    }

    let mut world = World {
        seed: archive.seed,
        size: archive.rules.world_size,
        width: archive.width,
        height: archive.height,
        spawn_x: archive.spawn_x.rem_euclid(w_i32),
        surface_base_y: archive.surface_base_y,
        sea_level_y: archive.sea_level_y,
        space_altitude_y: archive.space_altitude_y,
        sky_island_floor_y: archive.sky_island_floor_y,
        tiles,
        backwalls,
        fluid_level,
        frozen_fluid,
        wire_flags,
        origin_surface_y: archive.origin_surface_y,
        column_biome: archive.column_biome,
        explored,
        plants,
        chests,
        portal_chest,
        troll_lairs,
        stations,
        door_states,
        surface_y: vec![archive.surface_base_y; archive.width],
        sky_light: vec![0; total],
        warm_light: vec![0; total],
        cool_light: vec![0; total],
        block_light: vec![0; total],
        active_fluid_cells: Vec::new(),
        dirty_light_rects: Vec::new(),
        fluid_tick_counter: 0,
        power_dirty: true,
    };
    world.recompute_derived();

    Ok(ValidatedArchive {
        world,
        rules: archive.rules,
        blockheads: archive.blockheads,
        active_blockhead: archive.active_blockhead,
        creatures: archive.creatures,
        dropped_loot: archive.dropped_loot,
        trade_economy,
        power_grid,
        transport,
        time_crystals: archive.time_crystals,
        time_of_day: normalize_time_of_day(archive.time_of_day),
        counters: archive.counters,
        next_creature_id: archive.next_creature_id.max(1),
        respawn_timer: archive.respawn_timer.clamp(0.0, 60.0),
        respawn_epoch: archive.respawn_epoch,
        camera_x: wrap_x_f32_raw(archive.camera_x, width_f),
        camera_y: archive.camera_y.clamp(0.0, height_f),
        zoom: archive.zoom.clamp(0.5, 2.5),
    })
}

fn check_finite(val: f32, field: &'static str) -> Result<(), SaveError> {
    if !val.is_finite() {
        return Err(SaveError::NonFiniteFloat(field));
    }
    Ok(())
}

fn validate_item_stack(stack: &mut ItemStack, field: &'static str) -> Result<(), SaveError> {
    let max_stack = stack.item.max_stack().min(MAX_STACK_SIZE);
    if stack.qty == 0 || stack.qty > max_stack {
        return Err(SaveError::OutOfBounds(field));
    }
    if let Some(max_d) = stack.item.max_durability() {
        if let Some(d) = stack.durability {
            if d == 0 || d > max_d {
                return Err(SaveError::OutOfBounds(field));
            }
        } else {
            stack.durability = Some(max_d);
        }
    } else {
        stack.durability = None;
    }
    Ok(())
}

pub(crate) fn normalize_time_of_day(tod: f32) -> f32 {
    if !tod.is_finite() {
        return 0.0;
    }
    let wrapped = tod.rem_euclid(1.0);
    if wrapped >= 1.0 { 0.0 } else { wrapped }
}

fn wrap_x_f32_raw(x: f32, width_f: f32) -> f32 {
    let wrapped = x.rem_euclid(width_f);
    if wrapped >= width_f { 0.0 } else { wrapped }
}

fn validate_tile_pos(
    pos: TilePos,
    w_i32: i32,
    h_i32: i32,
    field: &'static str,
) -> Result<TilePos, SaveError> {
    let max_abs_x = (w_i32 as u32).saturating_mul(4);
    if !(0..h_i32).contains(&pos.y) || pos.x.unsigned_abs() > max_abs_x {
        return Err(SaveError::OutOfBounds(field));
    }
    Ok(TilePos::new(pos.x.rem_euclid(w_i32), pos.y))
}

fn validate_entity_coords(
    x: &mut f32,
    y: f32,
    width_f: f32,
    height_f: f32,
    x_field: &'static str,
    y_field: &'static str,
) -> Result<(), SaveError> {
    check_finite(*x, x_field)?;
    check_finite(y, y_field)?;
    if x.abs() > width_f * 4.0 {
        return Err(SaveError::OutOfBounds(x_field));
    }
    if !(0.0..=height_f).contains(&y) {
        return Err(SaveError::OutOfBounds(y_field));
    }
    *x = wrap_x_f32_raw(*x, width_f);
    Ok(())
}

fn validate_blockhead(
    bh: &mut Blockhead,
    w_i32: i32,
    h_i32: i32,
    width_f: f32,
    height_f: f32,
) -> Result<(), SaveError> {
    validate_entity_coords(
        &mut bh.x,
        bh.y,
        width_f,
        height_f,
        "blockhead.x",
        "blockhead.y",
    )?;
    check_finite(bh.vx, "blockhead.vx")?;
    check_finite(bh.vy, "blockhead.vy")?;
    check_finite(bh.facing, "blockhead.facing")?;
    check_finite(bh.anim_phase, "blockhead.anim_phase")?;
    check_finite(bh.swing_phase, "blockhead.swing_phase")?;
    check_finite(bh.step_sound_accum, "blockhead.step_sound_accum")?;
    check_finite(bh.stats.health, "stats.health")?;
    check_finite(bh.stats.hunger, "stats.hunger")?;
    check_finite(bh.stats.energy, "stats.energy")?;
    check_finite(bh.stats.happiness, "stats.happiness")?;
    check_finite(bh.stats.warmth, "stats.warmth")?;
    check_finite(bh.stats.oxygen, "stats.oxygen")?;
    check_finite(bh.stats.death_bar, "stats.death_bar")?;
    check_finite(bh.stats.ambient_temp_c, "stats.ambient_temp_c")?;
    check_finite(bh.work_progress, "blockhead.work_progress")?;
    check_finite(bh.meditation_timer, "blockhead.meditation_timer")?;
    check_finite(bh.regen_timer, "blockhead.regen_timer")?;
    check_finite(bh.coffee_buff_timer, "blockhead.coffee_buff_timer")?;
    check_finite(bh.jetpack_fuel, "blockhead.jetpack_fuel")?;
    check_finite(bh.jetpack_wear_accum, "blockhead.jetpack_wear_accum")?;

    bh.vx = bh.vx.clamp(-STEAM_LOCOMOTIVE_SPEED, STEAM_LOCOMOTIVE_SPEED);
    bh.vy = bh.vy.clamp(-TERMINAL_VY, TERMINAL_VY);
    bh.facing = if bh.facing < 0.0 { -1.0 } else { 1.0 };
    let wrapped_anim = bh.anim_phase.rem_euclid(TAU);
    bh.anim_phase = if wrapped_anim >= TAU { 0.0 } else { wrapped_anim };
    bh.swing_phase = bh.swing_phase.clamp(0.0, TAU);
    bh.step_sound_accum = bh.step_sound_accum.clamp(0.0, 10.0);
    bh.stats.health = bh.stats.health.clamp(0.0, 100.0);
    bh.stats.hunger = bh.stats.hunger.clamp(0.0, 100.0);
    bh.stats.energy = bh.stats.energy.clamp(0.0, 100.0);
    bh.stats.happiness = bh.stats.happiness.clamp(0.0, 100.0);
    bh.stats.warmth = bh.stats.warmth.clamp(0.0, 100.0);
    bh.stats.oxygen = bh.stats.oxygen.clamp(0.0, 100.0);
    bh.stats.death_bar = bh.stats.death_bar.clamp(0.0, 100.0);
    bh.stats.ambient_temp_c = bh.stats.ambient_temp_c.clamp(-60.0, 100.0);
    bh.work_progress = bh.work_progress.clamp(0.0, 1.0);
    bh.meditation_timer = bh.meditation_timer.clamp(0.0, MEDITATION_CYCLE_SECS);
    bh.regen_timer = bh.regen_timer.clamp(0.0, REGEN_DURATION_SECS);
    bh.coffee_buff_timer = bh.coffee_buff_timer.clamp(0.0, MAX_SPEED_BUFF_SECS);
    bh.jetpack_fuel = bh.jetpack_fuel.clamp(0.0, MAX_JETPACK_FUEL);
    bh.jetpack_wear_accum = bh.jetpack_wear_accum.clamp(0.0, 10.0);

    for idx in 0..bh.inventory.slots().len() {
        if let Some(slot) = bh.inventory.slot_mut(idx)
            && let Some(stack) = slot.as_mut()
        {
            validate_item_stack(stack, "blockhead.inventory")?;
        }
    }
    for slot_kind in [
        crate::types::EquipSlot::Head,
        crate::types::EquipSlot::Torso,
        crate::types::EquipSlot::Legs,
        crate::types::EquipSlot::Feet,
    ] {
        if let Some(stack) = bh.equipment.get_mut(slot_kind).as_mut() {
            validate_item_stack(stack, "blockhead.equipment")?;
            if stack.item.equip_slot() != Some(slot_kind) {
                return Err(SaveError::OutOfBounds("equipment"));
            }
        }
    }

    if bh.activity == ActivityState::Flying
        && (!bh.equipment.has_jetpack() || bh.jetpack_fuel <= 0.0)
    {
        bh.activity = ActivityState::Idle;
    }

    if let Some(st) = &mut bh.active_station {
        st.pos = validate_tile_pos(st.pos, w_i32, h_i32, "blockhead.active_station")?;
    }
    if let Some(target) = &mut bh.work_target {
        *target = validate_tile_pos(*target, w_i32, h_i32, "blockhead.work_target")?;
    }
    for action in &mut bh.action_queue {
        match action {
            QueuedAction::Move { pos }
            | QueuedAction::Mine { pos }
            | QueuedAction::Place { pos, .. }
            | QueuedAction::UseStation { pos, .. }
            | QueuedAction::Sleep { bed_pos: Some(pos) } => {
                *pos = validate_tile_pos(*pos, w_i32, h_i32, "blockhead.action_queue")?;
            }
            QueuedAction::Sleep { bed_pos: None }
            | QueuedAction::Attack { .. }
            | QueuedAction::Meditate => {}
        }
    }
    if let ActivityState::Mining { tx, ty } | ActivityState::Placing { tx, ty } = &mut bh.activity {
        let pos = validate_tile_pos(TilePos::new(*tx, *ty), w_i32, h_i32, "blockhead.activity")?;
        *tx = pos.x;
        *ty = pos.y;
    }
    Ok(())
}

fn validate_creature(
    c: &mut Creature,
    w_i32: i32,
    h_i32: i32,
    width_f: f32,
    height_f: f32,
) -> Result<(), SaveError> {
    validate_entity_coords(
        &mut c.x,
        c.y,
        width_f,
        height_f,
        "creature.x",
        "creature.y",
    )?;
    check_finite(c.vx, "creature.vx")?;
    check_finite(c.vy, "creature.vy")?;
    check_finite(c.facing, "creature.facing")?;
    check_finite(c.hp, "creature.hp")?;
    check_finite(c.wander_timer, "creature.wander_timer")?;
    check_finite(c.attack_cooldown, "creature.attack_cooldown")?;
    check_finite(c.hurt_flash, "creature.hurt_flash")?;
    check_finite(c.provoked_timer, "creature.provoked_timer")?;

    match c.kind {
        CreatureKind::Fish => {
            c.vx = c.vx.clamp(-FISH_MAX_SPEED_X, FISH_MAX_SPEED_X);
            c.vy = 0.0;
        }
        CreatureKind::Shark => {
            c.vx = c.vx.clamp(-SHARK_MAX_SPEED_X, SHARK_MAX_SPEED_X);
            c.vy = c.vy.clamp(-SHARK_MAX_SPEED_Y, SHARK_MAX_SPEED_Y);
        }
        _ => {
            c.vx = c.vx.clamp(-TERMINAL_VY, TERMINAL_VY);
            c.vy = c.vy.clamp(-TERMINAL_VY, TERMINAL_VY);
        }
    }
    c.facing = if c.facing < 0.0 { -1.0 } else { 1.0 };
    c.hp = c.hp.clamp(0.0, c.kind.max_hp());
    c.wander_timer = c.wander_timer.clamp(0.0, 60.0);
    c.attack_cooldown = c.attack_cooldown.clamp(0.0, 60.0);
    c.hurt_flash = c.hurt_flash.clamp(0.0, 60.0);
    c.provoked_timer = c.provoked_timer.clamp(0.0, 60.0);

    if let Some(lair) = &mut c.home_lair {
        *lair = validate_tile_pos(*lair, w_i32, h_i32, "creature.home_lair")?;
    }
    Ok(())
}

fn wrapped_dx_abs(a: f32, b: f32, width_f: f32) -> f32 {
    if width_f <= 0.0 {
        return (a - b).abs();
    }
    let d = (a - b).rem_euclid(width_f);
    d.min(width_f - d)
}

fn is_colocated_loot(ax: f32, ay: f32, bx: f32, by: f32, width_f: f32) -> bool {
    wrapped_dx_abs(ax, bx, width_f) < 1e-3 && (ay - by).abs() < 1e-3
}

fn normalize_dropped_stack(stack: ItemStack) -> Vec<ItemStack> {
    if stack.qty == 0 {
        return Vec::new();
    }
    if let Some(max_d) = stack.item.max_durability() {
        let dur = stack.durability.map_or(max_d, |d| d.clamp(1, max_d));
        return vec![
            ItemStack {
                item: stack.item,
                qty: 1,
                durability: Some(dur),
            };
            stack.qty as usize
        ];
    }
    let max_stack = stack.item.max_stack().clamp(1, MAX_STACK_SIZE);
    let mut rem = stack.qty;
    let mut out = Vec::new();
    while rem > 0 {
        let take = rem.min(max_stack);
        out.push(ItemStack {
            item: stack.item,
            qty: take,
            durability: None,
        });
        rem -= take;
    }
    out
}

fn merge_stack_into_loot(target: &mut Vec<ItemStack>, mut stack: ItemStack) -> Option<ItemStack> {
    if stack.qty == 0 {
        return None;
    }
    let stackable = stack.durability.is_none() && stack.item.max_durability().is_none();
    let max_stack = if stackable {
        stack.item.max_stack().clamp(1, MAX_STACK_SIZE)
    } else {
        1
    };

    if stackable && max_stack > 1 {
        for existing in target.iter_mut() {
            if existing.item == stack.item
                && existing.durability.is_none()
                && existing.qty < max_stack
            {
                let take = stack.qty.min(max_stack - existing.qty);
                existing.qty += take;
                stack.qty -= take;
                if stack.qty == 0 {
                    return None;
                }
            }
        }
    }

    while stack.qty > 0 && target.len() < MAX_DROPPED_LOOT_STACKS {
        let take = stack.qty.min(max_stack);
        target.push(ItemStack {
            item: stack.item,
            qty: take,
            durability: stack.durability,
        });
        stack.qty -= take;
    }

    if stack.qty > 0 { Some(stack) } else { None }
}

fn compact_colocated_dropped_loot(dropped_loot: &mut Vec<DroppedLoot>, width_f: f32) {
    let q_width = (width_f * 1000.0).round().max(1.0) as i64;
    let mut groups: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    for (idx, entry) in dropped_loot.iter().enumerate() {
        let wx = wrap_x_f32_raw(entry.x, width_f);
        let qx = ((wx * 1000.0).round() as i64).rem_euclid(q_width);
        let qy = (entry.y * 1000.0).round() as i64;
        groups.entry((qx, qy)).or_default().push(idx);
    }

    for indices in groups.into_values() {
        if indices.len() < 2 {
            continue;
        }
        for pos in 1..indices.len() {
            let src_idx = indices[pos];
            let drained = std::mem::take(&mut dropped_loot[src_idx].stacks);
            let mut leftover = Vec::new();
            for stack in drained {
                let mut rem = Some(stack);
                for &dst_idx in &indices[..pos] {
                    let Some(st) = rem else {
                        break;
                    };
                    rem = merge_stack_into_loot(&mut dropped_loot[dst_idx].stacks, st);
                }
                if let Some(st) = rem {
                    leftover.push(st);
                }
            }
            dropped_loot[src_idx].stacks = leftover;
        }
    }

    dropped_loot.retain(|entry| !entry.stacks.is_empty());
}

pub(crate) fn push_dropped_loot_bounded(
    dropped_loot: &mut Vec<DroppedLoot>,
    x: f32,
    y: f32,
    width_f: f32,
    height_f: f32,
    stacks: Vec<ItemStack>,
) {
    if stacks.is_empty() || !x.is_finite() || !y.is_finite() || width_f <= 0.0 || height_f <= 0.0 {
        return;
    }
    let wx = wrap_x_f32_raw(x, width_f);
    let cy = y.clamp(0.0, height_f);

    let mut pending = Vec::with_capacity(stacks.len());
    for stack in stacks {
        pending.extend(normalize_dropped_stack(stack));
    }
    if pending.is_empty() {
        return;
    }

    let mut remaining = Vec::new();
    for stack in pending {
        let mut rem = Some(stack);
        for entry in dropped_loot.iter_mut() {
            if is_colocated_loot(entry.x, entry.y, wx, cy, width_f) {
                let Some(st) = rem else {
                    break;
                };
                rem = merge_stack_into_loot(&mut entry.stacks, st);
            }
        }
        if let Some(st) = rem {
            remaining.push(st);
        }
    }

    let push_fresh_entries = |dropped_loot: &mut Vec<DroppedLoot>, rem_stacks: &mut Vec<ItemStack>| {
        while !rem_stacks.is_empty() && dropped_loot.len() < MAX_DROPPED_LOOT {
            let mut batch = Vec::new();
            let mut next_rem = Vec::new();
            for stack in rem_stacks.drain(..) {
                if let Some(left) = merge_stack_into_loot(&mut batch, stack) {
                    next_rem.push(left);
                }
            }
            if !batch.is_empty() {
                dropped_loot.push(DroppedLoot {
                    x: wx,
                    y: cy,
                    stacks: batch,
                });
            }
            *rem_stacks = next_rem;
        }
    };

    push_fresh_entries(dropped_loot, &mut remaining);
    if remaining.is_empty() {
        return;
    }

    compact_colocated_dropped_loot(dropped_loot, width_f);
    push_fresh_entries(dropped_loot, &mut remaining);
    if remaining.is_empty() {
        return;
    }

    let mut order: Vec<(f32, usize)> = dropped_loot
        .iter()
        .enumerate()
        .map(|(idx, entry)| {
            let dist = wrapped_dx_abs(entry.x, wx, width_f) + (entry.y - cy).abs();
            (dist, idx)
        })
        .collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    for stack in remaining {
        let mut rem = Some(stack);
        for &(_, idx) in &order {
            let Some(st) = rem else {
                break;
            };
            rem = merge_stack_into_loot(&mut dropped_loot[idx].stacks, st);
        }
    }
}

pub fn rle_encode(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let val = bytes[i];
        let mut run = 1_u8;
        while i + (run as usize) < bytes.len() && bytes[i + (run as usize)] == val && run < u8::MAX
        {
            run += 1;
        }
        out.push(run);
        out.push(val);
        i += run as usize;
    }
    out
}

pub fn rle_decode_bounded(encoded: &[u8], expected_len: usize) -> Result<Vec<u8>, SaveError> {
    if !encoded.len().is_multiple_of(2) {
        return Err(SaveError::InvalidRle);
    }
    let mut out = Vec::with_capacity(expected_len);
    let (pairs, _) = encoded.as_chunks::<2>();
    for pair in pairs {
        let run = pair[0] as usize;
        let val = pair[1];
        if run == 0 {
            return Err(SaveError::InvalidRle);
        }
        let Some(next_len) = out.len().checked_add(run) else {
            return Err(SaveError::InvalidRle);
        };
        if next_len > expected_len {
            return Err(SaveError::InvalidRle);
        }
        out.resize(next_len, val);
    }
    if out.len() != expected_len {
        return Err(SaveError::InvalidRle);
    }
    Ok(out)
}

const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;

        out.push(B64_TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(B64_TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64_TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(B64_TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn base64_decode(raw: &str) -> Result<Vec<u8>, SaveError> {
    let bytes = raw.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return Err(SaveError::InvalidBase64);
    }
    if bytes.is_empty() {
        return Ok(Vec::new());
    }

    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    let total_chunks = bytes.len() / 4;

    let (chunks, _) = bytes.as_chunks::<4>();
    for (chunk_idx, chunk) in chunks.iter().enumerate() {
        let is_last = chunk_idx + 1 == total_chunks;
        let v0 = b64_val(chunk[0]).ok_or(SaveError::InvalidBase64)?;
        let v1 = b64_val(chunk[1]).ok_or(SaveError::InvalidBase64)?;

        if chunk[2] == b'=' {
            if !is_last || chunk[3] != b'=' || (v1 & 0x0F) != 0 {
                return Err(SaveError::InvalidBase64);
            }
            out.push((v0 << 2) | (v1 >> 4));
        } else if chunk[3] == b'=' {
            if !is_last {
                return Err(SaveError::InvalidBase64);
            }
            let v2 = b64_val(chunk[2]).ok_or(SaveError::InvalidBase64)?;
            if (v2 & 0x03) != 0 {
                return Err(SaveError::InvalidBase64);
            }
            out.push((v0 << 2) | (v1 >> 4));
            out.push((v1 << 4) | (v2 >> 2));
        } else {
            let v2 = b64_val(chunk[2]).ok_or(SaveError::InvalidBase64)?;
            let v3 = b64_val(chunk[3]).ok_or(SaveError::InvalidBase64)?;
            out.push((v0 << 2) | (v1 >> 4));
            out.push((v1 << 4) | (v2 >> 2));
            out.push((v2 << 6) | v3);
        }
    }

    Ok(out)
}

const fn b64_val(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn decode_rle_b64(raw: &str, expected_len: usize) -> Result<Vec<u8>, SaveError> {
    let decoded = base64_decode(raw)?;
    rle_decode_bounded(&decoded, expected_len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::StationKind;

    #[test]
    fn rle_and_base64_reject_bombs_padding_corruption_and_truncation() {
        let sample = vec![0_u8, 0, 0, 5, 5, 255, 1, 2, 3];
        let enc = base64_encode(&rle_encode(&sample));
        let dec = decode_rle_b64(&enc, sample.len()).expect("valid round-trip");
        assert_eq!(dec, sample);

        // Decompression bomb: 255 * 20 bytes into expected_len 10
        let bomb = vec![255_u8, 1, 255, 1, 255, 1];
        assert_eq!(rle_decode_bounded(&bomb, 10), Err(SaveError::InvalidRle));

        // Zero run-length rejected
        assert_eq!(rle_decode_bounded(&[0, 1], 1), Err(SaveError::InvalidRle));

        // Odd RLE stream rejected
        assert_eq!(rle_decode_bounded(&[1], 1), Err(SaveError::InvalidRle));

        // Invalid Base64 characters / misplaced padding rejected
        assert_eq!(base64_decode("AB=C"), Err(SaveError::InvalidBase64));
        assert_eq!(base64_decode("A==="), Err(SaveError::InvalidBase64));
        assert_eq!(base64_decode("!!!!"), Err(SaveError::InvalidBase64));
    }

    #[test]
    fn save_validation_hardening_rejects_tampered_saves_and_normalizes_edge_cases() {
        use crate::entities::ActiveStation;
        use crate::ids::{ItemId, StationKind};
        use crate::rules::WorldSize;
        use crate::scoring::evaluate_blockheads_run;
        use crate::sim::Simulation;
        use crate::types::{DomainEvent, ManualInput};

        let mut quarter_rules = CustomRules::standard();
        quarter_rules.world_size = WorldSize::Quarter;
        let sim = Simulation::new(42, quarter_rules);
        let base_json = sim.to_save_json();
        let base_val: serde_json::Value =
            serde_json::from_str(&base_json).expect("parse valid save json");

        // 1a. Ranked-lock dimension mismatch: Quarter grid claiming world_size = "standard"
        let mut mismatch = base_val.clone();
        mismatch["rules"]["world_size"] = serde_json::json!("standard");
        mismatch["rules"]["custom_rules_enabled"] = serde_json::json!(false);
        assert!(matches!(
            Simulation::from_save_json(&mismatch.to_string()),
            Err(SaveError::InvalidDimensions {
                width: 192,
                height: 128
            })
        ));

        // 1b. Non-preset 64x64 grid claiming world_size = "standard"
        let mut small = base_val.clone();
        small["rules"]["world_size"] = serde_json::json!("standard");
        small["rules"]["custom_rules_enabled"] = serde_json::json!(false);
        small["width"] = serde_json::json!(64);
        small["height"] = serde_json::json!(64);
        assert!(matches!(
            Simulation::from_save_json(&small.to_string()),
            Err(SaveError::InvalidDimensions {
                width: 64,
                height: 64
            })
        ));

        // 1c. Valid Quarter save tampering custom_rules_enabled = false re-latches custom & blocks ranked
        let mut valid_quarter = base_val.clone();
        valid_quarter["rules"]["custom_rules_enabled"] = serde_json::json!(false);
        let loaded_q =
            Simulation::from_save_json(&valid_quarter.to_string()).expect("valid quarter loads");
        assert!(loaded_q.rules().is_custom());
        assert!(evaluate_blockheads_run(&loaded_q.run_input()).is_err());

        // 2a. Vertical bands & sea_level_y rejection
        let band_cases: [(&str, i64); 4] = [
            ("sky_island_floor_y", 200_000),
            ("space_altitude_y", -1),
            ("surface_base_y", 999),
            ("space_altitude_y", 40),
        ];
        for (field, bad_val) in band_cases {
            let mut v = base_val.clone();
            v[field] = serde_json::json!(bad_val);
            assert_eq!(
                Simulation::from_save_json(&v.to_string()).err(),
                Some(SaveError::OutOfBounds("world_vertical_bands")),
                "expected OutOfBounds for {field}={bad_val}"
            );
        }
        for bad_sea in [i32::MIN as i64, 0, 128 - 4, 128 - 3, 128 - 1] {
            let mut v = base_val.clone();
            v["sea_level_y"] = serde_json::json!(bad_sea);
            assert_eq!(
                Simulation::from_save_json(&v.to_string()).err(),
                Some(SaveError::OutOfBounds("sea_level_y")),
                "expected OutOfBounds(\"sea_level_y\") for sea_level_y={bad_sea}"
            );
        }

        // 2b. Keyed map & lair TilePos bounds rejection
        let mut bad_lair = base_val.clone();
        bad_lair["troll_lairs"] = serde_json::json!([{"x": 0, "y": i32::MAX}]);
        assert_eq!(
            Simulation::from_save_json(&bad_lair.to_string()).err(),
            Some(SaveError::OutOfBounds("troll_lairs"))
        );

        let mut bad_plant = base_val.clone();
        bad_plant["plants"][0]["pos"] = serde_json::json!({"x": 0, "y": -1});
        assert_eq!(
            Simulation::from_save_json(&bad_plant.to_string()).err(),
            Some(SaveError::OutOfBounds("plants"))
        );

        let mut bad_chest = base_val.clone();
        bad_chest["chests"][0]["pos"] = serde_json::json!({"x": i32::MAX, "y": 50});
        assert_eq!(
            Simulation::from_save_json(&bad_chest.to_string()).err(),
            Some(SaveError::OutOfBounds("chests"))
        );

        let mut bad_station = base_val.clone();
        bad_station["station_levels"][0]["pos"] = serde_json::json!({"x": 0, "y": 128});
        assert_eq!(
            Simulation::from_save_json(&bad_station.to_string()).err(),
            Some(SaveError::OutOfBounds("station_levels"))
        );

        // 3a. Entity & camera coordinate bounds rejection
        for (path, val) in [
            ("bh_x", serde_json::json!(3e9)),
            ("bh_y_neg", serde_json::json!(-3e9)),
            ("bh_y_hi", serde_json::json!(999.0)),
            ("c_x", serde_json::json!(3e9)),
            ("c_y", serde_json::json!(-1.0)),
            ("cam_x", serde_json::json!(1e30)),
            ("cam_y", serde_json::json!(1e30)),
        ] {
            let mut v = base_val.clone();
            match path {
                "bh_x" => v["blockheads"][0]["x"] = val,
                "bh_y_neg" | "bh_y_hi" => v["blockheads"][0]["y"] = val,
                "c_x" => v["creatures"][0]["x"] = val,
                "c_y" => v["creatures"][0]["y"] = val,
                "cam_x" => v["camera_x"] = val,
                "cam_y" => v["camera_y"] = val,
                _ => unreachable!(),
            }
            assert!(
                matches!(
                    Simulation::from_save_json(&v.to_string()),
                    Err(SaveError::OutOfBounds(_))
                ),
                "expected OutOfBounds for {path}"
            );
        }

        let mut bad_loot = base_val.clone();
        bad_loot["dropped_loot"] = serde_json::json!([{"x": 1.0, "y": 500.0, "stacks": []}]);
        assert!(matches!(
            Simulation::from_save_json(&bad_loot.to_string()),
            Err(SaveError::OutOfBounds("dropped_loot.y"))
        ));

        // 3b. In-bounds negative x wraps cleanly into [0, width)
        let mut neg_x = base_val.clone();
        neg_x["blockheads"][0]["x"] = serde_json::json!(-0.5);
        let wrapped_sim = Simulation::from_save_json(&neg_x.to_string()).expect("wrap neg x");
        let w_f = wrapped_sim.world().width() as f32;
        assert!(wrapped_sim.blockheads()[0].x >= 0.0 && wrapped_sim.blockheads()[0].x < w_f);

        // 4. Exhaustive 1e40 -> f32::INFINITY rejection on all previously unchecked fields
        let bh_float_fields = [
            "facing",
            "anim_phase",
            "swing_phase",
            "step_sound_accum",
        ];
        for field in bh_float_fields {
            let mut v = base_val.clone();
            v["blockheads"][0][field] = serde_json::json!(1e40_f64);
            assert!(
                matches!(
                    Simulation::from_save_json(&v.to_string()),
                    Err(SaveError::NonFiniteFloat(_))
                ),
                "expected NonFiniteFloat for blockheads[0].{field}"
            );
        }
        let mut v_amb = base_val.clone();
        v_amb["blockheads"][0]["stats"]["ambient_temp_c"] = serde_json::json!(1e40_f64);
        assert!(matches!(
            Simulation::from_save_json(&v_amb.to_string()),
            Err(SaveError::NonFiniteFloat("stats.ambient_temp_c"))
        ));

        let creature_float_fields = [
            "facing",
            "wander_timer",
            "attack_cooldown",
            "hurt_flash",
            "provoked_timer",
        ];
        for field in creature_float_fields {
            let mut v = base_val.clone();
            v["creatures"][0][field] = serde_json::json!(1e40_f64);
            assert!(
                matches!(
                    Simulation::from_save_json(&v.to_string()),
                    Err(SaveError::NonFiniteFloat(_))
                ),
                "expected NonFiniteFloat for creatures[0].{field}"
            );
        }

        // 5. Complete fluid/tile invariant rejection
        let total = 192 * 128;
        let mut tiles = decode_rle_b64(base_val["tiles_rle_b64"].as_str().unwrap(), total).unwrap();
        let mut fluid = decode_rle_b64(base_val["fluid_rle_b64"].as_str().unwrap(), total).unwrap();
        let mut frozen =
            decode_rle_b64(base_val["frozen_fluid_rle_b64"].as_str().unwrap(), total).unwrap();

        let stone_idx = tiles
            .iter()
            .position(|&t| TileId::from_u8(t) == TileId::Stone)
            .expect("stone tile");
        fluid[stone_idx] = 4;
        let mut bad_fluid_solid = base_val.clone();
        bad_fluid_solid["fluid_rle_b64"] = serde_json::json!(base64_encode(&rle_encode(&fluid)));
        assert_eq!(
            Simulation::from_save_json(&bad_fluid_solid.to_string()).err(),
            Some(SaveError::InvalidFluidInvariant(stone_idx))
        );
        fluid[stone_idx] = 0;

        tiles[stone_idx] = TileId::Water as u8;
        let mut bad_empty_water = base_val.clone();
        bad_empty_water["tiles_rle_b64"] = serde_json::json!(base64_encode(&rle_encode(&tiles)));
        assert_eq!(
            Simulation::from_save_json(&bad_empty_water.to_string()).err(),
            Some(SaveError::InvalidFluidInvariant(stone_idx))
        );

        tiles[stone_idx] = TileId::Torch as u8;
        frozen[stone_idx] = 4;
        let mut bad_frozen_torch = base_val.clone();
        bad_frozen_torch["tiles_rle_b64"] = serde_json::json!(base64_encode(&rle_encode(&tiles)));
        bad_frozen_torch["frozen_fluid_rle_b64"] =
            serde_json::json!(base64_encode(&rle_encode(&frozen)));
        assert_eq!(
            Simulation::from_save_json(&bad_frozen_torch.to_string()).err(),
            Some(SaveError::InvalidFluidInvariant(stone_idx))
        );

        // 6. Persisted queue/inventory caps & selected_slot sanitization
        let mut big_queue = base_val.clone();
        big_queue["blockheads"][0]["action_queue"] =
            serde_json::json!(vec![serde_json::json!({"kind": "meditate"}); MAX_ACTION_QUEUE + 1]);
        assert_eq!(
            Simulation::from_save_json(&big_queue.to_string()).err(),
            Some(SaveError::InvalidRoster)
        );

        let mut big_inv = base_val.clone();
        big_inv["blockheads"][0]["inventory"]["slots"] =
            serde_json::json!(vec![serde_json::Value::Null; MAX_INVENTORY_SLOTS + 1]);
        assert_eq!(
            Simulation::from_save_json(&big_inv.to_string()).err(),
            Some(SaveError::InvalidRoster)
        );

        let mut bad_slot = base_val.clone();
        bad_slot["blockheads"][0]["selected_slot"] = serde_json::json!(99);
        let sanitized = Simulation::from_save_json(&bad_slot.to_string()).expect("sanitize slot");
        assert_eq!(sanitized.blockheads()[0].selected_slot, None);

        // 7. time_of_day = -1e-20 normalization prevents spurious NewDay
        let mut neg_tod = base_val.clone();
        neg_tod["time_of_day"] = serde_json::json!(-1e-20_f64);
        let mut tod_sim = Simulation::from_save_json(&neg_tod.to_string()).expect("load neg tod");
        assert!(tod_sim.time_of_day() >= 0.0 && tod_sim.time_of_day() < 1.0);
        let _ = tod_sim.take_events();
        tod_sim.step(0.05, ManualInput::default());
        assert_eq!(tod_sim.counters().days_survived, 1);
        assert!(
            !tod_sim
                .take_events()
                .iter()
                .any(|e| matches!(e, DomainEvent::NewDay { .. }))
        );

        // 8. Named ActiveStation round-trip + immediate craft
        let mut station_sim = Simulation::new(42, quarter_rules);
        let portal = station_sim.world().spawn_portal_pos();
        station_sim.active_blockhead_mut().active_station = Some(ActiveStation {
            kind: StationKind::Portal,
            pos: portal,
        });
        station_sim.active_blockhead_mut().inventory.add_item(ItemId::Wood, 2);
        let saved_station = station_sim.to_save_json();
        let mut restored_station =
            Simulation::from_save_json(&saved_station).expect("restore active_station");
        assert_eq!(
            restored_station.active_blockhead().active_station,
            Some(ActiveStation {
                kind: StationKind::Portal,
                pos: portal,
            })
        );
        assert!(restored_station.craft("portal_torch").is_ok());

        // 9. Air with fluid_level = 8 ("invisible water") rejected
        let air_idx = tiles
            .iter()
            .position(|&t| TileId::from_u8(t) == TileId::Air)
            .expect("air tile");
        let mut invisible_fluid =
            decode_rle_b64(base_val["fluid_rle_b64"].as_str().unwrap(), total).unwrap();
        invisible_fluid[air_idx] = MAX_FLUID;
        let mut bad_air_fluid = base_val.clone();
        bad_air_fluid["fluid_rle_b64"] =
            serde_json::json!(base64_encode(&rle_encode(&invisible_fluid)));
        assert_eq!(
            Simulation::from_save_json(&bad_air_fluid.to_string()).err(),
            Some(SaveError::InvalidFluidInvariant(air_idx))
        );

        // 10. Finite 3.4e38 creature.facing & meditation_timer normalized/clamped safely
        let mut extreme_floats = base_val.clone();
        if let Some(arr) = extreme_floats["creatures"].as_array_mut() {
            for c in arr.iter_mut() {
                c["facing"] = serde_json::json!(3.4e38_f64);
                c["wander_timer"] = serde_json::json!(0.0);
            }
        }
        extreme_floats["blockheads"][0]["activity"] = serde_json::json!({"kind": "meditating"});
        extreme_floats["blockheads"][0]["meditation_timer"] = serde_json::json!(3.4e38_f64);
        let mut clamped_sim =
            Simulation::from_save_json(&extreme_floats.to_string()).expect("load extreme finite floats");
        assert_eq!(clamped_sim.blockheads()[0].meditation_timer, MEDITATION_CYCLE_SECS);
        for c in clamped_sim.creatures() {
            assert_eq!(c.facing.abs(), 1.0);
        }
        let _ = clamped_sim.take_events();
        let mut reward_count = 0_usize;
        for _ in 0..10 {
            clamped_sim.step(0.05, ManualInput::default());
            for ev in clamped_sim.take_events() {
                if matches!(ev, DomainEvent::MeditationReward { .. }) {
                    reward_count += 1;
                }
            }
        }
        assert!(
            reward_count <= 1,
            "clamped meditation_timer must not grant repeated per-tick rewards: got {reward_count}"
        );
        let resaved = clamped_sim.to_save_json();
        Simulation::from_save_json(&resaved)
            .expect("re-save after stepping normalized creatures must reload cleanly");
    }

    #[test]
    fn m3_save_archive_v2_round_trip_tamper_hardening_and_zero_hangul_snapshots() {
        use crate::crafting::{CoinExchangeMode, TradePortalMarket};
        use crate::entities::ActiveStation;
        use crate::ids::ItemId;
        use crate::power::Vehicle;
        use crate::rules::WorldSize;
        use crate::sim::Simulation;
        use crate::types::ManualInput;

        let mut rules = CustomRules::standard();
        rules.world_size = WorldSize::Quarter;
        let mut sim = Simulation::new(909, rules);
        let sp = sim.world().spawn_portal_pos();

        // Populate rich M3 state: upgraded station + queued job, chest with durable item, Trade Portal drift,
        // SteamGenerator + Flywheel, concealed elevator shaft, TrainStation, coupled Train, and Jetpack.
        sim.world_mut().set_station_level(sp, StationKind::Portal, 4);
        let cb_pos = TilePos::new(sp.x + 2, sp.y);
        sim.world_mut().edit_tile(cb_pos.x, cb_pos.y, TileId::CraftBench);
        sim.active_blockhead_mut().x = cb_pos.x as f32 + 0.5;
        sim.active_blockhead_mut().y = (cb_pos.y + 1) as f32;
        sim.active_blockhead_mut().inventory.add_item(ItemId::Stick, 10);
        sim.select_active_station(cb_pos).expect("open craft bench");
        sim.craft("cb_basket").expect("queue timed basket");

        let chest_pos = TilePos::new(sp.x + 3, sp.y);
        sim.world_mut().edit_tile(chest_pos.x, chest_pos.y, TileId::GoldChest);
        sim.active_blockhead_mut().inventory.add_stack(ItemStack {
            item: ItemId::DiamondPickaxe,
            qty: 1,
            durability: Some(123),
        });
        let pick_slot = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::DiamondPickaxe)
            .expect("pick slot");
        sim.select_active_station(chest_pos).expect("open chest");
        sim.chest_transfer(pick_slot, true, 1).expect("store pick");

        let tp_pos = TilePos::new(sp.x - 2, sp.y);
        sim.world_mut().edit_tile(tp_pos.x, tp_pos.y, TileId::TradePortal);
        sim.active_blockhead_mut().x = tp_pos.x as f32 + 0.5;
        sim.active_blockhead_mut().inventory.add_item(ItemId::GoldCoin, 10);
        sim.select_active_station(tp_pos).expect("open trade portal");
        let _ = sim.trade_buy(ItemId::Coal, 4).expect("buy coal");
        let _ = sim.exchange_coins(CoinExchangeMode::DepositInventoryCoins, 0);

        let gen_pos = TilePos::new(sp.x - 4, sp.y);
        let fw_pos = TilePos::new(sp.x - 5, sp.y);
        sim.world_mut().edit_tile(gen_pos.x, gen_pos.y, TileId::SteamGenerator);
        sim.world_mut().edit_tile(fw_pos.x, fw_pos.y, TileId::Flywheel);
        sim.active_blockhead_mut().x = gen_pos.x as f32 + 0.5;
        sim.active_blockhead_mut().inventory.add_item(ItemId::Coal, 5);
        sim.load_steam_generator(gen_pos, ItemId::Coal, 3)
            .expect("load steam gen");
        sim.step(0.05, ManualInput::default());

        let st_pos = TilePos::new(sp.x + 5, sp.y);
        sim.world_mut().edit_tile(st_pos.x, st_pos.y, TileId::TrainStation);
        sim.rename_train_station(st_pos, "Central Station".to_owned())
            .expect("rename station");

        sim.active_blockhead_mut().equipment.torso = Some(ItemStack::new(ItemId::Jetpack, 1));
        sim.active_blockhead_mut().jetpack_fuel = 7.5;

        // Verify pure-English snapshots (zero Hangul)
        let has_hangul = |s: &str| s.chars().any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c));
        let hud_json = serde_json::to_string(&sim.hud_snapshot()).expect("hud json");
        assert!(!has_hangul(&hud_json));

        // Round-trip save/load preserves all M3 state!
        let saved = sim.to_save_json();
        let restored = Simulation::from_save_json(&saved).expect("restore M3 save");
        assert_eq!(restored.world().station_level_at(sp), 4);
        assert!(restored.world().stations.get(&cb_pos).is_some_and(|s| s.active_job.is_some()));
        assert!(
            restored
                .world()
                .chests
                .get(&chest_pos)
                .is_some_and(|c| c.iter().any(|s| s.durability == Some(123)))
        );
        assert_eq!(
            restored.transport().train_stations.get(&st_pos).map(|m| m.name.as_str()),
            Some("Central Station")
        );
        assert!((restored.active_blockhead().jetpack_fuel - 7.5).abs() < 1e-4);
        assert!(restored.trade_economy().portal_market(tp_pos).is_some());
        assert!(restored.power_grid().steam_generators.contains_key(&gen_pos));

        // Tamper hardening checks:
        let base_val: serde_json::Value = serde_json::from_str(&saved).expect("parse save");

        // 1. jetpack_fuel > 10.0 clamped to MAX_JETPACK_FUEL (10.0)
        let mut high_fuel = base_val.clone();
        high_fuel["blockheads"][0]["jetpack_fuel"] = serde_json::json!(99.0);
        let loaded_fuel = Simulation::from_save_json(&high_fuel.to_string()).expect("clamp fuel");
        assert_eq!(loaded_fuel.blockheads()[0].jetpack_fuel, MAX_JETPACK_FUEL);

        // 2. Invalid wire_flags high bits rejected
        let total = 192 * 128;
        let mut bad_wf = decode_rle_b64(base_val["wire_flags_rle_b64"].as_str().unwrap(), total)
            .expect("decode wire flags");
        bad_wf[0] = 0b1000_0000;
        let mut bad_wf_val = base_val.clone();
        bad_wf_val["wire_flags_rle_b64"] = serde_json::json!(base64_encode(&rle_encode(&bad_wf)));
        assert_eq!(
            Simulation::from_save_json(&bad_wf_val.to_string()).err(),
            Some(SaveError::OutOfBounds("wire_flags"))
        );

        // 3. Duplicate occupant across two vehicles rejected with InvalidRoster
        let mut v1 = Vehicle::new(crate::ids::VehicleId(1), VehicleKind::WoodenBoat, 10.0, 20.0);
        v1.occupants.push(BlockheadId(0));
        let mut v2 = Vehicle::new(crate::ids::VehicleId(2), VehicleKind::Handcar, 12.0, 20.0);
        v2.occupants.push(BlockheadId(0));
        let mut dup_occ = base_val.clone();
        dup_occ["vehicles"] = serde_json::json!([v1, v2]);
        assert_eq!(
            Simulation::from_save_json(&dup_occ.to_string()).err(),
            Some(SaveError::InvalidRoster)
        );

        // 4. Excessive vehicle count (> MAX_VEHICLES) rejected
        let many_vehicles = vec![
            Vehicle::new(crate::ids::VehicleId(1), VehicleKind::WoodenBoat, 10.0, 20.0);
            MAX_VEHICLES + 1
        ];
        let mut too_many_v = base_val.clone();
        too_many_v["vehicles"] = serde_json::json!(many_vehicles);
        assert_eq!(
            Simulation::from_save_json(&too_many_v.to_string()).err(),
            Some(SaveError::OutOfBounds("vehicles"))
        );

        // 5. NaN/Inf trade multiplier rejected
        let mut bad_trade = base_val.clone();
        let mut m = TradePortalMarket::default();
        m.price_multipliers.insert(ItemId::Coal, 1.0);
        bad_trade["trade_portals"] = serde_json::json!([{
            "pos": { "x": tp_pos.x, "y": tp_pos.y },
            "market": { "price_multipliers": { "coal": 1e40_f64 } }
        }]);
        assert_eq!(
            Simulation::from_save_json(&bad_trade.to_string()).err(),
            Some(SaveError::NonFiniteFloat("trade.price_multiplier"))
        );

        // 6. Custom Rules save with PortalChest tile converts it to GoldChest preserving shared contents!
        let mut pc_sim = Simulation::new(910, CustomRules::standard());
        let p0 = pc_sim.world().spawn_portal_pos();
        let pc_pos = TilePos::new(p0.x + 2, p0.y);
        pc_sim.world_mut().edit_tile(pc_pos.x, pc_pos.y, TileId::PortalChest);
        pc_sim.world_mut().portal_chest.add_stack(ItemStack::new(ItemId::Ruby, 3));
        let mut pc_json: serde_json::Value =
            serde_json::from_str(&pc_sim.to_save_json()).expect("parse pc save");
        pc_json["rules"]["free_trade"] = serde_json::json!(true);
        let converted = Simulation::from_save_json(&pc_json.to_string()).expect("load converted");
        assert!(converted.rules().is_custom());
        assert_eq!(converted.world().tile_at(pc_pos.x, pc_pos.y), TileId::GoldChest);
        assert!(
            converted
                .world()
                .chests
                .get(&pc_pos)
                .is_some_and(|c| c.iter().any(|s| s.item == ItemId::Ruby && s.qty == 3))
        );
        let _ = ActiveStation {
            kind: StationKind::Portal,
            pos: p0,
        };
    }

    #[test]
    fn d10_d11_save_archive_v2_tamper_spoofing_caps_espresso_and_portal_chest_closure() {
        use crate::ids::{ItemId, VehicleId};
        use crate::power::Vehicle;
        use crate::rules::WorldSize;
        use crate::sim::Simulation;

        let mut rules = CustomRules::standard();
        rules.world_size = WorldSize::Quarter;
        let mut sim = Simulation::new(911, rules);
        let sp = sim.world().spawn_portal_pos();

        // 1. Espresso 120s speed buff preservation across save/load
        sim.active_blockhead_mut().coffee_buff_timer = 120.0;
        let saved = sim.to_save_json();
        let loaded = Simulation::from_save_json(&saved).expect("load espresso save");
        assert!(
            (loaded.active_blockhead().coffee_buff_timer - 120.0).abs() < 1e-4,
            "Espresso 120s buff must survive save/load without truncation"
        );
        let base_val: serde_json::Value = serde_json::from_str(&saved).expect("parse save");

        // 2. Spoofed equipment slot rejected
        let mut bad_equip = base_val.clone();
        bad_equip["blockheads"][0]["equipment"]["head"] =
            serde_json::json!({ "item": "carbon_fiber_chestplate", "qty": 1, "durability": 100 });
        assert_eq!(
            Simulation::from_save_json(&bad_equip.to_string()).err(),
            Some(SaveError::OutOfBounds("equipment"))
        );

        let mut non_armor_equip = base_val.clone();
        non_armor_equip["blockheads"][0]["equipment"]["torso"] =
            serde_json::json!({ "item": "stone", "qty": 1, "durability": null });
        assert_eq!(
            Simulation::from_save_json(&non_armor_equip.to_string()).err(),
            Some(SaveError::OutOfBounds("equipment"))
        );

        // 3. Spoofed WoodChest claiming kind: "gold" with 24 slots rejected
        let mut chest_sim = Simulation::new(912, rules);
        let csp = chest_sim.world().spawn_portal_pos();
        let wc_pos = TilePos::new(csp.x + 2, csp.y);
        chest_sim.world_mut().edit_tile(wc_pos.x, wc_pos.y, TileId::WoodChest);
        chest_sim
            .world_mut()
            .chests
            .insert(wc_pos, ChestState::new(ChestKind::Wooden));
        let mut spoof_chest: serde_json::Value =
            serde_json::from_str(&chest_sim.to_save_json()).expect("parse chest save");
        if let Some(arr) = spoof_chest["chests"].as_array_mut() {
            for entry in arr.iter_mut() {
                if entry["pos"]["x"] == serde_json::json!(wc_pos.x)
                    && entry["pos"]["y"] == serde_json::json!(wc_pos.y)
                {
                    entry["kind"] = serde_json::json!("gold");
                    entry["slots"] = serde_json::json!(vec![serde_json::Value::Null; 24]);
                }
            }
        }
        assert_eq!(
            Simulation::from_save_json(&spoof_chest.to_string()).err(),
            Some(SaveError::OutOfBounds("chests"))
        );

        // 4. Cross-station recipe_id & Air-tile StationState & Custom Rules disabled active_job rejected
        let mut bad_station_tile = base_val.clone();
        bad_station_tile["stations"] = serde_json::json!([{
            "pos": { "x": sp.x, "y": sp.y - 3 },
            "state": {
                "kind": "oil_refinery",
                "level": 1,
                "fuel_units": 0.0,
                "active_job": null,
                "queue": [],
                "completed_outputs": [],
                "sluice_counter": 0
            }
        }]);
        assert_eq!(
            Simulation::from_save_json(&bad_station_tile.to_string()).err(),
            Some(SaveError::OutOfBounds("stations"))
        );

        let mut cross_recipe = base_val.clone();
        cross_recipe["stations"] = serde_json::json!([{
            "pos": { "x": sp.x, "y": sp.y },
            "state": {
                "kind": "portal",
                "level": 1,
                "fuel_units": 0.0,
                "active_job": {
                    "recipe_id": "cb_jetpack",
                    "owner": 0,
                    "total_secs": 5.0,
                    "remaining_secs": 0.1
                },
                "queue": [],
                "completed_outputs": [],
                "sluice_counter": 0
            }
        }]);
        assert_eq!(
            Simulation::from_save_json(&cross_recipe.to_string()).err(),
            Some(SaveError::OutOfBounds("stations"))
        );

        let mut custom_pc_job = base_val.clone();
        custom_pc_job["rules"]["free_trade"] = serde_json::json!(true);
        custom_pc_job["stations"] = serde_json::json!([{
            "pos": { "x": sp.x, "y": sp.y },
            "state": {
                "kind": "portal",
                "level": 4,
                "fuel_units": 0.0,
                "active_job": {
                    "recipe_id": "portal_portal_chest",
                    "owner": 0,
                    "total_secs": 3.0,
                    "remaining_secs": 0.1
                },
                "queue": [],
                "completed_outputs": [],
                "sluice_counter": 0
            }
        }]);
        assert_eq!(
            Simulation::from_save_json(&custom_pc_job.to_string()).err(),
            Some(SaveError::OutOfBounds("stations"))
        );

        // 5. VehicleId(0), duplicate VehicleId, and Dying vehicle occupant rejected; living occupant activity synced
        let mut zero_vid = base_val.clone();
        zero_vid["vehicles"] = serde_json::json!([Vehicle::new(VehicleId(0), VehicleKind::WoodenBoat, 10.0, 20.0)]);
        assert_eq!(
            Simulation::from_save_json(&zero_vid.to_string()).err(),
            Some(SaveError::OutOfBounds("vehicles"))
        );

        let mut dup_vid = base_val.clone();
        dup_vid["vehicles"] = serde_json::json!([
            Vehicle::new(VehicleId(77), VehicleKind::WoodenBoat, 10.0, 20.0),
            Vehicle::new(VehicleId(77), VehicleKind::Handcar, 12.0, 20.0)
        ]);
        assert_eq!(
            Simulation::from_save_json(&dup_vid.to_string()).err(),
            Some(SaveError::OutOfBounds("vehicles"))
        );

        let mut dead_occ = base_val.clone();
        let mut boat_v = Vehicle::new(VehicleId(5), VehicleKind::WoodenBoat, 10.0, 20.0);
        boat_v.occupants.push(BlockheadId(0));
        dead_occ["vehicles"] = serde_json::json!([boat_v]);
        dead_occ["blockheads"][0]["activity"] = serde_json::json!({"kind": "dying"});
        assert_eq!(
            Simulation::from_save_json(&dead_occ.to_string()).err(),
            Some(SaveError::InvalidRoster)
        );

        let mut live_occ = base_val.clone();
        let mut boat_v2 = Vehicle::new(VehicleId(5), VehicleKind::WoodenBoat, 10.0, 20.0);
        boat_v2.occupants.push(BlockheadId(0));
        live_occ["vehicles"] = serde_json::json!([boat_v2]);
        live_occ["blockheads"][0]["activity"] = serde_json::json!({"kind": "idle"});
        let synced = Simulation::from_save_json(&live_occ.to_string()).expect("sync living occupant");
        assert_eq!(synced.blockheads()[0].activity, ActivityState::Boating);

        // 6. Collection caps for dropped_loot, dropped_loot.stacks, and plants
        let mut many_loot = base_val.clone();
        many_loot["dropped_loot"] =
            serde_json::json!(vec![serde_json::json!({"x": 1.0, "y": 50.0, "stacks": []}); MAX_DROPPED_LOOT + 1]);
        assert_eq!(
            Simulation::from_save_json(&many_loot.to_string()).err(),
            Some(SaveError::OutOfBounds("dropped_loot"))
        );

        let mut huge_stacks = base_val.clone();
        huge_stacks["dropped_loot"] = serde_json::json!([{
            "x": 1.0,
            "y": 50.0,
            "stacks": vec![serde_json::json!({"item": "dirt", "qty": 1, "durability": null}); MAX_DROPPED_LOOT_STACKS + 1]
        }]);
        assert_eq!(
            Simulation::from_save_json(&huge_stacks.to_string()).err(),
            Some(SaveError::OutOfBounds("dropped_loot.stacks"))
        );

        let mut many_plants = base_val.clone();
        let sample_plant = base_val["plants"]
            .as_array()
            .and_then(|arr| arr.first())
            .cloned()
            .expect("generated world has at least one plant");
        many_plants["plants"] = serde_json::json!(vec![sample_plant; MAX_PERSISTED_PLANTS + 1]);
        assert_eq!(
            Simulation::from_save_json(&many_plants.to_string()).err(),
            Some(SaveError::OutOfBounds("plants"))
        );

        // 7. Custom Rules save load upgrades existing PortalChest entry to Gold (24 slots) and converts station outputs & train cargo
        let mut pc_sim = Simulation::new(913, CustomRules::standard());
        let psp = pc_sim.world().spawn_portal_pos();
        let pc_pos = TilePos::new(psp.x + 2, psp.y);
        pc_sim.world_mut().edit_tile(pc_pos.x, pc_pos.y, TileId::PortalChest);
        pc_sim
            .world_mut()
            .chests
            .insert(pc_pos, ChestState::new(ChestKind::Portal));
        pc_sim
            .world_mut()
            .ensure_station(psp, StationKind::Portal)
            .completed_outputs
            .push(ItemStack::new(ItemId::PortalChest, 2));
        let mut loco = Vehicle::new(VehicleId(9), VehicleKind::SteamLocomotive, 10.0, 20.0);
        if let VehicleSpec::SteamLocomotive {
            freight_cars,
            cargo,
            ..
        } = &mut loco.spec
        {
            *freight_cars = 1;
            cargo.resize(FREIGHT_SLOTS_PER_CAR, None);
            cargo[0] = Some(ItemStack::new(ItemId::PortalChest, 1));
        }
        let mut pc_json: serde_json::Value =
            serde_json::from_str(&pc_sim.to_save_json()).expect("parse pc full save");
        pc_json["vehicles"] = serde_json::json!([loco]);
        pc_json["rules"]["free_trade"] = serde_json::json!(true);
        let converted =
            Simulation::from_save_json(&pc_json.to_string()).expect("load converted custom save");
        let upgraded_chest = converted
            .world()
            .chests
            .get(&pc_pos)
            .expect("upgraded gold chest");
        assert_eq!(upgraded_chest.kind, ChestKind::Gold);
        assert_eq!(upgraded_chest.slots.len(), GOLD_CHEST_SLOTS);
        assert!(
            converted
                .world()
                .stations
                .get(&psp)
                .is_some_and(|st| st
                    .completed_outputs
                    .iter()
                    .all(|s| s.item == ItemId::GoldChest))
        );
        let loco_after = &converted.transport().vehicles[0];
        if let VehicleSpec::SteamLocomotive { cargo, .. } = &loco_after.spec {
            assert_eq!(cargo[0].map(|s| s.item), Some(ItemId::GoldChest));
        } else {
            panic!("expected SteamLocomotive");
        }
    }
}
