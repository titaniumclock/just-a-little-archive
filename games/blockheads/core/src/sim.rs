use std::f32::consts::TAU;

use serde::{Deserialize, Serialize};

use crate::crafting::stations::MAX_STATION_FUEL_UNITS;
use crate::crafting::trade::find_catalog_entry;
use crate::crafting::{
    ActiveCraftJob, ChestKind, ChestSnapshot, ChestState, CoinBreakdown, CoinExchangeMode,
    CraftError, CraftOutcome, CraftStatus, GOLD_CHEST_SLOTS, IngredientView, MAX_STATION_QUEUE,
    QueuedStationCraft, Recipe, RecipeView, StationSnapshot, StorageError, TradeEconomy,
    TradeError, TradeSnapshot, UpgradeView, compute_bench_tier, find_recipe, flint_bonus_drop,
    gold_tool_bonus_drop, recipes_for_station, sluice_roll_gravel, station_spec,
    station_upgrade_cost,
};
use crate::entities::creature::settle_creature_on_floating_stair_if_unsupported;
use crate::entities::pathfind::fits_elevator_step;
use crate::entities::{
    ActiveStation, ActivityState, BLOCKHEAD_HALF_W, BLOCKHEAD_HEIGHT, Blockhead, Creature,
    CreatureStepContext, EquipError, MAX_ACTION_QUEUE, MAX_BLOCKHEADS, MAX_INVENTORY_SLOTS,
    MEDITATION_CYCLE_SECS, MoveCapabilities, PathStep, PhysiologyContext, QueuedAction,
    ToolWearResult, TraversalMode, WARP_COSTS, WarpError, deterministic_meditation_reward,
    find_path, is_standable_for, spawn_initial_creatures, step_creature_respawns, step_creatures,
    within_reach,
};
use crate::ids::{
    BlockheadId, CreatureId, CreatureKind, ItemId, StationKind, TileId, TilePos, VehicleId,
};
use crate::power::{
    ActivePowerLoads, CircuitSummary, ELEVATOR_SPEED, FREIGHT_SLOTS_PER_CAR,
    JETPACK_HOVER_BURN_PER_SEC, JETPACK_SPEED, JETPACK_THRUST_BURN_PER_SEC, JETPACK_WEAR_PER_FUEL,
    MAX_FREIGHT_CARS, MAX_JETPACK_FUEL, MAX_PASSENGER_CARS, MAX_VEHICLES, PowerError, PowerGrid,
    TrainStationMeta, TransportError, TransportSystem, Vehicle, VehicleAction, VehicleKind,
    VehicleSpec, find_boat_water_surface_y, locomotive_fuel_energy, sync_rail_orientations_around,
    vehicle_rail_tile,
};
use crate::rules::CustomRules;
use crate::save::{
    ArchivePayload, SaveError, deserialize_archive, normalize_time_of_day,
    push_dropped_loot_bounded, serialize_archive,
};
use crate::scoring::{BlockheadsRunInput, MAX_BENCH_TIER, evaluate_blockheads_run};
use crate::types::{
    BlockheadHudView, DAY_DURATION_SECS, DomainEvent, EquipSlot, EquipmentSlotView,
    HudSnapshot, InventorySlotView, ItemStack, MAX_STACK_SIZE, ManualInput, MeditationDrop,
    Particle, RunCounters, SoundCue, SteamGeneratorHudView, TapMode, ToolKind,
};
use crate::world::World;

const GRAVITY: f32 = 24.0;
pub const TERMINAL_VY: f32 = 15.0;
const EPS: f32 = 0.002;
const STAIR_BASE_SETTLE_MAX_OFFSET: f32 = 0.65;
const RESPAWN_INTERVAL_SECS: f32 = 30.0;
const STARTER_TIME_CRYSTALS: u32 = 50;
const VEHICLE_BOARD_REACH_TILES: f32 = 2.2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VehicleBoardability {
    Boardable,
    Full,
    DerailedRail,
    BeachedBoat,
}

fn split_item_qty_into_stacks(item: ItemId, mut qty: u32) -> Vec<ItemStack> {
    let mut stacks = Vec::new();
    let max_stack = if item.max_durability().is_some() || item.max_stack() == 1 {
        1_u32
    } else {
        item.max_stack().clamp(1, MAX_STACK_SIZE) as u32
    };
    while qty > 0 {
        let take = qty.min(max_stack);
        stacks.push(ItemStack::new(item, take as u16));
        qty -= take;
    }
    stacks
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DroppedLoot {
    pub x: f32,
    pub y: f32,
    pub stacks: Vec<ItemStack>,
}

pub struct Simulation {
    world: World,
    rules: CustomRules,
    blockheads: Vec<Blockhead>,
    active_blockhead: usize,
    creatures: Vec<Creature>,
    dropped_loot: Vec<DroppedLoot>,
    particles: Vec<Particle>,
    trade_economy: TradeEconomy,
    power_grid: PowerGrid,
    transport: TransportSystem,
    time_crystals: u32,
    time_of_day: f32,
    counters: RunCounters,
    next_creature_id: u32,
    respawn_timer: f32,
    respawn_epoch: u32,
    tick_accum: f32,
    fluid_accum: f32,
    sound_queue: Vec<SoundCue>,
    event_queue: Vec<DomainEvent>,
    recent_events: Vec<DomainEvent>,
    pub camera_x: f32,
    pub camera_y: f32,
    pub zoom: f32,
    camera_follow_active: bool,
}

impl Simulation {
    pub fn new(seed: u32, mut rules: CustomRules) -> Self {
        rules.enforce_latch();
        let world = World::generate(seed, &rules);
        let portal = world.spawn_portal_pos();
        let starter = Blockhead::spawn_starter(
            BlockheadId(0),
            "Blockhead 1".to_owned(),
            seed.wrapping_mul(1_664_525).wrapping_add(1),
            portal.x as f32 + 1.5,
            (portal.y + 1) as f32,
        );
        let mut next_creature_id = 1_u32;
        let creatures = spawn_initial_creatures(&world, &rules, &mut next_creature_id);

        let mut sim = Self {
            camera_x: starter.x,
            camera_y: starter.y - 1.5,
            zoom: 1.0,
            camera_follow_active: true,
            world,
            rules,
            blockheads: vec![starter],
            active_blockhead: 0,
            creatures,
            dropped_loot: Vec::new(),
            particles: Vec::new(),
            trade_economy: TradeEconomy::default(),
            power_grid: PowerGrid::default(),
            transport: TransportSystem::default(),
            time_crystals: STARTER_TIME_CRYSTALS,
            time_of_day: 0.30,
            counters: RunCounters::default(),
            next_creature_id,
            respawn_timer: 0.0,
            respawn_epoch: 0,
            tick_accum: 0.0,
            fluid_accum: 0.0,
            sound_queue: Vec::new(),
            event_queue: Vec::new(),
            recent_events: Vec::new(),
        };
        if sim.rules.is_custom() {
            sim.convert_portal_chests_to_gold_chests();
        }
        sim.push_event(DomainEvent::WorldStarted { seed });
        sim
    }

    pub fn from_save_json(raw: &str) -> Result<Self, SaveError> {
        let loaded = deserialize_archive(raw)?;
        let mut sim = Self {
            world: loaded.world,
            rules: loaded.rules,
            blockheads: loaded.blockheads,
            active_blockhead: loaded.active_blockhead,
            creatures: loaded.creatures,
            dropped_loot: loaded.dropped_loot,
            particles: Vec::new(),
            trade_economy: loaded.trade_economy,
            power_grid: loaded.power_grid,
            transport: loaded.transport,
            time_crystals: loaded.time_crystals,
            time_of_day: loaded.time_of_day,
            counters: loaded.counters,
            next_creature_id: loaded.next_creature_id,
            respawn_timer: loaded.respawn_timer,
            respawn_epoch: loaded.respawn_epoch,
            tick_accum: 0.0,
            fluid_accum: 0.0,
            sound_queue: Vec::new(),
            event_queue: Vec::new(),
            recent_events: Vec::new(),
            camera_x: loaded.camera_x,
            camera_y: loaded.camera_y,
            zoom: loaded.zoom,
            camera_follow_active: true,
        };
        for bh in &mut sim.blockheads {
            if sim.transport.vehicle_for_blockhead(bh.id).is_none()
                && !matches!(
                    bh.activity,
                    ActivityState::Flying
                        | ActivityState::RidingElevator
                        | ActivityState::Boating
                        | ActivityState::RidingTrain
                        | ActivityState::Regenerating
                )
            {
                let _ = settle_on_floating_stair_if_unsupported(&sim.world, bh);
            }
        }
        for c in &mut sim.creatures {
            if c.hp > 0.0 && !c.perched && c.kind == CreatureKind::CaveTroll {
                let _ = settle_creature_on_floating_stair_if_unsupported(
                    &sim.world,
                    c,
                    MoveCapabilities::cave_troll(),
                );
            }
        }
        sim.push_event(DomainEvent::WorldLoaded);
        Ok(sim)
    }

    pub fn to_save_json(&self) -> String {
        serialize_archive(&ArchivePayload {
            world: &self.world,
            rules: &self.rules,
            blockheads: &self.blockheads,
            active_blockhead: self.active_blockhead,
            creatures: &self.creatures,
            dropped_loot: &self.dropped_loot,
            trade_economy: &self.trade_economy,
            power_grid: &self.power_grid,
            transport: &self.transport,
            time_crystals: self.time_crystals,
            time_of_day: self.time_of_day,
            counters: self.counters,
            next_creature_id: self.next_creature_id,
            respawn_timer: self.respawn_timer,
            respawn_epoch: self.respawn_epoch,
            camera_x: self.camera_x,
            camera_y: self.camera_y,
            zoom: self.zoom,
        })
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    pub fn rules(&self) -> &CustomRules {
        &self.rules
    }

    pub fn apply_custom_rules(&mut self, mut rules: CustomRules) {
        let was_custom = self.rules.is_custom();
        rules.world_size = self.rules.world_size;
        rules.enforce_latch();
        if was_custom {
            rules.enable_custom_rules();
        }
        self.rules = rules;
        if self.rules.is_custom() {
            self.convert_portal_chests_to_gold_chests();
        }
    }

    pub fn trade_economy(&self) -> &TradeEconomy {
        &self.trade_economy
    }

    pub fn power_grid(&self) -> &PowerGrid {
        &self.power_grid
    }

    pub fn transport(&self) -> &TransportSystem {
        &self.transport
    }

    pub fn blockheads(&self) -> &[Blockhead] {
        &self.blockheads
    }

    pub fn blockheads_mut(&mut self) -> &mut [Blockhead] {
        &mut self.blockheads
    }

    pub fn active_blockhead_index(&self) -> usize {
        self.active_blockhead
    }

    pub fn active_blockhead(&self) -> &Blockhead {
        &self.blockheads[self.active_blockhead]
    }

    pub fn active_blockhead_mut(&mut self) -> &mut Blockhead {
        &mut self.blockheads[self.active_blockhead]
    }

    pub fn creatures(&self) -> &[Creature] {
        &self.creatures
    }

    pub fn creatures_mut(&mut self) -> &mut Vec<Creature> {
        &mut self.creatures
    }

    pub fn dropped_loot(&self) -> &[DroppedLoot] {
        &self.dropped_loot
    }

    fn push_dropped_loot_stacks(&mut self, x: f32, y: f32, stacks: Vec<ItemStack>) {
        push_dropped_loot_bounded(
            &mut self.dropped_loot,
            x,
            y,
            self.world.width() as f32,
            self.world.height() as f32,
            stacks,
        );
    }

    fn push_dropped_item_qty(&mut self, x: f32, y: f32, item: ItemId, qty: u32) {
        if qty == 0 {
            return;
        }
        let stacks = split_item_qty_into_stacks(item, qty);
        self.push_dropped_loot_stacks(x, y, stacks);
    }

    pub fn particles(&self) -> &[Particle] {
        &self.particles
    }

    pub fn time_crystals(&self) -> u32 {
        self.time_crystals
    }

    pub fn add_time_crystals(&mut self, amount: u32) {
        self.time_crystals = self.time_crystals.saturating_add(amount);
    }

    pub fn time_of_day(&self) -> f32 {
        self.time_of_day
    }

    pub fn set_time_of_day(&mut self, tod: f32) {
        self.time_of_day = normalize_time_of_day(tod);
    }

    pub fn tick_accum(&self) -> f32 {
        self.tick_accum
    }

    pub fn counters(&self) -> RunCounters {
        self.counters
    }

    pub fn day_brightness(&self) -> f32 {
        let angle = (self.time_of_day - 0.25) * TAU;
        ((angle.sin() + 0.25) / 1.25).clamp(0.0, 1.0)
    }

    pub fn time_scale(&self) -> f32 {
        compute_world_time_scale(&self.blockheads, &self.rules)
    }

    pub fn select_blockhead(&mut self, index: usize) -> bool {
        if index >= self.blockheads.len() {
            return false;
        }
        self.active_blockhead = index;
        self.snap_camera_to_active();
        true
    }

    pub fn warp_blockhead(&mut self, name: String, style_seed: u32) -> Result<usize, WarpError> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(WarpError::InvalidName);
        }
        let count = self.blockheads.len();
        if count >= MAX_BLOCKHEADS {
            return Err(WarpError::RosterFull);
        }

        let cost = WARP_COSTS[count - 1];
        if self.time_crystals < cost.time_crystals {
            return Err(WarpError::InsufficientTimeCrystals {
                required: cost.time_crystals,
                have: self.time_crystals,
            });
        }

        let total_fruit: u32 = self
            .blockheads
            .iter()
            .map(|bh| bh.inventory.count_fruit())
            .sum();
        if total_fruit < cost.fruit {
            return Err(WarpError::InsufficientFruit {
                required: cost.fruit,
                have: total_fruit,
            });
        }

        self.time_crystals -= cost.time_crystals;
        let mut fruit_needed = cost.fruit;
        let active_idx = self.active_blockhead;
        let mut order: Vec<usize> = Vec::with_capacity(count);
        order.push(active_idx);
        for idx in 0..count {
            if idx != active_idx {
                order.push(idx);
            }
        }
        for idx in order {
            if fruit_needed == 0 {
                break;
            }
            let avail = self.blockheads[idx].inventory.count_fruit();
            let take = avail.min(fruit_needed);
            if take > 0 && self.blockheads[idx].inventory.consume_fruit(take) {
                self.blockheads[idx].sanitize_selected_slot();
                fruit_needed -= take;
            }
        }

        let portal = self.world.spawn_portal_pos();
        let new_id = (0..MAX_BLOCKHEADS as u8)
            .map(BlockheadId)
            .find(|candidate| !self.blockheads.iter().any(|b| b.id == *candidate))
            .ok_or(WarpError::RosterFull)?;
        let preferred = (count as f32) * 0.35;
        let (spawn_x, spawn_y) = resolve_portal_arrival_pos(&self.world, portal, preferred);
        let mut bh =
            Blockhead::spawn_starter(new_id, trimmed.to_owned(), style_seed, spawn_x, spawn_y);
        if aabb_hits_solid(&self.world, bh.x, bh.y) {
            eject_from_solid_slab(&self.world, &mut bh);
        }

        self.world.reveal_circle(portal.x, portal.y, 11);
        self.blockheads.push(bh);
        self.sound_queue.push(SoundCue::Warp);
        self.push_event(DomainEvent::BlockheadWarped {
            blockhead_id: new_id,
            name: trimmed.to_owned(),
        });
        Ok(count)
    }

    pub fn pan_camera(&mut self, dx_tiles: f32, dy_tiles: f32) {
        if !dx_tiles.is_finite() || !dy_tiles.is_finite() {
            return;
        }
        let next_x = self.camera_x + dx_tiles;
        let next_y = self.camera_y + dy_tiles;
        if !next_x.is_finite() || !next_y.is_finite() {
            return;
        }
        self.camera_x = self.world.wrap_x_f32(next_x);
        self.camera_y = next_y.clamp(0.0, self.world.height() as f32);
        self.camera_follow_active = false;
    }

    pub fn snap_camera_to_active(&mut self) {
        let active = &self.blockheads[self.active_blockhead];
        self.camera_x = active.x;
        self.camera_y = active.y - 1.5;
        self.camera_follow_active = true;
    }

    pub fn jump_camera_to_tile(&mut self, tx: i32, ty: i32) {
        self.camera_x = self.world.wrap_x(tx) as f32 + 0.5;
        self.camera_y = ty.clamp(0, self.world.height() as i32 - 1) as f32;
        self.camera_follow_active = false;
    }

    pub fn clear_queue_active(&mut self) {
        let bh = &mut self.blockheads[self.active_blockhead];
        settle_on_stairs_if_stopping(&self.world, bh);
        bh.clear_queue();
        if bh.activity.is_sleeping() || bh.activity == ActivityState::Meditating {
            bh.activity = ActivityState::Idle;
        }
    }

    pub fn close_station_active(&mut self) {
        self.blockheads[self.active_blockhead].active_station = None;
    }

    pub fn select_item_by_str(&mut self, item_id: &str) {
        let Some(item) = ItemId::from_id_str(item_id) else {
            return;
        };
        let Some(slot_idx) = self.blockheads[self.active_blockhead]
            .inventory
            .find_item_slot(item)
        else {
            return;
        };
        self.select_slot(slot_idx);
    }

    pub fn select_slot(&mut self, slot_index: usize) {
        let idx = self.active_blockhead;
        let Some(stack) = self.blockheads[idx].inventory.slot(slot_index) else {
            return;
        };

        if stack.item.food_effect().is_some() {
            if let Some(outcome) = self.blockheads[idx].eat_from_slot(slot_index) {
                let bh_id = self.blockheads[idx].id;
                self.sound_queue.push(SoundCue::Eat);
                self.push_event(DomainEvent::FoodConsumed {
                    blockhead_id: bh_id,
                    item: outcome.item,
                });
                if outcome.revived {
                    if aabb_hits_solid(&self.world, self.blockheads[idx].x, self.blockheads[idx].y)
                        && is_in_elevator_shaft_column(&self.world, &self.blockheads[idx])
                        && !ensure_clear_along_elevator_shaft(
                            &self.world,
                            &mut self.blockheads[idx],
                            false,
                        )
                    {
                        self.blockheads[idx].activity = ActivityState::RidingElevator;
                        self.blockheads[idx].vx = 0.0;
                        self.blockheads[idx].vy = 0.0;
                        self.blockheads[idx].active_path.clear();
                    }
                    self.sound_queue.push(SoundCue::Revive);
                    self.push_event(DomainEvent::BlockheadRevived {
                        blockhead_id: bh_id,
                    });
                }
            }
            return;
        }

        if stack.item == ItemId::Fuel
            && self.blockheads[idx].equipment.has_jetpack()
            && self.blockheads[idx].jetpack_fuel < MAX_JETPACK_FUEL
        {
            let _ = self.refuel_jetpack();
            return;
        }

        if stack.item.equip_slot().is_some() {
            let _ = self.equip_slot(slot_index);
            return;
        }

        self.blockheads[idx].selected_slot = Some(slot_index);
    }

    pub fn select_slot_for_place(&mut self, slot_index: usize) -> bool {
        let idx = self.active_blockhead;
        let Some(stack) = self.blockheads[idx].inventory.slot(slot_index) else {
            return false;
        };
        if !stack.item.is_placeable() {
            return false;
        }
        self.blockheads[idx].selected_slot = Some(slot_index);
        true
    }

    pub fn equip_slot(&mut self, slot_index: usize) -> Result<(), EquipError> {
        let idx = self.active_blockhead;
        let equipped = self.blockheads[idx].equip_from_slot(slot_index)?;
        if equipped.slot == EquipSlot::Torso
            && !self.blockheads[idx].equipment.has_jetpack()
            && self.blockheads[idx].activity == ActivityState::Flying
        {
            self.blockheads[idx].activity = ActivityState::Idle;
            self.blockheads[idx].active_path.clear();
        }
        let bh_id = self.blockheads[idx].id;
        self.push_event(DomainEvent::EquipmentChanged {
            blockhead_id: bh_id,
            slot: equipped.slot,
            item: Some(equipped.item),
        });
        Ok(())
    }

    pub fn unequip_slot(&mut self, slot: EquipSlot) -> Result<(), EquipError> {
        let idx = self.active_blockhead;
        let _ = self.blockheads[idx].unequip(slot)?;
        if slot == EquipSlot::Torso && self.blockheads[idx].activity == ActivityState::Flying {
            self.blockheads[idx].activity = ActivityState::Idle;
            self.blockheads[idx].active_path.clear();
        }
        let bh_id = self.blockheads[idx].id;
        self.push_event(DomainEvent::EquipmentChanged {
            blockhead_id: bh_id,
            slot,
            item: None,
        });
        Ok(())
    }

    pub fn meditate_active(&mut self) {
        let idx = self.active_blockhead;
        let bh = &mut self.blockheads[idx];
        if !bh.activity.can_accept_commands() {
            return;
        }
        if self.transport.vehicle_for_blockhead(bh.id).is_some() {
            return;
        }
        if bh.activity == ActivityState::RidingElevator {
            if !ensure_clear_of_concealed_elevator(&self.world, bh) {
                return;
            }
            bh.vy = 0.0;
        }
        settle_on_stairs_if_stopping(&self.world, bh);
        bh.clear_queue();
        bh.active_station = None;
        halt_horizontal_and_ladder_motion(&self.world, bh);
        bh.activity = ActivityState::Meditating;
        self.sound_queue.push(SoundCue::Meditate);
    }

    pub fn sleep_active(&mut self) {
        let idx = self.active_blockhead;
        let bh = &mut self.blockheads[idx];
        if !bh.activity.can_accept_commands() {
            return;
        }
        if self.transport.vehicle_for_blockhead(bh.id).is_some() {
            return;
        }
        if bh.activity == ActivityState::RidingElevator {
            if !ensure_clear_of_concealed_elevator(&self.world, bh) {
                return;
            }
            bh.vy = 0.0;
        }
        let tx = bh.x.floor() as i32;
        let ty = (bh.y - 0.1).floor() as i32;
        let on_bed = matches!(
            self.world.tile_at(tx, ty),
            TileId::WoodBed | TileId::SoftBed | TileId::GoldenBed
        );
        settle_on_stairs_if_stopping(&self.world, bh);
        bh.clear_queue();
        bh.active_station = None;
        halt_horizontal_and_ladder_motion(&self.world, bh);
        bh.activity = ActivityState::Sleeping { on_bed };
        self.sound_queue.push(SoundCue::Sleep);
    }

    // =========================================================================
    // PORTAL TELEPORTATION, DOORS & PORTAL CHEST CUSTOM RULES (#15, #18)
    // =========================================================================

    pub fn convert_portal_chests_to_gold_chests(&mut self) -> u32 {
        let mut portal_items = self.world.portal_chest.drain_all();
        let mut converted_count = 0_u32;
        let mut first_converted: Option<TilePos> = None;

        for y in 0..self.world.height() {
            for x in 0..self.world.width() {
                let tx = x as i32;
                let ty = y as i32;
                if self.world.tile_at(tx, ty) == TileId::PortalChest {
                    let pos = TilePos::new(tx, ty);
                    self.world.edit_tile(tx, ty, TileId::GoldChest);
                    let chest = self
                        .world
                        .chests
                        .entry(pos)
                        .or_insert_with(|| ChestState::new(ChestKind::Gold));
                    chest.kind = ChestKind::Gold;
                    if chest.slots.len() < GOLD_CHEST_SLOTS {
                        chest.slots.resize(GOLD_CHEST_SLOTS, None);
                    }
                    if first_converted.is_none() {
                        first_converted = Some(pos);
                    }
                    converted_count += 1;
                }
            }
        }

        if !portal_items.is_empty() {
            let mut leftover = Vec::new();
            if let Some(pos) = first_converted
                && let Some(chest) = self.world.chests.get_mut(&pos)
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
                let sp = self.world.spawn_portal_pos();
                self.push_dropped_loot_stacks(sp.x as f32 + 0.5, (sp.y + 1) as f32, leftover);
            }
        }

        // Cancel any in-flight or queued craft jobs disabled under Custom Rules and refund inputs/TC.
        let mut refunds: Vec<(TilePos, BlockheadId, &'static Recipe)> = Vec::new();
        let mut promote_positions: Vec<TilePos> = Vec::new();
        let mut canceled_owners: Vec<BlockheadId> = Vec::new();
        for (&pos, st) in &mut self.world.stations {
            for stack in &mut st.completed_outputs {
                if stack.item == ItemId::PortalChest {
                    stack.item = ItemId::GoldChest;
                }
            }
            if let Some(job) = &st.active_job
                && let Some(recipe) = find_recipe(&job.recipe_id)
                && recipe.disabled_under_custom_rules
            {
                let owner = job.owner;
                st.active_job = None;
                canceled_owners.push(owner);
                refunds.push((pos, owner, recipe));
                promote_positions.push(pos);
            }
            let mut kept_queue = std::collections::VecDeque::new();
            while let Some(queued) = st.queue.pop_front() {
                if let Some(recipe) = find_recipe(&queued.recipe_id)
                    && recipe.disabled_under_custom_rules
                {
                    canceled_owners.push(queued.owner);
                    refunds.push((pos, queued.owner, recipe));
                } else {
                    kept_queue.push_back(queued);
                }
            }
            st.queue = kept_queue;
        }
        for (pos, owner, recipe) in refunds {
            self.time_crystals = self.time_crystals.saturating_add(recipe.tc_cost);
            let owner_idx = self
                .blockheads
                .iter()
                .position(|b| b.id == owner)
                .unwrap_or(self.active_blockhead);
            for ing in recipe.inputs {
                let item = if ing.item == ItemId::PortalChest {
                    ItemId::GoldChest
                } else {
                    ing.item
                };
                let rem = self.blockheads[owner_idx].inventory.add_item(item, ing.qty);
                if rem > 0 {
                    self.push_dropped_item_qty(pos.x as f32 + 0.5, (pos.y + 1) as f32, item, rem);
                }
            }
        }
        for pos in promote_positions {
            self.promote_next_station_job(pos);
        }
        for bh in &mut self.blockheads {
            if canceled_owners.contains(&bh.id)
                && matches!(bh.activity, ActivityState::Crafting { .. })
                && !self
                    .world
                    .stations
                    .values()
                    .any(|st| st.active_job.as_ref().is_some_and(|j| j.owner == bh.id))
            {
                bh.activity = ActivityState::Idle;
            }
        }

        for v in &mut self.transport.vehicles {
            if let VehicleSpec::SteamLocomotive { cargo, .. } = &mut v.spec {
                for stack in cargo.iter_mut().flatten() {
                    if stack.item == ItemId::PortalChest {
                        stack.item = ItemId::GoldChest;
                    }
                }
            }
        }

        for bh in &mut self.blockheads {
            for idx in 0..bh.inventory.slots().len() {
                if let Some(slot) = bh.inventory.slot_mut(idx)
                    && let Some(stack) = slot.as_mut()
                    && stack.item == ItemId::PortalChest
                {
                    stack.item = ItemId::GoldChest;
                }
            }
        }
        for chest in self.world.chests.values_mut() {
            for stack in chest.slots.iter_mut().flatten() {
                if stack.item == ItemId::PortalChest {
                    stack.item = ItemId::GoldChest;
                }
            }
        }
        for loot in &mut self.dropped_loot {
            for stack in &mut loot.stacks {
                if stack.item == ItemId::PortalChest {
                    stack.item = ItemId::GoldChest;
                }
            }
        }

        if converted_count > 0 {
            self.push_event(DomainEvent::PortalChestsConverted {
                count: converted_count,
            });
        }
        converted_count
    }

    fn is_embedded_in_concealed_elevator(&self, bh: &Blockhead) -> bool {
        bh.activity == ActivityState::RidingElevator && aabb_hits_solid(&self.world, bh.x, bh.y)
    }

    fn resolve_active_station_in_reach(
        &mut self,
        bh_idx: usize,
        reach: i32,
    ) -> Result<ActiveStation, CraftError> {
        if self.is_embedded_in_concealed_elevator(&self.blockheads[bh_idx]) {
            return Err(CraftError::StationOutOfRange);
        }
        let Some(active) = self.blockheads[bh_idx].active_station else {
            return Err(CraftError::StationOutOfRange);
        };
        if active.pos.y < 1 || active.pos.y >= self.world.height() as i32 - 1 {
            self.blockheads[bh_idx].active_station = None;
            return Err(CraftError::StationOutOfRange);
        }
        let norm = TilePos::new(self.world.wrap_x(active.pos.x) as i32, active.pos.y);
        if self.world.tile_at(norm.x, norm.y).station_kind() != Some(active.kind) {
            self.blockheads[bh_idx].active_station = None;
            return Err(CraftError::StationOutOfRange);
        }
        let px = self.blockheads[bh_idx].x.floor() as i32;
        let py = (self.blockheads[bh_idx].y - 0.1).floor() as i32;
        if !within_reach(&self.world, px, py, norm.x, norm.y, reach) {
            return Err(CraftError::StationOutOfRange);
        }
        Ok(ActiveStation {
            kind: active.kind,
            pos: norm,
        })
    }

    pub fn teleport_active_to_portal(&mut self, target_pos: TilePos) -> Result<(), CraftError> {
        let idx = self.active_blockhead;
        let bh = &self.blockheads[idx];
        if !bh.activity.can_accept_commands() {
            return Err(CraftError::BlockheadUnavailable);
        }
        let Some(active) = bh.active_station else {
            return Err(CraftError::WrongStation {
                required: StationKind::Portal,
                active: None,
            });
        };
        if active.kind != StationKind::Portal {
            return Err(CraftError::WrongStation {
                required: StationKind::Portal,
                active: Some(active.kind),
            });
        }
        let active = self.resolve_active_station_in_reach(idx, 3)?;
        let from_norm = active.pos;
        if target_pos.y < 1 || target_pos.y >= self.world.height() as i32 - 1 {
            return Err(CraftError::InvalidPortalTarget);
        }
        let dest_norm = TilePos::new(self.world.wrap_x(target_pos.x) as i32, target_pos.y);
        if dest_norm == from_norm || self.world.tile_at(dest_norm.x, dest_norm.y) != TileId::Portal
        {
            return Err(CraftError::InvalidPortalTarget);
        }

        let bh_id = self.blockheads[idx].id;
        let _ = self.transport.remove_occupant(bh_id);
        let bh = &mut self.blockheads[idx];
        place_blockhead_at_portal(&self.world, bh, dest_norm, 0.0);
        bh.clear_queue();
        bh.activity = ActivityState::Idle;
        bh.active_station = Some(ActiveStation {
            kind: StationKind::Portal,
            pos: dest_norm,
        });
        self.world.reveal_circle(dest_norm.x, dest_norm.y, 11);
        if self.camera_follow_active {
            self.snap_camera_to_active();
        }
        self.sound_queue.push(SoundCue::Warp);
        self.push_event(DomainEvent::BlockheadTeleported {
            blockhead_id: bh_id,
            from: from_norm,
            to: dest_norm,
        });
        Ok(())
    }

    pub fn toggle_door_at(&mut self, pos: TilePos) -> bool {
        if pos.y < 1 || pos.y >= self.world.height() as i32 - 1 {
            return false;
        }
        let wx = self.world.wrap_x(pos.x) as i32;
        let norm = TilePos::new(wx, pos.y);
        if !self.world.tile_at(wx, pos.y).is_door_or_trapdoor() {
            return false;
        }
        let bh = &self.blockheads[self.active_blockhead];
        if !bh.activity.can_accept_commands() || self.is_embedded_in_concealed_elevator(bh) {
            return false;
        }
        let px = bh.x.floor() as i32;
        let py = (bh.y - 0.1).floor() as i32;
        if !within_reach(&self.world, px, py, wx, pos.y, 3) {
            return false;
        }
        let entry = self.world.door_states.entry(norm).or_default();
        entry.manual_open = !entry.manual_open;
        entry.open = entry.manual_open;
        entry.auto_close_timer = 0.0;
        let open = entry.open;
        self.sound_queue.push(SoundCue::DoorOpen);
        self.push_event(DomainEvent::DoorToggled { pos: norm, open });
        true
    }

    // =========================================================================
    // CRAFTING, TIMED QUEUES, STOKING & UPGRADES (#15, #16)
    // =========================================================================

    pub fn select_active_station(&mut self, pos: TilePos) -> Result<StationKind, CraftError> {
        let idx = self.active_blockhead;
        let bh = &self.blockheads[idx];
        if !bh.activity.can_accept_commands() {
            return Err(CraftError::BlockheadUnavailable);
        }
        if self.is_embedded_in_concealed_elevator(bh) {
            return Err(CraftError::StationOutOfRange);
        }
        if pos.y < 1 || pos.y >= self.world.height() as i32 - 1 {
            return Err(CraftError::StationOutOfRange);
        }
        let norm = TilePos::new(self.world.wrap_x(pos.x) as i32, pos.y);
        let Some(kind) = self.world.tile_at(norm.x, norm.y).station_kind() else {
            return Err(CraftError::StationOutOfRange);
        };
        let px = bh.x.floor() as i32;
        let py = (bh.y - 0.1).floor() as i32;
        if !within_reach(&self.world, px, py, norm.x, norm.y, 3) {
            return Err(CraftError::StationOutOfRange);
        }
        let bh_id = bh.id;
        self.blockheads[idx].active_station = Some(ActiveStation { kind, pos: norm });
        if kind != StationKind::Chest && kind != StationKind::Bed {
            self.world.ensure_station(norm, kind);
            self.collect_station_outputs(idx, norm);
        }
        self.push_event(DomainEvent::StationOpened {
            blockhead_id: bh_id,
            station: kind,
        });
        Ok(kind)
    }

    pub fn stoke_active_station(&mut self, item: ItemId, qty: u32) -> Result<f32, CraftError> {
        let idx = self.active_blockhead;
        if !self.blockheads[idx].activity.can_accept_commands() {
            return Err(CraftError::BlockheadUnavailable);
        }
        let fuel_per = item.fuel_units();
        if qty == 0 || fuel_per <= 0.0 {
            return Err(CraftError::InsufficientFuel { required_units: 1 });
        }
        let active = self.resolve_active_station_in_reach(idx, 3)?;
        if !active.kind.requires_fuel() {
            return Err(CraftError::WrongStation {
                required: StationKind::Furnace,
                active: Some(active.kind),
            });
        }
        let have = self.blockheads[idx].inventory.count(item);
        if have < qty {
            return Err(CraftError::MissingIngredient {
                item,
                required: qty,
                have,
            });
        }
        let cur_fuel = self
            .world
            .stations
            .get(&active.pos)
            .map_or(0.0, |st| st.fuel_units);
        let room = (MAX_STATION_FUEL_UNITS - cur_fuel).max(0.0);
        if room <= 1e-4 {
            return Ok(cur_fuel);
        }
        let max_useful = (room / fuel_per).ceil().max(1.0) as u32;
        let to_consume = qty.min(max_useful);
        self.blockheads[idx].inventory.consume_item(item, to_consume);
        self.blockheads[idx].sanitize_selected_slot();
        let st = self.world.ensure_station(active.pos, active.kind);
        st.fuel_units = (st.fuel_units + fuel_per * to_consume as f32).min(MAX_STATION_FUEL_UNITS);
        Ok(st.fuel_units)
    }

    pub fn craft(&mut self, recipe_id: &str) -> Result<CraftOutcome, CraftError> {
        let idx = self.active_blockhead;
        if !self.blockheads[idx].activity.can_accept_commands() {
            return Err(CraftError::BlockheadUnavailable);
        }
        let Some(recipe) = find_recipe(recipe_id) else {
            return Err(CraftError::UnknownRecipe);
        };
        let active_station = self.blockheads[idx].active_station;
        let Some(st_ref) = active_station else {
            return Err(CraftError::WrongStation {
                required: recipe.station,
                active: None,
            });
        };
        if st_ref.kind != recipe.station {
            return Err(CraftError::WrongStation {
                required: recipe.station,
                active: Some(st_ref.kind),
            });
        }
        let active = self.resolve_active_station_in_reach(idx, 3)?;
        let pos = active.pos;
        if recipe.disabled_under_custom_rules && self.rules.is_custom() {
            return Err(CraftError::DisabledByCustomRules);
        }
        let station_lvl = self.world.station_level_at(pos);
        if station_lvl < recipe.min_station_level {
            return Err(CraftError::StationLevelTooLow {
                required: recipe.min_station_level,
                current: station_lvl,
            });
        }
        if self.time_crystals < recipe.tc_cost {
            return Err(CraftError::InsufficientTimeCrystals {
                required: recipe.tc_cost,
                have: self.time_crystals,
            });
        }
        if recipe.requires_electricity && !self.world.wire_powered_at(pos.x, pos.y) {
            return Err(CraftError::InsufficientPower);
        }

        // Check queue capacity before touching fuel or ingredients.
        {
            let st = self.world.ensure_station(pos, recipe.station);
            if st.active_job.is_some() && st.queue.len() >= MAX_STATION_QUEUE {
                return Err(CraftError::StationQueueFull);
            }
        }

        // Verify ingredients on a probe inventory so fuel auto-stoking cannot steal recipe inputs.
        let mut probe = self.blockheads[idx].inventory.clone();
        for ing in recipe.inputs {
            let have = probe.count(ing.item);
            if have < ing.qty {
                return Err(CraftError::MissingIngredient {
                    item: ing.item,
                    required: ing.qty,
                    have,
                });
            }
            probe.consume_item(ing.item, ing.qty);
        }

        // Handle fuel requirement (auto-stoking from leftover probe inventory if needed).
        let mut cur_fuel = self.world.ensure_station(pos, recipe.station).fuel_units;
        if recipe.fuel_cost > 0.0 && cur_fuel < recipe.fuel_cost {
            const AUTO_FUELS: [ItemId; 7] = [
                ItemId::Wood,
                ItemId::PalmWood,
                ItemId::Plank,
                ItemId::Stick,
                ItemId::Charcoal,
                ItemId::Coal,
                ItemId::Oil,
            ];
            for fuel_item in AUTO_FUELS {
                let unit = fuel_item.fuel_units();
                while cur_fuel < recipe.fuel_cost && probe.count(fuel_item) > 0 {
                    probe.consume_item(fuel_item, 1);
                    cur_fuel = (cur_fuel + unit).min(MAX_STATION_FUEL_UNITS);
                }
                if cur_fuel >= recipe.fuel_cost {
                    break;
                }
            }
            if cur_fuel < recipe.fuel_cost {
                return Err(CraftError::InsufficientFuel {
                    required_units: recipe.fuel_cost.ceil().max(1.0) as u32,
                });
            }
        }

        // Commit atomic inventory, TC, and fuel deductions.
        self.blockheads[idx].inventory = probe;
        self.blockheads[idx].sanitize_selected_slot();
        self.time_crystals -= recipe.tc_cost;
        let bh_id = self.blockheads[idx].id;

        let effective_secs = recipe.effective_craft_secs();
        let st = self.world.ensure_station(pos, recipe.station);
        st.fuel_units = (cur_fuel - recipe.fuel_cost).max(0.0);

        let queue_position = if st.active_job.is_none() {
            st.active_job = Some(ActiveCraftJob {
                recipe_id: recipe.id.to_owned(),
                owner: bh_id,
                total_secs: effective_secs,
                remaining_secs: effective_secs,
                paused_no_power: false,
                paused_no_fuel: false,
            });
            0
        } else {
            st.queue.push_back(QueuedStationCraft {
                recipe_id: recipe.id.to_owned(),
                owner: bh_id,
            });
            st.queue.len()
        };

        if matches!(
            self.blockheads[idx].activity,
            ActivityState::Idle | ActivityState::Moving
        ) {
            self.blockheads[idx].activity = ActivityState::Crafting {
                station: recipe.station,
            };
        }

        self.push_event(DomainEvent::CraftQueued {
            blockhead_id: bh_id,
            station: recipe.station,
            recipe_id: recipe.id.to_owned(),
        });

        Ok(CraftOutcome {
            recipe_id: recipe.id.to_owned(),
            output: recipe.output,
            qty: recipe.output_qty,
            returned_items: recipe.returned_items.to_vec(),
            is_smelt: recipe.is_smelt,
            bench_tier_unlock: recipe.bench_tier_unlock,
            status: CraftStatus::Queued {
                remaining_secs: effective_secs,
                queue_position,
            },
        })
    }

    pub fn finish_craft_with_tc(&mut self) -> Result<CraftOutcome, CraftError> {
        let idx = self.active_blockhead;
        if !self.blockheads[idx].activity.can_accept_commands() {
            return Err(CraftError::BlockheadUnavailable);
        }
        if self.blockheads[idx].active_station.is_none() {
            return Err(CraftError::NoActiveCraftJob);
        }
        let active = self.resolve_active_station_in_reach(idx, 3)?;
        let pos = active.pos;
        let (recipe_id, remaining_secs) = {
            let Some(st) = self.world.stations.get(&pos) else {
                return Err(CraftError::NoActiveCraftJob);
            };
            let Some(job) = &st.active_job else {
                return Err(CraftError::NoActiveCraftJob);
            };
            (job.recipe_id.clone(), job.remaining_secs)
        };
        let cost = Recipe::instant_tc_cost(remaining_secs);
        if self.time_crystals < cost {
            return Err(CraftError::InsufficientTimeCrystals {
                required: cost,
                have: self.time_crystals,
            });
        }
        let Some(recipe) = find_recipe(&recipe_id) else {
            return Err(CraftError::UnknownRecipe);
        };
        self.time_crystals -= cost;
        let Some(job) = self
            .world
            .stations
            .get_mut(&pos)
            .and_then(|st| st.active_job.take())
        else {
            return Err(CraftError::NoActiveCraftJob);
        };
        let (out_item, out_qty) = self.complete_craft_job(pos, job, recipe);
        self.promote_next_station_job(pos);
        Ok(CraftOutcome {
            recipe_id: recipe.id.to_owned(),
            output: out_item,
            qty: out_qty,
            returned_items: recipe.returned_items.to_vec(),
            is_smelt: recipe.is_smelt,
            bench_tier_unlock: recipe.bench_tier_unlock,
            status: CraftStatus::Completed,
        })
    }

    pub fn upgrade_active_station(&mut self) -> Result<u8, CraftError> {
        let idx = self.active_blockhead;
        if !self.blockheads[idx].activity.can_accept_commands() {
            return Err(CraftError::BlockheadUnavailable);
        }
        let active = self.resolve_active_station_in_reach(idx, 3)?;
        let pos = active.pos;
        let max_lvl = active.kind.max_level();
        if max_lvl <= 1 {
            return Err(CraftError::NotUpgradable);
        }
        let cur_lvl = self.world.station_level_at(pos);
        if cur_lvl >= max_lvl {
            return Err(CraftError::AlreadyAtMaxLevel);
        }
        let Some(cost) = station_upgrade_cost(active.kind, cur_lvl) else {
            return Err(CraftError::AlreadyAtMaxLevel);
        };

        if self.time_crystals < cost.tc_cost {
            return Err(CraftError::InsufficientTimeCrystals {
                required: cost.tc_cost,
                have: self.time_crystals,
            });
        }
        for ing in cost.inputs {
            let have = self.blockheads[idx].inventory.count(ing.item);
            if have < ing.qty {
                return Err(CraftError::MissingIngredient {
                    item: ing.item,
                    required: ing.qty,
                    have,
                });
            }
        }
        if cost.coin_copper_cost > 0 {
            let avail = self
                .trade_economy
                .total_liquidity_copper(&self.blockheads[idx].inventory);
            if avail < cost.coin_copper_cost {
                return Err(CraftError::InsufficientCoins {
                    required_copper: cost.coin_copper_cost,
                    have_copper: avail,
                });
            }
        }

        // Atomic commit
        self.time_crystals -= cost.tc_cost;
        for ing in cost.inputs {
            self.blockheads[idx].inventory.consume_item(ing.item, ing.qty);
        }
        if cost.coin_copper_cost > 0 {
            let _ = self
                .trade_economy
                .spend_copper(&mut self.blockheads[idx].inventory, cost.coin_copper_cost);
        }
        self.blockheads[idx].sanitize_selected_slot();

        self.world
            .set_station_level(pos, active.kind, cost.target_level);
        let tier = compute_bench_tier(active.kind, cost.target_level).max(cost.bench_tier_unlock);
        self.counters.bench_tier = self.counters.bench_tier.max(tier).min(MAX_BENCH_TIER);

        let bh_id = self.blockheads[idx].id;
        self.sound_queue.push(SoundCue::Craft);
        self.push_event(DomainEvent::StationUpgraded {
            blockhead_id: bh_id,
            station: active.kind,
            level: cost.target_level,
        });
        Ok(cost.target_level)
    }

    fn step_stations(&mut self, scaled_dt: f32) {
        let positions: Vec<TilePos> = self.world.stations.keys().copied().collect();
        let mut finished: Vec<(TilePos, ActiveCraftJob, &'static Recipe)> = Vec::new();

        for pos in positions {
            let powered = self.world.wire_powered_at(pos.x, pos.y);
            let Some(st) = self.world.stations.get_mut(&pos) else {
                continue;
            };
            let Some(job) = st.active_job.as_mut() else {
                continue;
            };
            let Some(recipe) = find_recipe(&job.recipe_id) else {
                st.active_job = None;
                continue;
            };
            if recipe.requires_electricity && !powered {
                job.paused_no_power = true;
                continue;
            }
            job.paused_no_power = false;
            job.remaining_secs -= scaled_dt;
            if job.remaining_secs <= 0.0
                && let Some(done_job) = st.active_job.take()
            {
                finished.push((pos, done_job, recipe));
            }
        }

        for (pos, job, recipe) in finished {
            let _ = self.complete_craft_job(pos, job, recipe);
            self.promote_next_station_job(pos);
        }
    }

    fn complete_craft_job(
        &mut self,
        pos: TilePos,
        job: ActiveCraftJob,
        recipe: &'static Recipe,
    ) -> (ItemId, u32) {
        let (mut out_item, out_qty) = if recipe.is_sluice {
            let counter = self.world.stations.get_mut(&pos).map_or(0, |st| {
                let c = st.sluice_counter;
                st.sluice_counter = st.sluice_counter.saturating_add(1);
                c
            });
            let drop = sluice_roll_gravel(self.world.seed, pos, counter);
            self.push_event(DomainEvent::SluiceExtracted {
                pos,
                item: drop.item,
                qty: drop.qty,
            });
            (drop.item, drop.qty)
        } else {
            (recipe.output, recipe.output_qty)
        };
        if out_item == ItemId::PortalChest && self.rules.is_custom() {
            out_item = ItemId::GoldChest;
        }

        let owner_idx = self
            .blockheads
            .iter()
            .position(|b| b.id == job.owner)
            .unwrap_or(self.active_blockhead);

        let rem_main = self.blockheads[owner_idx]
            .inventory
            .add_item(out_item, out_qty);
        if rem_main > 0
            && let Some(st) = self.world.stations.get_mut(&pos)
        {
            let overflow = st.push_completed_output(out_item, rem_main);
            if overflow > 0 {
                self.push_dropped_item_qty(pos.x as f32 + 0.5, (pos.y + 1) as f32, out_item, overflow);
            }
        }

        for ret in recipe.returned_items {
            let rem_ret = self.blockheads[owner_idx]
                .inventory
                .add_item(ret.item, ret.qty);
            if rem_ret > 0
                && let Some(st) = self.world.stations.get_mut(&pos)
            {
                let overflow = st.push_completed_output(ret.item, rem_ret);
                if overflow > 0 {
                    self.push_dropped_item_qty(
                        pos.x as f32 + 0.5,
                        (pos.y + 1) as f32,
                        ret.item,
                        overflow,
                    );
                }
            }
        }

        if recipe.is_smelt {
            self.counters.ores_smelted = self.counters.ores_smelted.saturating_add(1);
        } else {
            self.counters.items_crafted = self.counters.items_crafted.saturating_add(1);
        }
        let station_lvl = self.world.station_level_at(pos);
        let tier = compute_bench_tier(recipe.station, station_lvl).max(recipe.bench_tier_unlock);
        self.counters.bench_tier = self.counters.bench_tier.max(tier).min(MAX_BENCH_TIER);

        if matches!(
            self.blockheads[owner_idx].activity,
            ActivityState::Crafting { .. }
        ) {
            self.blockheads[owner_idx].activity = ActivityState::Idle;
        }

        self.sound_queue.push(SoundCue::Craft);
        self.push_event(DomainEvent::ItemCrafted {
            blockhead_id: job.owner,
            item: out_item,
            qty: out_qty,
        });
        (out_item, out_qty)
    }

    fn promote_next_station_job(&mut self, pos: TilePos) {
        let Some(st) = self.world.stations.get_mut(&pos) else {
            return;
        };
        if st.active_job.is_some() {
            return;
        }
        while let Some(next) = st.queue.pop_front() {
            if let Some(recipe) = find_recipe(&next.recipe_id) {
                let secs = recipe.effective_craft_secs();
                st.active_job = Some(ActiveCraftJob {
                    recipe_id: next.recipe_id,
                    owner: next.owner,
                    total_secs: secs,
                    remaining_secs: secs,
                    paused_no_power: false,
                    paused_no_fuel: false,
                });
                return;
            }
        }
    }

    fn collect_station_outputs(&mut self, bh_idx: usize, pos: TilePos) {
        let Some(st) = self.world.stations.get_mut(&pos) else {
            return;
        };
        if st.completed_outputs.is_empty() {
            return;
        }
        let mut leftover = Vec::new();
        for stack in st.completed_outputs.drain(..) {
            if let Some(rem) = self.blockheads[bh_idx].inventory.add_stack(stack) {
                leftover.push(rem);
            }
        }
        st.completed_outputs = leftover;
    }

    // =========================================================================
    // PERSISTENT CHESTS & STORAGE TRANSFER (#18)
    // =========================================================================

    pub fn chest_transfer(
        &mut self,
        slot_index: usize,
        to_chest: bool,
        qty: u32,
    ) -> Result<(), StorageError> {
        if qty == 0 {
            return Err(StorageError::ZeroQuantity);
        }
        let idx = self.active_blockhead;
        if !self.blockheads[idx].activity.can_accept_commands() {
            return Err(StorageError::BlockheadUnavailable);
        }
        if self.is_embedded_in_concealed_elevator(&self.blockheads[idx]) {
            return Err(StorageError::OutOfReach);
        }
        let Some(active) = self.blockheads[idx].active_station else {
            return Err(StorageError::NoActiveChest);
        };
        if active.kind != StationKind::Chest {
            return Err(StorageError::NoActiveChest);
        }
        let pos = TilePos::new(self.world.wrap_x(active.pos.x) as i32, active.pos.y);
        let tile = self.world.tile_at(pos.x, pos.y);
        let Some(chest_kind) = ChestKind::from_tile(tile) else {
            self.blockheads[idx].active_station = None;
            return Err(StorageError::NoActiveChest);
        };
        let px = self.blockheads[idx].x.floor() as i32;
        let py = (self.blockheads[idx].y - 0.1).floor() as i32;
        if !within_reach(&self.world, px, py, pos.x, pos.y, 3) {
            return Err(StorageError::OutOfReach);
        }
        let bh_id = self.blockheads[idx].id;
        let is_portal_chest = tile == TileId::PortalChest && !self.rules.is_custom();

        if to_chest {
            if slot_index >= self.blockheads[idx].inventory.slots().len() {
                return Err(StorageError::InvalidSlot);
            }
            let Some(src_stack) = self.blockheads[idx].inventory.slot(slot_index) else {
                return Err(StorageError::EmptySlot);
            };
            let take_qty = (src_stack.qty as u32).min(qty) as u16;
            let moving = ItemStack {
                item: src_stack.item,
                qty: take_qty,
                durability: src_stack.durability,
            };

            // Atomic probe on chest
            let chest = if is_portal_chest {
                &mut self.world.portal_chest
            } else {
                self.world
                    .chests
                    .entry(pos)
                    .or_insert_with(|| ChestState::new(chest_kind))
            };
            let mut chest_probe = chest.clone();
            if chest_probe.add_stack(moving).is_some() {
                return Err(StorageError::ChestFull);
            }
            let _ = self.blockheads[idx]
                .inventory
                .take_from_slot(slot_index, take_qty as u32);
            self.blockheads[idx].sanitize_selected_slot();
            *chest = chest_probe;

            self.push_event(DomainEvent::ChestTransferred {
                blockhead_id: bh_id,
                pos,
                item: moving.item,
                qty: take_qty as u32,
                to_chest: true,
            });
            return Ok(());
        }

        // Transfer from chest to Blockhead inventory
        let chest = if is_portal_chest {
            &mut self.world.portal_chest
        } else {
            self.world
                .chests
                .entry(pos)
                .or_insert_with(|| ChestState::new(chest_kind))
        };
        if slot_index >= chest.slots.len() {
            return Err(StorageError::InvalidSlot);
        }
        let Some(src_stack) = chest.slots[slot_index] else {
            return Err(StorageError::EmptySlot);
        };
        let take_qty = (src_stack.qty as u32).min(qty) as u16;
        let moving = ItemStack {
            item: src_stack.item,
            qty: take_qty,
            durability: src_stack.durability,
        };

        if moving.item == ItemId::TimeCrystal {
            self.time_crystals = self.time_crystals.saturating_add(take_qty as u32);
            if let Some(slot_stack) = chest.slots[slot_index].as_mut() {
                slot_stack.qty = slot_stack.qty.saturating_sub(take_qty);
                if slot_stack.qty == 0 {
                    chest.slots[slot_index] = None;
                }
            }
            self.push_event(DomainEvent::ChestTransferred {
                blockhead_id: bh_id,
                pos,
                item: moving.item,
                qty: take_qty as u32,
                to_chest: false,
            });
            return Ok(());
        }

        let mut inv_probe = self.blockheads[idx].inventory.clone();
        if inv_probe.add_stack(moving).is_some() {
            return Err(StorageError::InventoryFull);
        }
        if let Some(slot_stack) = chest.slots[slot_index].as_mut() {
            slot_stack.qty = slot_stack.qty.saturating_sub(take_qty);
            if slot_stack.qty == 0 {
                chest.slots[slot_index] = None;
            }
        }
        self.blockheads[idx].inventory = inv_probe;
        if moving.item.is_relic() {
            self.push_event(DomainEvent::RelicDiscovered { item: moving.item });
        }
        self.push_event(DomainEvent::ChestTransferred {
            blockhead_id: bh_id,
            pos,
            item: moving.item,
            qty: take_qty as u32,
            to_chest: false,
        });
        Ok(())
    }

    // =========================================================================
    // TRADE PORTAL & DYNAMIC SUPPLY/DEMAND ECONOMY (#19)
    // =========================================================================

    fn resolve_active_trade_portal_in_reach(
        &mut self,
        bh_idx: usize,
    ) -> Result<TilePos, TradeError> {
        if self.is_embedded_in_concealed_elevator(&self.blockheads[bh_idx]) {
            return Err(TradeError::PortalOutOfRange);
        }
        let Some(active) = self.blockheads[bh_idx].active_station else {
            return Err(TradeError::NoActiveTradePortal);
        };
        if active.kind != StationKind::TradePortal {
            return Err(TradeError::NoActiveTradePortal);
        }
        if active.pos.y < 1 || active.pos.y >= self.world.height() as i32 - 1 {
            self.blockheads[bh_idx].active_station = None;
            return Err(TradeError::NoActiveTradePortal);
        }
        let pos = TilePos::new(self.world.wrap_x(active.pos.x) as i32, active.pos.y);
        if self.world.tile_at(pos.x, pos.y) != TileId::TradePortal {
            self.blockheads[bh_idx].active_station = None;
            return Err(TradeError::NoActiveTradePortal);
        }
        let px = self.blockheads[bh_idx].x.floor() as i32;
        let py = (self.blockheads[bh_idx].y - 0.1).floor() as i32;
        if !within_reach(&self.world, px, py, pos.x, pos.y, 3) {
            return Err(TradeError::PortalOutOfRange);
        }
        Ok(pos)
    }

    pub fn trade_buy(&mut self, item: ItemId, qty: u32) -> Result<u32, TradeError> {
        if qty == 0 {
            return Err(TradeError::ZeroQuantity);
        }
        let idx = self.active_blockhead;
        if !self.blockheads[idx].activity.can_accept_commands() {
            return Err(TradeError::BlockheadUnavailable);
        }
        let pos = self.resolve_active_trade_portal_in_reach(idx)?;
        let Some(catalog) = find_catalog_entry(item) else {
            return Err(TradeError::ItemNotTradable(item));
        };
        let level = self.world.station_level_at(pos);
        if level < catalog.min_portal_level {
            return Err(TradeError::PortalLevelTooLow {
                required: catalog.min_portal_level,
                current: level,
            });
        }

        let max_slots = if item == ItemId::Basket {
            self.blockheads[idx]
                .inventory
                .slots()
                .len()
                .max(MAX_INVENTORY_SLOTS)
        } else {
            self.blockheads[idx].inventory.slots().len()
        };
        let max_possible = (max_slots as u32)
            .saturating_mul(item.max_stack().min(MAX_STACK_SIZE) as u32);
        if qty > max_possible {
            return Err(TradeError::InventoryFull);
        }

        let free_trade = self.rules.free_trade;
        let total_cost = self
            .trade_economy
            .portal_market(pos)
            .and_then(|m| m.quote_buy_copper(item, qty, free_trade))
            .unwrap_or_else(|| {
                crate::crafting::TradePortalMarket::default()
                    .quote_buy_copper(item, qty, free_trade)
                    .unwrap_or(0)
            });

        if !free_trade {
            let avail = self
                .trade_economy
                .total_liquidity_copper(&self.blockheads[idx].inventory);
            if avail < total_cost {
                return Err(TradeError::InsufficientFunds {
                    required_copper: total_cost,
                    have_copper: avail,
                });
            }
        }

        let mut inv_probe = self.blockheads[idx].inventory.clone();
        let mut econ_probe = self.trade_economy.clone();
        if !free_trade {
            econ_probe.spend_copper(&mut inv_probe, total_cost)?;
        }
        if inv_probe.add_item(item, qty) > 0 {
            return Err(TradeError::InventoryFull);
        }

        let market = econ_probe.portal_market_mut(pos);
        let drifted = market.apply_buy_drift(item, qty);
        let charged = if free_trade { 0 } else { drifted };

        self.blockheads[idx].inventory = inv_probe;
        self.blockheads[idx].sanitize_selected_slot();
        self.trade_economy = econ_probe;

        let bh_id = self.blockheads[idx].id;
        self.sound_queue.push(SoundCue::Coin);
        self.push_event(DomainEvent::TradeExecuted {
            blockhead_id: bh_id,
            item,
            qty,
            bought: true,
            copper_total: charged,
        });
        Ok(charged.min(u32::MAX as u64) as u32)
    }

    pub fn trade_sell(&mut self, item: ItemId, qty: u32) -> Result<u32, TradeError> {
        if qty == 0 {
            return Err(TradeError::ZeroQuantity);
        }
        let idx = self.active_blockhead;
        if !self.blockheads[idx].activity.can_accept_commands() {
            return Err(TradeError::BlockheadUnavailable);
        }
        let pos = self.resolve_active_trade_portal_in_reach(idx)?;
        let Some(catalog) = find_catalog_entry(item) else {
            return Err(TradeError::ItemNotTradable(item));
        };
        let level = self.world.station_level_at(pos);
        if level < catalog.min_portal_level {
            return Err(TradeError::PortalLevelTooLow {
                required: catalog.min_portal_level,
                current: level,
            });
        }
        let have = self.blockheads[idx].inventory.count(item);
        if have < qty {
            return Err(TradeError::InsufficientItems {
                item,
                required: qty,
                have,
            });
        }

        self.blockheads[idx].inventory.consume_item(item, qty);
        self.blockheads[idx].sanitize_selected_slot();
        let payout = self
            .trade_economy
            .portal_market_mut(pos)
            .apply_sell_drift(item, qty);
        self.trade_economy.credit_copper(payout);

        let bh_id = self.blockheads[idx].id;
        self.sound_queue.push(SoundCue::Coin);
        self.push_event(DomainEvent::TradeExecuted {
            blockhead_id: bh_id,
            item,
            qty,
            bought: false,
            copper_total: payout,
        });
        Ok(payout.min(u32::MAX as u64) as u32)
    }

    pub fn exchange_coins(
        &mut self,
        mode: CoinExchangeMode,
        qty: u32,
    ) -> Result<u64, TradeError> {
        if qty == 0 && mode != CoinExchangeMode::DepositInventoryCoins {
            return Err(TradeError::ZeroQuantity);
        }
        let idx = self.active_blockhead;
        if !self.blockheads[idx].activity.can_accept_commands() {
            return Err(TradeError::BlockheadUnavailable);
        }
        let _portal_pos = self.resolve_active_trade_portal_in_reach(idx)?;
        let inv = &mut self.blockheads[idx].inventory;
        let result = match mode {
            CoinExchangeMode::DepositInventoryCoins => {
                self.trade_economy.deposit_inventory_coins(inv)
            }
            CoinExchangeMode::CopperToGold => {
                let need = qty.saturating_mul(100);
                let have = inv.count(ItemId::CopperCoin);
                if have < need {
                    return Err(TradeError::InsufficientItems {
                        item: ItemId::CopperCoin,
                        required: need,
                        have,
                    });
                }
                let mut probe = inv.clone();
                probe.consume_item(ItemId::CopperCoin, need);
                if probe.add_item(ItemId::GoldCoin, qty) > 0 {
                    return Err(TradeError::InventoryFull);
                }
                *inv = probe;
                qty as u64
            }
            CoinExchangeMode::GoldToCopper => {
                let have = inv.count(ItemId::GoldCoin);
                if have < qty {
                    return Err(TradeError::InsufficientItems {
                        item: ItemId::GoldCoin,
                        required: qty,
                        have,
                    });
                }
                let out = qty.saturating_mul(100);
                let mut probe = inv.clone();
                probe.consume_item(ItemId::GoldCoin, qty);
                if probe.add_item(ItemId::CopperCoin, out) > 0 {
                    return Err(TradeError::InventoryFull);
                }
                *inv = probe;
                out as u64
            }
            CoinExchangeMode::GoldToPlatinum => {
                let need = qty.saturating_mul(100);
                let have = inv.count(ItemId::GoldCoin);
                if have < need {
                    return Err(TradeError::InsufficientItems {
                        item: ItemId::GoldCoin,
                        required: need,
                        have,
                    });
                }
                let mut probe = inv.clone();
                probe.consume_item(ItemId::GoldCoin, need);
                if probe.add_item(ItemId::PlatinumCoin, qty) > 0 {
                    return Err(TradeError::InventoryFull);
                }
                *inv = probe;
                qty as u64
            }
            CoinExchangeMode::PlatinumToGold => {
                let have = inv.count(ItemId::PlatinumCoin);
                if have < qty {
                    return Err(TradeError::InsufficientItems {
                        item: ItemId::PlatinumCoin,
                        required: qty,
                        have,
                    });
                }
                let out = qty.saturating_mul(100);
                let mut probe = inv.clone();
                probe.consume_item(ItemId::PlatinumCoin, qty);
                if probe.add_item(ItemId::GoldCoin, out) > 0 {
                    return Err(TradeError::InventoryFull);
                }
                *inv = probe;
                out as u64
            }
            CoinExchangeMode::CopperIngotToCoins => {
                let have = inv.count(ItemId::CopperIngot);
                if have < qty {
                    return Err(TradeError::InsufficientItems {
                        item: ItemId::CopperIngot,
                        required: qty,
                        have,
                    });
                }
                let out = qty.saturating_mul(20);
                let mut probe = inv.clone();
                probe.consume_item(ItemId::CopperIngot, qty);
                if probe.add_item(ItemId::CopperCoin, out) > 0 {
                    return Err(TradeError::InventoryFull);
                }
                *inv = probe;
                out as u64
            }
            CoinExchangeMode::GoldIngotToCoins => {
                let have = inv.count(ItemId::GoldIngot);
                if have < qty {
                    return Err(TradeError::InsufficientItems {
                        item: ItemId::GoldIngot,
                        required: qty,
                        have,
                    });
                }
                let mut probe = inv.clone();
                probe.consume_item(ItemId::GoldIngot, qty);
                if probe.add_item(ItemId::GoldCoin, qty) > 0 {
                    return Err(TradeError::InventoryFull);
                }
                *inv = probe;
                qty as u64
            }
            CoinExchangeMode::PlatinumIngotToCoins => {
                let have = inv.count(ItemId::PlatinumIngot);
                if have < qty {
                    return Err(TradeError::InsufficientItems {
                        item: ItemId::PlatinumIngot,
                        required: qty,
                        have,
                    });
                }
                let mut probe = inv.clone();
                probe.consume_item(ItemId::PlatinumIngot, qty);
                if probe.add_item(ItemId::PlatinumCoin, qty) > 0 {
                    return Err(TradeError::InventoryFull);
                }
                *inv = probe;
                qty as u64
            }
            CoinExchangeMode::WithdrawCopper => {
                let cost = qty as u64;
                if self.trade_economy.wallet_copper < cost {
                    return Err(TradeError::InsufficientFunds {
                        required_copper: cost,
                        have_copper: self.trade_economy.wallet_copper,
                    });
                }
                let mut probe = inv.clone();
                if probe.add_item(ItemId::CopperCoin, qty) > 0 {
                    return Err(TradeError::InventoryFull);
                }
                self.trade_economy.wallet_copper -= cost;
                *inv = probe;
                cost
            }
            CoinExchangeMode::WithdrawGold => {
                let cost = (qty as u64).saturating_mul(crate::crafting::COPPER_PER_GOLD);
                if self.trade_economy.wallet_copper < cost {
                    return Err(TradeError::InsufficientFunds {
                        required_copper: cost,
                        have_copper: self.trade_economy.wallet_copper,
                    });
                }
                let mut probe = inv.clone();
                if probe.add_item(ItemId::GoldCoin, qty) > 0 {
                    return Err(TradeError::InventoryFull);
                }
                self.trade_economy.wallet_copper -= cost;
                *inv = probe;
                qty as u64
            }
            CoinExchangeMode::WithdrawPlatinum => {
                let cost = (qty as u64).saturating_mul(crate::crafting::COPPER_PER_PLATINUM);
                if self.trade_economy.wallet_copper < cost {
                    return Err(TradeError::InsufficientFunds {
                        required_copper: cost,
                        have_copper: self.trade_economy.wallet_copper,
                    });
                }
                let mut probe = inv.clone();
                if probe.add_item(ItemId::PlatinumCoin, qty) > 0 {
                    return Err(TradeError::InventoryFull);
                }
                self.trade_economy.wallet_copper -= cost;
                *inv = probe;
                qty as u64
            }
        };
        self.blockheads[idx].sanitize_selected_slot();
        self.sound_queue.push(SoundCue::Coin);
        Ok(result)
    }

    // =========================================================================
    // ELECTRICITY, RAILWAYS, BOATS & JETPACK (#20, #21, #22)
    // =========================================================================

    pub fn inspect_power_at(&self, pos: TilePos) -> Option<CircuitSummary> {
        self.power_grid.circuit_summary_at(&self.world, pos)
    }

    pub fn load_steam_generator(
        &mut self,
        pos: TilePos,
        item: ItemId,
        qty: u32,
    ) -> Result<u32, PowerError> {
        let idx = self.active_blockhead;
        if !self.blockheads[idx].activity.can_accept_commands() {
            return Err(PowerError::BlockheadUnavailable);
        }
        if self.is_embedded_in_concealed_elevator(&self.blockheads[idx]) {
            return Err(PowerError::OutOfReach);
        }
        if pos.y < 1 || pos.y >= self.world.height() as i32 - 1 {
            return Err(PowerError::NotAGenerator);
        }
        let norm = TilePos::new(self.world.wrap_x(pos.x) as i32, pos.y);
        if self.world.tile_at(norm.x, norm.y) != TileId::SteamGenerator {
            return Err(PowerError::NotAGenerator);
        }
        if crate::power::steam_fuel_energy(item).is_none() {
            return Err(PowerError::InvalidFuel(item));
        }
        let px = self.blockheads[idx].x.floor() as i32;
        let py = (self.blockheads[idx].y - 0.1).floor() as i32;
        if !within_reach(&self.world, px, py, norm.x, norm.y, 3) {
            return Err(PowerError::OutOfReach);
        }
        let have = self.blockheads[idx].inventory.count(item);
        if qty == 0 || have < qty {
            return Err(PowerError::InsufficientFuel);
        }
        let gen_state = self.power_grid.steam_generators.entry(norm).or_default();
        let loaded = gen_state.load_fuel(item, qty)?;
        self.blockheads[idx].inventory.consume_item(item, loaded);
        self.blockheads[idx].sanitize_selected_slot();
        self.world.power_dirty = true;
        Ok(loaded)
    }

    pub fn toggle_jetpack_flight(&mut self) -> bool {
        self.try_toggle_jetpack_flight().unwrap_or(false)
    }

    pub fn try_toggle_jetpack_flight(&mut self) -> Result<bool, TransportError> {
        let idx = self.active_blockhead;
        let bh_id = self.blockheads[idx].id;
        if !self.blockheads[idx].activity.can_accept_commands() {
            return Err(TransportError::BlockheadUnavailable);
        }
        if self.transport.vehicle_for_blockhead(bh_id).is_some() {
            return Err(TransportError::InVehicle);
        }
        if self.blockheads[idx].activity == ActivityState::Flying {
            self.blockheads[idx].activity = ActivityState::Idle;
            self.blockheads[idx].active_path.clear();
            return Ok(false);
        }
        if self.blockheads[idx].is_exhausted(&self.rules) {
            return Err(TransportError::BlockheadUnavailable);
        }
        if !self.blockheads[idx].equipment.has_jetpack() {
            return Err(TransportError::NoJetpackEquipped);
        }
        let needs_fuel_item = self.blockheads[idx].jetpack_fuel <= 0.0;
        if needs_fuel_item && self.blockheads[idx].inventory.count(ItemId::Fuel) == 0 {
            return Err(TransportError::OutOfFuel);
        }
        if self.blockheads[idx].activity == ActivityState::RidingElevator {
            if !ensure_clear_of_concealed_elevator(&self.world, &mut self.blockheads[idx]) {
                return Err(TransportError::BlockheadUnavailable);
            }
            self.blockheads[idx].vx = 0.0;
            self.blockheads[idx].vy = 0.0;
        }
        if needs_fuel_item {
            let _ = self.blockheads[idx].inventory.consume_item(ItemId::Fuel, 1);
            self.blockheads[idx].sanitize_selected_slot();
            self.blockheads[idx].jetpack_fuel =
                (self.blockheads[idx].jetpack_fuel + 1.0).min(MAX_JETPACK_FUEL);
        }
        let bh = &mut self.blockheads[idx];
        settle_on_stairs_if_stopping(&self.world, bh);
        bh.clear_queue();
        bh.active_station = None;
        bh.activity = ActivityState::Flying;
        self.sound_queue.push(SoundCue::Jetpack);
        Ok(true)
    }

    pub fn refuel_jetpack(&mut self) -> Result<f32, TransportError> {
        let idx = self.active_blockhead;
        if !self.blockheads[idx].activity.can_accept_commands() {
            return Err(TransportError::BlockheadUnavailable);
        }
        if !self.blockheads[idx].equipment.has_jetpack() {
            return Err(TransportError::NoJetpackEquipped);
        }
        if self.blockheads[idx].jetpack_fuel >= MAX_JETPACK_FUEL {
            return Ok(MAX_JETPACK_FUEL);
        }
        if !self.blockheads[idx].inventory.consume_item(ItemId::Fuel, 1) {
            return Err(TransportError::OutOfFuel);
        }
        self.blockheads[idx].sanitize_selected_slot();
        self.blockheads[idx].jetpack_fuel =
            (self.blockheads[idx].jetpack_fuel + 1.0).min(MAX_JETPACK_FUEL);
        Ok(self.blockheads[idx].jetpack_fuel)
    }

    pub fn board_or_exit_vehicle(&mut self) -> bool {
        self.try_board_or_exit_vehicle().is_ok()
    }

    pub fn try_board_or_exit_vehicle(&mut self) -> Result<VehicleAction, TransportError> {
        let idx = self.active_blockhead;
        let bh_id = self.blockheads[idx].id;
        if !self.blockheads[idx].activity.can_accept_commands()
            || self.is_embedded_in_concealed_elevator(&self.blockheads[idx])
        {
            return Err(TransportError::BlockheadUnavailable);
        }

        // 1. If already aboard a vehicle, dismount cleanly.
        if let Some(action) = self.transport.remove_occupant(bh_id) {
            let bh = &mut self.blockheads[idx];
            bh.clear_queue();
            if aabb_hits_solid(&self.world, bh.x, bh.y) {
                bh.vx = 0.0;
                bh.vy = 0.0;
                eject_from_solid_slab(&self.world, bh);
            }
            let in_water = self
                .world
                .is_water_at(bh.x.floor() as i32, (bh.y - 0.5).floor() as i32);
            bh.activity = if in_water {
                ActivityState::Swimming
            } else {
                ActivityState::Idle
            };
            return Ok(action);
        }

        let bx = self.blockheads[idx].x;
        let by = self.blockheads[idx].y;

        // 2. Board the nearest nearby vehicle with a free seat on a valid surface.
        let mut best_boardable: Option<(usize, f32)> = None;
        let mut nearby_full = false;
        let mut derailed_rail = false;
        let mut beached_boat = false;
        for (v_idx, v) in self.transport.vehicles.iter().enumerate() {
            let Some((dist, status)) = self.vehicle_boardability(&self.blockheads[idx], v) else {
                continue;
            };
            match status {
                VehicleBoardability::Boardable => {
                    if best_boardable.is_none_or(|(_, best_dist)| dist < best_dist) {
                        best_boardable = Some((v_idx, dist));
                    }
                }
                VehicleBoardability::Full => nearby_full = true,
                VehicleBoardability::DerailedRail => derailed_rail = true,
                VehicleBoardability::BeachedBoat => beached_boat = true,
            }
        }
        if let Some((v_idx, _)) = best_boardable {
            let v = &mut self.transport.vehicles[v_idx];
            v.occupants.push(bh_id);
            let vid = v.id;
            let kind = v.kind();
            let vx = v.x;
            let vy = v.y;
            let vfacing = v.facing;
            let bh = &mut self.blockheads[idx];
            bh.clear_queue();
            bh.active_station = None;
            bh.x = vx;
            bh.y = vy;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.facing = vfacing;
            bh.activity = match kind {
                VehicleKind::WoodenBoat => ActivityState::Boating,
                VehicleKind::Handcar | VehicleKind::SteamLocomotive => ActivityState::RidingTrain,
            };
            return Ok(VehicleAction::Boarded {
                vehicle_id: vid,
                kind,
            });
        }
        if nearby_full {
            return Err(TransportError::VehicleFull);
        }
        if derailed_rail {
            return Err(TransportError::RailRequiredForTrain);
        }
        if beached_boat {
            return Err(TransportError::WaterRequiredForBoat);
        }

        // 3. Deploy vehicle from inventory if holding WoodenBoat / Handcar / SteamLocomotive.
        let tx = self.world.wrap_x(bx.floor() as i32) as i32;
        let ty = (by - 0.1).floor() as i32;
        let candidate_item = self.blockheads[idx]
            .selected_item()
            .filter(|i| matches!(i, ItemId::WoodenBoat | ItemId::Handcar | ItemId::SteamLocomotive))
            .or_else(|| {
                [
                    ItemId::SteamLocomotive,
                    ItemId::Handcar,
                    ItemId::WoodenBoat,
                ]
                .into_iter()
                .find(|&it| self.blockheads[idx].inventory.count(it) > 0)
            });

        let Some(vehicle_item) = candidate_item else {
            return Err(TransportError::NoValidVehicleOrSurface);
        };
        if self.transport.vehicles.len() >= MAX_VEHICLES {
            return Err(TransportError::VehicleLimitReached);
        }

        let (kind, spawn_x, spawn_y) = match vehicle_item {
            ItemId::WoodenBoat => {
                let mut found = None;
                for dx in [0_i32, 1, -1] {
                    let cx = self.world.wrap_x(tx + dx) as i32;
                    if let Some(sy) = find_boat_water_surface_y(&self.world, cx, ty) {
                        found = Some((cx as f32 + 0.5, sy as f32 + 0.85));
                        break;
                    }
                }
                let Some((sx, sy)) = found else {
                    return Err(TransportError::WaterRequiredForBoat);
                };
                (VehicleKind::WoodenBoat, sx, sy)
            }
            ItemId::Handcar | ItemId::SteamLocomotive => {
                let mut found = None;
                'rail_search: for dx in [0_i32, 1, -1] {
                    let cx = self.world.wrap_x(tx + dx) as i32;
                    for dy in [0_i32, -1, 1] {
                        let cy = ty + dy;
                        if rail_tile_has_headroom(&self.world, cx, cy) {
                            found = Some((cx as f32 + 0.5, (cy + 1) as f32));
                            break 'rail_search;
                        }
                    }
                }
                let Some((sx, sy)) = found else {
                    return Err(TransportError::RailRequiredForTrain);
                };
                let kind = if vehicle_item == ItemId::Handcar {
                    VehicleKind::Handcar
                } else {
                    VehicleKind::SteamLocomotive
                };
                (kind, sx, sy)
            }
            _ => return Err(TransportError::NoValidVehicleOrSurface),
        };

        self.blockheads[idx].inventory.consume_item(vehicle_item, 1);
        self.blockheads[idx].sanitize_selected_slot();
        let vid = self.transport.allocate_id();
        let mut vehicle = Vehicle::new(vid, kind, spawn_x, spawn_y);
        vehicle.occupants.push(bh_id);
        self.transport.vehicles.push(vehicle);

        let bh = &mut self.blockheads[idx];
        bh.clear_queue();
        bh.active_station = None;
        bh.x = spawn_x;
        bh.y = spawn_y;
        bh.vx = 0.0;
        bh.vy = 0.0;
        bh.activity = match kind {
            VehicleKind::WoodenBoat => ActivityState::Boating,
            VehicleKind::Handcar | VehicleKind::SteamLocomotive => ActivityState::RidingTrain,
        };
        Ok(VehicleAction::Boarded {
            vehicle_id: vid,
            kind,
        })
    }

    fn vehicle_boardability(
        &self,
        bh: &Blockhead,
        vehicle: &Vehicle,
    ) -> Option<(f32, VehicleBoardability)> {
        let dist = self.world.shortest_dx(bh.x, vehicle.x).abs() + (bh.y - vehicle.y).abs();
        if dist > VEHICLE_BOARD_REACH_TILES {
            return None;
        }
        let status = match vehicle.kind() {
            VehicleKind::Handcar | VehicleKind::SteamLocomotive => {
                let valid_rail = vehicle_rail_tile(&self.world, vehicle)
                    .is_some_and(|p| rail_tile_has_headroom(&self.world, p.x, p.y));
                if !valid_rail {
                    VehicleBoardability::DerailedRail
                } else if vehicle.occupants.len() < vehicle.seat_capacity() {
                    VehicleBoardability::Boardable
                } else {
                    VehicleBoardability::Full
                }
            }
            VehicleKind::WoodenBoat => {
                let vtx = self.world.wrap_x(vehicle.x.floor() as i32) as i32;
                let vty = (vehicle.y - 0.1).floor() as i32;
                if !self.world.is_water_at(vtx, vty)
                    || self.world.tile_at(vtx, vty).is_solid()
                    || self.world.tile_at(vtx, vty - 1).is_solid()
                {
                    VehicleBoardability::BeachedBoat
                } else if vehicle.occupants.len() < vehicle.seat_capacity() {
                    VehicleBoardability::Boardable
                } else {
                    VehicleBoardability::Full
                }
            }
        };
        Some((dist, status))
    }

    fn nearest_boardable_vehicle_index(&self, bh: &Blockhead) -> Option<usize> {
        if !bh.activity.can_accept_commands() || self.is_embedded_in_concealed_elevator(bh) {
            return None;
        }
        let mut best: Option<(usize, f32)> = None;
        for (idx, v) in self.transport.vehicles.iter().enumerate() {
            if let Some((dist, VehicleBoardability::Boardable)) = self.vehicle_boardability(bh, v)
                && best.is_none_or(|(_, best_dist)| dist < best_dist)
            {
                best = Some((idx, dist));
            }
        }
        best.map(|(idx, _)| idx)
    }

    pub fn couple_train_car(
        &mut self,
        vehicle_id: VehicleId,
        car_item: ItemId,
    ) -> Result<(), TransportError> {
        let idx = self.active_blockhead;
        if !self.blockheads[idx].activity.can_accept_commands()
            || self.is_embedded_in_concealed_elevator(&self.blockheads[idx])
        {
            return Err(TransportError::BlockheadUnavailable);
        }
        if !matches!(car_item, ItemId::PassengerCar | ItemId::FreightCar) {
            return Err(TransportError::NotALocomotive);
        }
        if self.blockheads[idx].inventory.count(car_item) == 0 {
            return Err(TransportError::NoValidVehicleOrSurface);
        }
        let bx = self.blockheads[idx].x;
        let by = self.blockheads[idx].y;
        let Some(v) = self.transport.vehicle_mut(vehicle_id) else {
            return Err(TransportError::VehicleNotFound);
        };
        if self.world.shortest_dx(bx, v.x).abs() + (by - v.y).abs() > 3.5 {
            return Err(TransportError::VehicleNotFound);
        }
        let VehicleSpec::SteamLocomotive {
            passenger_cars,
            freight_cars,
            cargo,
            ..
        } = &mut v.spec
        else {
            return Err(TransportError::NotALocomotive);
        };
        match car_item {
            ItemId::PassengerCar => {
                if *passenger_cars >= MAX_PASSENGER_CARS {
                    return Err(TransportError::CarLimitReached);
                }
                *passenger_cars += 1;
            }
            ItemId::FreightCar => {
                if *freight_cars >= MAX_FREIGHT_CARS {
                    return Err(TransportError::CarLimitReached);
                }
                *freight_cars += 1;
                cargo.resize((*freight_cars as usize) * FREIGHT_SLOTS_PER_CAR, None);
            }
            _ => return Err(TransportError::NotALocomotive),
        }
        self.blockheads[idx].inventory.consume_item(car_item, 1);
        self.blockheads[idx].sanitize_selected_slot();
        Ok(())
    }

    pub fn refuel_vehicle(
        &mut self,
        vehicle_id: VehicleId,
        item: ItemId,
        qty: u32,
    ) -> Result<f32, TransportError> {
        let idx = self.active_blockhead;
        if !self.blockheads[idx].activity.can_accept_commands() {
            return Err(TransportError::BlockheadUnavailable);
        }
        if self.is_embedded_in_concealed_elevator(&self.blockheads[idx]) {
            return Err(TransportError::OutOfReach);
        }
        let Some(energy_per) = locomotive_fuel_energy(item) else {
            return Err(TransportError::InvalidFuel(item));
        };
        if qty == 0 || self.blockheads[idx].inventory.count(item) < qty {
            return Err(TransportError::OutOfFuel);
        }
        let bx = self.blockheads[idx].x;
        let by = self.blockheads[idx].y;
        let Some(v) = self.transport.vehicle_mut(vehicle_id) else {
            return Err(TransportError::VehicleNotFound);
        };
        if self.world.shortest_dx(bx, v.x).abs() + (by - v.y).abs() > 3.5 {
            return Err(TransportError::OutOfReach);
        }
        let VehicleSpec::SteamLocomotive { fuel, max_fuel, .. } = &mut v.spec else {
            return Err(TransportError::NotALocomotive);
        };
        let room = (*max_fuel - *fuel).max(0.0);
        if room <= 1e-4 {
            return Ok(*fuel);
        }
        let max_useful = (room / energy_per).ceil().max(1.0) as u32;
        let to_consume = qty.min(max_useful);
        *fuel = (*fuel + energy_per * to_consume as f32).min(*max_fuel);
        let new_fuel = *fuel;
        self.blockheads[idx].inventory.consume_item(item, to_consume);
        self.blockheads[idx].sanitize_selected_slot();
        Ok(new_fuel)
    }

    pub fn rename_train_station(
        &mut self,
        pos: TilePos,
        name: String,
    ) -> Result<(), TransportError> {
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.chars().count() > 48 {
            return Err(TransportError::InvalidStationName);
        }
        if pos.y < 1 || pos.y >= self.world.height() as i32 - 1 {
            return Err(TransportError::InvalidTrainStation);
        }
        let norm = TilePos::new(self.world.wrap_x(pos.x) as i32, pos.y);
        if self.world.tile_at(norm.x, norm.y) != TileId::TrainStation {
            return Err(TransportError::InvalidTrainStation);
        }
        self.transport.train_stations.insert(
            norm,
            TrainStationMeta {
                name: trimmed.to_owned(),
            },
        );
        Ok(())
    }

    pub fn dispatch_train_to_station(
        &mut self,
        target_station: TilePos,
    ) -> Result<(), TransportError> {
        let idx = self.active_blockhead;
        let bh_id = self.blockheads[idx].id;
        if target_station.y < 1 || target_station.y >= self.world.height() as i32 - 1 {
            return Err(TransportError::InvalidTrainStation);
        }
        let dest = TilePos::new(self.world.wrap_x(target_station.x) as i32, target_station.y);
        if self.world.tile_at(dest.x, dest.y) != TileId::TrainStation {
            return Err(TransportError::InvalidTrainStation);
        }
        let Some(v_idx) = self.transport.vehicle_index_for_blockhead(bh_id) else {
            return Err(TransportError::NotInTrain);
        };
        if !self.transport.vehicles[v_idx].is_rail_vehicle() {
            return Err(TransportError::NotInTrain);
        }
        if let VehicleSpec::SteamLocomotive { fuel, .. } = &self.transport.vehicles[v_idx].spec
            && *fuel <= 1e-4
        {
            return Err(TransportError::OutOfFuel);
        }

        let Some(rail_pos) = vehicle_rail_tile(&self.world, &self.transport.vehicles[v_idx]) else {
            return Err(TransportError::TrackUnreachable);
        };
        let (cur_tx, cur_ty) = (rail_pos.x, rail_pos.y);
        let rail_caps = MoveCapabilities {
            on_rail: true,
            ..MoveCapabilities::blockhead_default()
        };
        let Some(path) = find_path(&self.world, cur_tx, cur_ty, dest.x, dest.y, 0, rail_caps)
        else {
            return Err(TransportError::TrackUnreachable);
        };
        let reaches_dest = path
            .last()
            .map_or(cur_tx == dest.x && cur_ty == dest.y, |step| {
                self.world.wrap_x(step.x) as i32 == dest.x && step.y == dest.y
            });
        if !reaches_dest {
            return Err(TransportError::TrackUnreachable);
        }
        let v = &mut self.transport.vehicles[v_idx];
        v.rail_path = path;
        if let VehicleSpec::SteamLocomotive {
            target_station: ts, ..
        } = &mut v.spec
        {
            *ts = Some(dest);
        }
        Ok(())
    }

    pub fn train_cargo_transfer(
        &mut self,
        vehicle_id: VehicleId,
        slot_index: usize,
        to_train: bool,
        qty: u32,
    ) -> Result<(), StorageError> {
        if qty == 0 {
            return Err(StorageError::ZeroQuantity);
        }
        let idx = self.active_blockhead;
        if !self.blockheads[idx].activity.can_accept_commands() {
            return Err(StorageError::BlockheadUnavailable);
        }
        if self.is_embedded_in_concealed_elevator(&self.blockheads[idx]) {
            return Err(StorageError::OutOfReach);
        }
        let bx = self.blockheads[idx].x;
        let by = self.blockheads[idx].y;
        let Some(v_idx) = self.transport.vehicles.iter().position(|v| v.id == vehicle_id) else {
            return Err(StorageError::NoActiveChest);
        };
        let vx = self.transport.vehicles[v_idx].x;
        let vy = self.transport.vehicles[v_idx].y;
        if self.world.shortest_dx(bx, vx).abs() + (by - vy).abs() > 3.5 {
            return Err(StorageError::OutOfReach);
        }

        if to_train {
            if slot_index >= self.blockheads[idx].inventory.slots().len() {
                return Err(StorageError::InvalidSlot);
            }
            let Some(src) = self.blockheads[idx].inventory.slot(slot_index) else {
                return Err(StorageError::EmptySlot);
            };
            let take = (src.qty as u32).min(qty) as u16;
            let moving = ItemStack {
                item: src.item,
                qty: take,
                durability: src.durability,
            };
            let mut v_probe = self.transport.vehicles[v_idx].clone();
            if v_probe.add_cargo_stack(moving).is_some() {
                return Err(StorageError::ChestFull);
            }
            let _ = self.blockheads[idx]
                .inventory
                .take_from_slot(slot_index, take as u32);
            self.blockheads[idx].sanitize_selected_slot();
            self.transport.vehicles[v_idx] = v_probe;
            return Ok(());
        }

        let VehicleSpec::SteamLocomotive { cargo, .. } = &mut self.transport.vehicles[v_idx].spec
        else {
            return Err(StorageError::NoActiveChest);
        };
        if slot_index >= cargo.len() {
            return Err(StorageError::InvalidSlot);
        }
        let Some(src) = cargo[slot_index] else {
            return Err(StorageError::EmptySlot);
        };
        let take = (src.qty as u32).min(qty) as u16;
        let moving = ItemStack {
            item: src.item,
            qty: take,
            durability: src.durability,
        };
        let mut inv_probe = self.blockheads[idx].inventory.clone();
        if inv_probe.add_stack(moving).is_some() {
            return Err(StorageError::InventoryFull);
        }
        if let Some(slot) = cargo[slot_index].as_mut() {
            slot.qty = slot.qty.saturating_sub(take);
            if slot.qty == 0 {
                cargo[slot_index] = None;
            }
        }
        self.blockheads[idx].inventory = inv_probe;
        Ok(())
    }

    // =========================================================================
    // TAP & ACTION QUEUE
    // =========================================================================

    fn blockhead_move_capabilities(&self, idx: usize) -> MoveCapabilities {
        let bh = &self.blockheads[idx];
        MoveCapabilities {
            in_boat: bh.activity == ActivityState::Boating,
            on_rail: bh.activity == ActivityState::RidingTrain,
            jetpack_flying: bh.activity == ActivityState::Flying
                && bh.equipment.has_jetpack()
                && bh.jetpack_fuel > 0.0,
            ..MoveCapabilities::blockhead_default()
        }
    }

    pub fn tap_tile(&mut self, tx: i32, ty: i32, mode: TapMode) {
        let idx = self.active_blockhead;
        let bh_id = self.blockheads[idx].id;
        if !self.blockheads[idx].activity.can_accept_commands() {
            return;
        }
        if ty < 1 || ty >= self.world.height() as i32 - 1 {
            return;
        }
        let wx = self.world.wrap_x(tx) as i32;
        let pos = TilePos::new(wx, ty);

        // 1. Check creature feet-to-head AABB hitbox first.
        if mode == TapMode::Action {
            let tap_x = wx as f32 + 0.5;
            let tap_y = ty as f32 + 0.5;
            if let Some(creature) = self
                .creatures
                .iter()
                .find(|c| c.contains_tap(&self.world, tap_x, tap_y, 0.55))
            {
                let cid = creature.id;
                self.enqueue_for(idx, QueuedAction::Attack { creature_id: cid });
                return;
            }
        }

        // 2. Place mode
        if mode == TapMode::Place {
            let Some(item) = self.blockheads[idx].selected_item() else {
                return;
            };
            if item.is_placeable() {
                self.enqueue_for(idx, QueuedAction::Place { pos, item });
            }
            return;
        }

        let tile = self.world.tile_at(wx, ty);

        // 3. Station interaction (holding a Crowbar dismantles mineable stations/portals)
        if let Some(station) = tile.station_kind() {
            let holding_crowbar = self.blockheads[idx]
                .selected_item()
                .and_then(ItemId::tool_spec)
                .is_some_and(|spec| spec.kind == ToolKind::Crowbar);
            if holding_crowbar && self.world.is_mineable_at(pos) {
                self.enqueue_for(idx, QueuedAction::Mine { pos });
                return;
            }
            if station == StationKind::Bed {
                self.enqueue_for(idx, QueuedAction::Sleep { bed_pos: Some(pos) });
            } else {
                self.enqueue_for(idx, QueuedAction::UseStation { pos, station });
            }
            return;
        }

        // 4. Mineable block / flora (enforcing irremovable starter Spawn Portal!)
        if self.world.is_mineable_at(pos) {
            self.enqueue_for(idx, QueuedAction::Mine { pos });
            return;
        }

        // 5. Move to nearest standable/swimmable/flyable/boatable tile
        let caps = self.blockhead_move_capabilities(idx);
        if caps.jetpack_flying {
            self.enqueue_for(idx, QueuedAction::Move { pos });
        } else if caps.in_boat {
            if let Some(surf_y) = find_boat_water_surface_y(&self.world, wx, ty) {
                self.enqueue_for(
                    idx,
                    QueuedAction::Move {
                        pos: TilePos::new(wx, surf_y),
                    },
                );
            } else {
                self.push_event(DomainEvent::TargetUnreachable {
                    blockhead_id: bh_id,
                });
            }
        } else if let Some(target_y) = find_move_target_y(&self.world, wx, ty, caps) {
            self.enqueue_for(
                idx,
                QueuedAction::Move {
                    pos: TilePos::new(wx, target_y),
                },
            );
        } else {
            self.push_event(DomainEvent::TargetUnreachable {
                blockhead_id: bh_id,
            });
        }
    }

    fn enqueue_for(&mut self, bh_idx: usize, action: QueuedAction) {
        let bh = &mut self.blockheads[bh_idx];
        if bh.action_queue.len() >= MAX_ACTION_QUEUE {
            let id = bh.id;
            self.push_event(DomainEvent::ActionQueueFull { blockhead_id: id });
            return;
        }
        if bh.activity.is_sleeping() || bh.activity == ActivityState::Meditating {
            bh.activity = ActivityState::Idle;
        }
        bh.action_queue.push_back(action);
    }

    // =========================================================================
    // SIMULATION STEP LOOP
    // =========================================================================

    pub fn step(&mut self, raw_dt: f32, input: ManualInput) {
        if !raw_dt.is_finite() || raw_dt <= 0.0 {
            return;
        }
        let input = ManualInput {
            dx: if input.dx.is_finite() { input.dx } else { 0.0 },
            dy: if input.dy.is_finite() { input.dy } else { 0.0 },
            jump: input.jump,
            fly_up: input.fly_up,
        };
        let dt = raw_dt.min(0.05);
        self.tick_accum += dt;

        // 1. World time_scale (critical 6x sleep rule across ALL living Blockheads)
        let time_scale = self.time_scale();
        let scaled = dt * time_scale;

        // 2. Advance day clock + daily trade price mean reversion
        let prev_tod = self.time_of_day;
        self.time_of_day = normalize_time_of_day(self.time_of_day + scaled / DAY_DURATION_SECS);
        if self.time_of_day < prev_tod {
            self.counters.days_survived = self.counters.days_survived.saturating_add(1);
            self.trade_economy.mean_revert_day();
            self.push_event(DomainEvent::NewDay {
                day: self.counters.days_survived,
            });
        }

        let day_b = self.day_brightness();
        let axial_tilt = World::season_axial_tilt(self.counters.days_survived, self.time_of_day);

        // 3. Step fluids & flora
        self.fluid_accum += scaled;
        if self.fluid_accum >= 0.25 {
            self.fluid_accum -= 0.25;
            self.world.step_fluid(day_b, axial_tilt, &self.rules, 64);
        }
        self.world
            .step_flora(scaled, day_b, axial_tilt, &self.rules);

        // 3.5 Step Power Grid (wrap-aware circuits, Solar, on-demand zero-waste Steam, Flywheels)
        let active_stations: Vec<TilePos> = self
            .world
            .stations
            .iter()
            .filter(|(_, st)| st.is_drawing_power())
            .map(|(&pos, _)| pos)
            .collect();
        let active_elevator_riders: Vec<TilePos> = self
            .blockheads
            .iter()
            .filter(|bh| {
                bh.activity == ActivityState::RidingElevator
                    || bh
                        .active_path
                        .first()
                        .is_some_and(|s| s.mode == TraversalMode::Elevator)
            })
            .map(|bh| {
                TilePos::new(
                    self.world.wrap_x(bh.x.floor() as i32) as i32,
                    (bh.y - 0.1).floor() as i32,
                )
            })
            .collect();
        let loads = ActivePowerLoads {
            active_stations: &active_stations,
            active_elevator_riders: &active_elevator_riders,
        };
        self.power_grid.step(&mut self.world, day_b, scaled, &loads);

        // 3.6 Step timed station crafting queues (v1.6 2x speed, electric pause/resume, sluice)
        self.step_stations(scaled);

        // 3.7 Step door auto-close timers
        self.step_doors(dt);

        // 3.75 Process tap-to-sail action queues for mounted WoodenBoat drivers
        self.step_mounted_boat_queues(input);

        // 3.8 Step vehicles (Boats, Handcars, Steam Locomotives) & sync riders
        let mut vehicle_sounds = Vec::new();
        self.transport.step_vehicles(
            &self.world,
            &mut self.blockheads,
            self.active_blockhead,
            input,
            dt,
            &mut vehicle_sounds,
        );
        self.sound_queue.extend(vehicle_sounds);

        // 4. Step EVERY Blockhead independently
        let bh_count = self.blockheads.len();
        for idx in 0..bh_count {
            let bh_input = if idx == self.active_blockhead {
                input
            } else {
                ManualInput::default()
            };
            self.step_single_blockhead(idx, dt, time_scale, bh_input, day_b, axial_tilt);
        }

        // Flush any dirty lighting from block edits/fluid/flora
        self.world.flush_dirty_lighting();

        // 5. Step creatures & periodic population-capped respawning
        let c_ctx = CreatureStepContext {
            world: &self.world,
            rules: &self.rules,
            day_brightness: day_b,
            dt: scaled.min(0.25),
        };
        let mut c_events = Vec::new();
        let mut c_sounds = Vec::new();
        let bh_was_on_stairs: Vec<bool> = self
            .blockheads
            .iter()
            .map(|bh| {
                bh.active_path
                    .first()
                    .is_some_and(|step| step.mode == TraversalMode::Stairs)
            })
            .collect();
        step_creatures(
            &c_ctx,
            &mut self.creatures,
            &mut self.blockheads,
            &mut c_events,
            &mut c_sounds,
        );
        for (bh_idx, bh) in self.blockheads.iter_mut().enumerate() {
            if matches!(
                bh.activity,
                ActivityState::Dying | ActivityState::Regenerating
            ) {
                let _ = self.transport.remove_occupant(bh.id);
                if bh.activity == ActivityState::Dying {
                    if bh_was_on_stairs.get(bh_idx).copied().unwrap_or(false) {
                        settle_on_stair_base_if_unsupported(&self.world, bh);
                    }
                    clear_dying_blockhead_from_solid(&self.world, bh);
                }
            }
        }
        self.sound_queue.extend(c_sounds);
        for ev in c_events {
            self.push_event(ev);
        }

        self.respawn_timer += scaled;
        if self.respawn_timer >= RESPAWN_INTERVAL_SECS {
            self.respawn_timer -= RESPAWN_INTERVAL_SECS;
            self.respawn_epoch = self.respawn_epoch.wrapping_add(1);
            step_creature_respawns(
                &self.world,
                &self.rules,
                &self.blockheads,
                &mut self.creatures,
                &mut self.next_creature_id,
                self.respawn_epoch,
            );
        }

        // 6. Step particles
        let world_ref = &self.world;
        for p in &mut self.particles {
            p.life -= dt;
            p.x = world_ref.wrap_x_f32(p.x + p.vx * dt);
            p.y += p.vy * dt;
            p.vy += 12.0 * dt;
        }
        self.particles.retain(|p| p.life > 0.0);

        // 7. Smooth camera follow across wrap seam
        if self.camera_follow_active {
            let active = &self.blockheads[self.active_blockhead];
            let dx = self.world.shortest_dx(self.camera_x, active.x);
            let dy = (active.y - 1.5) - self.camera_y;
            let follow = (dt * 8.0).clamp(0.0, 1.0);
            self.camera_x = self.world.wrap_x_f32(self.camera_x + dx * follow);
            self.camera_y =
                (self.camera_y + dy * follow).clamp(0.0, self.world.height() as f32 - 1.0);
        }
    }

    fn step_doors(&mut self, dt: f32) {
        let keys: Vec<TilePos> = self.world.door_states.keys().copied().collect();
        for pos in keys {
            if !self.world.tile_at(pos.x, pos.y).is_door_or_trapdoor() {
                self.world.door_states.remove(&pos);
                continue;
            }
            let occupied = self.blockheads.iter().any(|bh| {
                bh.activity.is_living() && aabb_overlaps_tile(&self.world, bh.x, bh.y, pos)
            });
            if let Some(ds) = self.world.door_states.get_mut(&pos) {
                if ds.manual_open {
                    ds.open = true;
                    ds.auto_close_timer = 0.0;
                } else if occupied {
                    ds.open = true;
                    ds.auto_close_timer = 0.6;
                } else if ds.open {
                    ds.auto_close_timer = (ds.auto_close_timer - dt).max(0.0);
                    if ds.auto_close_timer <= 0.0 {
                        ds.open = false;
                    }
                }
            }
        }
    }

    fn step_mounted_boat_queues(&mut self, active_input: ManualInput) {
        let bh_count = self.blockheads.len();
        for idx in 0..bh_count {
            let bh_id = self.blockheads[idx].id;
            let is_boat_driver = self
                .transport
                .vehicle_for_blockhead(bh_id)
                .is_some_and(|v| {
                    v.kind() == VehicleKind::WoodenBoat && v.occupants.first() == Some(&bh_id)
                });
            if !is_boat_driver || !self.blockheads[idx].activity.can_accept_commands() {
                continue;
            }
            if idx == self.active_blockhead && active_input.dx.abs() > 0.05 {
                self.blockheads[idx].clear_queue();
                continue;
            }
            if self.blockheads[idx].is_exhausted(&self.rules) {
                self.blockheads[idx].active_path.clear();
                continue;
            }
            let Some(&front) = self.blockheads[idx].action_queue.front() else {
                continue;
            };
            let QueuedAction::Move { pos } = front else {
                self.blockheads[idx].action_queue.pop_front();
                self.blockheads[idx].active_path.clear();
                continue;
            };
            let px = self.world.wrap_x(self.blockheads[idx].x.floor() as i32) as i32;
            let py = (self.blockheads[idx].y - 0.1).floor() as i32;
            let goal_wx = self.world.wrap_x(pos.x) as i32;
            let arrived = py == pos.y
                && self
                    .world
                    .shortest_dx(self.blockheads[idx].x, goal_wx as f32 + 0.5)
                    .abs()
                    < 0.05;
            if arrived {
                self.blockheads[idx].action_queue.pop_front();
                self.blockheads[idx].active_path.clear();
                continue;
            }
            if self.blockheads[idx].active_path.is_empty() {
                if px == goal_wx
                    && py == pos.y
                    && self.world.is_water_at(goal_wx, pos.y)
                    && !self.world.tile_at(goal_wx, pos.y).is_solid()
                    && !self.world.tile_at(goal_wx, pos.y - 1).is_solid()
                {
                    self.blockheads[idx].active_path.push(crate::entities::PathStep {
                        x: goal_wx,
                        y: pos.y,
                        mode: TraversalMode::Boat,
                    });
                    continue;
                }
                let boat_caps = MoveCapabilities {
                    in_boat: true,
                    ..MoveCapabilities::blockhead_default()
                };
                match find_path(&self.world, px, py, pos.x, pos.y, 0, boat_caps) {
                    Some(path) if !path.is_empty() => {
                        self.blockheads[idx].active_path = path;
                    }
                    _ => {
                        self.blockheads[idx].action_queue.pop_front();
                        self.blockheads[idx].active_path.clear();
                        self.push_event(DomainEvent::TargetUnreachable {
                            blockhead_id: bh_id,
                        });
                    }
                }
            }
        }
    }

    fn step_single_blockhead(
        &mut self,
        idx: usize,
        dt: f32,
        time_scale: f32,
        input: ManualInput,
        day_b: f32,
        axial_tilt: f32,
    ) {
        let scaled = dt * time_scale;
        let bh_id = self.blockheads[idx].id;
        let mounted = self.transport.vehicle_for_blockhead(bh_id).is_some();

        if !mounted {
            let exhausted = self.blockheads[idx].is_exhausted(&self.rules);
            let activity = self.blockheads[idx].activity;

            if activity == ActivityState::Flying {
                if exhausted {
                    self.blockheads[idx].activity = ActivityState::Idle;
                    self.blockheads[idx].active_path.clear();
                    halt_horizontal_and_ladder_motion(&self.world, &mut self.blockheads[idx]);
                } else {
                    self.step_jetpack_flight(idx, dt, input);
                }
            } else if activity == ActivityState::RidingElevator && exhausted {
                let bh = &mut self.blockheads[idx];
                bh.vx = 0.0;
                bh.vy = 0.0;
                bh.active_path.clear();
                if ensure_clear_along_elevator_shaft(&self.world, bh, true) {
                    bh.activity = ActivityState::Idle;
                }
            } else {
                let manual_active =
                    input.dx.abs() > 0.05 || input.dy.abs() > 0.05 || input.jump || input.fly_up;

                if manual_active && activity.can_accept_commands() {
                    if exhausted {
                        if matches!(
                            self.blockheads[idx].activity,
                            ActivityState::Mining { .. } | ActivityState::Placing { .. }
                        ) {
                            self.blockheads[idx].activity = ActivityState::Idle;
                        }
                        settle_on_stairs_if_stopping(&self.world, &mut self.blockheads[idx]);
                        halt_horizontal_and_ladder_motion(&self.world, &mut self.blockheads[idx]);
                    } else if self.blockheads[idx].activity == ActivityState::RidingElevator {
                        let bh = &mut self.blockheads[idx];
                        bh.clear_queue();
                        bh.active_station = None;
                        if input.dx.abs() > 0.1 {
                            bh.facing = if input.dx > 0.0 { 1.0 } else { -1.0 };
                            if aabb_hits_solid(&self.world, bh.x, bh.y) {
                                bh.vx = 0.0;
                                bh.vy = 0.0;
                                if ensure_clear_of_concealed_elevator(&self.world, bh) {
                                    bh.activity = ActivityState::Idle;
                                }
                            } else {
                                let speed = bh.effective_move_speed(false);
                                bh.activity = ActivityState::Idle;
                                bh.vx = input.dx.clamp(-1.0, 1.0) * speed;
                                bh.vy = 0.0;
                            }
                        } else {
                            bh.vx = 0.0;
                            bh.vy = if input.dy.abs() > 0.1 {
                                input.dy.clamp(-1.0, 1.0) * ELEVATOR_SPEED
                            } else {
                                0.0
                            };
                        }
                    } else {
                        let bh = &mut self.blockheads[idx];
                        if input.dy <= 0.1 {
                            settle_on_stairs_if_stopping(&self.world, bh);
                        }
                        bh.clear_queue();
                        bh.active_station = None;
                        if bh.activity.is_sleeping()
                            || bh.activity == ActivityState::Meditating
                            || matches!(
                                bh.activity,
                                ActivityState::Crafting { .. }
                                    | ActivityState::Mining { .. }
                                    | ActivityState::Placing { .. }
                            )
                        {
                            bh.activity = ActivityState::Idle;
                        }
                        let mid_tx = bh.x.floor() as i32;
                        let torso_in_water = self
                            .world
                            .is_water_at(mid_tx, (bh.y - 0.5).floor() as i32);
                        let feet_in_water = is_feet_touching_water(&self.world, mid_tx, bh.y);
                        let climbing_water = feet_in_water && (input.dy < -0.1 || input.jump);
                        let in_water = torso_in_water || climbing_water;
                        let speed = bh.effective_move_speed(in_water);
                        bh.vx = input.dx.clamp(-1.0, 1.0) * speed;
                        if input.dx.abs() > 0.05 {
                            bh.facing = if input.dx > 0.0 { 1.0 } else { -1.0 };
                        }
                        let below_row = (bh.y + EPS).floor() as i32;
                        let left_tx = (bh.x - BLOCKHEAD_HALF_W + EPS).floor() as i32;
                        let right_tx = (bh.x + BLOCKHEAD_HALF_W - EPS).floor() as i32;
                        let below_tile = self.world.tile_at(mid_tx, below_row);
                        let on_ladder = is_touching_ladder(&self.world, mid_tx, bh.y)
                            || (input.dy < -0.1
                                && is_climbing_trapdoor_cap(&self.world, mid_tx, bh.y));
                        let descend_one_way = input.dy > 0.1
                            && (is_one_way_floor(below_tile)
                                || has_stair_base_floor(&self.world, left_tx, right_tx, below_row));
                        if in_water {
                            bh.vy = if input.dy.abs() > 0.1 {
                                input.dy.clamp(-1.0, 1.0) * 3.6
                            } else if input.jump {
                                -3.6
                            } else {
                                0.0
                            };
                        } else if on_ladder || descend_one_way {
                            bh.vy = input.dy.clamp(-1.0, 1.0) * 3.6;
                        } else if input.jump && is_grounded(&self.world, bh.x, bh.y) {
                            bh.vy = -8.6;
                        }
                    }
                } else {
                    match activity {
                        ActivityState::Regenerating => {}
                        ActivityState::Dying => {
                            clear_dying_blockhead_from_solid(
                                &self.world,
                                &mut self.blockheads[idx],
                            );
                            halt_horizontal_and_ladder_motion(
                                &self.world,
                                &mut self.blockheads[idx],
                            );
                        }
                        ActivityState::Sleeping { .. } => {
                            halt_horizontal_and_ladder_motion(
                                &self.world,
                                &mut self.blockheads[idx],
                            );
                        }
                        ActivityState::Meditating => {
                            halt_horizontal_and_ladder_motion(
                                &self.world,
                                &mut self.blockheads[idx],
                            );
                            self.blockheads[idx].meditation_timer += scaled;
                            if self.blockheads[idx].meditation_timer >= MEDITATION_CYCLE_SECS {
                                self.blockheads[idx].meditation_timer -= MEDITATION_CYCLE_SECS;
                                self.blockheads[idx].meditation_cycles =
                                    self.blockheads[idx].meditation_cycles.saturating_add(1);
                                let cycle = self.blockheads[idx].meditation_cycles;
                                let reward =
                                    deterministic_meditation_reward(self.world.seed, bh_id, cycle);
                                match reward {
                                    MeditationDrop::TimeCrystals { amount } => {
                                        self.time_crystals =
                                            self.time_crystals.saturating_add(amount);
                                    }
                                    MeditationDrop::Item { item, qty } => {
                                        let rem =
                                            self.blockheads[idx].inventory.add_item(item, qty);
                                        if rem > 0 {
                                            let x = self.blockheads[idx].x;
                                            let y = self.blockheads[idx].y;
                                            self.push_dropped_item_qty(x, y, item, rem);
                                        }
                                    }
                                }
                                self.sound_queue.push(SoundCue::MeditationReward);
                                self.push_event(DomainEvent::MeditationReward {
                                    blockhead_id: bh_id,
                                    reward,
                                });
                            }
                        }
                        _ => {
                            if exhausted {
                                if matches!(
                                    self.blockheads[idx].activity,
                                    ActivityState::Mining { .. } | ActivityState::Placing { .. }
                                ) {
                                    self.blockheads[idx].activity = ActivityState::Idle;
                                }
                                settle_on_stairs_if_stopping(
                                    &self.world,
                                    &mut self.blockheads[idx],
                                );
                                halt_horizontal_and_ladder_motion(
                                    &self.world,
                                    &mut self.blockheads[idx],
                                );
                            } else {
                                self.step_blockhead_queue(idx, dt);
                            }
                        }
                    }
                }
            }

            // Physics (skipped while Regenerating)
            if self.blockheads[idx].activity != ActivityState::Regenerating {
                let exhausted_now = self.blockheads[idx].is_exhausted(&self.rules);
                let manual_dy =
                    if !exhausted_now && self.blockheads[idx].activity.can_accept_commands() {
                        input.dy
                    } else {
                        0.0
                    };
                let mut phys_sounds = Vec::new();
                let mut opened_doors = Vec::new();
                apply_blockhead_physics(
                    &self.world,
                    &mut self.blockheads[idx],
                    dt,
                    manual_dy,
                    &mut phys_sounds,
                    &mut opened_doors,
                );
                self.sound_queue.extend(phys_sounds);
                for dpos in opened_doors {
                    let norm = TilePos::new(self.world.wrap_x(dpos.x) as i32, dpos.y);
                    let ds = self.world.door_states.entry(norm).or_default();
                    ds.open = true;
                    ds.auto_close_timer = 0.6;
                }
            }
        }

        // Physiology
        let was_regenerating = self.blockheads[idx].activity == ActivityState::Regenerating;
        let was_on_stairs = self.blockheads[idx]
            .active_path
            .first()
            .is_some_and(|step| step.mode == TraversalMode::Stairs);
        let old_x = self.blockheads[idx].x;
        let old_y = self.blockheads[idx].y;
        let p_ctx = PhysiologyContext {
            world: &self.world,
            rules: &self.rules,
            day_brightness: day_b,
            axial_tilt,
            dt,
            time_scale,
        };
        let mut p_events = Vec::new();
        let mut p_sounds = Vec::new();
        let dropped = self.blockheads[idx].step_physiology(&p_ctx, &mut p_events, &mut p_sounds);
        self.sound_queue.extend(p_sounds);
        for ev in p_events {
            self.push_event(ev);
        }
        if was_regenerating && self.blockheads[idx].activity == ActivityState::Idle {
            let portal = self.world.spawn_portal_pos();
            place_blockhead_at_portal(&self.world, &mut self.blockheads[idx], portal, 0.0);
        }
        if matches!(
            self.blockheads[idx].activity,
            ActivityState::Dying | ActivityState::Regenerating
        ) {
            let _ = self.transport.remove_occupant(bh_id);
            if self.blockheads[idx].activity == ActivityState::Dying {
                if was_on_stairs {
                    settle_on_stair_base_if_unsupported(&self.world, &mut self.blockheads[idx]);
                }
                clear_dying_blockhead_from_solid(&self.world, &mut self.blockheads[idx]);
            }
        }
        if let Some(stacks) = dropped
            && !stacks.is_empty()
        {
            self.push_dropped_loot_stacks(old_x, old_y, stacks);
        }

        // Dropped loot pickup, fog reveal & immutable depth tracking
        if self.blockheads[idx].activity.can_accept_commands() {
            let bx = self.blockheads[idx].x;
            let by = self.blockheads[idx].y;
            if !self.is_embedded_in_concealed_elevator(&self.blockheads[idx]) {
                let mut discovered_relics = Vec::new();
                for loot in &mut self.dropped_loot {
                    let dist = self.world.shortest_dx(bx, loot.x).abs() + (by - loot.y).abs();
                    if dist <= 1.25 {
                        let mut leftover = Vec::new();
                        for stack in loot.stacks.drain(..) {
                            if stack.item == ItemId::TimeCrystal {
                                self.time_crystals =
                                    self.time_crystals.saturating_add(stack.qty as u32);
                                continue;
                            }
                            let orig_qty = stack.qty;
                            let item = stack.item;
                            match self.blockheads[idx].inventory.add_stack(stack) {
                                None => {
                                    if item.is_relic() {
                                        discovered_relics.push(item);
                                    }
                                }
                                Some(rem) => {
                                    if rem.qty < orig_qty && item.is_relic() {
                                        discovered_relics.push(item);
                                    }
                                    leftover.push(rem);
                                }
                            }
                        }
                        loot.stacks = leftover;
                    }
                }
                self.dropped_loot.retain(|l| !l.stacks.is_empty());
                for relic in discovered_relics {
                    self.push_event(DomainEvent::RelicDiscovered { item: relic });
                }
            }

            let tx = bx.floor() as i32;
            let ty = by.floor() as i32;
            self.world.reveal_circle(tx, ty, 11);

            let depth = self.world.depth_m_at(tx, ty).max(0) as u32;
            self.counters.deepest_depth = self.counters.deepest_depth.max(depth);
        }
    }

    fn step_jetpack_flight(&mut self, idx: usize, dt: f32, input: ManualInput) {
        let bh = &mut self.blockheads[idx];
        if !bh.equipment.has_jetpack() || bh.jetpack_fuel <= 0.0 {
            bh.activity = ActivityState::Idle;
            bh.active_path.clear();
            return;
        }

        let manual_active =
            input.dx.abs() > 0.05 || input.dy.abs() > 0.05 || input.jump || input.fly_up;
        if manual_active {
            bh.clear_queue();
            bh.active_station = None;
            bh.vx = input.dx.clamp(-1.0, 1.0) * JETPACK_SPEED;
            if input.dx.abs() > 0.05 {
                bh.facing = if input.dx > 0.0 { 1.0 } else { -1.0 };
            }
            let vy_input = if input.fly_up || input.jump {
                -1.0
            } else {
                input.dy.clamp(-1.0, 1.0)
            };
            bh.vy = vy_input * JETPACK_SPEED;
        } else {
            self.step_blockhead_queue(idx, dt);
            if self.blockheads[idx].activity != ActivityState::Flying {
                return;
            }
        }

        let bh = &mut self.blockheads[idx];
        let moving = bh.vx.abs() > 0.1 || bh.vy.abs() > 0.1;
        let burn = if moving {
            JETPACK_THRUST_BURN_PER_SEC
        } else {
            JETPACK_HOVER_BURN_PER_SEC
        } * dt;
        bh.jetpack_fuel = (bh.jetpack_fuel - burn).max(0.0);
        bh.jetpack_wear_accum += burn * JETPACK_WEAR_PER_FUEL;

        if bh.jetpack_wear_accum >= 1.0 {
            let wear_pts = bh.jetpack_wear_accum.floor() as u16;
            bh.jetpack_wear_accum -= wear_pts as f32;
            if let Some(broken_item) = bh.equipment.wear_torso_durability(wear_pts) {
                let bh_id = bh.id;
                bh.activity = ActivityState::Idle;
                bh.active_path.clear();
                bh.vy = bh.vy.max(0.0);
                self.sound_queue.push(SoundCue::ToolBreak);
                self.push_event(DomainEvent::ToolBroken {
                    blockhead_id: bh_id,
                    item: broken_item,
                });
                return;
            }
        }

        if self.blockheads[idx].jetpack_fuel <= 0.0 {
            self.blockheads[idx].activity = ActivityState::Idle;
            self.blockheads[idx].active_path.clear();
            self.blockheads[idx].vy = self.blockheads[idx].vy.max(0.0);
        }
    }

    fn step_blockhead_queue(&mut self, idx: usize, dt: f32) {
        self.blockheads[idx].repath_cooldown =
            (self.blockheads[idx].repath_cooldown - dt).max(0.0);

        let Some(&action) = self.blockheads[idx].action_queue.front() else {
            let bh = &mut self.blockheads[idx];
            if bh.activity == ActivityState::Flying {
                bh.vx = 0.0;
                bh.vy = 0.0;
            } else {
                halt_horizontal_and_ladder_motion(&self.world, bh);
            }
            if matches!(
                bh.activity,
                ActivityState::Mining { .. } | ActivityState::Placing { .. }
            ) {
                bh.activity = ActivityState::Idle;
            }
            bh.work_progress = 0.0;
            bh.work_target = None;
            return;
        };

        let (goal_x, goal_y, reach) = match action {
            QueuedAction::Move { pos } => (pos.x, pos.y, 0),
            QueuedAction::Mine { pos }
            | QueuedAction::Place { pos, .. }
            | QueuedAction::UseStation { pos, .. } => (pos.x, pos.y, 2),
            QueuedAction::Sleep { bed_pos } => match bed_pos {
                Some(pos) => (pos.x, pos.y, 1),
                None => (
                    self.blockheads[idx].x.floor() as i32,
                    (self.blockheads[idx].y - 0.1).floor() as i32,
                    0,
                ),
            },
            QueuedAction::Meditate => (
                self.blockheads[idx].x.floor() as i32,
                (self.blockheads[idx].y - 0.1).floor() as i32,
                0,
            ),
            QueuedAction::Attack { creature_id } => {
                let Some(c) = self.creatures.iter().find(|c| c.id == creature_id) else {
                    self.blockheads[idx].action_queue.pop_front();
                    settle_on_stairs_if_stopping(&self.world, &mut self.blockheads[idx]);
                    self.blockheads[idx].active_path.clear();
                    halt_horizontal_and_ladder_motion(&self.world, &mut self.blockheads[idx]);
                    return;
                };
                let weapon = self.blockheads[idx]
                    .inventory
                    .best_weapon_with_preference(self.blockheads[idx].selected_slot);
                let attack_reach = weapon
                    .and_then(|w| w.item.tool_spec())
                    .map_or(2, |spec| spec.attack_reach_tiles as i32);
                (c.x.floor() as i32, (c.y - 0.1).floor() as i32, attack_reach)
            }
        };

        let px = self.blockheads[idx].x.floor() as i32;
        let py = (self.blockheads[idx].y - 0.1).floor() as i32;
        let embedded_in_elevator = self.is_embedded_in_concealed_elevator(&self.blockheads[idx]);
        let requires_clear_position = !matches!(
            action,
            QueuedAction::Sleep { bed_pos: None } | QueuedAction::Meditate
        );
        let mid_stair_transition = requires_clear_position
            && self.blockheads[idx]
                .active_path
                .first()
                .is_some_and(|s| s.mode == TraversalMode::Stairs)
            && !is_grounded(
                &self.world,
                self.blockheads[idx].x,
                self.blockheads[idx].y,
            )
            && {
                let bh = &self.blockheads[idx];
                let left_tx = (bh.x - BLOCKHEAD_HALF_W + EPS).floor() as i32;
                let right_tx = (bh.x + BLOCKHEAD_HALF_W - EPS).floor() as i32;
                let foot_row = (bh.y - EPS).floor() as i32;
                !has_floor_at_row(&self.world, left_tx, right_tx, foot_row + 1)
            };

        if (requires_clear_position && embedded_in_elevator)
            || mid_stair_transition
            || !within_reach(&self.world, px, py, goal_x, goal_y, reach)
        {
            if matches!(
                self.blockheads[idx].activity,
                ActivityState::Mining { .. } | ActivityState::Placing { .. }
            ) {
                self.blockheads[idx].activity = ActivityState::Idle;
            }
            if self.blockheads[idx].active_path.is_empty()
                && self.blockheads[idx].repath_cooldown <= 0.0
            {
                let caps = self.blockhead_move_capabilities(idx);
                let bh_y = self.blockheads[idx].y;
                let repath_y = if caps.can_use_stairs
                    && !caps.jetpack_flying
                    && !caps.in_boat
                    && !caps.on_rail
                    && !is_standable_for(&self.world, px, py, caps)
                    && py > 0
                    && self.world.tile_at(px, py - 1).is_stairs()
                    && bh_y - py as f32 <= STAIR_BASE_SETTLE_MAX_OFFSET
                {
                    (py - 1).max(2)
                } else {
                    py
                };
                let found_path = find_path(&self.world, px, repath_y, goal_x, goal_y, reach, caps)
                    .map(|mut path| {
                        if repath_y != py
                            && path
                                .first()
                                .is_none_or(|step| step.mode != TraversalMode::Stairs)
                        {
                            path.insert(
                                0,
                                PathStep {
                                    x: self.world.wrap_x(px) as i32,
                                    y: repath_y,
                                    mode: TraversalMode::Stairs,
                                },
                            );
                        }
                        path
                    });
                match found_path {
                    Some(path) if !path.is_empty() => {
                        self.blockheads[idx].active_path = path;
                        self.blockheads[idx].repath_cooldown = 0.25;
                    }
                    _ => {
                        let bh_id = self.blockheads[idx].id;
                        self.blockheads[idx].action_queue.pop_front();
                        settle_on_stairs_if_stopping(&self.world, &mut self.blockheads[idx]);
                        if repath_y != py {
                            let _ = settle_on_floating_stair_if_unsupported(
                                &self.world,
                                &mut self.blockheads[idx],
                            );
                        }
                        self.blockheads[idx].active_path.clear();
                        self.blockheads[idx].work_progress = 0.0;
                        self.blockheads[idx].work_target = None;
                        halt_horizontal_and_ladder_motion(&self.world, &mut self.blockheads[idx]);
                        self.push_event(DomainEvent::TargetUnreachable {
                            blockhead_id: bh_id,
                        });
                        return;
                    }
                }
            }
            self.follow_active_path(idx, dt);
            return;
        }

        // Within reach: execute front action
        if self.blockheads[idx].activity == ActivityState::Flying {
            self.blockheads[idx].vx = 0.0;
            self.blockheads[idx].vy = 0.0;
        } else {
            settle_on_stairs_if_stopping(&self.world, &mut self.blockheads[idx]);
            halt_horizontal_and_ladder_motion(&self.world, &mut self.blockheads[idx]);
        }
        self.blockheads[idx].active_path.clear();

        match action {
            QueuedAction::Move { .. } => {
                self.blockheads[idx].action_queue.pop_front();
            }
            QueuedAction::Sleep { bed_pos } => {
                let on_bed = bed_pos.is_some();
                self.blockheads[idx].action_queue.pop_front();
                if self.blockheads[idx].activity == ActivityState::RidingElevator {
                    if !ensure_clear_of_concealed_elevator(&self.world, &mut self.blockheads[idx]) {
                        let bh_id = self.blockheads[idx].id;
                        self.push_event(DomainEvent::TargetUnreachable {
                            blockhead_id: bh_id,
                        });
                        return;
                    }
                    self.blockheads[idx].vy = 0.0;
                }
                self.blockheads[idx].activity = ActivityState::Sleeping { on_bed };
                self.sound_queue.push(SoundCue::Sleep);
            }
            QueuedAction::Meditate => {
                self.blockheads[idx].action_queue.pop_front();
                if self.blockheads[idx].activity == ActivityState::RidingElevator {
                    if !ensure_clear_of_concealed_elevator(&self.world, &mut self.blockheads[idx]) {
                        let bh_id = self.blockheads[idx].id;
                        self.push_event(DomainEvent::TargetUnreachable {
                            blockhead_id: bh_id,
                        });
                        return;
                    }
                    self.blockheads[idx].vy = 0.0;
                }
                self.blockheads[idx].activity = ActivityState::Meditating;
                self.sound_queue.push(SoundCue::Meditate);
            }
            QueuedAction::UseStation { pos, station } => {
                self.blockheads[idx].action_queue.pop_front();
                if self.is_embedded_in_concealed_elevator(&self.blockheads[idx]) {
                    let bh_id = self.blockheads[idx].id;
                    self.push_event(DomainEvent::TargetUnreachable {
                        blockhead_id: bh_id,
                    });
                    return;
                }
                let norm = TilePos::new(self.world.wrap_x(pos.x) as i32, pos.y);
                self.blockheads[idx].active_station = Some(ActiveStation {
                    kind: station,
                    pos: norm,
                });
                if station != StationKind::Chest && station != StationKind::Bed {
                    self.world.ensure_station(norm, station);
                    self.collect_station_outputs(idx, norm);
                }
                let bh_id = self.blockheads[idx].id;
                self.push_event(DomainEvent::StationOpened {
                    blockhead_id: bh_id,
                    station,
                });
            }
            QueuedAction::Place { pos, item } => {
                self.execute_place(idx, pos, item);
            }
            QueuedAction::Mine { pos } => {
                self.execute_mine(idx, pos, dt);
            }
            QueuedAction::Attack { creature_id } => {
                self.execute_attack(idx, creature_id, dt);
            }
        }
    }

    fn follow_active_path(&mut self, idx: usize, dt: f32) {
        let bh = &mut self.blockheads[idx];
        let Some(&step) = bh.active_path.first() else {
            halt_horizontal_and_ladder_motion(&self.world, bh);
            return;
        };
        let is_final_step = bh.active_path.len() == 1;
        let target_x = step.x as f32 + 0.5;
        let target_y = step.y as f32 + 1.0;
        let dx = self.world.shortest_dx(bh.x, target_x);
        let dy = target_y - bh.y;

        if dx.abs() < 0.22 && dy.abs() < 0.30 {
            bh.active_path.remove(0);
            let next_is_stairs = bh
                .active_path
                .first()
                .is_some_and(|s| s.mode == TraversalMode::Stairs);
            let next_is_ladder = bh
                .active_path
                .first()
                .is_some_and(|s| s.mode == TraversalMode::Ladder);
            let next_is_swim = bh
                .active_path
                .first()
                .is_some_and(|s| s.mode == TraversalMode::Swim);
            let next_is_elevator = bh
                .active_path
                .first()
                .is_some_and(|s| s.mode == TraversalMode::Elevator);
            if bh.active_path.is_empty() {
                if bh.activity == ActivityState::Flying {
                    bh.vx = 0.0;
                    bh.vy = 0.0;
                } else {
                    halt_horizontal_and_ladder_motion(&self.world, bh);
                }
            }
            if step.mode == TraversalMode::Elevator && !next_is_elevator {
                if !aabb_hits_solid(&self.world, target_x, target_y) {
                    bh.x = self.world.wrap_x_f32(target_x);
                    bh.y = target_y;
                    bh.vy = 0.0;
                    if bh.activity == ActivityState::RidingElevator {
                        bh.activity = ActivityState::Idle;
                    }
                } else {
                    bh.vx = 0.0;
                    bh.vy = 0.0;
                    bh.active_path.clear();
                    if ensure_clear_of_concealed_elevator(&self.world, bh)
                        && bh.activity == ActivityState::RidingElevator
                    {
                        bh.activity = ActivityState::Idle;
                    }
                }
            } else if step.mode == TraversalMode::Stairs && !next_is_stairs {
                if !aabb_hits_solid(&self.world, bh.x, target_y) {
                    bh.y = target_y;
                }
                bh.vy = 0.0;
            } else if step.mode == TraversalMode::Ladder && !next_is_ladder {
                if dy < 0.0 && !aabb_hits_solid(&self.world, bh.x, target_y) {
                    bh.y = target_y;
                }
                bh.vy = 0.0;
            } else if step.mode == TraversalMode::Swim
                && !next_is_swim
                && dy < 0.0
                && !aabb_hits_solid(&self.world, bh.x, target_y)
            {
                bh.y = target_y;
                bh.vy = 0.0;
            }
            return;
        }

        if step.mode == TraversalMode::Fly {
            if dx.abs() > 0.04 {
                bh.facing = if dx > 0.0 { 1.0 } else { -1.0 };
            }
            let dist = (dx * dx + dy * dy).sqrt().max(0.001);
            let max_s = JETPACK_SPEED.min(dist / dt.max(EPS));
            bh.vx = (dx / dist) * max_s;
            bh.vy = (dy / dist) * max_s;
            return;
        }

        if step.mode == TraversalMode::Elevator {
            let cur_tx = self.world.wrap_x(bh.x.floor() as i32) as i32;
            let shaft_powered = self.world.elevator_powered_at(step.x, step.y)
                || aabb_y_row_range(bh.y).any(|row| self.world.elevator_powered_at(cur_tx, row));
            if !shaft_powered {
                bh.active_path.clear();
                bh.vx = 0.0;
                bh.vy = 0.0;
                if ensure_clear_along_elevator_shaft(&self.world, bh, false)
                    && bh.activity == ActivityState::RidingElevator
                {
                    bh.activity = ActivityState::Idle;
                }
                return;
            }
            if !fits_elevator_step(
                &self.world,
                step.x,
                step.y,
                MoveCapabilities::blockhead_default(),
            ) {
                bh.vx = 0.0;
                bh.vy = 0.0;
                bh.active_path.clear();
                if aabb_hits_solid(&self.world, bh.x, bh.y) {
                    if ensure_clear_of_concealed_elevator(&self.world, bh)
                        && bh.activity == ActivityState::RidingElevator
                    {
                        bh.activity = ActivityState::Idle;
                    }
                } else if bh.activity == ActivityState::RidingElevator {
                    bh.activity = ActivityState::Idle;
                }
                return;
            }
            bh.activity = ActivityState::RidingElevator;
            let align_speed = 6.0_f32.min(dx.abs() / dt.max(EPS));
            bh.vx = if dx.abs() > 0.02 {
                dx.signum() * align_speed
            } else {
                0.0
            };
            let elev_step = ELEVATOR_SPEED.min(dy.abs() / dt.max(EPS));
            bh.vy = if dy.abs() > 0.02 {
                dy.signum() * elev_step
            } else {
                0.0
            };
            self.sound_queue.push(SoundCue::Elevator);
            return;
        }

        if bh.activity == ActivityState::RidingElevator
            && !aabb_hits_solid(&self.world, bh.x, bh.y)
        {
            bh.activity = ActivityState::Idle;
            bh.vy = 0.0;
        }

        let mid_tx = bh.x.floor() as i32;
        let torso_in_water = self
            .world
            .is_water_at(mid_tx, (bh.y - 0.5).floor() as i32);
        let feet_in_water = is_feet_touching_water(&self.world, mid_tx, bh.y);
        let ascending_water = feet_in_water
            && dy < 0.0
            && matches!(step.mode, TraversalMode::Swim | TraversalMode::StepUp);
        let in_water = torso_in_water || ascending_water;
        let speed = bh.effective_move_speed(in_water);

        if step.mode == TraversalMode::Stairs {
            if dx.abs() > 0.04 {
                bh.facing = if dx > 0.0 { 1.0 } else { -1.0 };
            }
            let dist = (dx * dx + dy * dy).sqrt().max(0.001);
            bh.vx = (dx / dist) * speed;
            bh.vy = (dy / dist) * speed;
            return;
        }

        let clamp_approach = matches!(
            step.mode,
            TraversalMode::Drop | TraversalMode::Ladder | TraversalMode::Swim
        ) || is_final_step;
        if dx.abs() > 0.04 {
            bh.facing = if dx > 0.0 { 1.0 } else { -1.0 };
            let eff_speed = if clamp_approach {
                speed.min(dx.abs() / dt.max(EPS))
            } else {
                speed
            };
            bh.vx = bh.facing * eff_speed;
        } else {
            bh.vx = 0.0;
        }

        let below_tile = self.world.tile_at(mid_tx, (bh.y + EPS).floor() as i32);
        let on_ladder = is_touching_ladder(&self.world, mid_tx, bh.y)
            || (step.mode == TraversalMode::Ladder
                && dy > 0.0
                && (below_tile.is_trapdoor() || below_tile.is_climbable()))
            || (step.mode == TraversalMode::Ladder
                && dy < 0.0
                && is_climbing_trapdoor_cap(&self.world, mid_tx, bh.y));
        if in_water || on_ladder {
            bh.vy = if ascending_water && step.mode == TraversalMode::StepUp {
                -3.6
            } else {
                dy.clamp(-1.0, 1.0) * 3.6
            };
        } else if dy < -0.55 && is_grounded(&self.world, bh.x, bh.y) {
            bh.vy = -8.4;
        }
    }

    fn execute_place(&mut self, idx: usize, pos: TilePos, item: ItemId) {
        self.blockheads[idx].action_queue.pop_front();
        self.blockheads[idx].work_progress = 0.0;
        self.blockheads[idx].work_target = None;
        if self.is_embedded_in_concealed_elevator(&self.blockheads[idx]) {
            let bh_id = self.blockheads[idx].id;
            self.push_event(DomainEvent::TargetUnreachable {
                blockhead_id: bh_id,
            });
            return;
        }
        if matches!(
            self.blockheads[idx].activity,
            ActivityState::Mining { .. } | ActivityState::Placing { .. }
        ) {
            self.blockheads[idx].activity = ActivityState::Idle;
        }
        if self.blockheads[idx].inventory.count(item) == 0 {
            return;
        }
        let norm = TilePos::new(self.world.wrap_x(pos.x) as i32, pos.y);

        // 1. Empty bucket filling from Water or OilDeposit
        if item == ItemId::EmptyBucket {
            let cur = self.world.tile_at(norm.x, norm.y);
            let filled = if self.world.is_water_at(norm.x, norm.y) {
                Some(ItemId::WaterBucket)
            } else if cur == TileId::OilDeposit {
                Some(ItemId::OilBucket)
            } else {
                None
            };
            if let Some(target_bucket) = filled {
                let mut probe = self.blockheads[idx].inventory.clone();
                probe.consume_item(ItemId::EmptyBucket, 1);
                if probe.add_item(target_bucket, 1) == 0 {
                    self.blockheads[idx].inventory = probe;
                    self.blockheads[idx].sanitize_selected_slot();
                    self.sound_queue.push(SoundCue::Splash);
                }
            }
            return;
        }

        // 2. Backwall placement
        if let Some(bw) = item.place_backwall() {
            if self.world.backwall_at(norm.x, norm.y) != bw
                && self.blockheads[idx].inventory.consume_item(item, 1)
            {
                self.blockheads[idx].sanitize_selected_slot();
                self.world.set_backwall(norm.x, norm.y, bw);
                self.sound_queue.push(SoundCue::Place);
            }
            return;
        }

        // 3. Vehicle placement via Place mode
        if matches!(
            item,
            ItemId::WoodenBoat | ItemId::Handcar | ItemId::SteamLocomotive
        ) {
            if self.transport.vehicles.len() >= MAX_VEHICLES {
                return;
            }
            let spawned = match item {
                ItemId::WoodenBoat => find_boat_water_surface_y(&self.world, norm.x, norm.y)
                    .map(|sy| (VehicleKind::WoodenBoat, norm.x as f32 + 0.5, sy as f32 + 0.85)),
                ItemId::Handcar => rail_tile_has_headroom(&self.world, norm.x, norm.y).then_some((
                    VehicleKind::Handcar,
                    norm.x as f32 + 0.5,
                    (norm.y + 1) as f32,
                )),
                ItemId::SteamLocomotive => {
                    rail_tile_has_headroom(&self.world, norm.x, norm.y).then_some((
                        VehicleKind::SteamLocomotive,
                        norm.x as f32 + 0.5,
                        (norm.y + 1) as f32,
                    ))
                }
                _ => None,
            };
            if let Some((kind, vx, vy)) = spawned
                && self.blockheads[idx].inventory.consume_item(item, 1)
            {
                self.blockheads[idx].sanitize_selected_slot();
                let vid = self.transport.allocate_id();
                self.transport
                    .vehicles
                    .push(Vehicle::new(vid, kind, vx, vy));
                self.sound_queue.push(SoundCue::Place);
            }
            return;
        }

        // 4. Plant/crop placement
        if let Some(species) = item.plant_species() {
            if self.world.try_plant(norm.x, norm.y, species).is_ok()
                && self.blockheads[idx].inventory.consume_item(item, 1)
            {
                self.blockheads[idx].sanitize_selected_slot();
                self.sound_queue.push(SoundCue::Place);
            }
            return;
        }

        // 5. Copper Wire placement (supports coexistence inside/behind solid blocks & stations!)
        if item == ItemId::CopperWire {
            if self.world.has_wire_at(norm.x, norm.y) {
                return;
            }
            if self.blockheads[idx].inventory.consume_item(item, 1) {
                self.blockheads[idx].sanitize_selected_slot();
                if self.world.tile_at(norm.x, norm.y) == TileId::Air {
                    self.world.edit_tile(norm.x, norm.y, TileId::CopperWire);
                }
                self.world.set_wire_at(norm.x, norm.y, true);
                self.sound_queue.push(SoundCue::Place);
            }
            return;
        }

        // 6. Elevator Shaft placement (supports concealed shafts behind solid foreground blocks!)
        if item == ItemId::ElevatorShaft {
            if self.world.has_elevator_shaft_at(norm.x, norm.y) {
                return;
            }
            let cur = self.world.tile_at(norm.x, norm.y);
            if (cur == TileId::Air || cur == TileId::CopperWire || cur.is_solid())
                && self.blockheads[idx].inventory.consume_item(item, 1)
            {
                self.blockheads[idx].sanitize_selected_slot();
                if cur == TileId::Air || cur == TileId::CopperWire {
                    self.world.edit_tile(norm.x, norm.y, TileId::ElevatorShaft);
                }
                self.world.set_elevator_shaft_at(norm.x, norm.y, true);
                self.sound_queue.push(SoundCue::Place);
            }
            return;
        }

        let Some(mut tile) = item.place_tile() else {
            return;
        };

        // Portal Chest Custom Rules enforcement: automatically place GoldChest instead.
        if tile == TileId::PortalChest && self.rules.is_custom() {
            tile = TileId::GoldChest;
        }

        let cur = self.world.tile_at(norm.x, norm.y);
        let replaceable = matches!(
            cur,
            TileId::Air | TileId::Water | TileId::CopperWire | TileId::ElevatorShaft
        );
        if !replaceable {
            return;
        }
        if tile.is_solid()
            && self.blockheads.iter().any(|bh| {
                bh.activity != ActivityState::Regenerating
                    && aabb_overlaps_tile(&self.world, bh.x, bh.y, norm)
            })
        {
            return;
        }

        if self.blockheads[idx].inventory.consume_item(item, 1) {
            self.blockheads[idx].sanitize_selected_slot();
            let had_wire = self.world.has_wire_at(norm.x, norm.y);
            let had_shaft = self.world.has_elevator_shaft_at(norm.x, norm.y);
            self.world.edit_tile(norm.x, norm.y, tile);
            if had_wire {
                self.world.set_wire_at(norm.x, norm.y, true);
            }
            if had_shaft {
                self.world.set_elevator_shaft_at(norm.x, norm.y, true);
            }
            if let Some(chest_kind) = ChestKind::from_tile(tile)
                && chest_kind != ChestKind::Portal
            {
                self.world
                    .chests
                    .entry(norm)
                    .or_insert_with(|| ChestState::new(chest_kind));
            }
            if let Some(station) = tile.station_kind() {
                if station != StationKind::Chest && station != StationKind::Bed {
                    self.world.ensure_station(norm, station);
                }
                let tier = compute_bench_tier(station, 1);
                self.counters.bench_tier = self.counters.bench_tier.max(tier).min(MAX_BENCH_TIER);
            }
            if tile.is_rail() {
                sync_rail_orientations_around(&mut self.world, norm.x, norm.y);
            }
            self.sound_queue.push(SoundCue::Place);
        }
    }

    fn execute_mine(&mut self, idx: usize, pos: TilePos, dt: f32) {
        let norm = TilePos::new(self.world.wrap_x(pos.x) as i32, pos.y);
        let tile = self.world.tile_at(norm.x, norm.y);
        if !self.world.is_mineable_at(norm) {
            self.blockheads[idx].action_queue.pop_front();
            self.blockheads[idx].work_progress = 0.0;
            self.blockheads[idx].work_target = None;
            if matches!(
                self.blockheads[idx].activity,
                ActivityState::Mining { .. } | ActivityState::Placing { .. }
            ) {
                self.blockheads[idx].activity = ActivityState::Idle;
            }
            return;
        }

        let px = self.blockheads[idx].x.floor() as i32;
        let py = (self.blockheads[idx].y - 0.1).floor() as i32;
        if self.is_embedded_in_concealed_elevator(&self.blockheads[idx])
            || !within_reach(&self.world, px, py, norm.x, norm.y, 2)
        {
            let bh_id = self.blockheads[idx].id;
            self.blockheads[idx].action_queue.pop_front();
            self.blockheads[idx].active_path.clear();
            self.blockheads[idx].work_progress = 0.0;
            self.blockheads[idx].work_target = None;
            halt_horizontal_and_ladder_motion(&self.world, &mut self.blockheads[idx]);
            self.push_event(DomainEvent::TargetUnreachable {
                blockhead_id: bh_id,
            });
            return;
        }

        let bh = &mut self.blockheads[idx];
        if bh.activity == ActivityState::RidingElevator {
            bh.vy = 0.0;
        }
        if bh.activity != ActivityState::Flying {
            bh.activity = ActivityState::Mining {
                tx: norm.x,
                ty: norm.y,
            };
        }
        let dx = self.world.shortest_dx(bh.x, norm.x as f32 + 0.5);
        if dx.abs() > 0.05 {
            bh.facing = if dx > 0.0 { 1.0 } else { -1.0 };
        }

        if bh.work_target != Some(norm) {
            bh.work_target = Some(norm);
            bh.work_progress = 0.0;
        }

        let tool = bh
            .inventory
            .best_mining_tool_with_preference(tile, bh.selected_slot);
        let used_crowbar = tool.is_some_and(|t| {
            t.item
                .tool_spec()
                .is_some_and(|s| s.kind == ToolKind::Crowbar)
        });
        let effective_hardness = if tile.is_rail() && !used_crowbar {
            tile.hardness() * 2.0
        } else {
            tile.hardness()
        };

        let speed = tool.map_or(1.0, |t| t.mining_speed);
        let eff_speed = bh.effective_work_speed(speed);
        let prev_step = (bh.work_progress * 4.0).floor() as i32;
        bh.work_progress += (dt * eff_speed) / effective_hardness.max(0.1);
        bh.swing_phase += dt * 11.0;
        let cur_step = (bh.work_progress * 4.0).floor() as i32;

        if cur_step > prev_step {
            let cue = if tile.is_wood() || tile.is_foliage() {
                SoundCue::MineWood
            } else {
                SoundCue::MineStone
            };
            self.sound_queue.push(cue);
            self.particles.push(Particle {
                x: norm.x as f32 + 0.5,
                y: norm.y as f32 + 0.5,
                vx: bh.facing * -1.4,
                vy: -2.4,
                life: 0.35,
                max_life: 0.35,
                color: [0.76, 0.72, 0.64],
                size: 0.16,
            });

            // Genuine tool durability wear with seamless fallback preserving work_progress.
            if let Some(selected) = tool
                && let ToolWearResult::Broken { item } = bh.inventory.wear_tool(selected.slot, 1)
            {
                if bh.selected_slot == Some(selected.slot) {
                    bh.selected_slot = None;
                }
                bh.sanitize_selected_slot();
                let bh_id = bh.id;
                self.sound_queue.push(SoundCue::ToolBreak);
                self.push_event(DomainEvent::ToolBroken {
                    blockhead_id: bh_id,
                    item,
                });
            }
        }

        if self.blockheads[idx].work_progress >= 1.0 {
            let flora_drops = self.world.harvest_flora_at(norm.x, norm.y);
            let mut drops = if !flora_drops.is_empty() {
                flora_drops
            } else {
                self.world.edit_tile(norm.x, norm.y, TileId::Air);
                tile.drop_item().into_iter().collect()
            };

            // Wire & concealed elevator shaft reveal/removal semantics (zero orphaned flags in Air!)
            if tile == TileId::CopperWire {
                self.world.set_wire_at(norm.x, norm.y, false);
            } else if tile == TileId::ElevatorShaft {
                self.world.set_elevator_shaft_at(norm.x, norm.y, false);
            }
            if self.world.tile_at(norm.x, norm.y) == TileId::Air
                && self.world.fluid_level_at(norm.x, norm.y) == 0
            {
                if self.world.has_elevator_shaft_at(norm.x, norm.y) {
                    self.world.edit_tile(norm.x, norm.y, TileId::ElevatorShaft);
                } else if self.world.has_wire_at(norm.x, norm.y) {
                    self.world.edit_tile(norm.x, norm.y, TileId::CopperWire);
                }
            }

            // Crowbar clean rail removal vs rail destruction without Crowbar
            if tile.is_rail() {
                if !used_crowbar {
                    drops.clear();
                }
                if tile == TileId::TrainStation {
                    self.transport.train_stations.remove(&norm);
                }
                sync_rail_orientations_around(&mut self.world, norm.x, norm.y);
                self.transport
                    .dismount_vehicles_on_tile(&self.world, norm, &mut self.blockheads);
                for bh in &mut self.blockheads {
                    if bh.activity == ActivityState::Idle
                        && aabb_hits_solid(&self.world, bh.x, bh.y)
                    {
                        bh.vx = 0.0;
                        bh.vy = 0.0;
                        eject_from_solid_slab(&self.world, bh);
                    }
                }
            }

            // Door state cleanup
            if tile.is_door_or_trapdoor() {
                self.world.door_states.remove(&norm);
            }

            // Chest break: drop all contained items into dropped_loot (PortalChest contents stay shared)
            if matches!(
                tile,
                TileId::WoodChest | TileId::GoldChest | TileId::TreasureChest
            ) && let Some(mut chest) = self.world.chests.remove(&norm)
            {
                let stacks = chest.drain_all();
                self.push_dropped_loot_stacks(norm.x as f32 + 0.5, norm.y as f32 + 0.5, stacks);
            }

            // Station break: refund active/queued crafts, drop completed outputs & reset crafting state
            if tile.station_kind().is_some() {
                let mut canceled_owners = Vec::new();
                if let Some(st) = self.world.stations.remove(&norm) {
                    let drop_x = norm.x as f32 + 0.5;
                    let drop_y = norm.y as f32 + 0.5;
                    self.push_dropped_loot_stacks(drop_x, drop_y, st.completed_outputs);

                    let mut canceled_jobs = Vec::new();
                    if let Some(job) = st.active_job {
                        canceled_jobs.push((job.owner, job.recipe_id));
                    }
                    for queued in st.queue {
                        canceled_jobs.push((queued.owner, queued.recipe_id));
                    }
                    let mut refund_overflow = Vec::new();
                    for (owner, recipe_id) in canceled_jobs {
                        canceled_owners.push(owner);
                        if let Some(recipe) = find_recipe(&recipe_id) {
                            self.time_crystals = self.time_crystals.saturating_add(recipe.tc_cost);
                            let owner_idx = self.blockheads.iter().position(|b| b.id == owner);
                            for ing in recipe.inputs {
                                let item = if ing.item == ItemId::PortalChest && self.rules.is_custom()
                                {
                                    ItemId::GoldChest
                                } else {
                                    ing.item
                                };
                                let rem = if let Some(oi) = owner_idx {
                                    self.blockheads[oi].inventory.add_item(item, ing.qty)
                                } else {
                                    ing.qty
                                };
                                if rem > 0 {
                                    refund_overflow.extend(split_item_qty_into_stacks(item, rem));
                                }
                            }
                        }
                    }
                    self.push_dropped_loot_stacks(drop_x, drop_y, refund_overflow);
                }
                if tile == TileId::TradePortal {
                    self.trade_economy.portals.remove(&norm);
                }
                for bh in &mut self.blockheads {
                    let was_at_station = bh.active_station.is_some_and(|st| st.pos == norm);
                    if was_at_station {
                        bh.active_station = None;
                    }
                    if (was_at_station || canceled_owners.contains(&bh.id))
                        && matches!(bh.activity, ActivityState::Crafting { .. })
                    {
                        let other_station = self
                            .world
                            .stations
                            .values()
                            .find(|st| st.active_job.as_ref().is_some_and(|j| j.owner == bh.id))
                            .map(|st| st.kind);
                        bh.activity = match other_station {
                            Some(station) => ActivityState::Crafting { station },
                            None => ActivityState::Idle,
                        };
                    }
                }
            }

            // Power device break: drop stored Steam Generator fuel
            if matches!(tile, TileId::SteamGenerator | TileId::Flywheel) {
                let fuel_drops = self.power_grid.handle_tile_mined(&self.world, norm);
                self.push_dropped_loot_stacks(
                    norm.x as f32 + 0.5,
                    norm.y as f32 + 0.5,
                    fuel_drops,
                );
            }

            // Apply specialized tool multipliers & Gold tool bonus drops
            if let Some(selected) = tool
                && let Some(spec) = selected.item.tool_spec()
            {
                if tile.is_ore() && spec.ore_yield_multiplier > 1 {
                    for drop in &mut drops {
                        drop.qty = drop.qty.saturating_mul(spec.ore_yield_multiplier);
                    }
                }
                if tile.is_foliage() && spec.foliage_yield_multiplier > 1 {
                    for drop in &mut drops {
                        drop.qty = drop.qty.saturating_mul(spec.foliage_yield_multiplier);
                    }
                }
                if spec.gold_bonus_drops
                    && ((spec.kind == ToolKind::Pickaxe && tile.is_rock())
                        || (spec.kind == ToolKind::Spade && tile.is_soil()))
                    && let Some(bonus) =
                        gold_tool_bonus_drop(self.world.seed, norm, self.counters.blocks_mined)
                {
                    drops.push(bonus);
                }
            }

            // Deterministic survival Flint bonus drop from mining Dirt or Gravel
            if let Some(flint_drop) =
                flint_bonus_drop(self.world.seed, norm, self.counters.blocks_mined, tile)
            {
                drops.push(flint_drop);
            }

            let bx = self.blockheads[idx].x;
            let by = self.blockheads[idx].y;
            let bh_id = self.blockheads[idx].id;
            for drop in drops {
                if drop.item == ItemId::TimeCrystal {
                    self.time_crystals = self.time_crystals.saturating_add(drop.qty);
                    continue;
                }
                let rem = self.blockheads[idx].inventory.add_item(drop.item, drop.qty);
                if rem > 0 {
                    self.push_dropped_item_qty(bx, by, drop.item, rem);
                    self.push_event(DomainEvent::InventoryFull {
                        blockhead_id: bh_id,
                    });
                }
            }

            self.counters.blocks_mined = self.counters.blocks_mined.saturating_add(1);
            if !self.rules.no_energy_drain() {
                self.blockheads[idx].stats.energy =
                    (self.blockheads[idx].stats.energy - 0.85).max(0.0);
            }
            self.blockheads[idx].action_queue.pop_front();
            self.blockheads[idx].work_progress = 0.0;
            self.blockheads[idx].work_target = None;
            if self.blockheads[idx].activity != ActivityState::Flying {
                self.blockheads[idx].activity = ActivityState::Idle;
            }
            self.sound_queue.push(SoundCue::Break);
        }
    }

    fn execute_attack(&mut self, idx: usize, creature_id: CreatureId, dt: f32) {
        if self.is_embedded_in_concealed_elevator(&self.blockheads[idx]) {
            let bh_id = self.blockheads[idx].id;
            self.blockheads[idx].action_queue.pop_front();
            self.blockheads[idx].active_path.clear();
            self.blockheads[idx].work_progress = 0.0;
            halt_horizontal_and_ladder_motion(&self.world, &mut self.blockheads[idx]);
            self.push_event(DomainEvent::TargetUnreachable {
                blockhead_id: bh_id,
            });
            return;
        }
        let Some(c_idx) = self.creatures.iter().position(|c| c.id == creature_id) else {
            self.blockheads[idx].action_queue.pop_front();
            self.blockheads[idx].work_progress = 0.0;
            return;
        };

        let bh = &mut self.blockheads[idx];
        let dx = self.world.shortest_dx(bh.x, self.creatures[c_idx].x);
        if dx.abs() > 0.05 {
            bh.facing = if dx > 0.0 { 1.0 } else { -1.0 };
        }
        bh.work_progress += dt * 2.2;
        bh.swing_phase += dt * 12.0;

        if bh.work_progress >= 1.0 {
            bh.work_progress = 0.0;
            let weapon = bh.inventory.best_weapon_with_preference(bh.selected_slot);
            let mut dmg = weapon.map_or(6.0, |w| w.attack_damage);

            if let Some(selected) = weapon {
                if selected
                    .item
                    .tool_spec()
                    .is_some_and(|spec| spec.requires_ammo)
                {
                    if bh.inventory.consume_item(ItemId::PoisonArrow, 1) {
                        dmg += 12.0;
                    } else if !bh.inventory.consume_item(ItemId::Arrow, 1) {
                        dmg = 6.0;
                    }
                    bh.sanitize_selected_slot();
                }
                if let ToolWearResult::Broken { item } = bh.inventory.wear_tool(selected.slot, 1) {
                    if bh.selected_slot == Some(selected.slot) {
                        bh.selected_slot = None;
                    }
                    bh.sanitize_selected_slot();
                    let bh_id = bh.id;
                    self.sound_queue.push(SoundCue::ToolBreak);
                    self.push_event(DomainEvent::ToolBroken {
                        blockhead_id: bh_id,
                        item,
                    });
                }
            }

            self.creatures[c_idx].hp -= dmg;
            self.creatures[c_idx].hurt_flash = 0.25;
            self.creatures[c_idx].provoked_timer = 8.0;
            self.sound_queue.push(SoundCue::HitMob);

            if self.creatures[c_idx].hp <= 0.0 {
                let kind = self.creatures[c_idx].kind;
                let cx = self.creatures[c_idx].x;
                let cy = self.creatures[c_idx].y;
                self.creatures.remove(c_idx);
                self.counters.mobs_defeated = self.counters.mobs_defeated.saturating_add(1);
                let bh_id = self.blockheads[idx].id;
                let mut overflow_stacks = Vec::new();
                for &drop in Creature::loot_drops(kind) {
                    if drop.item == ItemId::TimeCrystal {
                        self.time_crystals = self.time_crystals.saturating_add(drop.qty);
                        continue;
                    }
                    let rem = self.blockheads[idx].inventory.add_item(drop.item, drop.qty);
                    if rem > 0 {
                        overflow_stacks.extend(split_item_qty_into_stacks(drop.item, rem));
                    }
                }
                if !overflow_stacks.is_empty() {
                    self.push_dropped_loot_stacks(cx, cy, overflow_stacks);
                    self.push_event(DomainEvent::InventoryFull {
                        blockhead_id: bh_id,
                    });
                }
                self.blockheads[idx].action_queue.pop_front();
                self.push_event(DomainEvent::CreatureDefeated {
                    blockhead_id: bh_id,
                    creature: kind,
                });
            }
        }
    }

    // =========================================================================
    // SCORING, MINIMAP & PURE-ENGLISH SNAPSHOTS
    // =========================================================================

    pub fn run_input(&self) -> BlockheadsRunInput {
        BlockheadsRunInput {
            days_survived: self.counters.days_survived.max(1),
            blocks_mined: self.counters.blocks_mined,
            ores_smelted: self.counters.ores_smelted,
            items_crafted: self.counters.items_crafted,
            deepest_depth: self.counters.deepest_depth,
            mobs_defeated: self.counters.mobs_defeated,
            bench_tier: self.counters.bench_tier,
            custom_rules_enabled: self.rules.is_custom(),
        }
    }

    pub fn preview_score(&self) -> u32 {
        evaluate_blockheads_run(&self.run_input()).map_or(0, |eval| eval.score)
    }

    pub fn minimap_bytes(&self) -> Vec<u8> {
        let portals = self.world.portal_positions();
        self.world
            .minimap_bytes(&self.blockheads, self.active_blockhead, &portals)
    }

    pub fn take_sounds(&mut self) -> Vec<SoundCue> {
        std::mem::take(&mut self.sound_queue)
    }

    pub fn take_events(&mut self) -> Vec<DomainEvent> {
        std::mem::take(&mut self.event_queue)
    }

    fn push_event(&mut self, ev: DomainEvent) {
        self.event_queue.push(ev.clone());
        self.recent_events.push(ev);
        if self.recent_events.len() > 16 {
            let overflow = self.recent_events.len() - 16;
            self.recent_events.drain(0..overflow);
        }
    }

    pub fn station_snapshot(&self) -> Option<StationSnapshot> {
        let active = &self.blockheads[self.active_blockhead];
        let st_ref = active.active_station?;
        if matches!(st_ref.kind, StationKind::Chest | StationKind::Bed) {
            return None;
        }
        let pos = TilePos::new(self.world.wrap_x(st_ref.pos.x) as i32, st_ref.pos.y);
        let spec = station_spec(st_ref.kind);
        let state = self.world.stations.get(&pos);
        let level = state.map_or(1, |s| s.level);
        let powered = self.world.wire_powered_at(pos.x, pos.y);
        let avail_copper = self.trade_economy.total_liquidity_copper(&active.inventory);

        let upgrade = station_upgrade_cost(st_ref.kind, level).map(|cost| {
            let ingredients: Vec<IngredientView> = cost
                .inputs
                .iter()
                .map(|ing| IngredientView {
                    item: ing.item,
                    need: ing.qty,
                    have: active.inventory.count(ing.item),
                })
                .collect();
            let can_upgrade = self.time_crystals >= cost.tc_cost
                && avail_copper >= cost.coin_copper_cost
                && ingredients.iter().all(|i| i.have >= i.need);
            UpgradeView {
                target_level: cost.target_level,
                ingredients,
                tc_cost: cost.tc_cost,
                coin_copper_cost: cost.coin_copper_cost,
                can_upgrade,
            }
        });

        Some(StationSnapshot {
            pos,
            kind: st_ref.kind,
            level,
            max_level: spec.max_level,
            requires_fuel: spec.requires_fuel,
            fuel_units: state.map_or(0.0, |s| s.fuel_units),
            requires_electricity: spec.requires_electricity,
            powered,
            active_job: state.and_then(|s| s.active_job.clone()),
            queue_len: state.map_or(0, |s| s.queue.len()),
            completed_outputs: state.map_or_else(Vec::new, |s| s.completed_outputs.clone()),
            upgrade,
        })
    }

    pub fn chest_snapshot(&self) -> Option<ChestSnapshot> {
        let active = &self.blockheads[self.active_blockhead];
        let st_ref = active.active_station?;
        if st_ref.kind != StationKind::Chest {
            return None;
        }
        let pos = TilePos::new(self.world.wrap_x(st_ref.pos.x) as i32, st_ref.pos.y);
        let tile = self.world.tile_at(pos.x, pos.y);
        if tile == TileId::PortalChest && !self.rules.is_custom() {
            return Some(self.world.portal_chest.snapshot(pos, true));
        }
        if let Some(chest) = self.world.chests.get(&pos) {
            return Some(chest.snapshot(pos, false));
        }
        let kind = ChestKind::from_tile(tile)?;
        Some(ChestState::new(kind).snapshot(pos, false))
    }

    pub fn trade_snapshot(&self) -> Option<TradeSnapshot> {
        let active = &self.blockheads[self.active_blockhead];
        let st_ref = active.active_station?;
        if st_ref.kind != StationKind::TradePortal {
            return None;
        }
        let pos = TilePos::new(self.world.wrap_x(st_ref.pos.x) as i32, st_ref.pos.y);
        let level = self.world.station_level_at(pos);
        Some(
            self.trade_economy
                .snapshot(pos, level, self.rules.free_trade, &active.inventory),
        )
    }

    pub fn hud_snapshot(&self) -> HudSnapshot {
        let total_minutes = (self.time_of_day * 24.0 * 60.0) as u32;
        let hour = (total_minutes / 60) % 24;
        let minute = total_minutes % 60;
        let active = &self.blockheads[self.active_blockhead];

        let bh_views: Vec<BlockheadHudView> = self
            .blockheads
            .iter()
            .map(|bh| {
                let tx = bh.x.floor() as i32;
                let ty = bh.y.floor() as i32;
                BlockheadHudView {
                    id: bh.id,
                    name: bh.name.clone(),
                    style_seed: bh.style_seed,
                    activity: bh.activity,
                    stats: bh.stats,
                    queue_len: bh.action_queue.len(),
                    work_progress: bh.work_progress,
                    jetpack_fuel: bh.jetpack_fuel,
                    jetpack_equipped: bh.equipment.has_jetpack(),
                    jetpack_max_fuel: MAX_JETPACK_FUEL,
                    vehicle_kind: self
                        .transport
                        .vehicle_for_blockhead(bh.id)
                        .map(Vehicle::kind),
                    armor_defense: bh.equipment.armor_mitigation(),
                    x: bh.x,
                    y: bh.y,
                    biome: self.world.biome_at_pos(tx, ty),
                    depth_m: self.world.depth_m_at(tx, ty),
                    selected_slot: bh.selected_slot,
                }
            })
            .collect();

        let active_station = active.active_station.map(|st| st.kind);
        let active_station_pos = active.active_station.map(|st| st.pos);
        let active_station_level = active
            .active_station
            .map_or(0, |st| self.world.station_level_at(st.pos));
        let active_station_powered =
            active_station_pos.is_some_and(|p| self.world.wire_powered_at(p.x, p.y));

        let recipes = if let Some(station) = active_station {
            recipes_for_station(station)
                .map(|r| {
                    let ingredients: Vec<IngredientView> = r
                        .inputs
                        .iter()
                        .map(|ing| IngredientView {
                            item: ing.item,
                            need: ing.qty,
                            have: active.inventory.count(ing.item),
                        })
                        .collect();
                    let can_craft = active_station_level >= r.min_station_level
                        && self.time_crystals >= r.tc_cost
                        && !(r.disabled_under_custom_rules && self.rules.is_custom())
                        && (!r.requires_electricity || active_station_powered)
                        && ingredients.iter().all(|i| i.have >= i.need);
                    RecipeView {
                        id: r.id.to_owned(),
                        station: r.station,
                        min_station_level: r.min_station_level,
                        output: r.output,
                        output_qty: r.output_qty,
                        craft_secs: r.effective_craft_secs(),
                        tc_cost: r.tc_cost,
                        fuel_cost: r.fuel_cost,
                        requires_electricity: r.requires_electricity,
                        returned_items: r.returned_items.to_vec(),
                        can_craft,
                        ingredients,
                    }
                })
                .collect()
        } else {
            Vec::new()
        };

        let inventory = active
            .inventory
            .slots()
            .iter()
            .enumerate()
            .filter_map(|(slot, maybe_stack)| {
                let stack = (*maybe_stack)?;
                Some(InventorySlotView {
                    slot,
                    item: stack.item,
                    qty: stack.qty,
                    durability: stack.durability,
                    max_durability: stack.item.max_durability(),
                    placeable: stack.item.is_placeable(),
                    edible: stack.item.food_effect().is_some(),
                    equippable: stack.item.equip_slot().is_some(),
                    selected: active.selected_slot == Some(slot),
                })
            })
            .collect();

        let equipment = [
            EquipSlot::Head,
            EquipSlot::Torso,
            EquipSlot::Legs,
            EquipSlot::Feet,
        ]
        .into_iter()
        .filter_map(|slot| {
            let stack = active.equipment.get(slot)?;
            Some(EquipmentSlotView {
                slot,
                item: stack.item,
                durability: stack.durability,
                max_durability: stack.item.max_durability(),
            })
        })
        .collect();

        let can_warp_more = self.blockheads.len() < MAX_BLOCKHEADS;
        let next_warp_tc_cost = if can_warp_more {
            Some(WARP_COSTS[self.blockheads.len() - 1].time_crystals)
        } else {
            None
        };

        let active_tx = active.x.floor() as i32;
        let active_ty = active.y.floor() as i32;
        let ranked_eligible = !self.rules.is_custom();
        let score_preview = evaluate_blockheads_run(&self.run_input())
            .ok()
            .map(|e| e.score);

        let total_copper = self.trade_economy.total_liquidity_copper(&active.inventory);

        let nearby_steam_generator = self.nearby_steam_generator_view(active);

        let active_vehicle = self
            .transport
            .vehicle_for_blockhead(active.id)
            .map(Vehicle::hud_view);
        let nearby_vehicle = if active_vehicle.is_none() {
            self.nearest_boardable_vehicle_index(active)
                .map(|v_idx| self.transport.vehicles[v_idx].hud_view())
        } else {
            None
        };

        HudSnapshot {
            day: self.counters.days_survived,
            hour,
            minute,
            is_daytime: self.day_brightness() >= 0.40,
            time_scale: self.time_scale(),
            season: World::season_for_day(self.counters.days_survived),
            biome: self.world.biome_at_pos(active_tx, active_ty),
            depth_m: self.world.depth_m_at(active_tx, active_ty),
            active_blockhead: self.active_blockhead,
            blockheads: bh_views,
            time_crystals: self.time_crystals,
            can_warp_more,
            next_warp_tc_cost,
            active_station,
            active_station_level,
            active_station_state: self.station_snapshot(),
            active_chest: self.chest_snapshot(),
            trade_snapshot: self.trade_snapshot(),
            power_summary: self.power_grid.hud_summary(active_station_pos, &self.world),
            nearby_steam_generator,
            active_vehicle,
            nearby_vehicle,
            coin_wallet: CoinBreakdown::from_copper(total_copper),
            portal_destinations: self.world.portal_positions(),
            equipment,
            recipes,
            inventory,
            selected_slot: active.selected_slot,
            counters: self.counters,
            custom_rules_enabled: self.rules.is_custom(),
            ranked_eligible,
            score_preview,
            world_width: self.world.width(),
            world_height: self.world.height(),
            camera_x: self.camera_x,
            camera_y: self.camera_y,
            zoom: self.zoom,
            recent_events: self.recent_events.clone(),
        }
    }

    fn nearby_steam_generator_view(&self, active: &Blockhead) -> Option<SteamGeneratorHudView> {
        if !active.activity.can_accept_commands() || self.is_embedded_in_concealed_elevator(active) {
            return None;
        }
        let px = active.x.floor() as i32;
        let py = (active.y - 0.1).floor() as i32;
        let h = self.world.height() as i32;

        let mut best: Option<((i32, i32, i32), TilePos)> = None;
        for dy in -4_i32..=4 {
            let ny = py + dy;
            if ny < 1 || ny >= h - 1 {
                continue;
            }
            for dx in -3_i32..=3 {
                let nx = self.world.wrap_x(px + dx) as i32;
                if self.world.tile_at(nx, ny) != TileId::SteamGenerator {
                    continue;
                }
                if !within_reach(&self.world, px, py, nx, ny, 3) {
                    continue;
                }
                let manhattan = self.world.shortest_dx_i32(px, nx).abs() + (ny - py).abs();
                let key = (manhattan, ny, nx);
                if best.is_none_or(|(best_key, _)| key < best_key) {
                    best = Some((key, TilePos::new(nx, ny)));
                }
            }
        }

        let (_, pos) = best?;
        let state = self.power_grid.steam_generators.get(&pos);
        Some(SteamGeneratorHudView {
            x: pos.x,
            y: pos.y,
            coal: state.map_or(0, |s| s.coal.min(u16::MAX as u32) as u16),
            charcoal: state.map_or(0, |s| s.charcoal.min(u16::MAX as u32) as u16),
            oil: state.map_or(0, |s| s.oil.min(u16::MAX as u32) as u16),
            is_running: state.is_some_and(|s| s.is_running),
        })
    }
}

/// Critical 6x Sleep Rule:
/// 6x time speed triggers ONLY when `living_count > 0` AND every living Blockhead is `Sleeping`.
/// `Dying` counts as living; `Regenerating` does not.
pub fn compute_world_time_scale(blockheads: &[Blockhead], rules: &CustomRules) -> f32 {
    let mut living_count = 0_usize;
    let mut all_living_sleeping = true;
    for bh in blockheads {
        if bh.activity.is_living() {
            living_count += 1;
            if !bh.activity.is_sleeping() {
                all_living_sleeping = false;
            }
        }
    }
    let sleep_mult = if living_count > 0 && all_living_sleeping {
        6.0
    } else {
        1.0
    };
    sleep_mult * rules.time_speed_multiplier()
}

fn find_move_target_y(world: &World, tx: i32, ty: i32, caps: MoveCapabilities) -> Option<i32> {
    if is_standable_for(world, tx, ty, caps) {
        return Some(ty);
    }
    for delta in 1..=6 {
        if is_standable_for(world, tx, ty + delta, caps) {
            return Some(ty + delta);
        }
        if is_standable_for(world, tx, ty - delta, caps) {
            return Some(ty - delta);
        }
    }
    None
}

fn has_stair_base_floor(world: &World, left_tx: i32, right_tx: i32, floor_row: i32) -> bool {
    floor_row > 0
        && (world.tile_at(left_tx, floor_row - 1).is_stairs()
            || world.tile_at(right_tx, floor_row - 1).is_stairs())
}

fn has_floor_at_row(world: &World, left_tx: i32, right_tx: i32, floor_row: i32) -> bool {
    let left_tile = world.tile_at(left_tx, floor_row);
    let right_tile = world.tile_at(right_tx, floor_row);
    left_tile.is_solid()
        || right_tile.is_solid()
        || is_one_way_floor(left_tile)
        || is_one_way_floor(right_tile)
        || has_stair_base_floor(world, left_tx, right_tx, floor_row)
}

fn settle_on_floating_stair_if_unsupported(world: &World, bh: &mut Blockhead) -> bool {
    let left_tx = (bh.x - BLOCKHEAD_HALF_W + EPS).floor() as i32;
    let right_tx = (bh.x + BLOCKHEAD_HALF_W - EPS).floor() as i32;
    let foot_row = (bh.y - EPS).floor() as i32;
    if !has_floor_at_row(world, left_tx, right_tx, foot_row + 1)
        && bh.y - foot_row as f32 <= STAIR_BASE_SETTLE_MAX_OFFSET
        && has_stair_base_floor(world, left_tx, right_tx, foot_row)
        && !aabb_hits_solid(world, bh.x, foot_row as f32)
    {
        bh.y = foot_row as f32;
        bh.vx = 0.0;
        bh.vy = 0.0;
        return true;
    }
    false
}

fn settle_on_stair_base_if_unsupported(world: &World, bh: &mut Blockhead) {
    bh.vy = 0.0;
    let _ = settle_on_floating_stair_if_unsupported(world, bh);
}

fn settle_on_stairs_if_stopping(world: &World, bh: &mut Blockhead) {
    let was_on_stairs = bh
        .active_path
        .first()
        .is_some_and(|step| step.mode == TraversalMode::Stairs);
    if was_on_stairs {
        settle_on_stair_base_if_unsupported(world, bh);
    }
}

fn is_grounded(world: &World, x: f32, y: f32) -> bool {
    let below_y = (y + EPS).floor() as i32;
    let left_tx = (x - BLOCKHEAD_HALF_W + EPS).floor() as i32;
    let right_tx = (x + BLOCKHEAD_HALF_W - EPS).floor() as i32;
    let left_tile = world.tile_at(left_tx, below_y);
    let right_tile = world.tile_at(right_tx, below_y);
    if left_tile.is_solid() || right_tile.is_solid() {
        return true;
    }
    (y - below_y as f32).abs() <= EPS
        && (is_one_way_floor(left_tile)
            || is_one_way_floor(right_tile)
            || has_stair_base_floor(world, left_tx, right_tx, below_y))
}

const fn is_one_way_floor(tile: TileId) -> bool {
    tile.is_stairs() || tile.is_trapdoor() || tile.is_platform() || tile.is_climbable()
}

fn is_touching_ladder(world: &World, mid_tx: i32, y: f32) -> bool {
    let feet_row = (y - EPS).floor() as i32;
    let head_row = (y - 1.1).floor() as i32;
    world.tile_at(mid_tx, feet_row).is_climbable()
        || world.tile_at(mid_tx, head_row).is_climbable()
}

fn is_climbing_trapdoor_cap(world: &World, mid_tx: i32, y: f32) -> bool {
    let feet_row = (y - EPS).floor() as i32;
    world.tile_at(mid_tx, feet_row).is_trapdoor()
        && world.tile_at(mid_tx, feet_row + 1).is_climbable()
}

fn halt_horizontal_and_ladder_motion(world: &World, bh: &mut Blockhead) {
    bh.vx = 0.0;
    let mid_tx = bh.x.floor() as i32;
    if matches!(
        bh.activity,
        ActivityState::Flying | ActivityState::RidingElevator
    ) || is_touching_ladder(world, mid_tx, bh.y)
        || is_climbing_trapdoor_cap(world, mid_tx, bh.y)
    {
        bh.vy = 0.0;
    }
}

fn is_feet_touching_water(world: &World, mid_tx: i32, y: f32) -> bool {
    world.is_water_at(mid_tx, (y - EPS).floor() as i32)
        || world.is_water_at(mid_tx, (y + EPS).floor() as i32)
}

fn wants_one_way_descent(
    world: &World,
    bh: &Blockhead,
    mid_tx: i32,
    foot_row: i32,
    manual_dy: f32,
) -> bool {
    if manual_dy > 0.1 {
        return true;
    }
    let Some(&step) = bh.active_path.first() else {
        return false;
    };
    if step.y < foot_row {
        return false;
    }
    match step.mode {
        TraversalMode::Ladder | TraversalMode::Drop | TraversalMode::Swim => {
            world.wrap_x(step.x) == world.wrap_x(mid_tx)
        }
        TraversalMode::Stairs => true,
        _ => false,
    }
}

fn aabb_y_row_range(y: f32) -> std::ops::RangeInclusive<i32> {
    let top_ty = (y - BLOCKHEAD_HEIGHT + EPS).floor() as i32;
    let bot_ty = (y - EPS).floor() as i32;
    top_ty..=bot_ty
}

fn aabb_hits_solid(world: &World, x: f32, y: f32) -> bool {
    let left_tx = (x - BLOCKHEAD_HALF_W + EPS).floor() as i32;
    let right_tx = (x + BLOCKHEAD_HALF_W - EPS).floor() as i32;

    for row in aabb_y_row_range(y) {
        if world.tile_at(left_tx, row).is_solid() || world.tile_at(right_tx, row).is_solid() {
            return true;
        }
    }
    false
}

fn aabb_overlaps_tile(world: &World, x: f32, y: f32, pos: TilePos) -> bool {
    let left_tx = (x - BLOCKHEAD_HALF_W + EPS).floor() as i32;
    let right_tx = (x + BLOCKHEAD_HALF_W - EPS).floor() as i32;
    if !aabb_y_row_range(y).contains(&pos.y) {
        return false;
    }
    let target_wx = world.wrap_x(pos.x);
    target_wx == world.wrap_x(left_tx) || target_wx == world.wrap_x(right_tx)
}

fn rail_tile_has_headroom(world: &World, tx: i32, ty: i32) -> bool {
    let h = world.height() as i32;
    ty >= 2
        && ty < h - 1
        && world.rail_at(tx, ty).is_some()
        && !world.tile_at(tx, ty - 1).is_solid()
}

fn resolve_portal_arrival_pos(
    world: &World,
    portal: TilePos,
    preferred_offset: f32,
) -> (f32, f32) {
    let candidate_offsets = [
        preferred_offset,
        -preferred_offset,
        0.0,
        0.35,
        -0.35,
        0.70,
        -0.70,
        1.0,
        -1.0,
        1.05,
        -1.05,
        1.40,
        -1.40,
    ];
    let portal_center_x = world.wrap_x_f32(portal.x as f32 + 0.5);
    let spawn_y = (portal.y + 1) as f32;
    let spawn_x = candidate_offsets
        .into_iter()
        .map(|offset| world.wrap_x_f32(portal.x as f32 + 0.5 + offset))
        .find(|&candidate_x| !aabb_hits_solid(world, candidate_x, spawn_y))
        .unwrap_or(portal_center_x);
    (spawn_x, spawn_y)
}

fn place_blockhead_at_portal(
    world: &World,
    bh: &mut Blockhead,
    portal: TilePos,
    preferred_offset: f32,
) {
    let (spawn_x, spawn_y) = resolve_portal_arrival_pos(world, portal, preferred_offset);
    bh.x = spawn_x;
    bh.y = spawn_y;
    bh.vx = 0.0;
    bh.vy = 0.0;
    if aabb_hits_solid(world, bh.x, bh.y) {
        eject_from_solid_slab(world, bh);
    }
}

fn is_in_elevator_shaft_column(world: &World, bh: &Blockhead) -> bool {
    let mid_tx = world.wrap_x(bh.x.floor() as i32) as i32;
    aabb_y_row_range(bh.y).any(|row| world.has_elevator_shaft_at(mid_tx, row))
}

fn clear_dying_blockhead_from_solid(world: &World, bh: &mut Blockhead) {
    if !aabb_hits_solid(world, bh.x, bh.y) {
        return;
    }
    bh.vx = 0.0;
    bh.vy = 0.0;
    if is_in_elevator_shaft_column(world, bh) {
        let _ = ensure_clear_along_elevator_shaft(world, bh, false);
    } else {
        eject_from_solid_slab(world, bh);
    }
}

fn ensure_clear_of_concealed_elevator(world: &World, bh: &mut Blockhead) -> bool {
    ensure_clear_along_elevator_shaft(world, bh, true)
}

fn ensure_clear_along_elevator_shaft(
    world: &World,
    bh: &mut Blockhead,
    require_powered: bool,
) -> bool {
    if !aabb_hits_solid(world, bh.x, bh.y) {
        return true;
    }
    let mid_tx = world.wrap_x(bh.x.floor() as i32) as i32;
    let h = world.height() as i32;
    let centered_x = world.wrap_x_f32(mid_tx as f32 + 0.5);
    if !aabb_hits_solid(world, centered_x, bh.y) {
        bh.x = centered_x;
        bh.vy = 0.0;
        return true;
    }
    let shaft_at = |row: i32| -> bool {
        if require_powered {
            world.elevator_powered_at(mid_tx, row)
        } else {
            world.has_elevator_shaft_at(mid_tx, row)
        }
    };

    let mut best: Option<(f32, f32)> = None;
    let mut consider = |cand_y: f32| {
        let dist = (cand_y - bh.y).abs();
        let better = match best {
            None => true,
            Some((best_dist, best_y)) => {
                dist < best_dist - 1e-4 || ((dist - best_dist).abs() <= 1e-4 && cand_y < best_y)
            }
        };
        if better {
            best = Some((dist, cand_y));
        }
    };

    for seed_row in aabb_y_row_range(bh.y) {
        if !shaft_at(seed_row) {
            continue;
        }
        if seed_row >= 2 && seed_row < h - 2 {
            let same_y = (seed_row + 1) as f32;
            if !aabb_hits_solid(world, centered_x, same_y) {
                consider(same_y);
            }
        }

        let mut row = seed_row;
        while row > 1 {
            let next_row = row - 1;
            let next_y = (next_row + 1) as f32;
            if !aabb_hits_solid(world, centered_x, next_y) {
                consider(next_y);
                break;
            }
            if !shaft_at(next_row) {
                break;
            }
            row = next_row;
        }

        let mut row = seed_row;
        while row + 1 < h - 2 {
            let next_row = row + 1;
            let next_y = (next_row + 1) as f32;
            if !aabb_hits_solid(world, centered_x, next_y) {
                consider(next_y);
                break;
            }
            if !shaft_at(next_row) {
                if !world.tile_at(mid_tx, next_row).is_solid() && next_row + 1 < h - 1 {
                    let below_clear_y = (next_row + 2) as f32;
                    if !aabb_hits_solid(world, centered_x, below_clear_y) {
                        consider(below_clear_y);
                    }
                }
                break;
            }
            row = next_row;
        }
    }

    let Some((_, cand_y)) = best else {
        return false;
    };
    bh.x = centered_x;
    bh.y = cand_y;
    bh.vy = 0.0;
    true
}

fn eject_from_solid_slab(world: &World, bh: &mut Blockhead) {
    if !aabb_hits_solid(world, bh.x, bh.y) {
        return;
    }
    let mid_tx = world.wrap_x(bh.x.floor() as i32) as i32;
    let base_y = (bh.y - 0.1).floor() as i32;
    let h = world.height() as i32;
    let centered_x = mid_tx as f32 + 0.5;
    for d in 1..h {
        if base_y - d >= 2 {
            let cand_y = (base_y - d + 1) as f32;
            if !aabb_hits_solid(world, centered_x, cand_y) {
                bh.x = centered_x;
                bh.y = cand_y;
                bh.vy = 0.0;
                return;
            }
        }
        if base_y + d < h - 1 {
            let cand_y = (base_y + d + 1) as f32;
            if !aabb_hits_solid(world, centered_x, cand_y) {
                bh.x = centered_x;
                bh.y = cand_y;
                bh.vy = 0.0;
                return;
            }
        }
    }
    for dx in 1_i32..=16 {
        for sign in [-1_i32, 1_i32] {
            let col_x = world.wrap_x(mid_tx + dx * sign) as f32 + 0.5;
            for d in 0..h {
                if base_y - d >= 2 {
                    let cand_y = (base_y - d + 1) as f32;
                    if !aabb_hits_solid(world, col_x, cand_y) {
                        bh.x = col_x;
                        bh.y = cand_y;
                        bh.vy = 0.0;
                        return;
                    }
                }
                if d > 0 && base_y + d < h - 1 {
                    let cand_y = (base_y + d + 1) as f32;
                    if !aabb_hits_solid(world, col_x, cand_y) {
                        bh.x = col_x;
                        bh.y = cand_y;
                        bh.vy = 0.0;
                        return;
                    }
                }
            }
        }
    }
}

fn apply_blockhead_physics(
    world: &World,
    bh: &mut Blockhead,
    dt: f32,
    manual_dy: f32,
    sounds: &mut Vec<SoundCue>,
    opened_doors: &mut Vec<TilePos>,
) {
    let h = world.height() as i32;

    // Special mode A: Jetpack zero-gravity 2D flight with strict solid AABB bounds
    if bh.activity == ActivityState::Flying {
        bh.vx = bh.vx.clamp(-JETPACK_SPEED, JETPACK_SPEED);
        bh.vy = bh.vy.clamp(-JETPACK_SPEED, JETPACK_SPEED);
        let next_x = world.wrap_x_f32(bh.x + bh.vx * dt);
        if !aabb_hits_solid(world, next_x, bh.y) {
            bh.x = next_x;
        } else {
            clamp_against_wall(world, bh, next_x);
        }
        let next_y = (bh.y + bh.vy * dt).clamp(2.0, (h - 2) as f32);
        if !aabb_hits_solid(world, bh.x, next_y) {
            bh.y = next_y;
        } else {
            bh.vy = 0.0;
        }
        return;
    }

    if bh.activity == ActivityState::Dying && aabb_hits_solid(world, bh.x, bh.y) {
        bh.vx = 0.0;
        bh.vy = 0.0;
        return;
    }

    // Special mode B: Powered Electric Elevator transit (passes through concealed solid slabs)
    if bh.activity == ActivityState::RidingElevator {
        let mid_tx = world.wrap_x(bh.x.floor() as i32) as i32;
        let step_powered = bh.active_path.first().is_some_and(|s| {
            s.mode == TraversalMode::Elevator && world.elevator_powered_at(s.x, s.y)
        });
        let still_powered = step_powered
            || aabb_y_row_range(bh.y).any(|row| world.elevator_powered_at(mid_tx, row));
        if !still_powered {
            bh.active_path.clear();
            bh.vx = 0.0;
            bh.vy = 0.0;
            if ensure_clear_along_elevator_shaft(world, bh, false) {
                bh.activity = ActivityState::Idle;
            }
            return;
        }
        if bh.vx.abs() > 1e-4 {
            let cand_x = world.wrap_x_f32(bh.x + bh.vx * dt);
            if !aabb_hits_solid(world, cand_x, bh.y) {
                bh.x = cand_x;
            } else {
                let center_x = mid_tx as f32 + 0.5;
                let cand_tx = world.wrap_x(cand_x.floor() as i32) as i32;
                let moving_toward_center = cand_tx == mid_tx
                    && (cand_x - center_x).abs() <= (bh.x - center_x).abs() + 1e-4;
                if aabb_hits_solid(world, bh.x, bh.y) && moving_toward_center {
                    bh.x = cand_x;
                } else {
                    bh.vx = 0.0;
                }
            }
        }
        let mid_tx = world.wrap_x(bh.x.floor() as i32) as i32;
        let centered_x = world.wrap_x_f32(mid_tx as f32 + 0.5);
        let next_y = (bh.y + bh.vy * dt).clamp(2.0, (h - 2) as f32);
        let next_foot = (next_y - EPS).floor() as i32;
        let next_head = (next_y - BLOCKHEAD_HEIGHT + EPS).floor() as i32;
        let check_row = if bh.vy >= 0.0 { next_foot } else { next_head };
        if world.elevator_powered_at(mid_tx, check_row) || !world.tile_at(mid_tx, check_row).is_solid()
        {
            if bh.vy.abs() > 1e-4 {
                let shaft_tx = bh
                    .active_path
                    .first()
                    .filter(|s| s.mode == TraversalMode::Elevator)
                    .map_or(mid_tx, |s| world.wrap_x(s.x) as i32);
                if shaft_tx == mid_tx {
                    let to_center = world.shortest_dx(bh.x, centered_x);
                    if to_center.abs() > 1e-4 {
                        let aligned_x = if bh.vx.abs() > 1e-4 {
                            bh.x
                        } else {
                            let max_step = 6.0 * dt;
                            if to_center.abs() <= max_step {
                                centered_x
                            } else {
                                world.wrap_x_f32(bh.x + to_center.signum() * max_step)
                            }
                        };
                        let left_tx =
                            world.wrap_x((aligned_x - BLOCKHEAD_HALF_W + EPS).floor() as i32)
                                as i32;
                        let right_tx =
                            world.wrap_x((aligned_x + BLOCKHEAD_HALF_W - EPS).floor() as i32)
                                as i32;
                        let hits_side_wall = aabb_y_row_range(next_y).any(|row| {
                            (left_tx != mid_tx && world.tile_at(left_tx, row).is_solid())
                                || (right_tx != mid_tx && world.tile_at(right_tx, row).is_solid())
                        });
                        if hits_side_wall {
                            let centered_clear_or_powered = !aabb_hits_solid(
                                world, centered_x, next_y,
                            ) || aabb_y_row_range(next_y)
                                .any(|row| world.elevator_powered_at(mid_tx, row));
                            if centered_clear_or_powered {
                                bh.x = centered_x;
                            }
                        } else {
                            bh.x = aligned_x;
                        }
                    }
                }
            }
            bh.y = next_y;
        } else {
            bh.vy = 0.0;
        }
        return;
    }

    let prev_x = bh.x;
    let grounded_before = is_grounded(world, bh.x, bh.y);
    let pre_mid_tx = bh.x.floor() as i32;
    let pre_foot_tile_y = (bh.y - 0.1).floor() as i32;
    let on_stairs_path = bh
        .active_path
        .first()
        .is_some_and(|step| step.mode == TraversalMode::Stairs);
    let exiting_stairs_to_walk = world.tile_at(pre_mid_tx, pre_foot_tile_y).is_stairs()
        && bh
            .active_path
            .first()
            .is_some_and(|step| step.y <= pre_foot_tile_y);
    let on_stairs_support = on_stairs_path || exiting_stairs_to_walk;
    let on_ladder_before = is_touching_ladder(world, pre_mid_tx, bh.y)
        || (bh.vy < 0.0 && is_climbing_trapdoor_cap(world, pre_mid_tx, bh.y));
    let on_ladder_step_up = on_ladder_before && bh.vy <= 0.0 && manual_dy <= 0.1;
    let pre_bot_row = (bh.y - EPS).floor() as i32;
    let emerging_from_water =
        world.is_water_at(pre_mid_tx, pre_bot_row + 1) && bh.y > pre_bot_row as f32 + 0.45;
    let in_water_before = world.is_water_at(pre_mid_tx, (bh.y - 0.5).floor() as i32)
        || is_feet_touching_water(world, pre_mid_tx, bh.y)
        || emerging_from_water;
    let in_water_step_up = in_water_before && bh.vy <= 0.0 && manual_dy <= 0.1;

    // 1. Horizontal AABB pass across both body edges and full height
    let next_x = world.wrap_x_f32(bh.x + bh.vx * dt);
    if !aabb_hits_solid(world, next_x, bh.y) {
        let cur_tx = bh.x.floor() as i32;
        let new_tx = next_x.floor() as i32;
        let door_row = (bh.y - 0.5).floor() as i32;
        if cur_tx != new_tx && world.tile_at(new_tx, door_row).is_door_or_trapdoor() {
            sounds.push(SoundCue::DoorOpen);
            opened_doors.push(TilePos::new(new_tx, door_row));
        }
        bh.x = next_x;
    } else if grounded_before || on_stairs_support || on_ladder_step_up || in_water_step_up {
        // Attempt 1-block auto step-up ONLY if target stepped-up AABB is completely clear.
        let bot_row = (bh.y - EPS).floor() as i32;
        let stepped_y = bot_row as f32;
        if !aabb_hits_solid(world, next_x, stepped_y) && !aabb_hits_solid(world, bh.x, stepped_y) {
            bh.x = next_x;
            bh.y = stepped_y;
            bh.vy = 0.0;
        } else {
            clamp_against_wall(world, bh, next_x);
        }
    } else {
        clamp_against_wall(world, bh, next_x);
    }

    // 2. Vertical AABB pass across both left and right body edges
    let prev_y = bh.y;
    let mid_tx = bh.x.floor() as i32;
    let torso_in_water = world.is_water_at(mid_tx, (bh.y - 0.5).floor() as i32);
    let feet_in_water = is_feet_touching_water(world, mid_tx, bh.y);
    let water_ascent = feet_in_water
        && (bh.vy < 0.0
            || manual_dy < -0.1
            || bh.active_path.first().is_some_and(|step| {
                matches!(step.mode, TraversalMode::Swim | TraversalMode::StepUp)
                    && (step.y as f32 + 1.0) < bh.y
            }));
    let in_water = torso_in_water || water_ascent;
    let below_row = (bh.y + EPS).floor() as i32;
    let below_tile = world.tile_at(mid_tx, below_row);
    let ladder_descent_through_floor = (manual_dy > 0.1
        || bh.active_path.first().is_some_and(|step| {
            step.mode == TraversalMode::Ladder
                && step.y >= below_row
                && world.wrap_x(step.x) == world.wrap_x(mid_tx)
        }))
        && (below_tile.is_trapdoor() || below_tile.is_climbable());
    let ladder_ascent_through_cap = (manual_dy < -0.1
        || bh.active_path.first().is_some_and(|step| {
            step.mode == TraversalMode::Ladder
                && step.y < below_row
                && world.wrap_x(step.x) == world.wrap_x(mid_tx)
        }))
        && is_climbing_trapdoor_cap(world, mid_tx, bh.y);
    let on_ladder = is_touching_ladder(world, mid_tx, bh.y)
        || ladder_descent_through_floor
        || ladder_ascent_through_cap;

    if in_water {
        bh.vy = (bh.vy + 4.5 * dt).clamp(-4.2, 3.2);
    } else if on_stairs_support {
        bh.vy = bh.vy.clamp(-9.0, 9.0);
    } else if on_ladder {
        bh.vy = bh.vy.clamp(-4.0, 4.0);
    } else {
        bh.vy = (bh.vy + GRAVITY * dt).clamp(-TERMINAL_VY, TERMINAL_VY);
    }

    let raw_next_y = bh.y + bh.vy * dt;
    let next_y = raw_next_y.clamp(2.0, (h - 2) as f32);
    let left_tx = (bh.x - BLOCKHEAD_HALF_W + EPS).floor() as i32;
    let right_tx = (bh.x + BLOCKHEAD_HALF_W - EPS).floor() as i32;

    if bh.vy >= 0.0 {
        let start_foot_row = (prev_y - EPS).floor() as i32;
        let end_foot_row = raw_next_y.min((h - 1) as f32).floor() as i32;
        let lo_row = start_foot_row.min(end_foot_row);
        let mut landed_row = None;
        for foot_row in lo_row..=end_foot_row {
            let left_tile = world.tile_at(left_tx, foot_row);
            let right_tile = world.tile_at(right_tx, foot_row);
            let hit_solid = left_tile.is_solid() || right_tile.is_solid();
            let hit_one_way = !wants_one_way_descent(world, bh, mid_tx, foot_row, manual_dy)
                && prev_y <= foot_row as f32 + EPS
                && (is_one_way_floor(left_tile)
                    || is_one_way_floor(right_tile)
                    || has_stair_base_floor(world, left_tx, right_tx, foot_row));
            if hit_solid || hit_one_way {
                landed_row = Some(foot_row);
                break;
            }
        }
        if let Some(foot_row) = landed_row {
            bh.y = foot_row as f32;
            bh.vy = 0.0;
        } else {
            bh.y = next_y;
            if raw_next_y >= (h - 2) as f32 {
                bh.vy = 0.0;
            }
        }
    } else {
        let start_head_row = (prev_y - BLOCKHEAD_HEIGHT + EPS).floor() as i32;
        let end_head_row = (next_y - BLOCKHEAD_HEIGHT + EPS).floor() as i32;
        let top_row = end_head_row.min(start_head_row);
        let bot_row = end_head_row.max(start_head_row);
        let mut blocked_row = None;
        for head_row in (top_row..=bot_row).rev() {
            if world.tile_at(left_tx, head_row).is_solid()
                || world.tile_at(right_tx, head_row).is_solid()
            {
                blocked_row = Some(head_row);
                break;
            }
        }
        if let Some(head_row) = blocked_row {
            bh.y = ((head_row + 1) as f32 + BLOCKHEAD_HEIGHT).min((h - 2) as f32);
            bh.vy = 0.0;
        } else {
            bh.y = next_y;
        }
    }

    // 3. Stride animation & SoundCue::Step / SoundCue::Swim emission
    let torso_in_water_now = world.is_water_at(bh.x.floor() as i32, (bh.y - 0.5).floor() as i32);
    let moved_dx = world.shortest_dx(prev_x, bh.x).abs();
    if moved_dx > 0.001 {
        bh.anim_phase += moved_dx * 3.2;
        let grounded_now = is_grounded(world, bh.x, bh.y);
        if torso_in_water_now {
            bh.step_sound_accum += moved_dx;
            if bh.step_sound_accum >= 1.1 {
                bh.step_sound_accum -= 1.1;
                sounds.push(SoundCue::Swim);
            }
        } else if grounded_now {
            bh.step_sound_accum += moved_dx;
            if bh.step_sound_accum >= 0.85 {
                bh.step_sound_accum -= 0.85;
                sounds.push(SoundCue::Step);
            }
        }
    }

    // 4. Sync transient ActivityState without overwriting work/rest/death states
    if matches!(
        bh.activity,
        ActivityState::Idle | ActivityState::Moving | ActivityState::Swimming
    ) {
        bh.activity = if torso_in_water_now {
            ActivityState::Swimming
        } else if bh.vx.abs() > 0.1 || bh.vy.abs() > 0.1 {
            ActivityState::Moving
        } else {
            ActivityState::Idle
        };
    }
}

fn clamp_against_wall(world: &World, bh: &mut Blockhead, attempted_x: f32) {
    if bh.vx > 0.0 {
        let blocking_col = (attempted_x + BLOCKHEAD_HALF_W - EPS).floor() as i32;
        bh.x = world.wrap_x_f32(blocking_col as f32 - BLOCKHEAD_HALF_W - EPS);
    } else if bh.vx < 0.0 {
        let blocking_col = (attempted_x - BLOCKHEAD_HALF_W + EPS).floor() as i32;
        bh.x = world.wrap_x_f32((blocking_col + 1) as f32 + BLOCKHEAD_HALF_W + EPS);
    }
    bh.vx = 0.0;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::CreatureKind;
    use crate::rules::{HealthMode, StatDrainMode, TimeSpeedPreset, WorldSize};
    use crate::world::fluid::MAX_FLUID;

    fn quick_rules() -> CustomRules {
        let mut r = CustomRules::standard();
        r.world_size = WorldSize::Quarter;
        r
    }

    #[test]
    fn wrap_seam_coordinates_tiles_and_movement_match_modulo_width() {
        let mut sim = Simulation::new(42, quick_rules());
        let w = sim.world().width() as i32;
        let sy = sim.world().origin_surface_y_at(0);

        for dx in -4..=4 {
            let tx = sim.world().wrap_x(dx) as i32;
            sim.world_mut().set_tile(tx, sy, TileId::Stone);
            sim.world_mut().set_tile(tx, sy - 1, TileId::Air);
            sim.world_mut().set_tile(tx, sy - 2, TileId::Air);
        }
        sim.world_mut().set_tile(-1, sy - 3, TileId::WoodPlank);
        assert_eq!(sim.world().tile_at(w - 1, sy - 3), TileId::WoodPlank);
        assert_eq!(sim.world().shortest_dx_i32(0, w - 1), -1);
        assert!((sim.world().shortest_dx(w as f32 - 0.2, 0.2) - 0.4).abs() < 1e-4);

        sim.active_blockhead_mut().x = w as f32 - 0.6;
        sim.active_blockhead_mut().y = sy as f32;
        for _ in 0..15 {
            sim.step(0.05, ManualInput { dx: 1.0, ..Default::default() });
        }
        assert!(sim.active_blockhead().x < 5.0, "expected east wrap across seam");

        for _ in 0..30 {
            sim.step(0.05, ManualInput { dx: -1.0, ..Default::default() });
        }
        assert!(
            sim.active_blockhead().x > w as f32 - 8.0,
            "expected west wrap across seam"
        );
    }

    #[test]
    fn multi_blockhead_warp_costs_cap_and_independent_queues() {
        let mut sim = Simulation::new(101, quick_rules());
        assert_eq!(sim.blockheads().len(), 1);
        assert_eq!(sim.time_crystals(), STARTER_TIME_CRYSTALS);
        assert_eq!(sim.blockheads()[0].inventory.count(ItemId::Apple), 5);

        // Drain starter TC explicitly to verify InsufficientTimeCrystals failure path
        sim.time_crystals = 0;
        assert!(matches!(
            sim.warp_blockhead("B2".to_owned(), 2),
            Err(WarpError::InsufficientTimeCrystals { required: 50, have: 0 })
        ));

        sim.add_time_crystals(500);
        // Drain 2 starter apples (5 -> 3) to verify InsufficientFruit failure path
        assert!(
            sim.active_blockhead_mut()
                .inventory
                .consume_item(ItemId::Apple, 2)
        );
        assert!(matches!(
            sim.warp_blockhead("B2".to_owned(), 2),
            Err(WarpError::InsufficientFruit { required: 5, have: 3 })
        ));

        // Grant exact total fruit needed for 4 warps (20 - 3 = 17)
        sim.active_blockhead_mut().inventory.add_item(ItemId::Apple, 17);

        for i in 2..=5 {
            let idx = sim
                .warp_blockhead(format!("Miner {i}"), i * 17)
                .expect("warp blockhead");
            assert_eq!(idx, (i - 1) as usize);
        }
        assert_eq!(sim.blockheads().len(), MAX_BLOCKHEADS);
        assert_eq!(sim.time_crystals(), 0);
        assert_eq!(sim.blockheads()[0].inventory.count_fruit(), 0);
        assert_eq!(
            sim.warp_blockhead("Overflow".to_owned(), 99),
            Err(WarpError::RosterFull)
        );

        // Verify 13th queued action rejected with ActionQueueFull
        let sx = sim.world().spawn_x;
        let sy = sim.world().origin_surface_y_at(sx);
        let _ = sim.take_events();
        for i in 0..13 {
            sim.tap_tile(sx + 2 + (i % 3), sy - 1, TapMode::Action);
        }
        assert_eq!(sim.active_blockhead().action_queue.len(), MAX_ACTION_QUEUE);
        let events = sim.take_events();
        assert!(events
            .iter()
            .any(|e| matches!(e, DomainEvent::ActionQueueFull { .. })));

        // Independent simultaneous queues on BH 0 and BH 1
        sim.clear_queue_active();
        let x0_start = sim.blockheads()[0].x;
        let x1_start = sim.blockheads()[1].x;
        sim.select_blockhead(0);
        sim.tap_tile(sx + 5, sy - 1, TapMode::Action);
        sim.select_blockhead(1);
        sim.tap_tile(sx - 4, sy - 1, TapMode::Action);
        sim.select_blockhead(0);

        for _ in 0..25 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(sim.blockheads()[0].x > x0_start + 0.5);
        assert!(sim.blockheads()[1].x < x1_start - 0.5);
    }

    #[test]
    fn sleep_6x_time_scale_requires_all_living_blockheads_sleeping() {
        let mut sim = Simulation::new(7, quick_rules());
        assert!((sim.time_scale() - 1.0).abs() < 1e-4);

        sim.sleep_active();
        assert!((sim.time_scale() - 6.0).abs() < 1e-4);

        // Warp 2nd BH
        sim.add_time_crystals(50);
        sim.blockheads_mut()[0].inventory.add_item(ItemId::Apple, 5);
        sim.warp_blockhead("B2".to_owned(), 2).expect("warp 2nd");

        // BH0 sleeping, BH1 awake -> 1.0x, yet BH0 energy still rises!
        sim.blockheads_mut()[0].stats.energy = 40.0;
        assert!((sim.time_scale() - 1.0).abs() < 1e-4);
        sim.step(0.05, ManualInput::default());
        assert!(sim.blockheads()[0].stats.energy > 40.0);

        // Both sleeping -> 6.0x
        sim.select_blockhead(1);
        sim.sleep_active();
        assert!((sim.time_scale() - 6.0).abs() < 1e-4);

        // BH1 Dying while BH0 Sleeping -> 1.0x (Dying counts as living!)
        sim.blockheads_mut()[1].activity = ActivityState::Dying;
        assert!((sim.time_scale() - 1.0).abs() < 1e-4);

        // BH1 Regenerating while BH0 Sleeping -> 6.0x
        sim.blockheads_mut()[1].activity = ActivityState::Regenerating;
        assert!((sim.time_scale() - 6.0).abs() < 1e-4);

        // Both Regenerating -> 1.0x (non-vacuous!)
        sim.blockheads_mut()[0].activity = ActivityState::Regenerating;
        assert!((sim.time_scale() - 1.0).abs() < 1e-4);

        // Verify 2x CustomRules time speed multiplies sleep scale (12x)
        let mut fast_rules = quick_rules();
        fast_rules.time_speed = TimeSpeedPreset::Double;
        let mut fast_sim = Simulation::new(7, fast_rules);
        assert!((fast_sim.time_scale() - 2.0).abs() < 1e-4);
        fast_sim.sleep_active();
        assert!((fast_sim.time_scale() - 12.0).abs() < 1e-4);
    }

    #[test]
    fn death_bar_revive_loot_drop_and_non_global_portal_regeneration() {
        let mut sim = Simulation::new(21, quick_rules());
        sim.add_time_crystals(50);
        sim.blockheads_mut()[0].inventory.add_item(ItemId::Apple, 5);
        sim.warp_blockhead("Scout".to_owned(), 5).expect("warp 2nd");
        sim.blockheads_mut()[1].inventory.add_item(ItemId::CopperOre, 4);
        sim.blockheads_mut()[1].inventory.add_item(ItemId::Apple, 2);

        // Drop BH1 health to 0 -> enters Dying while BH0 keeps working
        sim.blockheads_mut()[1].stats.health = 0.0;
        sim.step(0.05, ManualInput::default());
        assert_eq!(sim.blockheads()[1].activity, ActivityState::Dying);

        let x0_before = sim.blockheads()[0].x;
        sim.select_blockhead(0);
        sim.step(0.05, ManualInput { dx: 1.0, ..Default::default() });
        assert!(sim.blockheads()[0].x > x0_before);

        // Feed Apple to Dying BH1 -> revives to Idle!
        sim.select_blockhead(1);
        let apple_slot = sim.blockheads()[1]
            .inventory
            .find_item_slot(ItemId::Apple)
            .expect("apple slot");
        sim.select_slot(apple_slot);
        assert_eq!(sim.blockheads()[1].activity, ActivityState::Idle);
        assert!(sim.blockheads()[1].stats.health > 0.0);

        // Kill BH1 again and let Death Bar expire -> drops loot & regenerates at Spawn Portal
        sim.blockheads_mut()[1].x += 5.0;
        sim.blockheads_mut()[1].stats.health = 0.0;
        sim.step(0.05, ManualInput::default());
        assert_eq!(sim.blockheads()[1].activity, ActivityState::Dying);

        for _ in 0..950 {
            sim.step(0.05, ManualInput::default());
            if sim.blockheads()[1].activity == ActivityState::Regenerating {
                break;
            }
        }
        assert_eq!(sim.blockheads()[1].activity, ActivityState::Regenerating);
        assert!(!sim.dropped_loot().is_empty());

        for _ in 0..300 {
            sim.step(0.05, ManualInput::default());
            if sim.blockheads()[1].activity == ActivityState::Idle {
                break;
            }
        }
        assert_eq!(sim.blockheads()[1].activity, ActivityState::Idle);
        assert!((sim.blockheads()[1].stats.health - 100.0).abs() < 1e-3);
    }

    #[test]
    fn oxygen_drains_underwater_and_in_space_and_kelp_restores_immediately() {
        let mut sim = Simulation::new(33, quick_rules());
        let tx = sim.world().spawn_x + 3;
        let sy = sim.world().origin_surface_y_at(tx);
        for dy in 1..=4 {
            sim.world_mut().set_tile(tx, sy - dy, TileId::Water);
            if let Some(idx) = sim.world().tile_index(tx, sy - dy) {
                sim.world_mut().fluid_level[idx] = MAX_FLUID;
            }
        }

        sim.active_blockhead_mut().x = tx as f32 + 0.5;
        sim.active_blockhead_mut().y = sy as f32;
        sim.active_blockhead_mut().inventory.add_item(ItemId::Kelp, 2);

        for _ in 0..70 {
            sim.step(0.05, ManualInput::default());
        }
        let oxy_after_submerge = sim.active_blockhead().stats.oxygen;
        assert!(oxy_after_submerge < 75.0);

        let kelp_slot = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::Kelp)
            .expect("kelp slot");
        sim.select_slot(kelp_slot);
        assert!(sim.active_blockhead().stats.oxygen > oxy_after_submerge + 20.0);

        // Space altitude band drains oxygen even in Air
        let space_y = (sim.world().space_altitude_y() - 2) as f32;
        sim.active_blockhead_mut().x = sim.world().spawn_x as f32 + 0.5;
        sim.active_blockhead_mut().y = space_y;
        sim.active_blockhead_mut().stats.oxygen = 100.0;
        sim.step(0.05, ManualInput::default());
        assert!(sim.active_blockhead().stats.oxygen < 100.0);
    }

    #[test]
    fn meditation_preserves_energy_raises_happiness_and_spawns_deterministic_bonus() {
        let run_once = || {
            let mut sim = Simulation::new(77, quick_rules());
            sim.active_blockhead_mut().stats.happiness = 40.0;
            sim.active_blockhead_mut().stats.energy = 60.0;
            let _ = sim.take_events();
            sim.meditate_active();

            for _ in 0..380 {
                sim.step(0.05, ManualInput::default());
            }
            let energy = sim.active_blockhead().stats.energy;
            let happiness = sim.active_blockhead().stats.happiness;
            let reward = sim.take_events().into_iter().find_map(|ev| match ev {
                DomainEvent::MeditationReward { reward, .. } => Some(reward),
                _ => None,
            });
            (energy, happiness, reward)
        };

        let (e1, h1, r1) = run_once();
        let (e2, h2, r2) = run_once();

        assert!(e1 >= 60.0, "meditation must not drain energy, got {e1}");
        assert!(h1 > 40.0, "meditation must raise happiness, got {h1}");
        assert!(r1.is_some(), "expected deterministic meditation reward");
        assert_eq!(r1, r2);
        assert!((e1 - e2).abs() < 1e-4 && (h1 - h2).abs() < 1e-4);
    }

    #[test]
    fn coffee_buff_and_exhaustion_stall() {
        let mut sim = Simulation::new(50, quick_rules());
        sim.active_blockhead_mut().stats.energy = 0.0;
        sim.active_blockhead_mut().stats.happiness = 0.0;
        sim.active_blockhead_mut()
            .inventory
            .add_item(ItemId::CoffeeCup, 1);

        let start_x = sim.active_blockhead().x;
        let _ = sim.take_events();
        for _ in 0..10 {
            sim.step(0.05, ManualInput { dx: 1.0, ..Default::default() });
        }
        assert!((sim.active_blockhead().x - start_x).abs() < 1e-4);
        assert!(sim
            .take_events()
            .iter()
            .any(|e| matches!(e, DomainEvent::BlockheadExhausted { .. })));

        // Measure unbuffed distance over 0.5s
        let mut base = Simulation::new(50, quick_rules());
        let bx0 = base.active_blockhead().x;
        for _ in 0..10 {
            base.step(0.05, ManualInput { dx: 1.0, ..Default::default() });
        }
        let base_dist = base.active_blockhead().x - bx0;

        // Drink Coffee -> wakes from exhaustion & moves ~1.45x faster
        let coffee_slot = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::CoffeeCup)
            .expect("coffee slot");
        sim.select_slot(coffee_slot);
        assert!(sim.active_blockhead().stats.energy > 20.0);
        assert!(sim.active_blockhead().coffee_buff_timer > 30.0);

        let cx0 = sim.active_blockhead().x;
        for _ in 0..10 {
            sim.step(0.05, ManualInput { dx: 1.0, ..Default::default() });
        }
        let coffee_dist = sim.active_blockhead().x - cx0;
        assert!(coffee_dist > base_dist * 1.30);
    }

    #[test]
    fn tool_durability_breaks_and_falls_back_preserving_work_progress() {
        let mut sim = Simulation::new(64, quick_rules());
        let tx = sim.world().spawn_x + 2;
        let sy = sim.world().origin_surface_y_at(tx);
        sim.world_mut().set_tile(tx, sy - 1, TileId::DiamondOre);
        sim.active_blockhead_mut().x = (tx - 1) as f32 + 0.5;
        sim.active_blockhead_mut().y = sy as f32;

        // Give StonePickaxe with durability = 1
        let _ = sim.active_blockhead_mut().inventory.add_stack(ItemStack {
            item: ItemId::StonePickaxe,
            qty: 1,
            durability: Some(1),
        });

        let _ = sim.take_events();
        let _ = sim.take_sounds();
        sim.tap_tile(tx, sy - 1, TapMode::Action);

        let mut broke = false;
        let mut progress_at_break = 0.0;
        for _ in 0..200 {
            sim.step(0.05, ManualInput::default());
            let events = sim.take_events();
            if events
                .iter()
                .any(|e| matches!(e, DomainEvent::ToolBroken { item: ItemId::StonePickaxe, .. }))
            {
                broke = true;
                progress_at_break = sim.active_blockhead().work_progress;
                break;
            }
        }
        assert!(broke, "expected StonePickaxe to break");
        assert!(progress_at_break > 0.1, "work_progress must be preserved on tool break");
        assert!(sim.take_sounds().contains(&SoundCue::ToolBreak));

        // Continue stepping with bare-hand fallback until DiamondOre breaks
        for _ in 0..200 {
            sim.step(0.05, ManualInput::default());
            if sim.world().tile_at(tx, sy - 1) == TileId::Air {
                break;
            }
        }
        assert_eq!(sim.world().tile_at(tx, sy - 1), TileId::Air);
    }

    #[test]
    fn aabb_collision_blocks_wall_clipping_and_low_ceiling_step_up() {
        let mut sim = Simulation::new(15, quick_rules());
        let sx = sim.world().spawn_x;
        let sy = sim.world().origin_surface_y_at(sx);

        // 2-high solid wall at sx + 3
        sim.world_mut().set_tile(sx + 3, sy - 1, TileId::Stone);
        sim.world_mut().set_tile(sx + 3, sy - 2, TileId::Stone);

        sim.active_blockhead_mut().x = (sx + 1) as f32 + 0.5;
        sim.active_blockhead_mut().y = sy as f32;

        for _ in 0..60 {
            sim.step(0.05, ManualInput { dx: 1.0, ..Default::default() });
        }
        assert!(
            sim.active_blockhead().x <= (sx + 3) as f32 - BLOCKHEAD_HALF_W + 0.01,
            "wall penetration right: x={}",
            sim.active_blockhead().x
        );

        // 2-high wall to the left at sx - 2
        sim.world_mut().set_tile(sx - 2, sy - 1, TileId::Stone);
        sim.world_mut().set_tile(sx - 2, sy - 2, TileId::Stone);
        for _ in 0..80 {
            sim.step(0.05, ManualInput { dx: -1.0, ..Default::default() });
        }
        assert!(
            sim.active_blockhead().x >= (sx - 1) as f32 + BLOCKHEAD_HALF_W - 0.01,
            "wall penetration left: x={}",
            sim.active_blockhead().x
        );

        // 1-block step with low ceiling blocks auto step-up
        sim.world_mut().set_tile(sx + 3, sy - 2, TileId::Air);
        sim.world_mut().set_tile(sx + 3, sy - 3, TileId::Stone);
        sim.active_blockhead_mut().x = (sx + 1) as f32 + 0.5;
        sim.active_blockhead_mut().y = sy as f32;
        for _ in 0..60 {
            sim.step(0.05, ManualInput { dx: 1.0, ..Default::default() });
        }
        assert!(sim.active_blockhead().x <= (sx + 3) as f32 - BLOCKHEAD_HALF_W + 0.01);
    }

    #[test]
    fn cave_troll_respects_door_one_high_barrier_light_flee_tall_hitbox_and_respawns() {
        let mut sim = Simulation::new(81, quick_rules());
        let sx = sim.world().spawn_x;
        let sy = sim.world().origin_surface_y_at(sx);
        sim.creatures_mut().clear();

        // Construct flat test chamber with a closed WoodDoor between Troll (sx + 1) and BH (sx + 5)
        for dx in -4..=8 {
            sim.world_mut().set_tile(sx + dx, sy, TileId::Stone);
            sim.world_mut().set_tile(sx + dx, sy - 1, TileId::Air);
            sim.world_mut().set_tile(sx + dx, sy - 2, TileId::Air);
            sim.world_mut().set_tile(sx + dx, sy - 3, TileId::Stone);
        }
        sim.world_mut().set_tile(sx + 3, sy - 1, TileId::WoodDoor);
        sim.world_mut().set_tile(sx + 3, sy - 2, TileId::WoodDoor);
        sim.world_mut().recompute_lighting_full();

        sim.active_blockhead_mut().x = (sx + 5) as f32 + 0.5;
        sim.active_blockhead_mut().y = sy as f32;
        sim.creatures_mut().push(Creature::spawn(
            CreatureId(900),
            CreatureKind::CaveTroll,
            (sx + 1) as f32 + 0.5,
            sy as f32,
            Some(TilePos::new(sx, sy - 1)),
        ));

        for _ in 0..80 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            sim.creatures()[0].x < (sx + 3) as f32,
            "cave troll crossed closed WoodDoor: x={}",
            sim.creatures()[0].x
        );

        // 1-high crawlspace barrier (2-tall Cave Troll cannot enter)
        sim.world_mut().set_tile(sx + 3, sy - 1, TileId::Air);
        sim.world_mut().set_tile(sx + 3, sy - 2, TileId::Stone);
        sim.creatures_mut()[0].x = (sx + 1) as f32 + 0.5;
        sim.creatures_mut()[0].y = sy as f32;
        sim.creatures_mut()[0].active_path.clear();
        let crawl_path = find_path(
            sim.world(),
            sx + 1,
            sy - 1,
            sx + 5,
            sy - 1,
            0,
            MoveCapabilities::cave_troll(),
        );
        if let Some(steps) = crawl_path {
            assert!(
                steps.iter().all(|s| s.x < sx + 3),
                "cave troll must not route through 1-high crawlspace"
            );
        }
        for _ in 0..80 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            sim.creatures()[0].x < (sx + 3) as f32,
            "cave troll crossed 1-high crawlspace: x={}",
            sim.creatures()[0].x
        );

        // Tall feet-to-head hitbox check: tapping upper torso queues Attack
        let troll = sim.creatures()[0].clone();
        sim.tap_tile(troll.x.floor() as i32, (troll.y - 1.4).floor() as i32, TapMode::Action);
        assert!(matches!(
            sim.active_blockhead().action_queue.back(),
            Some(QueuedAction::Attack { creature_id: CreatureId(900) })
        ));

        // Bright torch makes Cave Troll flee away from light
        let tx_before = sim.creatures()[0].x;
        sim.world_mut().edit_tile(tx_before.floor() as i32 + 1, sy - 1, TileId::Torch);
        sim.world_mut().flush_dirty_lighting();
        for _ in 0..30 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(sim.creatures()[0].x < tx_before);

        // Periodic population-capped respawning
        sim.creatures_mut().clear();
        for _ in 0..700 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(!sim.creatures().is_empty(), "expected periodic creature respawn");
    }

    #[test]
    fn custom_rules_govern_physiology_and_reject_ranked_scoring() {
        let mut rules = quick_rules();
        rules.health_mode = HealthMode::Invincible;
        rules.hunger_mode = StatDrainMode::None;
        rules.energy_mode = StatDrainMode::None;
        rules.happiness_mode = StatDrainMode::None;
        rules.environment_mode = StatDrainMode::None;
        rules.time_speed = TimeSpeedPreset::Double;

        let mut sim = Simulation::new(9, rules);
        let tod0 = sim.time_of_day();
        for _ in 0..100 {
            sim.step(0.05, ManualInput::default());
        }
        assert!((sim.active_blockhead().stats.health - 100.0).abs() < 1e-3);
        assert!((sim.active_blockhead().stats.hunger - 100.0).abs() < 1e-3);
        assert!((sim.active_blockhead().stats.energy - 100.0).abs() < 1e-3);
        assert!((sim.active_blockhead().stats.happiness - 100.0).abs() < 1e-3);
        let expected_dtod = (100.0 * 0.05 * 2.0) / DAY_DURATION_SECS;
        assert!((sim.time_of_day() - tod0 - expected_dtod).abs() < 1e-3);

        assert!(evaluate_blockheads_run(&sim.run_input()).is_err());
        assert_eq!(sim.preview_score(), 0);
    }

    #[test]
    fn save_archive_v2_round_trip_and_malformed_json_never_panic() {
        let mut sim = Simulation::new(42, CustomRules::standard());
        assert_eq!(sim.time_crystals(), STARTER_TIME_CRYSTALS);
        sim.add_time_crystals(75);
        sim.active_blockhead_mut().inventory.add_item(ItemId::Apple, 6);
        sim.active_blockhead_mut().inventory.add_item(ItemId::Basket, 1);
        sim.active_blockhead_mut()
            .inventory
            .add_stack(ItemStack {
                item: ItemId::CopperPickaxe,
                qty: 1,
                durability: Some(33),
            });
        sim.warp_blockhead("Artisan".to_owned(), 77).expect("warp");

        let json = sim.to_save_json();
        let restored = Simulation::from_save_json(&json).expect("restore save v2");
        assert_eq!(restored.world().seed, 42);
        assert_eq!(restored.blockheads().len(), 2);
        assert_eq!(restored.blockheads()[1].name, "Artisan");
        assert_eq!(restored.time_crystals(), 75);
        assert_eq!(restored.blockheads()[0].inventory.capacity(), 12);

        let bad_inputs = [
            "",
            "{not json",
            r#"{"version":999}"#,
            r#"{"version":2,"width":999999,"height":999999}"#,
            &json[..json.len() / 2],
        ];
        for bad in bad_inputs {
            assert!(Simulation::from_save_json(bad).is_err());
        }
    }

    #[test]
    fn sound_step_emitted_and_zero_korean_prose_in_core_outputs() {
        let mut sim = Simulation::new(42, CustomRules::standard());
        let _ = sim.take_sounds();
        for _ in 0..20 {
            sim.step(0.05, ManualInput { dx: 1.0, ..Default::default() });
        }
        let sounds = sim.take_sounds();
        assert!(sounds.contains(&SoundCue::Step));

        // Verify preview_score equals evaluate_blockheads_run directly on standard rules
        assert_eq!(
            sim.preview_score(),
            evaluate_blockheads_run(&sim.run_input()).expect("ranked").score
        );

        let hud_json = serde_json::to_string(&sim.hud_snapshot()).expect("serialize hud");
        let events_json = serde_json::to_string(&sim.take_events()).expect("serialize events");
        let has_hangul = |s: &str| s.chars().any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c));
        assert!(!has_hangul(&hud_json), "Korean prose leaked into HudSnapshot");
        assert!(!has_hangul(&events_json), "Korean prose leaked into DomainEvents");
    }

    #[test]
    fn stairs_climb_and_trapdoor_standing_and_descent_in_physics() {
        let mut sim = Simulation::new(44, quick_rules());
        sim.creatures_mut().clear();
        let sx = sim.world().spawn_x;
        let sy = sim.world().origin_surface_y_at(sx);

        // 1. Trapdoor standing over 4-tile-deep open air shaft
        let tx = sx + 2;
        for dy in -4..=3 {
            sim.world_mut().set_tile(tx, sy + dy, TileId::Air);
        }
        sim.world_mut().set_tile(tx, sy + 4, TileId::Stone);
        sim.world_mut().set_tile(tx, sy, TileId::Trapdoor);
        sim.active_blockhead_mut().x = tx as f32 + 0.5;
        sim.active_blockhead_mut().y = sy as f32;
        sim.active_blockhead_mut().vy = 0.0;
        for _ in 0..40 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            (sim.active_blockhead().y - sy as f32).abs() < 0.01,
            "blockhead fell through Trapdoor: y={} expected={}",
            sim.active_blockhead().y,
            sy
        );

        // 2. Stairs standing over 4-tile-deep open air shaft
        let stx = tx + 2;
        for dy in -4..=3 {
            sim.world_mut().set_tile(stx, sy + dy, TileId::Air);
        }
        sim.world_mut().set_tile(stx, sy + 4, TileId::Stone);
        sim.world_mut().set_tile(stx, sy, TileId::Stairs);
        sim.active_blockhead_mut().x = stx as f32 + 0.5;
        sim.active_blockhead_mut().y = sy as f32;
        sim.active_blockhead_mut().vy = 0.0;
        for _ in 0..40 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            (sim.active_blockhead().y - sy as f32).abs() < 0.01,
            "blockhead fell through Stairs: y={} expected={}",
            sim.active_blockhead().y,
            sy
        );

        // 3. Deliberate downward descent through Trapdoor (Manual & A* Ladder)
        sim.world_mut().set_tile(tx, sy + 1, TileId::Ladder);
        sim.world_mut().set_tile(tx, sy + 2, TileId::Ladder);
        sim.world_mut().set_tile(tx, sy + 3, TileId::Stone);
        sim.world_mut().set_tile(tx + 1, sy + 1, TileId::Air);
        sim.world_mut().set_tile(tx + 1, sy + 2, TileId::Air);
        sim.world_mut().set_tile(tx + 1, sy + 3, TileId::Stone);
        sim.active_blockhead_mut().x = tx as f32 + 0.5;
        sim.active_blockhead_mut().y = sy as f32;
        sim.active_blockhead_mut().vy = 0.0;
        for _ in 0..20 {
            sim.step(0.05, ManualInput { dy: 1.0, ..Default::default() });
        }
        assert!(
            sim.active_blockhead().y > sy as f32 + 1.0,
            "manual dy failed to descend through Trapdoor: y={}",
            sim.active_blockhead().y
        );

        sim.active_blockhead_mut().clear_queue();
        sim.active_blockhead_mut().x = tx as f32 + 0.5;
        sim.active_blockhead_mut().y = sy as f32;
        sim.active_blockhead_mut().vy = 0.0;
        sim.tap_tile(tx + 1, sy + 2, TapMode::Action);
        for _ in 0..80 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            sim.active_blockhead().y >= (sy + 2) as f32 - 0.1,
            "A* ladder descent stalled on Trapdoor: y={}",
            sim.active_blockhead().y
        );

        // 4. Floating diagonal Stairs ascent & descent in Simulation::step
        for dx in 8..=15 {
            sim.world_mut().set_tile(sx + dx, sy, TileId::Stone);
            for dy in 1..=6 {
                sim.world_mut().set_tile(sx + dx, sy - dy, TileId::Air);
            }
        }
        sim.world_mut().set_tile(sx + 10, sy - 1, TileId::Stairs);
        sim.world_mut().set_tile(sx + 11, sy - 2, TileId::Stairs);
        sim.world_mut().set_tile(sx + 12, sy - 2, TileId::Stone);
        sim.world_mut().set_tile(sx + 13, sy - 2, TileId::Stone);

        sim.active_blockhead_mut().clear_queue();
        sim.active_blockhead_mut().x = (sx + 9) as f32 + 0.5;
        sim.active_blockhead_mut().y = sy as f32;
        sim.active_blockhead_mut().vx = 0.0;
        sim.active_blockhead_mut().vy = 0.0;
        sim.tap_tile(sx + 12, sy - 3, TapMode::Action);
        for _ in 0..100 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            (sim.active_blockhead().x - ((sx + 12) as f32 + 0.5)).abs() < 0.6
                && (sim.active_blockhead().y - (sy - 2) as f32).abs() < 0.15,
            "failed to ascend diagonal Stairs: pos=({}, {})",
            sim.active_blockhead().x,
            sim.active_blockhead().y
        );

        sim.tap_tile(sx + 9, sy - 1, TapMode::Action);
        for _ in 0..100 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            (sim.active_blockhead().x - ((sx + 9) as f32 + 0.5)).abs() < 0.6
                && (sim.active_blockhead().y - sy as f32).abs() < 0.15,
            "failed to descend diagonal Stairs: pos=({}, {})",
            sim.active_blockhead().x,
            sim.active_blockhead().y
        );

        // 5. A* horizontal approach emitting TraversalMode::Drop through Trapdoor over Ladder shaft
        sim.world_mut().set_tile(tx - 2, sy, TileId::Stone);
        sim.world_mut().set_tile(tx - 1, sy, TileId::Stone);
        sim.world_mut().set_tile(tx, sy, TileId::Trapdoor);
        sim.world_mut().set_tile(tx + 1, sy, TileId::Stone);
        for dx in -2..=1 {
            sim.world_mut().set_tile(tx + dx, sy - 1, TileId::Air);
            sim.world_mut().set_tile(tx + dx, sy - 2, TileId::Air);
        }
        sim.world_mut().set_tile(tx, sy + 1, TileId::Ladder);
        sim.world_mut().set_tile(tx, sy + 2, TileId::Ladder);
        sim.world_mut().set_tile(tx, sy + 3, TileId::Stone);
        sim.world_mut().set_tile(tx + 1, sy + 1, TileId::Air);
        sim.world_mut().set_tile(tx + 1, sy + 2, TileId::Air);
        sim.world_mut().set_tile(tx + 1, sy + 3, TileId::Stone);
        let side_path = find_path(
            sim.world(),
            tx - 2,
            sy - 1,
            tx + 1,
            sy + 2,
            0,
            MoveCapabilities::blockhead_default(),
        )
        .expect("path from side into trapdoor ladder shaft");
        assert!(
            side_path.iter().any(|s| s.mode == TraversalMode::Drop),
            "expected TraversalMode::Drop in path: {side_path:?}"
        );
        sim.active_blockhead_mut().clear_queue();
        sim.active_blockhead_mut().x = (tx - 2) as f32 + 0.5;
        sim.active_blockhead_mut().y = sy as f32;
        sim.active_blockhead_mut().vx = 0.0;
        sim.active_blockhead_mut().vy = 0.0;
        sim.tap_tile(tx + 1, sy + 2, TapMode::Action);
        for _ in 0..100 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            (sim.active_blockhead().x - ((tx + 1) as f32 + 0.5)).abs() < 0.6
                && (sim.active_blockhead().y - (sy + 3) as f32).abs() < 0.15,
            "A* Drop through Trapdoor over Ladder stalled: pos=({}, {})",
            sim.active_blockhead().x,
            sim.active_blockhead().y
        );

        // 6. A* TraversalMode::Drop through Trapdoor over plain Air + Stone cellar (no ladder)
        sim.world_mut().set_tile(tx, sy + 1, TileId::Air);
        sim.world_mut().set_tile(tx, sy + 2, TileId::Air);
        sim.active_blockhead_mut().clear_queue();
        sim.active_blockhead_mut().x = (tx - 2) as f32 + 0.5;
        sim.active_blockhead_mut().y = sy as f32;
        sim.active_blockhead_mut().vx = 0.0;
        sim.active_blockhead_mut().vy = 0.0;
        sim.tap_tile(tx + 1, sy + 2, TapMode::Action);
        for _ in 0..100 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            (sim.active_blockhead().x - ((tx + 1) as f32 + 0.5)).abs() < 0.6
                && (sim.active_blockhead().y - (sy + 3) as f32).abs() < 0.15,
            "A* Drop through Trapdoor over plain cellar stalled: pos=({}, {})",
            sim.active_blockhead().x,
            sim.active_blockhead().y
        );

        // 6b. A* TraversalMode::Drop through floating Stairs over plain Air + Stone cellar
        sim.world_mut().set_tile(tx, sy, TileId::Stairs);
        sim.active_blockhead_mut().clear_queue();
        sim.active_blockhead_mut().x = (tx - 2) as f32 + 0.5;
        sim.active_blockhead_mut().y = sy as f32;
        sim.active_blockhead_mut().vx = 0.0;
        sim.active_blockhead_mut().vy = 0.0;
        sim.tap_tile(tx + 1, sy + 2, TapMode::Action);
        for _ in 0..100 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            (sim.active_blockhead().x - ((tx + 1) as f32 + 0.5)).abs() < 0.6
                && (sim.active_blockhead().y - (sy + 3) as f32).abs() < 0.15,
            "A* Drop through floating Stairs stalled: pos=({}, {})",
            sim.active_blockhead().x,
            sim.active_blockhead().y
        );

        // 7. Floating diagonal Stairs ending flush with same-level Stone ledge (C2 1j reproducer)
        sim.creatures_mut().clear();
        let fx = sx + 20;
        for dx in 0..=8 {
            sim.world_mut().set_tile(fx + dx, sy, TileId::Stone);
            for dy in 1..=6 {
                sim.world_mut().set_tile(fx + dx, sy - dy, TileId::Air);
            }
        }
        sim.world_mut().set_tile(fx + 2, sy - 1, TileId::Stairs);
        sim.world_mut().set_tile(fx + 3, sy - 2, TileId::Stairs);
        sim.world_mut().set_tile(fx + 4, sy - 3, TileId::Stairs);
        sim.world_mut().set_tile(fx + 5, sy - 2, TileId::Stone);
        sim.world_mut().set_tile(fx + 6, sy - 2, TileId::Stone);

        sim.active_blockhead_mut().clear_queue();
        sim.active_blockhead_mut().x = (fx + 1) as f32 + 0.5;
        sim.active_blockhead_mut().y = sy as f32;
        sim.active_blockhead_mut().vx = 0.0;
        sim.active_blockhead_mut().vy = 0.0;
        sim.tap_tile(fx + 6, sy - 3, TapMode::Action);
        for _ in 0..120 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            (sim.active_blockhead().x - ((fx + 6) as f32 + 0.5)).abs() < 0.6
                && (sim.active_blockhead().y - (sy - 2) as f32).abs() < 0.15,
            "failed to exit floating diagonal Stairs onto flush same-level Stone ledge: pos=({}, {})",
            sim.active_blockhead().x,
            sim.active_blockhead().y
        );

        sim.creatures_mut().clear();
        sim.tap_tile(fx + 1, sy - 1, TapMode::Action);
        for _ in 0..120 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            (sim.active_blockhead().x - ((fx + 1) as f32 + 0.5)).abs() < 0.6
                && (sim.active_blockhead().y - sy as f32).abs() < 0.15,
            "failed to descend from flush same-level Stone ledge down floating Stairs: pos=({}, {})",
            sim.active_blockhead().x,
            sim.active_blockhead().y
        );
    }

    #[test]
    fn cave_troll_complete_barriers_melee_and_lair_tether() {
        let mut sim = Simulation::new(82, quick_rules());
        let sx = sim.world().spawn_x;
        let sy = sim.world().origin_surface_y_at(sx);
        sim.creatures_mut().clear();

        // Build 4-high dark chamber
        for dx in -2..=28 {
            sim.world_mut().set_tile(sx + dx, sy, TileId::Stone);
            for dy in 1..=4 {
                sim.world_mut().set_tile(sx + dx, sy - dy, TileId::Air);
            }
            sim.world_mut().set_tile(sx + dx, sy - 5, TileId::Stone);
        }
        sim.world_mut().recompute_lighting_full();

        // 1. 1-tile WoodDoor in a 4-high tall chamber: Troll must not step up over it
        sim.world_mut().set_tile(sx + 3, sy - 1, TileId::WoodDoor);
        sim.active_blockhead_mut().x = (sx + 5) as f32 + 0.5;
        sim.active_blockhead_mut().y = sy as f32;
        sim.creatures_mut().push(Creature::spawn(
            CreatureId(901),
            CreatureKind::CaveTroll,
            (sx + 1) as f32 + 0.5,
            sy as f32,
            Some(TilePos::new(sx, sy - 1)),
        ));
        let path_door = find_path(
            sim.world(),
            sx + 1,
            sy - 1,
            sx + 5,
            sy - 1,
            0,
            MoveCapabilities::cave_troll(),
        );
        if let Some(steps) = path_door {
            assert!(steps.iter().all(|s| s.x < sx + 3));
        }
        for _ in 0..80 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            sim.creatures()[0].x < (sx + 3) as f32,
            "troll stepped over 1-tile WoodDoor: x={}",
            sim.creatures()[0].x
        );

        // 2. 1-tile Trapdoor in a 4-high tall chamber: Troll must not step onto/over it
        sim.world_mut().set_tile(sx + 3, sy - 1, TileId::Trapdoor);
        sim.creatures_mut()[0].x = (sx + 1) as f32 + 0.5;
        sim.creatures_mut()[0].y = sy as f32;
        sim.creatures_mut()[0].active_path.clear();
        let path_trap = find_path(
            sim.world(),
            sx + 1,
            sy - 1,
            sx + 5,
            sy - 1,
            0,
            MoveCapabilities::cave_troll(),
        );
        if let Some(steps) = path_trap {
            assert!(steps.iter().all(|s| s.x < sx + 3));
        }
        for _ in 0..80 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            sim.creatures()[0].x < (sx + 3) as f32,
            "troll stepped over 1-tile Trapdoor: x={}",
            sim.creatures()[0].x
        );
        sim.world_mut().set_tile(sx + 3, sy - 1, TileId::Air);

        // 3. Vertical ladder head-row Trapdoor barrier
        sim.world_mut().set_tile(sx + 1, sy - 1, TileId::Ladder);
        sim.world_mut().set_tile(sx + 1, sy - 2, TileId::Ladder);
        sim.world_mut().set_tile(sx + 1, sy - 3, TileId::Trapdoor);
        sim.world_mut().set_tile(sx + 1, sy - 4, TileId::Air);
        sim.world_mut().set_tile(sx + 1, sy - 5, TileId::Air);
        sim.world_mut().set_tile(sx, sy - 3, TileId::Stone);
        sim.world_mut().set_tile(sx + 2, sy - 3, TileId::Stone);
        sim.active_blockhead_mut().x = (sx + 1) as f32 + 0.5;
        sim.active_blockhead_mut().y = (sy - 3) as f32;
        sim.creatures_mut()[0].x = (sx + 1) as f32 + 0.5;
        sim.creatures_mut()[0].y = sy as f32;
        sim.creatures_mut()[0].vy = -2.0;
        sim.creatures_mut()[0].active_path.clear();
        for _ in 0..60 {
            sim.step(0.05, ManualInput::default());
        }
        let head_row = (sim.creatures()[0].y - 0.1).floor() as i32 - 1;
        let trapdoor_bottom = (sy - 3 + 1) as f32;
        assert!(
            head_row > sy - 3,
            "troll clipped head into vertical ladder Trapdoor: head_row={head_row}"
        );
        assert!(
            sim.creatures()[0].aabb().min_y >= trapdoor_bottom - 1e-4,
            "troll AABB head penetrated vertical ladder Trapdoor: min_y={} < {trapdoor_bottom}",
            sim.creatures()[0].aabb().min_y
        );

        // 3b. Enclosed 1-wide water shaft under closed Trapdoor: zero AABB head penetration
        sim.world_mut().edit_tile(sx + 1, sy - 1, TileId::Water);
        sim.world_mut().edit_tile(sx + 1, sy - 2, TileId::Water);
        sim.world_mut().set_tile(sx, sy - 1, TileId::Stone);
        sim.world_mut().set_tile(sx, sy - 2, TileId::Stone);
        sim.world_mut().set_tile(sx + 2, sy - 1, TileId::Stone);
        sim.world_mut().set_tile(sx + 2, sy - 2, TileId::Stone);
        sim.creatures_mut()[0].x = (sx + 1) as f32 + 0.5;
        sim.creatures_mut()[0].y = sy as f32;
        sim.creatures_mut()[0].vy = -2.0;
        sim.creatures_mut()[0].active_path.clear();
        for _ in 0..60 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            sim.creatures()[0].aabb().min_y >= trapdoor_bottom - 1e-4,
            "troll AABB head penetrated vertical swim Trapdoor: min_y={} < {trapdoor_bottom}",
            sim.creatures()[0].aabb().min_y
        );

        // Clean ladder/water shaft
        for dy in 1..=4 {
            sim.world_mut().edit_tile(sx + 1, sy - dy, TileId::Air);
        }
        for dy in 1..=3 {
            sim.world_mut().set_tile(sx, sy - dy, TileId::Air);
            sim.world_mut().set_tile(sx + 2, sy - dy, TileId::Air);
        }
        sim.world_mut().set_tile(sx + 1, sy - 5, TileId::Stone);

        // 4. Vertical Trapdoor melee barrier
        sim.world_mut().set_tile(sx + 1, sy - 1, TileId::Stone);
        sim.world_mut().set_tile(sx + 1, sy - 2, TileId::Trapdoor);
        sim.world_mut().set_tile(sx, sy - 2, TileId::Stone);
        sim.world_mut().set_tile(sx + 2, sy - 2, TileId::Stone);
        sim.active_blockhead_mut().x = (sx + 1) as f32 + 0.5;
        sim.active_blockhead_mut().y = (sy - 1) as f32;
        sim.active_blockhead_mut().stats.health = 100.0;
        sim.creatures_mut()[0].x = (sx + 1) as f32 + 0.5;
        sim.creatures_mut()[0].y = (sy - 2) as f32;
        sim.creatures_mut()[0].attack_cooldown = 0.0;
        for _ in 0..60 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            (sim.active_blockhead().stats.health - 100.0).abs() < 1e-3,
            "troll dealt melee damage through closed vertical Trapdoor: hp={}",
            sim.active_blockhead().stats.health
        );
        sim.world_mut().set_tile(sx + 1, sy - 1, TileId::Air);
        sim.world_mut().set_tile(sx + 1, sy - 2, TileId::Air);
        sim.world_mut().set_tile(sx, sy - 2, TileId::Air);
        sim.world_mut().set_tile(sx + 2, sy - 2, TileId::Air);

        // 5. Horizontal WoodDoor melee barrier (including mid_x rounding edge case)
        sim.world_mut().set_tile(sx + 2, sy - 1, TileId::WoodDoor);
        sim.world_mut().set_tile(sx + 2, sy - 2, TileId::WoodDoor);
        sim.world_mut().set_tile(sx + 2, sy - 3, TileId::Stone);
        sim.world_mut().set_tile(sx + 2, sy - 4, TileId::Stone);
        sim.creatures_mut()[0].x = (sx + 1) as f32 + 0.65;
        sim.creatures_mut()[0].y = sy as f32;
        sim.creatures_mut()[0].attack_cooldown = 0.0;
        sim.active_blockhead_mut().x = (sx + 2) as f32 + 0.20;
        sim.active_blockhead_mut().y = sy as f32;
        sim.active_blockhead_mut().stats.health = 100.0;
        for _ in 0..60 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            (sim.active_blockhead().stats.health - 100.0).abs() < 1e-3,
            "troll dealt melee damage through closed horizontal WoodDoor: hp={}",
            sim.active_blockhead().stats.health
        );
        for dy in 1..=4 {
            sim.world_mut().set_tile(sx + 2, sy - dy, TileId::Air);
        }

        // 6. Lair tether <= 18 tiles
        sim.creatures_mut()[0].home_lair = Some(TilePos::new(sx, sy - 1));
        sim.creatures_mut()[0].x = (sx + 15) as f32 + 0.5;
        sim.creatures_mut()[0].y = sy as f32;
        sim.creatures_mut()[0].active_path.clear();
        sim.creatures_mut()[0].repath_timer = 0.0;
        sim.active_blockhead_mut().x = (sx + 22) as f32 + 0.5;
        sim.active_blockhead_mut().y = sy as f32;
        for _ in 0..80 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            sim.creatures()[0].x < (sx + 15) as f32,
            "troll ignored lair tether and chased BH past 18 tiles: x={}",
            sim.creatures()[0].x
        );

        sim.creatures_mut()[0].x = (sx + 20) as f32 + 0.5;
        sim.creatures_mut()[0].active_path.clear();
        sim.creatures_mut()[0].repath_timer = 0.0;
        sim.active_blockhead_mut().x = (sx + 22) as f32 + 0.5;
        for _ in 0..80 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            sim.creatures()[0].x < (sx + 19) as f32,
            "troll past 18-tile tether failed to return toward lair: x={}",
            sim.creatures()[0].x
        );
    }

    #[test]
    fn crop_planting_sapling_failure_and_full_aabb_self_trap_guard() {
        use crate::world::flora::PlantSpecies;

        let mut sim = Simulation::new(63, quick_rules());
        sim.creatures_mut().clear();
        let sx = sim.world().spawn_x;
        let sy = sim.world().origin_surface_y_at(sx);
        let w = sim.world().width() as i32;

        // Clear planting strip and underwater kelp basin
        for dx in 1..=7 {
            for dy in 1..=4 {
                sim.world_mut().set_tile(sx + dx, sy - dy, TileId::Air);
            }
        }
        sim.world_mut().edit_tile(sx + 2, sy, TileId::Dirt);
        sim.world_mut().edit_tile(sx + 3, sy, TileId::Compost);
        sim.world_mut().edit_tile(sx + 4, sy, TileId::Dirt);
        sim.world_mut().edit_tile(sx + 5, sy + 1, TileId::Sand);
        sim.world_mut().edit_tile(sx + 5, sy, TileId::Water);
        sim.world_mut().edit_tile(sx + 6, sy, TileId::Stone);
        sim.world_mut().flush_dirty_lighting();

        sim.active_blockhead_mut().x = (sx + 3) as f32 + 0.5;
        sim.active_blockhead_mut().y = sy as f32;
        let inv = &mut sim.active_blockhead_mut().inventory;
        inv.add_item(ItemId::Basket, 1);
        inv.add_item(ItemId::FlaxSeed, 2);
        inv.add_item(ItemId::Carrot, 2);
        inv.add_item(ItemId::CoffeeCherry, 2);
        inv.add_item(ItemId::Kelp, 2);
        inv.add_item(ItemId::AppleSapling, 2);
        inv.add_item(ItemId::Stone, 4);

        // 1. FlaxSeed planting via Simulation
        let flax_slot = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::FlaxSeed)
            .expect("flax slot");
        assert!(sim.select_slot_for_place(flax_slot));
        sim.tap_tile(sx + 2, sy - 1, TapMode::Place);
        for _ in 0..5 {
            sim.step(0.05, ManualInput::default());
        }
        assert_eq!(sim.world().tile_at(sx + 2, sy - 1), TileId::FlaxCrop);
        assert_eq!(
            sim.world().plants[&TilePos::new(sx + 2, sy - 1)].species,
            PlantSpecies::Flax
        );
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::FlaxSeed), 1);

        // 2. Carrot planting via select_slot_for_place does NOT eat Carrot
        let carrot_slot = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::Carrot)
            .expect("carrot slot");
        assert!(sim.select_slot_for_place(carrot_slot));
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::Carrot), 2);
        sim.tap_tile(sx + 3, sy - 1, TapMode::Place);
        for _ in 0..5 {
            sim.step(0.05, ManualInput::default());
        }
        assert_eq!(sim.world().tile_at(sx + 3, sy - 1), TileId::CarrotCrop);
        assert_eq!(
            sim.world().plants[&TilePos::new(sx + 3, sy - 1)].species,
            PlantSpecies::Carrot
        );
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::Carrot), 1);

        // 3. CoffeeCherry planting
        let coffee_slot = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::CoffeeCherry)
            .expect("coffee slot");
        assert!(sim.select_slot_for_place(coffee_slot));
        sim.tap_tile(sx + 4, sy - 1, TapMode::Place);
        for _ in 0..5 {
            sim.step(0.05, ManualInput::default());
        }
        assert_eq!(sim.world().tile_at(sx + 4, sy - 1), TileId::CoffeePlant);
        assert_eq!(
            sim.world().plants[&TilePos::new(sx + 4, sy - 1)].species,
            PlantSpecies::Coffee
        );
        assert_eq!(
            sim.active_blockhead().inventory.count(ItemId::CoffeeCherry),
            1
        );

        // 4. Kelp planting preserves MAX_FLUID and does NOT eat Kelp
        let kelp_slot = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::Kelp)
            .expect("kelp slot");
        assert!(sim.select_slot_for_place(kelp_slot));
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::Kelp), 2);
        sim.tap_tile(sx + 5, sy, TapMode::Place);
        for _ in 0..5 {
            sim.step(0.05, ManualInput::default());
        }
        assert_eq!(sim.world().tile_at(sx + 5, sy), TileId::Kelp);
        assert_eq!(sim.world().fluid_level_at(sx + 5, sy), MAX_FLUID);
        assert_eq!(
            sim.world().plants[&TilePos::new(sx + 5, sy)].species,
            PlantSpecies::Kelp
        );
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::Kelp), 1);

        // Normal food eating via select_slot still works
        sim.active_blockhead_mut().stats.hunger = 50.0;
        let carrot_slot_now = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::Carrot)
            .expect("remaining carrot");
        sim.select_slot(carrot_slot_now);
        assert!(sim.active_blockhead().stats.hunger > 50.0);
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::Carrot), 0);

        // 5. Failed AppleSapling on Stone never falls through to raw edit_tile
        sim.active_blockhead_mut().x = (sx + 5) as f32 + 0.5;
        let sapling_slot = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::AppleSapling)
            .expect("sapling slot");
        assert!(sim.select_slot_for_place(sapling_slot));
        sim.tap_tile(sx + 6, sy - 1, TapMode::Place);
        for _ in 0..5 {
            sim.step(0.05, ManualInput::default());
        }
        assert_eq!(sim.world().tile_at(sx + 6, sy - 1), TileId::Air);
        assert!(!sim.world().plants.contains_key(&TilePos::new(sx + 6, sy - 1)));
        assert_eq!(
            sim.active_blockhead().inventory.count(ItemId::AppleSapling),
            2
        );

        // 6. Full-AABB self-trap guard (off-center right edge overlaps sx + 2)
        sim.world_mut().edit_tile(sx + 2, sy - 1, TileId::Air);
        sim.active_blockhead_mut().x = (sx + 1) as f32 + 0.85;
        sim.active_blockhead_mut().y = sy as f32;
        let stone_slot = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::Stone)
            .expect("stone slot");
        assert!(sim.select_slot_for_place(stone_slot));
        sim.tap_tile(sx + 2, sy - 1, TapMode::Place);
        for _ in 0..5 {
            sim.step(0.05, ManualInput::default());
        }
        assert_eq!(sim.world().tile_at(sx + 2, sy - 1), TileId::Air);
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::Stone), 4);

        // 7. Full-AABB self-trap guard across wrap seam (x = w - 1 + 0.85 overlaps tile 0)
        let sy0 = sim.world().origin_surface_y_at(0);
        sim.world_mut().set_tile(w - 1, sy0, TileId::Stone);
        sim.world_mut().set_tile(0, sy0, TileId::Stone);
        sim.world_mut().edit_tile(w - 1, sy0 - 1, TileId::Air);
        sim.world_mut().edit_tile(w - 1, sy0 - 2, TileId::Air);
        sim.world_mut().edit_tile(0, sy0 - 1, TileId::Air);
        sim.world_mut().edit_tile(0, sy0 - 2, TileId::Air);
        sim.active_blockhead_mut().x = (w - 1) as f32 + 0.85;
        sim.active_blockhead_mut().y = sy0 as f32;
        sim.tap_tile(0, sy0 - 1, TapMode::Place);
        for _ in 0..5 {
            sim.step(0.05, ManualInput::default());
        }
        assert_eq!(sim.world().tile_at(0, sy0 - 1), TileId::Air);
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::Stone), 4);
    }

    #[test]
    fn speed_buffed_one_wide_shaft_drops_succeed_across_subtile_offsets() {
        #[derive(Clone, Copy)]
        struct ShaftCase {
            name: &'static str,
            top_tile: TileId,
            shaft_tile: TileId,
        }

        #[derive(Clone, Copy)]
        struct BuffCase {
            name: &'static str,
            coffee: bool,
            boots: bool,
        }

        let shafts = [
            ShaftCase {
                name: "trapdoor_ladder",
                top_tile: TileId::Trapdoor,
                shaft_tile: TileId::Ladder,
            },
            ShaftCase {
                name: "trapdoor_cellar",
                top_tile: TileId::Trapdoor,
                shaft_tile: TileId::Air,
            },
            ShaftCase {
                name: "stairs_cellar",
                top_tile: TileId::Stairs,
                shaft_tile: TileId::Air,
            },
            ShaftCase {
                name: "open_air_cellar",
                top_tile: TileId::Air,
                shaft_tile: TileId::Air,
            },
        ];

        let buffs = [
            BuffCase {
                name: "coffee",
                coffee: true,
                boots: false,
            },
            BuffCase {
                name: "south_pole_boots",
                coffee: false,
                boots: true,
            },
            BuffCase {
                name: "coffee_and_south_pole_boots",
                coffee: true,
                boots: true,
            },
        ];

        let mut sim = Simulation::new(44, quick_rules());
        sim.creatures_mut().clear();

        let start_col = 25_i32;
        let shaft_x = 28_i32;
        let goal_x = 30_i32;
        let sy = 54_i32;

        // Build clean dry 1-wide shaft chamber at x = 28, surface y = 54, cellar floor y = 57.
        for x in (start_col - 2)..=(goal_x + 2) {
            for y in (sy - 4)..=(sy + 4) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
            sim.world_mut().edit_tile(x, sy, TileId::Stone);
            sim.world_mut().edit_tile(x, sy + 3, TileId::Stone);
        }
        for y in (sy + 1)..=(sy + 2) {
            sim.world_mut().edit_tile(shaft_x - 1, y, TileId::Stone);
            sim.world_mut().edit_tile(goal_x + 1, y, TileId::Stone);
        }

        let mut offsets: Vec<f32> = (0..20).map(|i| i as f32 * 0.05).collect();
        offsets.push(0.370);

        for shaft in shafts {
            sim.world_mut().edit_tile(shaft_x, sy, shaft.top_tile);
            sim.world_mut().edit_tile(shaft_x, sy + 1, shaft.shaft_tile);
            sim.world_mut().edit_tile(shaft_x, sy + 2, shaft.shaft_tile);
            sim.world_mut().flush_dirty_lighting();

            for buff in buffs {
                for &offset in &offsets {
                    sim.creatures_mut().clear();
                    let start_x = start_col as f32 + offset;
                    let bh = sim.active_blockhead_mut();
                    bh.clear_queue();
                    bh.x = start_x;
                    bh.y = sy as f32;
                    bh.vx = 0.0;
                    bh.vy = 0.0;
                    bh.activity = ActivityState::Idle;
                    bh.stats = crate::entities::SurvivalStats::default();
                    bh.coffee_buff_timer = if buff.coffee { 120.0 } else { 0.0 };
                    bh.equipment.feet = if buff.boots {
                        Some(ItemStack::new(ItemId::SouthPoleBoots, 1))
                    } else {
                        None
                    };

                    sim.tap_tile(goal_x, sy + 2, TapMode::Action);
                    for _ in 0..100 {
                        sim.step(0.05, ManualInput::default());
                    }

                    let bh = sim.active_blockhead();
                    assert!(
                        (bh.x - (goal_x as f32 + 0.5)).abs() < 0.6
                            && (bh.y - (sy + 3) as f32).abs() < 0.15,
                        "failed 1-wide drop for shaft={} buff={} start_x={start_x:.3}: end=({:.3}, {:.3}) front={:?}",
                        shaft.name,
                        buff.name,
                        bh.x,
                        bh.y,
                        bh.active_path.first()
                    );
                }
            }
        }

        // Fine 200-offset sub-tile sweep on open-Air 1-wide shaft at maximum speed (Coffee + SouthPoleBoots).
        sim.world_mut().edit_tile(shaft_x, sy, TileId::Air);
        sim.world_mut().edit_tile(shaft_x, sy + 1, TileId::Air);
        sim.world_mut().edit_tile(shaft_x, sy + 2, TileId::Air);
        sim.world_mut().flush_dirty_lighting();
        for i in 0..200 {
            sim.creatures_mut().clear();
            let start_x = start_col as f32 + i as f32 * 0.005;
            let bh = sim.active_blockhead_mut();
            bh.clear_queue();
            bh.x = start_x;
            bh.y = sy as f32;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.activity = ActivityState::Idle;
            bh.stats = crate::entities::SurvivalStats::default();
            bh.coffee_buff_timer = 120.0;
            bh.equipment.feet = Some(ItemStack::new(ItemId::SouthPoleBoots, 1));

            sim.tap_tile(goal_x, sy + 2, TapMode::Action);
            for _ in 0..100 {
                sim.step(0.05, ManualInput::default());
            }
            let bh = sim.active_blockhead();
            assert!(
                (bh.x - (goal_x as f32 + 0.5)).abs() < 0.6
                    && (bh.y - (sy + 3) as f32).abs() < 0.15,
                "failed 200-offset open-Air drop at start_x={start_x:.3}: end=({:.3}, {:.3}) front={:?}",
                bh.x,
                bh.y,
                bh.active_path.first()
            );
        }
    }

    #[test]
    fn midair_jump_rejected_while_falling_through_one_way_floors() {
        let mut sim = Simulation::new(45, quick_rules());
        sim.creatures_mut().clear();

        let tx = 28_i32;
        let floor_y = 54_i32;
        for dx in -1..=1 {
            for dy in -3..=3 {
                sim.world_mut().edit_tile(tx + dx, floor_y + dy, TileId::Air);
            }
            sim.world_mut().edit_tile(tx + dx, floor_y + 4, TileId::Stone);
        }

        for tile in [TileId::Trapdoor, TileId::Stairs] {
            sim.world_mut().edit_tile(tx, floor_y, tile);
            sim.world_mut().flush_dirty_lighting();

            // Falling inside the one-way floor tile must never trigger a mid-air jump.
            let bh = sim.active_blockhead_mut();
            bh.clear_queue();
            bh.x = tx as f32 + 0.5;
            bh.y = floor_y as f32 + 0.5;
            bh.vx = 0.0;
            bh.vy = 5.0;
            bh.stats.energy = 100.0;
            bh.stats.happiness = 100.0;

            sim.step(
                0.05,
                ManualInput {
                    jump: true,
                    ..Default::default()
                },
            );
            assert!(
                sim.active_blockhead().vy > 0.0
                    && sim.active_blockhead().y > floor_y as f32 + 0.5,
                "mid-air jump fired inside {tile:?}: y={:.3} vy={:.3}",
                sim.active_blockhead().y,
                sim.active_blockhead().vy
            );

            // Positive control: standing flush on top of the one-way floor still allows jumping.
            let bh = sim.active_blockhead_mut();
            bh.clear_queue();
            bh.x = tx as f32 + 0.5;
            bh.y = floor_y as f32;
            bh.vx = 0.0;
            bh.vy = 0.0;
            sim.step(
                0.05,
                ManualInput {
                    jump: true,
                    ..Default::default()
                },
            );
            assert!(
                sim.active_blockhead().vy < 0.0 && sim.active_blockhead().y < floor_y as f32,
                "standing jump failed on top of {tile:?}: y={:.3} vy={:.3}",
                sim.active_blockhead().y,
                sim.active_blockhead().vy
            );
        }
    }

    #[test]
    fn one_wide_ladder_shaft_ascent_exits_and_caps_succeed() {
        #[derive(Clone, Copy)]
        struct AscentCase {
            name: &'static str,
            cap_tile: TileId,
            target_dx: i32,
        }

        #[derive(Clone, Copy)]
        struct DtCase {
            dt: f32,
            steps: usize,
        }

        let cases = [
            AscentCase {
                name: "trapdoor_cap_to_top_of_trapdoor",
                cap_tile: TileId::Trapdoor,
                target_dx: 0,
            },
            AscentCase {
                name: "trapdoor_cap_to_left_ledge",
                cap_tile: TileId::Trapdoor,
                target_dx: -3,
            },
            AscentCase {
                name: "trapdoor_cap_to_right_ledge",
                cap_tile: TileId::Trapdoor,
                target_dx: 3,
            },
            AscentCase {
                name: "openair_cap_to_left_ledge",
                cap_tile: TileId::Air,
                target_dx: -3,
            },
            AscentCase {
                name: "ladder_cap_to_left_ledge",
                cap_tile: TileId::Ladder,
                target_dx: -3,
            },
            AscentCase {
                name: "ladder_cap_to_top_of_ladder",
                cap_tile: TileId::Ladder,
                target_dx: 0,
            },
        ];

        let dt_cases = [
            DtCase { dt: 0.001, steps: 6000 },
            DtCase { dt: 0.05, steps: 120 },
            DtCase { dt: 0.2, steps: 120 },
        ];

        let mut sim = Simulation::new(46, quick_rules());
        sim.creatures_mut().clear();
        let sy = 54_i32;

        // Test both interior column (28) and cylindrical wrap seam (0).
        for shaft_x in [28_i32, 0_i32] {
            for dx in -5..=5 {
                let x = sim.world().wrap_x(shaft_x + dx) as i32;
                for y in (sy - 4)..=(sy + 4) {
                    sim.world_mut().edit_tile(x, y, TileId::Air);
                }
                sim.world_mut().edit_tile(x, sy, TileId::Stone);
                sim.world_mut().edit_tile(x, sy + 3, TileId::Stone);
            }
            for y in (sy + 1)..=(sy + 2) {
                sim.world_mut().edit_tile(shaft_x - 1, y, TileId::Stone);
                sim.world_mut().edit_tile(shaft_x + 3, y, TileId::Stone);
            }
            sim.world_mut().edit_tile(shaft_x, sy + 1, TileId::Ladder);
            sim.world_mut().edit_tile(shaft_x, sy + 2, TileId::Ladder);

            for case in cases {
                sim.world_mut().edit_tile(shaft_x, sy, case.cap_tile);
                sim.world_mut().flush_dirty_lighting();

                let target_x = sim.world().wrap_x(shaft_x + case.target_dx) as i32;
                let target_y = sy - 1;
                let start_x = sim.world().wrap_x_f32((shaft_x + 2) as f32 + 0.5);

                for buffed in [false, true] {
                    for dt_case in dt_cases {
                        sim.creatures_mut().clear();
                        let bh = sim.active_blockhead_mut();
                        bh.clear_queue();
                        bh.x = start_x;
                        bh.y = (sy + 3) as f32;
                        bh.vx = 0.0;
                        bh.vy = 0.0;
                        bh.activity = ActivityState::Idle;
                        bh.stats = crate::entities::SurvivalStats::default();
                        bh.coffee_buff_timer = if buffed { 120.0 } else { 0.0 };
                        bh.equipment.feet = if buffed {
                            Some(ItemStack::new(ItemId::SouthPoleBoots, 1))
                        } else {
                            None
                        };

                        sim.tap_tile(target_x, target_y, TapMode::Action);
                        for _ in 0..dt_case.steps {
                            sim.step(dt_case.dt, ManualInput::default());
                            if sim.active_blockhead().action_queue.is_empty() {
                                break;
                            }
                        }

                        // Settle gravity and verify resting stability on surface / Trapdoor / Ladder cap.
                        for _ in 0..20 {
                            sim.step(0.05, ManualInput::default());
                        }

                        let bh = sim.active_blockhead();
                        let expected_x = target_x as f32 + 0.5;
                        let expected_y = sy as f32;
                        let dx_err = sim.world().shortest_dx(bh.x, expected_x).abs();
                        let dy_err = (bh.y - expected_y).abs();
                        assert!(
                            dx_err < 0.6 && dy_err < 0.005 && bh.action_queue.is_empty(),
                            "failed ladder ascent case={} shaft_x={shaft_x} buffed={buffed} dt={}: end=({:.3}, {:.3}) expected=({:.1}, {:.1}) front={:?} qlen={}",
                            case.name,
                            dt_case.dt,
                            bh.x,
                            bh.y,
                            expected_x,
                            expected_y,
                            bh.active_path.first(),
                            bh.action_queue.len()
                        );
                    }
                }
            }
        }

        // Negative control: idle Blockhead over open-Air shaft with Ladder below must fall, not float.
        sim.world_mut().edit_tile(28, sy, TileId::Air);
        sim.world_mut().edit_tile(28, sy + 1, TileId::Ladder);
        sim.world_mut().flush_dirty_lighting();
        let bh = sim.active_blockhead_mut();
        bh.clear_queue();
        bh.x = 28.5;
        bh.y = sy as f32;
        bh.vx = 0.0;
        bh.vy = 0.0;
        for _ in 0..20 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            sim.active_blockhead().y > sy as f32 + 0.5,
            "idle blockhead floated over open-Air shaft with Ladder below: y={:.3}",
            sim.active_blockhead().y
        );
    }

    #[test]
    fn one_wide_water_shaft_drops_succeed_for_trapdoor_stairs_and_air() {
        #[derive(Clone, Copy)]
        struct WaterCapCase {
            name: &'static str,
            top_tile: TileId,
        }

        let mut sim = Simulation::new(47, quick_rules());
        sim.creatures_mut().clear();

        let start_col = 25_i32;
        let shaft_x = 28_i32;
        let goal_x = 30_i32;
        let sy = 54_i32;

        // Build walled 1-wide water shaft cistern at x = 28, surface y = 54, water rows 55..=56.
        for x in (start_col - 2)..=(goal_x + 2) {
            for y in (sy - 4)..=(sy + 4) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
            sim.world_mut().edit_tile(x, sy, TileId::Stone);
            sim.world_mut().edit_tile(x, sy + 3, TileId::Stone);
        }
        for y in (sy + 1)..=(sy + 2) {
            sim.world_mut().edit_tile(shaft_x - 1, y, TileId::Stone);
            sim.world_mut().edit_tile(goal_x + 1, y, TileId::Stone);
            for x in shaft_x..=goal_x {
                sim.world_mut().edit_tile(x, y, TileId::Water);
                if let Some(idx) = sim.world().tile_index(x, y) {
                    sim.world_mut().fluid_level[idx] = MAX_FLUID;
                }
            }
        }

        let caps = [
            WaterCapCase {
                name: "trapdoor_over_water",
                top_tile: TileId::Trapdoor,
            },
            WaterCapCase {
                name: "stairs_over_water",
                top_tile: TileId::Stairs,
            },
        ];

        let mut offsets: Vec<f32> = (0..20).map(|i| i as f32 * 0.05).collect();
        offsets.push(0.370);

        for cap in caps {
            sim.world_mut().edit_tile(shaft_x, sy, cap.top_tile);
            sim.world_mut().flush_dirty_lighting();

            for buffed in [false, true] {
                for &offset in &offsets {
                    sim.creatures_mut().clear();
                    let start_x = start_col as f32 + offset;
                    let bh = sim.active_blockhead_mut();
                    bh.clear_queue();
                    bh.x = start_x;
                    bh.y = sy as f32;
                    bh.vx = 0.0;
                    bh.vy = 0.0;
                    bh.activity = ActivityState::Idle;
                    bh.stats = crate::entities::SurvivalStats::default();
                    bh.coffee_buff_timer = if buffed { 120.0 } else { 0.0 };
                    bh.equipment.feet = if buffed {
                        Some(ItemStack::new(ItemId::SouthPoleBoots, 1))
                    } else {
                        None
                    };

                    sim.tap_tile(goal_x, sy + 2, TapMode::Action);
                    for _ in 0..160 {
                        sim.step(0.05, ManualInput::default());
                        if sim.active_blockhead().action_queue.is_empty() {
                            break;
                        }
                    }

                    let bh = sim.active_blockhead();
                    assert!(
                        (bh.x - (goal_x as f32 + 0.5)).abs() < 0.6
                            && (bh.y - (sy + 3) as f32).abs() < 0.5
                            && bh.action_queue.is_empty(),
                        "failed water shaft drop case={} buffed={buffed} start_x={start_x:.3}: end=({:.3}, {:.3}) front={:?}",
                        cap.name,
                        bh.x,
                        bh.y,
                        bh.active_path.first()
                    );
                }
            }
        }

        // Fine 200-offset sweep on open-Air over Water at Coffee + SouthPoleBoots (including 25.370).
        sim.world_mut().edit_tile(shaft_x, sy, TileId::Air);
        sim.world_mut().flush_dirty_lighting();
        for i in 0..200 {
            sim.creatures_mut().clear();
            let start_x = start_col as f32 + i as f32 * 0.005;
            let bh = sim.active_blockhead_mut();
            bh.clear_queue();
            bh.x = start_x;
            bh.y = sy as f32;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.activity = ActivityState::Idle;
            bh.stats = crate::entities::SurvivalStats::default();
            bh.coffee_buff_timer = 120.0;
            bh.equipment.feet = Some(ItemStack::new(ItemId::SouthPoleBoots, 1));

            sim.tap_tile(goal_x, sy + 2, TapMode::Action);
            for _ in 0..160 {
                sim.step(0.05, ManualInput::default());
                if sim.active_blockhead().action_queue.is_empty() {
                    break;
                }
            }

            let bh = sim.active_blockhead();
            assert!(
                (bh.x - (goal_x as f32 + 0.5)).abs() < 0.6
                    && (bh.y - (sy + 3) as f32).abs() < 0.5
                    && bh.action_queue.is_empty(),
                "failed 200-offset open-Air water drop start_x={start_x:.3}: end=({:.3}, {:.3}) front={:?}",
                bh.x,
                bh.y,
                bh.active_path.first()
            );
        }
    }

    #[test]
    fn step_rejects_non_finite_and_non_positive_dt() {
        let mut sim = Simulation::new(48, quick_rules());
        sim.creatures_mut().clear();
        let x0 = sim.active_blockhead().x;
        let y0 = sim.active_blockhead().y;
        let vx0 = sim.active_blockhead().vx;
        let vy0 = sim.active_blockhead().vy;
        let tick0 = sim.tick_accum();
        let tod0 = sim.time_of_day();

        let bad_dts = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0, -0.0, 0.0];
        for bad_dt in bad_dts {
            sim.step(
                bad_dt,
                ManualInput {
                    dx: 1.0,
                    jump: true,
                    ..Default::default()
                },
            );
            let bh = sim.active_blockhead();
            assert!(bh.x.is_finite() && bh.y.is_finite() && bh.vx.is_finite() && bh.vy.is_finite());
            assert!(sim.tick_accum().is_finite() && sim.time_of_day().is_finite());
            assert_eq!(bh.x, x0, "dt={bad_dt:?} mutated x");
            assert_eq!(bh.y, y0, "dt={bad_dt:?} mutated y");
            assert_eq!(bh.vx, vx0, "dt={bad_dt:?} mutated vx");
            assert_eq!(bh.vy, vy0, "dt={bad_dt:?} mutated vy");
            assert_eq!(sim.tick_accum(), tick0, "dt={bad_dt:?} mutated tick_accum");
            assert_eq!(sim.time_of_day(), tod0, "dt={bad_dt:?} mutated time_of_day");
        }

        // Positive control: normal dt advances simulation cleanly.
        sim.step(0.05, ManualInput::default());
        assert!((sim.tick_accum() - 0.05).abs() < 1e-6);
        assert!(sim.active_blockhead().x.is_finite() && sim.active_blockhead().y.is_finite());
    }

    #[test]
    fn upward_and_diagonal_underwater_swim_moves_complete_across_dts() {
        use crate::rules::TemperatureSetting;

        #[derive(Clone, Copy)]
        struct SwimMoveCase {
            name: &'static str,
            start_x: i32,
            start_y: i32,
            goal_x: i32,
            goal_y: i32,
            expect_air_refill: bool,
        }

        #[derive(Clone, Copy)]
        struct DtBudget {
            dt: f32,
            steps: usize,
        }

        let mut rules = quick_rules();
        rules.temperature = TemperatureSetting::Hot;
        let mut sim = Simulation::new(49, rules);
        sim.creatures_mut().clear();

        // Build walled warm water cistern: rows 54..=57 are Water, row 58 is Stone floor, rows <=53 are Air.
        for x in 26..=34 {
            for y in 50..=53 {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
            for y in 54..=57 {
                if x == 26 || x == 34 {
                    sim.world_mut().edit_tile(x, y, TileId::Stone);
                } else {
                    sim.world_mut().edit_tile(x, y, TileId::Water);
                    if let Some(idx) = sim.world().tile_index(x, y) {
                        sim.world_mut().fluid_level[idx] = MAX_FLUID;
                    }
                }
            }
            sim.world_mut().edit_tile(x, 58, TileId::Stone);
        }
        sim.world_mut().flush_dirty_lighting();

        let cases = [
            SwimMoveCase {
                name: "straight_up_submerged",
                start_x: 30,
                start_y: 57,
                goal_x: 30,
                goal_y: 55,
                expect_air_refill: false,
            },
            SwimMoveCase {
                name: "straight_up_to_surface_air",
                start_x: 30,
                start_y: 57,
                goal_x: 30,
                goal_y: 54,
                expect_air_refill: true,
            },
            SwimMoveCase {
                name: "up_and_horizontal_swim",
                start_x: 30,
                start_y: 56,
                goal_x: 31,
                goal_y: 55,
                expect_air_refill: false,
            },
        ];

        let budgets = [
            DtBudget { dt: 0.001, steps: 6000 },
            DtBudget { dt: 0.016, steps: 400 },
            DtBudget { dt: 0.05, steps: 140 },
        ];

        for case in cases {
            for buffed in [false, true] {
                for budget in budgets {
                    sim.creatures_mut().clear();
                    let bh = sim.active_blockhead_mut();
                    bh.clear_queue();
                    bh.x = case.start_x as f32 + 0.5;
                    bh.y = (case.start_y + 1) as f32;
                    bh.vx = 0.0;
                    bh.vy = 0.0;
                    bh.activity = ActivityState::Idle;
                    bh.stats = crate::entities::SurvivalStats::default();
                    if case.expect_air_refill {
                        bh.stats.oxygen = 50.0;
                    }
                    bh.coffee_buff_timer = if buffed { 120.0 } else { 0.0 };
                    bh.equipment.feet = if buffed {
                        Some(ItemStack::new(ItemId::SouthPoleBoots, 1))
                    } else {
                        None
                    };

                    sim.tap_tile(case.goal_x, case.goal_y, TapMode::Action);
                    for _ in 0..budget.steps {
                        sim.step(budget.dt, ManualInput::default());
                        if sim.active_blockhead().action_queue.is_empty() {
                            break;
                        }
                    }

                    let bh = sim.active_blockhead();
                    let px = bh.x.floor() as i32;
                    let py = (bh.y - 0.1).floor() as i32;
                    assert!(
                        bh.action_queue.is_empty()
                            && px == case.goal_x
                            && py == case.goal_y
                            && bh.x.is_finite()
                            && bh.y.is_finite(),
                        "upward swim case={} buffed={buffed} dt={}: end=({:.3}, {:.3}) tile=({px}, {py}) expected=({}, {}) qlen={} front={:?}",
                        case.name,
                        budget.dt,
                        bh.x,
                        bh.y,
                        case.goal_x,
                        case.goal_y,
                        bh.action_queue.len(),
                        bh.active_path.first()
                    );

                    if case.expect_air_refill {
                        let oxy_at_surface = bh.stats.oxygen;
                        sim.step(0.05, ManualInput::default());
                        assert!(
                            sim.active_blockhead().stats.oxygen > oxy_at_surface,
                            "expected oxygen to refill at surface water: before={oxy_at_surface:.2} after={:.2}",
                            sim.active_blockhead().stats.oxygen
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn swim_out_of_ocean_basin_and_one_wide_water_shafts_astar_and_manual() {
        use crate::rules::TemperatureSetting;

        // 1. Real generated standard world: natural warm ocean shore climb-out (A* and manual).
        let mut std_sim = Simulation::new(42, CustomRules::standard());
        std_sim.creatures_mut().clear();
        let w = std_sim.world().width() as i32;
        let sea_y = std_sim.world().sea_level_y;
        let day_b = std_sim.day_brightness();
        let tilt = World::season_axial_tilt(1, std_sim.time_of_day());

        let mut natural_shores: Vec<(i32, i32)> = Vec::new();
        for x in 0..w {
            if !std_sim.world().is_water_at(x, sea_y)
                || std_sim.world().tile_at(x, sea_y - 1).is_solid()
                || std_sim.world().tile_at(x, sea_y - 2).is_solid()
            {
                continue;
            }
            let temp = std_sim
                .world()
                .ambient_temperature_c(x, sea_y, day_b, tilt, std_sim.rules());
            if temp < 4.0 {
                continue;
            }
            for dir in [-1_i32, 1_i32] {
                let nx = std_sim.world().wrap_x(x + dir) as i32;
                if std_sim.world().tile_at(nx, sea_y).is_solid()
                    && !std_sim.world().tile_at(nx, sea_y - 1).is_solid()
                    && !std_sim.world().tile_at(nx, sea_y - 2).is_solid()
                    && !std_sim.world().is_water_at(nx, sea_y - 1)
                    && std_sim.world().tile_at(nx, sea_y - 1).station_kind().is_none()
                    && !std_sim.world().tile_at(nx, sea_y - 1).is_mineable()
                {
                    natural_shores.push((x, nx));
                    break;
                }
            }
            if natural_shores.len() >= 3 {
                break;
            }
        }
        assert!(
            natural_shores.len() >= 2,
            "expected at least 2 natural warm ocean shores in seed 42 standard world, found {}",
            natural_shores.len()
        );

        for &(water_x, shore_x) in &natural_shores {
            std_sim.creatures_mut().clear();
            let bh = std_sim.active_blockhead_mut();
            bh.clear_queue();
            bh.x = water_x as f32 + 0.5;
            bh.y = (sea_y + 1) as f32;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.activity = ActivityState::Idle;
            bh.stats = crate::entities::SurvivalStats::default();

            std_sim.tap_tile(shore_x, sea_y - 1, TapMode::Action);
            for _ in 0..160 {
                std_sim.step(0.05, ManualInput::default());
                if std_sim.active_blockhead().action_queue.is_empty() {
                    break;
                }
            }
            std_sim.step(0.05, ManualInput::default());

            let bh = std_sim.active_blockhead();
            let px = std_sim.world().wrap_x(bh.x.floor() as i32) as i32;
            let py = (bh.y - 0.1).floor() as i32;
            assert!(
                bh.action_queue.is_empty()
                    && px == shore_x
                    && py == sea_y - 1
                    && bh.activity != ActivityState::Swimming,
                "natural ocean A* climb-out failed ({water_x}->{shore_x}, sea_y={sea_y}): end=({:.3}, {:.3}) tile=({px}, {py}) act={:?} qlen={} front={:?}",
                bh.x,
                bh.y,
                bh.activity,
                bh.action_queue.len(),
                bh.active_path.first()
            );
        }

        // Manual climb-out on the first natural warm ocean shore across (dy=-1), (dy=-1,jump), and (jump).
        let (nat_water_x, nat_shore_x) = natural_shores[0];
        let shore_dir = std_sim
            .world()
            .shortest_dx_i32(nat_water_x, nat_shore_x)
            .signum() as f32;
        let manual_inputs = [
            ManualInput {
                dx: shore_dir,
                dy: -1.0,
                jump: false,
                fly_up: false,
            },
            ManualInput {
                dx: shore_dir,
                dy: -1.0,
                jump: true,
                fly_up: false,
            },
            ManualInput {
                dx: shore_dir,
                dy: 0.0,
                jump: true,
                fly_up: false,
            },
        ];
        for input in manual_inputs {
            std_sim.creatures_mut().clear();
            let bh = std_sim.active_blockhead_mut();
            bh.clear_queue();
            bh.x = nat_water_x as f32 + 0.5;
            bh.y = (sea_y + 1) as f32;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.activity = ActivityState::Idle;
            bh.stats = crate::entities::SurvivalStats::default();

            let mut climbed = false;
            for _ in 0..80 {
                std_sim.step(0.05, input);
                let bh = std_sim.active_blockhead();
                let px = std_sim.world().wrap_x(bh.x.floor() as i32) as i32;
                if px == nat_shore_x && bh.y <= sea_y as f32 + 0.05 {
                    climbed = true;
                    break;
                }
            }
            assert!(
                climbed,
                "manual natural ocean shore climb-out failed for input={input:?}: end=({:.3}, {:.3}) target_x={nat_shore_x} sea_y={sea_y}",
                std_sim.active_blockhead().x,
                std_sim.active_blockhead().y
            );
        }

        // 2. Controlled basin swim + shore climb-out (pathfind.rs:536 geometry) at normal & buffed speeds.
        let mut warm_rules = quick_rules();
        warm_rules.temperature = TemperatureSetting::Hot;
        let mut sim = Simulation::new(51, warm_rules);
        sim.creatures_mut().clear();

        let bx = 60_i32;
        let b_sy = 54_i32;
        for dx in 0..=6 {
            for dy in -2..=3 {
                sim.world_mut().edit_tile(bx + dx, b_sy + dy, TileId::Air);
            }
            sim.world_mut().edit_tile(bx + dx, b_sy + 4, TileId::Stone);
        }
        sim.world_mut().edit_tile(bx, b_sy + 1, TileId::Stone);
        sim.world_mut().edit_tile(bx + 6, b_sy + 1, TileId::Stone);
        for dx in 1..=5 {
            for dy in 1..=3 {
                sim.world_mut().edit_tile(bx + dx, b_sy + dy, TileId::Water);
                if let Some(idx) = sim.world().tile_index(bx + dx, b_sy + dy) {
                    sim.world_mut().fluid_level[idx] = MAX_FLUID;
                }
            }
        }
        sim.world_mut().flush_dirty_lighting();

        for buffed in [false, true] {
            sim.creatures_mut().clear();
            let bh = sim.active_blockhead_mut();
            bh.clear_queue();
            bh.x = bx as f32 + 0.5;
            bh.y = (b_sy + 1) as f32;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.activity = ActivityState::Idle;
            bh.stats = crate::entities::SurvivalStats::default();
            bh.coffee_buff_timer = if buffed { 120.0 } else { 0.0 };
            bh.equipment.feet = if buffed {
                Some(ItemStack::new(ItemId::SouthPoleBoots, 1))
            } else {
                None
            };

            sim.tap_tile(bx + 6, b_sy, TapMode::Action);
            for _ in 0..240 {
                sim.step(0.05, ManualInput::default());
                if sim.active_blockhead().action_queue.is_empty() {
                    break;
                }
            }
            sim.step(0.05, ManualInput::default());

            let bh = sim.active_blockhead();
            let px = bh.x.floor() as i32;
            let py = (bh.y - 0.1).floor() as i32;
            assert!(
                bh.action_queue.is_empty()
                    && px == bx + 6
                    && py == b_sy
                    && bh.activity != ActivityState::Swimming,
                "basin swim + shore climb-out failed buffed={buffed}: end=({:.3}, {:.3}) tile=({px}, {py}) act={:?} front={:?}",
                bh.x,
                bh.y,
                bh.activity,
                bh.active_path.first()
            );
        }

        // 3. 1-wide water shaft ascent: Air & Trapdoor caps x left/right ledges (+ Trapdoor top) x normal & buffed + manual.
        let shaft_x = 28_i32;
        let sy = 54_i32;
        for x in 24..=32 {
            for y in (sy - 4)..=(sy + 4) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
            sim.world_mut().edit_tile(x, sy, TileId::Stone);
            sim.world_mut().edit_tile(x, sy + 3, TileId::Stone);
        }
        for y in (sy + 1)..=(sy + 2) {
            sim.world_mut().edit_tile(shaft_x - 1, y, TileId::Stone);
            sim.world_mut().edit_tile(shaft_x + 1, y, TileId::Stone);
            sim.world_mut().edit_tile(shaft_x, y, TileId::Water);
            if let Some(idx) = sim.world().tile_index(shaft_x, y) {
                sim.world_mut().fluid_level[idx] = MAX_FLUID;
            }
        }

        for cap_tile in [TileId::Air, TileId::Trapdoor] {
            sim.world_mut().edit_tile(shaft_x, sy, cap_tile);
            sim.world_mut().flush_dirty_lighting();

            let targets: &[i32] = if cap_tile == TileId::Trapdoor {
                &[shaft_x - 2, shaft_x + 2, shaft_x]
            } else {
                &[shaft_x - 2, shaft_x + 2]
            };

            for &goal_x in targets {
                for buffed in [false, true] {
                    for &(dt, steps) in &[(0.05_f32, 200_usize), (0.001_f32, 8000_usize)] {
                        sim.creatures_mut().clear();
                        let bh = sim.active_blockhead_mut();
                        bh.clear_queue();
                        bh.x = shaft_x as f32 + 0.5;
                        bh.y = (sy + 3) as f32;
                        bh.vx = 0.0;
                        bh.vy = 0.0;
                        bh.activity = ActivityState::Idle;
                        bh.stats = crate::entities::SurvivalStats::default();
                        bh.coffee_buff_timer = if buffed { 120.0 } else { 0.0 };
                        bh.equipment.feet = if buffed {
                            Some(ItemStack::new(ItemId::SouthPoleBoots, 1))
                        } else {
                            None
                        };

                        sim.tap_tile(goal_x, sy - 1, TapMode::Action);
                        for _ in 0..steps {
                            sim.step(dt, ManualInput::default());
                            if sim.active_blockhead().action_queue.is_empty() {
                                break;
                            }
                        }
                        for _ in 0..10 {
                            sim.step(0.05, ManualInput::default());
                        }

                        let bh = sim.active_blockhead();
                        let px = bh.x.floor() as i32;
                        let py = (bh.y - 0.1).floor() as i32;
                        assert!(
                            bh.action_queue.is_empty()
                                && px == goal_x
                                && py == sy - 1
                                && (bh.y - sy as f32).abs() < 0.05,
                            "1-wide water shaft ascent failed cap={cap_tile:?} goal_x={goal_x} buffed={buffed} dt={dt}: end=({:.3}, {:.3}) tile=({px}, {py}) qlen={} front={:?}",
                            bh.x,
                            bh.y,
                            bh.action_queue.len(),
                            bh.active_path.first()
                        );
                    }
                }
            }

            // Manual swim up+left out of 1-wide water shaft onto left ledge.
            sim.creatures_mut().clear();
            let bh = sim.active_blockhead_mut();
            bh.clear_queue();
            bh.x = shaft_x as f32 + 0.5;
            bh.y = (sy + 3) as f32;
            bh.vx = 0.0;
            bh.vy = 0.0;
            bh.activity = ActivityState::Idle;
            bh.stats = crate::entities::SurvivalStats::default();
            bh.coffee_buff_timer = 0.0;
            bh.equipment.feet = None;

            let mut exited_manual = false;
            for _ in 0..120 {
                sim.step(
                    0.05,
                    ManualInput {
                        dx: -1.0,
                        dy: -1.0,
                        jump: false,
                        fly_up: false,
                    },
                );
                let bh = sim.active_blockhead();
                if bh.x < shaft_x as f32 - 0.1 && (bh.y - sy as f32).abs() < 0.1 {
                    exited_manual = true;
                    break;
                }
            }
            assert!(
                exited_manual,
                "manual 1-wide water shaft exit failed cap={cap_tile:?}: end=({:.3}, {:.3})",
                sim.active_blockhead().x,
                sim.active_blockhead().y
            );
        }

        // Negative control 1: 2-high solid wall on shore still blocks swimming clip-through.
        sim.world_mut().edit_tile(shaft_x, sy, TileId::Air);
        sim.world_mut().edit_tile(shaft_x - 1, sy - 1, TileId::Stone);
        sim.world_mut().flush_dirty_lighting();
        let bh = sim.active_blockhead_mut();
        bh.clear_queue();
        bh.x = shaft_x as f32 + 0.5;
        bh.y = (sy + 2) as f32;
        bh.vx = 0.0;
        bh.vy = 0.0;
        for _ in 0..80 {
            sim.step(
                0.05,
                ManualInput {
                    dx: -1.0,
                    dy: -1.0,
                    jump: false,
                    fly_up: false,
                },
            );
        }
        assert!(
            sim.active_blockhead().x >= shaft_x as f32 + BLOCKHEAD_HALF_W - 0.01,
            "swimming clipped through 2-high shore wall: x={:.3}",
            sim.active_blockhead().x
        );

        // Negative control 2: idle Blockhead at water surface settles into water (never floats in air).
        let bh = sim.active_blockhead_mut();
        bh.clear_queue();
        bh.x = shaft_x as f32 + 0.5;
        bh.y = (sy + 1) as f32;
        bh.vx = 0.0;
        bh.vy = 0.0;
        for _ in 0..25 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            sim.active_blockhead().y > (sy + 1) as f32 + 0.35,
            "idle blockhead floated above water surface: y={:.3}",
            sim.active_blockhead().y
        );
    }

    #[test]
    fn non_finite_manual_input_and_pan_camera_never_poison_state() {
        let mut sim = Simulation::new(52, quick_rules());
        sim.creatures_mut().clear();

        let sx = 28_i32;
        let sy = 54_i32;
        // Clear x = 0 at surface height to match wrap-boundary NaN probe condition.
        for x in [0_i32, sx - 1, sx, sx + 1] {
            for y in (sy - 3)..=(sy + 2) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
            sim.world_mut().edit_tile(x, sy + 3, TileId::Stone);
        }
        sim.world_mut().edit_tile(sx, sy, TileId::Stone);
        sim.world_mut().flush_dirty_lighting();

        let bh = sim.active_blockhead_mut();
        bh.clear_queue();
        bh.x = sx as f32 + 0.5;
        bh.y = sy as f32;
        bh.vx = 0.0;
        bh.vy = 0.0;

        // 1. Non-finite ManualInput on solid ground (with jump: true and extreme +/-Inf).
        let bad_inputs = [
            ManualInput {
                dx: f32::NAN,
                dy: 0.0,
                jump: true,
                fly_up: false,
            },
            ManualInput {
                dx: f32::INFINITY,
                dy: f32::NEG_INFINITY,
                jump: false,
                fly_up: false,
            },
            ManualInput {
                dx: f32::NEG_INFINITY,
                dy: f32::NAN,
                jump: true,
                fly_up: false,
            },
        ];
        for bad in bad_inputs {
            sim.step(0.05, bad);
            let bh = sim.active_blockhead();
            assert!(
                bh.x.is_finite() && bh.y.is_finite() && bh.vx.is_finite() && bh.vy.is_finite(),
                "non-finite ground ManualInput {bad:?} poisoned bh: ({}, {}) v=({}, {})",
                bh.x,
                bh.y,
                bh.vx,
                bh.vy
            );
        }

        // 2. Non-finite dy on a Ladder and in Water.
        for tile in [TileId::Ladder, TileId::Water] {
            sim.world_mut().edit_tile(sx, sy - 1, tile);
            sim.world_mut().edit_tile(sx, sy - 2, tile);
            if tile == TileId::Water {
                for row in [sy - 1, sy - 2] {
                    if let Some(idx) = sim.world().tile_index(sx, row) {
                        sim.world_mut().fluid_level[idx] = MAX_FLUID;
                    }
                }
            }
            let bh = sim.active_blockhead_mut();
            bh.x = sx as f32 + 0.5;
            bh.y = sy as f32;
            bh.vx = 0.0;
            bh.vy = 0.0;

            sim.step(
                0.05,
                ManualInput {
                    dx: 1.0,
                    dy: f32::NAN,
                    jump: false,
                    fly_up: false,
                },
            );
            let bh = sim.active_blockhead();
            assert!(
                bh.x.is_finite() && bh.y.is_finite() && bh.vx.is_finite() && bh.vy.is_finite(),
                "NaN dy in {tile:?} poisoned bh: ({}, {}) v=({}, {})",
                bh.x,
                bh.y,
                bh.vx,
                bh.vy
            );
        }

        // 3. Non-finite pan_camera inputs preserve exact camera coordinates; huge finite inputs stay finite & bounded.
        let cam_x0 = sim.camera_x;
        let cam_y0 = sim.camera_y;
        for (dx, dy) in [
            (f32::NAN, f32::NAN),
            (f32::NAN, 1.0),
            (1.0, f32::NAN),
            (f32::INFINITY, f32::NEG_INFINITY),
        ] {
            sim.pan_camera(dx, dy);
            assert!(sim.camera_x.is_finite() && sim.camera_y.is_finite());
            assert_eq!(sim.camera_x, cam_x0, "bad pan_camera({dx}, {dy}) mutated camera_x");
            assert_eq!(sim.camera_y, cam_y0, "bad pan_camera({dx}, {dy}) mutated camera_y");
        }
        sim.pan_camera(f32::MAX, f32::MAX);
        assert!(
            sim.camera_x.is_finite()
                && sim.camera_y.is_finite()
                && sim.camera_x >= 0.0
                && sim.camera_x < sim.world().width() as f32
                && sim.camera_y >= 0.0
                && sim.camera_y <= sim.world().height() as f32
        );
        sim.camera_x = cam_x0;
        sim.camera_y = cam_y0;

        // Positive control: finite pan_camera updates camera cleanly.
        sim.pan_camera(2.5, -1.5);
        assert!(sim.camera_x.is_finite() && sim.camera_y.is_finite());
        assert!((sim.camera_y - (cam_y0 - 1.5)).abs() < 1e-4);
    }

    #[test]
    fn releasing_manual_ladder_input_halts_vertical_drift() {
        let mut sim = Simulation::new(53, quick_rules());
        sim.creatures_mut().clear();

        let shaft_x = 28_i32;
        let top_y = 55_i32;
        for x in (shaft_x - 2)..=(shaft_x + 2) {
            for y in (top_y - 3)..=(top_y + 5) {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
            sim.world_mut().edit_tile(x, top_y + 5, TileId::Stone);
        }
        for y in top_y..(top_y + 5) {
            sim.world_mut().edit_tile(shaft_x - 1, y, TileId::Stone);
            sim.world_mut().edit_tile(shaft_x + 1, y, TileId::Stone);
            sim.world_mut().edit_tile(shaft_x, y, TileId::Ladder);
        }
        sim.world_mut().flush_dirty_lighting();

        // Climb upward for 5 ticks, then release all manual inputs for 40 idle ticks.
        let bh = sim.active_blockhead_mut();
        bh.clear_queue();
        bh.x = shaft_x as f32 + 0.5;
        bh.y = (top_y + 5) as f32;
        bh.vx = 0.0;
        bh.vy = 0.0;
        bh.activity = ActivityState::Idle;
        bh.stats = crate::entities::SurvivalStats::default();

        for _ in 0..5 {
            sim.step(
                0.05,
                ManualInput {
                    dy: -1.0,
                    ..Default::default()
                },
            );
        }
        let y_at_up_release = sim.active_blockhead().y;
        assert!(
            y_at_up_release < (top_y + 5) as f32 - 0.5,
            "expected upward ladder climb before release: y={y_at_up_release:.3}"
        );

        for _ in 0..40 {
            sim.step(0.05, ManualInput::default());
        }
        let bh = sim.active_blockhead();
        assert_eq!(bh.vy, 0.0, "expected zero vy after releasing ladder up input");
        assert!(
            (bh.y - y_at_up_release).abs() < 0.001,
            "blockhead drifted vertically after releasing ladder up input: release={y_at_up_release:.3} after={:.3}",
            bh.y
        );

        // Descend for 3 ticks, then release all manual inputs for 40 idle ticks.
        for _ in 0..3 {
            sim.step(
                0.05,
                ManualInput {
                    dy: 1.0,
                    ..Default::default()
                },
            );
        }
        let y_at_down_release = sim.active_blockhead().y;
        assert!(
            y_at_down_release > y_at_up_release + 0.3,
            "expected downward ladder descent before release: y={y_at_down_release:.3}"
        );

        for _ in 0..40 {
            sim.step(0.05, ManualInput::default());
        }
        let bh = sim.active_blockhead();
        assert_eq!(bh.vy, 0.0, "expected zero vy after releasing ladder down input");
        assert!(
            (bh.y - y_at_down_release).abs() < 0.001,
            "blockhead drifted vertically after releasing ladder down input: release={y_at_down_release:.3} after={:.3}",
            bh.y
        );
    }

    #[test]
    fn ladder_action_execution_and_unreachable_halt_vertical_drift() {
        let mut sim = Simulation::new(54, quick_rules());
        sim.creatures_mut().clear();

        let shaft_x = 28_i32;
        let top_y = 55_i32;
        let floor_y = 65_i32;

        // Build a 10-tile ladder shaft at x = 28, rows 55..65, with Stone walls and floor.
        for x in (shaft_x - 2)..=(shaft_x + 8) {
            for y in (top_y - 3)..=floor_y {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
            sim.world_mut().edit_tile(x, floor_y, TileId::Stone);
        }
        for y in top_y..floor_y {
            sim.world_mut().edit_tile(shaft_x - 1, y, TileId::Stone);
            sim.world_mut().edit_tile(shaft_x + 1, y, TileId::Stone);
            sim.world_mut().edit_tile(shaft_x, y, TileId::Ladder);
        }
        sim.world_mut().edit_tile(shaft_x + 1, 62, TileId::DiamondOre);
        sim.world_mut().flush_dirty_lighting();

        // Probe A: Manual climb on 10-tile ladder -> tap adjacent DiamondOre -> release.
        let bh = sim.active_blockhead_mut();
        bh.clear_queue();
        bh.x = shaft_x as f32 + 0.5;
        bh.y = floor_y as f32;
        bh.vx = 0.0;
        bh.vy = 0.0;
        bh.activity = ActivityState::Idle;
        bh.stats = crate::entities::SurvivalStats::default();

        for _ in 0..9 {
            sim.step(
                0.05,
                ManualInput {
                    dy: -1.0,
                    ..Default::default()
                },
            );
        }
        assert!(
            sim.active_blockhead().vy < -3.0,
            "expected active upward ladder velocity before mining tap: vy={:.3}",
            sim.active_blockhead().vy
        );

        sim.tap_tile(shaft_x + 1, 62, TapMode::Action);
        assert!(matches!(
            sim.active_blockhead().action_queue.front(),
            Some(QueuedAction::Mine { pos }) if *pos == TilePos::new(shaft_x + 1, 62)
        ));

        let y_at_mine_tap = sim.active_blockhead().y;
        let mut max_mine_drift = 0.0_f32;
        let mut mine_ticks = 0_usize;
        let mut broke = false;

        for tick in 0..200 {
            sim.step(0.05, ManualInput::default());
            let bh = sim.active_blockhead();
            let drift = (bh.y - y_at_mine_tap).abs();
            max_mine_drift = max_mine_drift.max(drift);
            assert_eq!(
                bh.vy, 0.0,
                "Probe A: nonzero vy on ladder while mining at tick {tick}: vy={:.3} y={:.3}",
                bh.vy, bh.y
            );
            assert!(
                drift < 0.05,
                "Probe A: vertical drift on ladder while mining at tick {tick}: start={y_at_mine_tap:.3} y={:.3} drift={drift:.3}",
                bh.y
            );
            mine_ticks += 1;
            if sim.world().tile_at(shaft_x + 1, 62) == TileId::Air {
                broke = true;
                break;
            }
        }
        assert!(
            broke && mine_ticks >= 5,
            "Probe A: expected DiamondOre to break over multiple mining ticks: broke={broke} ticks={mine_ticks}"
        );
        assert!(
            max_mine_drift < 0.05,
            "Probe A: max vertical drift exceeded threshold: {max_mine_drift:.4}"
        );

        // Probe B: Pure A* Attack (zero manual input) while climbing a 10-tile ladder as a Dodo enters reach.
        sim.creatures_mut().clear();
        for y in top_y..floor_y {
            sim.world_mut().edit_tile(shaft_x + 1, y, TileId::Air);
            sim.world_mut().edit_tile(shaft_x + 2, y, TileId::Stone);
        }
        sim.world_mut().edit_tile(shaft_x + 1, 64, TileId::Stone);
        sim.world_mut().flush_dirty_lighting();

        let dodo_id = CreatureId(950);
        sim.creatures_mut().push(Creature::spawn(
            dodo_id,
            CreatureKind::Dodo,
            (shaft_x + 1) as f32 + 0.5,
            59.0,
            None,
        ));

        let bh = sim.active_blockhead_mut();
        bh.clear_queue();
        bh.x = shaft_x as f32 + 0.5;
        bh.y = floor_y as f32;
        bh.vx = 0.0;
        bh.vy = 0.0;
        bh.activity = ActivityState::Idle;
        bh.stats = crate::entities::SurvivalStats::default();
        bh.action_queue
            .push_back(QueuedAction::Attack { creature_id: dodo_id });

        let mut saw_astar_climb = false;
        let mut y_at_attack_start: Option<f32> = None;
        let mut attack_ticks = 0_usize;
        let mut dodo_defeated = false;

        for tick in 0..200 {
            sim.step(0.05, ManualInput::default());
            let bh = sim.active_blockhead();
            let dodo_alive = sim.creatures().iter().any(|c| c.id == dodo_id);

            if !bh.active_path.is_empty() && bh.vy < -1.0 {
                saw_astar_climb = true;
            }

            if saw_astar_climb && bh.active_path.is_empty() && dodo_alive {
                let start_y = *y_at_attack_start.get_or_insert(bh.y);
                let drift = (bh.y - start_y).abs();
                assert_eq!(
                    bh.vy, 0.0,
                    "Probe B: nonzero vy on ladder during pure A* Attack at tick {tick}: vy={:.3} y={:.3}",
                    bh.vy, bh.y
                );
                assert!(
                    drift < 0.05,
                    "Probe B: vertical drift on ladder during pure A* Attack at tick {tick}: start={start_y:.3} y={:.3} drift={drift:.3}",
                    bh.y
                );
                attack_ticks += 1;
            }

            if !dodo_alive {
                dodo_defeated = true;
                break;
            }
        }
        assert!(
            saw_astar_climb,
            "Probe B: expected pure A* to climb ladder before Dodo entered reach"
        );
        assert!(
            attack_ticks >= 5,
            "Probe B: expected sustained in-reach attack ticks on ladder, got {attack_ticks}"
        );
        assert!(dodo_defeated, "Probe B: expected Dodo to be defeated");

        // Probe C: TargetUnreachable on a ladder after climbing must halt immediately with zero drift.
        sim.creatures_mut().clear();
        for y in (top_y - 1)..floor_y {
            sim.world_mut().edit_tile(shaft_x - 1, y, TileId::Stone);
            sim.world_mut().edit_tile(shaft_x + 1, y, TileId::Stone);
        }
        sim.world_mut().edit_tile(shaft_x, top_y - 1, TileId::Stone);
        for x in (shaft_x + 4)..=(shaft_x + 6) {
            for y in 61..=64 {
                sim.world_mut().edit_tile(x, y, TileId::Stone);
            }
        }
        sim.world_mut().edit_tile(shaft_x + 5, 62, TileId::Air);
        sim.world_mut().edit_tile(shaft_x + 5, 63, TileId::Air);
        sim.world_mut().flush_dirty_lighting();

        let bh = sim.active_blockhead_mut();
        bh.clear_queue();
        bh.repath_cooldown = 0.0;
        bh.x = shaft_x as f32 + 0.5;
        bh.y = floor_y as f32;
        bh.vx = 0.0;
        bh.vy = 0.0;
        bh.activity = ActivityState::Idle;
        bh.stats = crate::entities::SurvivalStats::default();

        for _ in 0..8 {
            sim.step(
                0.05,
                ManualInput {
                    dy: -1.0,
                    ..Default::default()
                },
            );
        }
        assert!(
            sim.active_blockhead().vy < -3.0,
            "Probe C: expected upward ladder velocity before unreachable tap: vy={:.3}",
            sim.active_blockhead().vy
        );
        let mid_climb_row = (sim.active_blockhead().y - 0.1).floor() as i32;
        assert_eq!(mid_climb_row, 63);

        let _ = sim.take_events();
        sim.tap_tile(shaft_x + 5, 63, TapMode::Action);
        assert!(matches!(
            sim.active_blockhead().action_queue.front(),
            Some(QueuedAction::Move { pos }) if *pos == TilePos::new(shaft_x + 5, 63)
        ));

        let y_before_unreachable = sim.active_blockhead().y;
        sim.step(0.05, ManualInput::default());
        let events = sim.take_events();
        assert!(
            events
                .iter()
                .any(|ev| matches!(ev, DomainEvent::TargetUnreachable { .. })),
            "Probe C: expected TargetUnreachable event, got {events:?}"
        );
        assert_eq!(
            sim.active_blockhead().vy,
            0.0,
            "Probe C: nonzero vy after TargetUnreachable on ladder"
        );
        assert!(
            (sim.active_blockhead().y - y_before_unreachable).abs() < 1e-5,
            "Probe C: vertical drift on TargetUnreachable tick: before={y_before_unreachable:.5} after={:.5}",
            sim.active_blockhead().y
        );

        for _ in 0..20 {
            sim.step(0.05, ManualInput::default());
        }
        assert_eq!(sim.active_blockhead().vy, 0.0);
        assert!(
            (sim.active_blockhead().y - y_before_unreachable).abs() < 1e-5,
            "Probe C: vertical drift after TargetUnreachable settle: before={y_before_unreachable:.5} after={:.5}",
            sim.active_blockhead().y
        );
    }

    // =========================================================================
    // M3 COMPREHENSIVE VERIFICATION TESTS (Features #15 - #22)
    // =========================================================================

    #[test]
    fn m3_portal_upgrades_teleportation_mineability_and_portal_chest_custom_rules() {
        let mut rules = CustomRules::standard();
        rules.world_size = crate::rules::WorldSize::Quarter;
        let mut sim = Simulation::new(101, rules);
        let sp = sim.world().spawn_portal_pos();

        // Starter Spawn Portal is strictly irremovable.
        assert!(!sim.world().is_mineable_at(sp));
        assert!(sim.select_active_station(sp).is_ok());

        // Lv1 -> Lv6 Spawn Portal upgrade chain (Amethyst -> Sapphire -> Emerald -> Ruby -> Diamond + TC).
        assert_eq!(sim.time_crystals(), STARTER_TIME_CRYSTALS);
        sim.active_blockhead_mut().inventory.take_all_stacks();
        sim.add_time_crystals(500);
        assert_eq!(sim.time_crystals(), 550);
        for gem in [
            ItemId::Amethyst,
            ItemId::Sapphire,
            ItemId::Emerald,
            ItemId::Ruby,
            ItemId::Diamond,
        ] {
            sim.active_blockhead_mut().inventory.add_item(gem, 1);
        }
        let mut expected_tc = 550_u32;
        for (idx, tc_cost) in [20_u32, 40, 60, 80, 100].into_iter().enumerate() {
            let new_lvl = sim
                .upgrade_active_station()
                .expect("portal upgrade should succeed");
            assert_eq!(new_lvl, (idx + 2) as u8);
            expected_tc -= tc_cost;
            assert_eq!(sim.time_crystals(), expected_tc);
        }
        assert_eq!(
            sim.upgrade_active_station(),
            Err(CraftError::AlreadyAtMaxLevel)
        );
        assert_eq!(sim.world().station_level_at(sp), 6);

        // Lv6 unlocks Diamond Pickaxe & Golden Bed.
        let hud = sim.hud_snapshot();
        assert!(hud.recipes.iter().any(|r| r.id == "portal_diamond_pickaxe"));
        assert!(hud.recipes.iter().any(|r| r.id == "portal_golden_bed"));

        // Craftable secondary Portal: place, teleport to/from, appears in minimap & HUD, and IS mineable.
        let sec_pos = TilePos::new(sim.world().wrap_x(sp.x + 12) as i32, sp.y);
        sim.world_mut().edit_tile(sec_pos.x, sec_pos.y + 1, TileId::Stone);
        sim.world_mut().edit_tile(sec_pos.x, sec_pos.y, TileId::Portal);
        assert!(sim.world().is_mineable_at(sec_pos));
        assert_eq!(sim.world().portal_positions().len(), 2);

        let mm = sim.minimap_bytes();
        assert_eq!(&mm[0..4], b"BHMM");
        assert!(sim.hud_snapshot().portal_destinations.contains(&sec_pos));

        sim.teleport_active_to_portal(sec_pos)
            .expect("teleport to secondary portal");
        assert!((sim.active_blockhead().x - (sec_pos.x as f32 + 0.5)).abs() < 0.01);
        assert_eq!(
            sim.active_blockhead().active_station,
            Some(ActiveStation {
                kind: StationKind::Portal,
                pos: sec_pos,
            })
        );
        // Teleport back to Spawn Portal
        sim.teleport_active_to_portal(sp)
            .expect("teleport back to spawn portal");
        assert!((sim.active_blockhead().x - (sp.x as f32 + 0.5)).abs() < 0.01);

        // Mine secondary Portal -> recovers ItemId::Portal
        sim.active_blockhead_mut().x = sec_pos.x as f32 + 1.4;
        sim.active_blockhead_mut().y = (sec_pos.y + 1) as f32;
        sim.active_blockhead_mut()
            .inventory
            .add_item(ItemId::DiamondPickaxe, 1);
        sim.active_blockhead_mut().clear_queue();
        sim.tap_tile(sec_pos.x, sec_pos.y, TapMode::Action);
        // Note: tap_tile on Portal opens station, so enqueue Mine directly to test mining secondary Portal.
        sim.active_blockhead_mut().clear_queue();
        sim.active_blockhead_mut()
            .action_queue
            .push_back(QueuedAction::Mine { pos: sec_pos });
        for _ in 0..80 {
            sim.step(0.05, ManualInput::default());
        }
        assert_eq!(sim.world().tile_at(sec_pos.x, sec_pos.y), TileId::Air);
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::Portal), 1);

        // PortalChest works in standard mode (shared storage across 2 PortalChests)
        let mut std_sim = Simulation::new(102, CustomRules::standard());
        let p0 = std_sim.world().spawn_portal_pos();
        let pc_a = TilePos::new(p0.x + 2, p0.y);
        let pc_b = TilePos::new(p0.x - 2, p0.y);
        std_sim.world_mut().edit_tile(pc_a.x, pc_a.y, TileId::PortalChest);
        std_sim.world_mut().edit_tile(pc_b.x, pc_b.y, TileId::PortalChest);
        std_sim.active_blockhead_mut().x = pc_a.x as f32 + 0.5;
        std_sim.active_blockhead_mut().y = (pc_a.y + 1) as f32;
        std_sim.active_blockhead_mut().inventory.add_item(ItemId::Diamond, 4);
        let dia_slot = std_sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::Diamond)
            .expect("diamond slot");
        std_sim.select_active_station(pc_a).expect("open portal chest A");
        std_sim.chest_transfer(dia_slot, true, 4).expect("store in portal chest A");

        // Open PortalChest B -> sees same 4 Diamonds!
        std_sim.active_blockhead_mut().x = pc_b.x as f32 + 0.5;
        std_sim.select_active_station(pc_b).expect("open portal chest B");
        let snap_b = std_sim.chest_snapshot().expect("portal chest B snapshot");
        assert!(snap_b.is_portal_chest);
        assert!(snap_b.slots.iter().any(|s| s.item == ItemId::Diamond && s.qty == 4));

        // Toggling Custom Rules converts PortalChests to GoldChests preserving all items!
        let mut custom_rules = CustomRules::standard();
        custom_rules.free_trade = true;
        std_sim.apply_custom_rules(custom_rules);
        assert_eq!(std_sim.world().tile_at(pc_a.x, pc_a.y), TileId::GoldChest);
        assert_eq!(std_sim.world().tile_at(pc_b.x, pc_b.y), TileId::GoldChest);
        let total_diamonds_in_converted: u32 = [pc_a, pc_b]
            .into_iter()
            .filter_map(|p| std_sim.world().chests.get(&p))
            .flat_map(|c| c.iter())
            .filter(|s| s.item == ItemId::Diamond)
            .map(|s| s.qty as u32)
            .sum();
        assert_eq!(
            total_diamonds_in_converted, 4,
            "zero items lost during PortalChest conversion"
        );

        // Crafting PortalChest under Custom Rules is blocked.
        std_sim.world_mut().set_station_level(p0, StationKind::Portal, 4);
        std_sim.active_blockhead_mut().x = p0.x as f32 + 1.0;
        std_sim.active_blockhead_mut().y = (p0.y + 1) as f32;
        std_sim.add_time_crystals(50);
        std_sim.active_blockhead_mut().inventory.add_item(ItemId::GoldChest, 1);
        std_sim.active_blockhead_mut().inventory.add_item(ItemId::Emerald, 1);
        std_sim.select_active_station(p0).expect("open portal");
        assert_eq!(
            std_sim.craft("portal_portal_chest"),
            Err(CraftError::DisabledByCustomRules)
        );
    }

    #[test]
    fn m3_all_21_benches_timed_crafting_fuel_power_bucket_return_and_sluice() {
        use crate::crafting::{ALL_CRAFT_STATIONS, V16_CRAFT_SPEED_MULT};

        // 1. All 21 benches registered with valid specs & recipes + accurate max_level()
        assert_eq!(ALL_CRAFT_STATIONS.len(), 21);
        for &station in &ALL_CRAFT_STATIONS {
            let spec = station_spec(station);
            assert_eq!(spec.kind, station);
            assert!(
                recipes_for_station(station).next().is_some(),
                "station {station:?} must have at least one recipe"
            );
        }
        assert_eq!(StationKind::Portal.max_level(), 6);
        assert_eq!(StationKind::TradePortal.max_level(), 6);
        assert_eq!(StationKind::Workbench.max_level(), 4);
        assert_eq!(StationKind::CraftBench.max_level(), 4);
        assert_eq!(StationKind::ToolBench.max_level(), 4);
        assert_eq!(StationKind::MetalworkBench.max_level(), 2);
        assert_eq!(StationKind::BuildersBench.max_level(), 2);

        let mut rules = CustomRules::standard();
        rules.world_size = crate::rules::WorldSize::Quarter;
        let mut sim = Simulation::new(202, rules);
        let sp = sim.world().spawn_portal_pos();

        // 2. Timed crafting at v1.6 2x speed + TC instant finish
        let wb_pos = TilePos::new(sp.x + 2, sp.y);
        sim.world_mut().edit_tile(wb_pos.x, wb_pos.y, TileId::Workbench);
        sim.active_blockhead_mut().x = wb_pos.x as f32 + 0.5;
        sim.active_blockhead_mut().y = (wb_pos.y + 1) as f32;
        sim.select_active_station(wb_pos).expect("open workbench");
        sim.active_blockhead_mut().inventory.add_item(ItemId::Wood, 10);
        sim.active_blockhead_mut().inventory.add_item(ItemId::Stone, 10);

        let r_camp = find_recipe("wb_campfire").expect("wb_campfire");
        let outcome = sim.craft("wb_campfire").expect("queue campfire");
        match outcome.status {
            CraftStatus::Queued {
                remaining_secs,
                queue_position,
            } => {
                assert_eq!(queue_position, 0);
                assert!((remaining_secs - r_camp.base_craft_secs / V16_CRAFT_SPEED_MULT).abs() < 1e-4);
            }
            CraftStatus::Completed => panic!("expected timed queued craft"),
        }
        for _ in 0..30 {
            sim.step(0.05, ManualInput::default());
        }
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::Campfire), 1);

        // TC instant finish
        sim.add_time_crystals(10);
        let _ = sim.craft("wb_woodwork_bench").expect("queue woodwork bench");
        let tc_before = sim.time_crystals();
        let finished = sim.finish_craft_with_tc().expect("instant TC finish");
        assert_eq!(finished.status, CraftStatus::Completed);
        assert!(sim.time_crystals() < tc_before);
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::WoodworkBench), 1);

        // 3. Fuel burning on Campfire + EmptyBucket return on Clay / Coffee / Dye / Espresso
        let cf_pos = TilePos::new(sp.x + 3, sp.y);
        sim.world_mut().edit_tile(cf_pos.x, cf_pos.y, TileId::Campfire);
        sim.active_blockhead_mut().inventory.take_all_stacks();
        sim.active_blockhead_mut().inventory.add_item(ItemId::RawMeat, 1);
        sim.select_active_station(cf_pos).expect("open campfire");
        assert!(matches!(
            sim.craft("cf_cooked_meat"),
            Err(CraftError::InsufficientFuel { .. })
        ));
        sim.active_blockhead_mut().inventory.add_item(ItemId::Coal, 2);
        let stoked = sim.stoke_active_station(ItemId::Coal, 1).expect("stoke coal");
        assert!(stoked >= 5.0);
        sim.craft("cf_cooked_meat").expect("craft cooked meat with fuel");

        // CraftBench empty-bucket return on Clay & Dye
        let cb_pos = TilePos::new(sp.x + 4, sp.y);
        sim.world_mut().edit_tile(cb_pos.x, cb_pos.y, TileId::CraftBench);
        sim.active_blockhead_mut().x = cb_pos.x as f32 + 0.5;
        sim.select_active_station(cb_pos).expect("open craft bench");
        sim.active_blockhead_mut().inventory.add_item(ItemId::Dirt, 2);
        sim.active_blockhead_mut().inventory.add_item(ItemId::WaterBucket, 1);
        sim.craft("cb_clay_mix").expect("queue clay mix");
        for _ in 0..30 {
            sim.step(0.05, ManualInput::default());
        }
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::Clay), 2);
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::EmptyBucket), 1);
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::WaterBucket), 0);

        // Fill EmptyBucket on Water -> WaterBucket
        let water_pos = TilePos::new(cb_pos.x + 1, cb_pos.y);
        sim.world_mut().edit_tile(water_pos.x, water_pos.y, TileId::Water);
        let eb_slot = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::EmptyBucket)
            .expect("empty bucket slot");
        sim.select_slot(eb_slot);
        sim.tap_tile(water_pos.x, water_pos.y, TapMode::Place);
        for _ in 0..10 {
            sim.step(0.05, ManualInput::default());
        }
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::WaterBucket), 1);

        // 4. Electric Sluice deterministic gravel -> ore/gem table + power pause/resume
        let sl_pos = TilePos::new(sp.x - 3, sp.y);
        let sol_pos = TilePos::new(sp.x - 4, sp.y);
        sim.world_mut().edit_tile(sl_pos.x, sl_pos.y, TileId::ElectricSluice);
        sim.active_blockhead_mut().x = sl_pos.x as f32 + 0.5;
        sim.active_blockhead_mut().y = (sl_pos.y + 1) as f32;
        sim.active_blockhead_mut().inventory.add_item(ItemId::Gravel, 5);
        sim.select_active_station(sl_pos).expect("open sluice");
        sim.set_time_of_day(0.5); // noon
        sim.step(0.05, ManualInput::default());
        assert_eq!(sim.craft("esl_sluice_gravel"), Err(CraftError::InsufficientPower));

        // Connect Solar Panel -> power flows -> craft queues, pauses when midnight hits, resumes at noon
        for cy in 2..=sol_pos.y {
            sim.world_mut().set_tile(sol_pos.x, cy, TileId::Air);
        }
        sim.world_mut().edit_tile(sol_pos.x, sol_pos.y, TileId::SolarPanel);
        sim.world_mut().recompute_lighting_full();
        sim.step(0.05, ManualInput::default());
        assert!(sim.world().wire_powered_at(sl_pos.x, sl_pos.y));
        sim.craft("esl_sluice_gravel").expect("queue sluice");
        sim.step(0.05, ManualInput::default());
        let rem_mid = sim
            .station_snapshot()
            .and_then(|s| s.active_job)
            .expect("active sluice job")
            .remaining_secs;
        sim.set_time_of_day(0.0); // midnight -> solar off -> pauses without losing progress!
        for _ in 0..10 {
            sim.step(0.05, ManualInput::default());
        }
        let paused_job = sim
            .station_snapshot()
            .and_then(|s| s.active_job)
            .expect("paused sluice job");
        assert!(paused_job.paused_no_power);
        assert!((paused_job.remaining_secs - rem_mid).abs() < 1e-4);

        sim.set_time_of_day(0.5); // noon -> resumes and completes!
        for _ in 0..30 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            sim.take_events()
                .iter()
                .any(|e| matches!(e, DomainEvent::SluiceExtracted { .. }))
        );

        // Verify deterministic sluice table covers all ores & all 5 gems
        let first_roll = sluice_roll_gravel(42, sl_pos, 0);
        assert_eq!(first_roll, sluice_roll_gravel(42, sl_pos, 0));
        let mut seen = std::collections::BTreeSet::new();
        for c in 0..1500 {
            seen.insert(sluice_roll_gravel(42, sl_pos, c).item);
        }
        for expected_item in [
            ItemId::CopperOre,
            ItemId::TinOre,
            ItemId::IronOre,
            ItemId::GoldOre,
            ItemId::TitaniumOre,
            ItemId::PlatinumOre,
            ItemId::Amethyst,
            ItemId::Sapphire,
            ItemId::Emerald,
            ItemId::Ruby,
            ItemId::Diamond,
        ] {
            assert!(seen.contains(&expected_item), "sluice missing {expected_item:?}");
        }

        // Verify bench_tier reaches 10 (clamped to MAX_BENCH_TIER)
        let ref_pos = TilePos::new(sp.x - 5, sp.y);
        sim.active_blockhead_mut().inventory.add_item(ItemId::OilRefinery, 1);
        let ref_slot = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::OilRefinery)
            .expect("refinery slot");
        sim.select_slot_for_place(ref_slot);
        sim.active_blockhead_mut().x = ref_pos.x as f32 + 1.5;
        sim.tap_tile(ref_pos.x, ref_pos.y, TapMode::Place);
        for _ in 0..10 {
            sim.step(0.05, ManualInput::default());
        }
        assert_eq!(sim.counters().bench_tier, MAX_BENCH_TIER);
    }

    #[test]
    fn m3_tools_specialization_armor_tiers_thermal_and_four_relics() {
        let mut rules = CustomRules::standard();
        rules.world_size = crate::rules::WorldSize::Quarter;
        let mut sim = Simulation::new(303, rules);
        let sp = sim.world().spawn_portal_pos();

        // 1. Selected-slot tool preference + Gem Pickaxe 2x..6x ore yields
        let ore_pos = TilePos::new(sp.x + 2, sp.y);
        sim.active_blockhead_mut().x = sp.x as f32 + 1.2;
        sim.active_blockhead_mut().y = (sp.y + 1) as f32;
        sim.active_blockhead_mut().inventory.take_all_stacks();
        sim.active_blockhead_mut().inventory.add_item(ItemId::TitaniumPickaxe, 1);

        for (pick, expected_qty) in [
            (ItemId::AmethystPickaxe, 2_u32),
            (ItemId::SapphirePickaxe, 3),
            (ItemId::EmeraldPickaxe, 4),
            (ItemId::RubyPickaxe, 5),
            (ItemId::DiamondPickaxe, 6),
        ] {
            sim.active_blockhead_mut().inventory.take_all_stacks();
            sim.active_blockhead_mut().inventory.add_item(ItemId::TitaniumPickaxe, 1);
            sim.active_blockhead_mut().inventory.add_item(pick, 1);
            let slot = sim
                .active_blockhead()
                .inventory
                .find_item_slot(pick)
                .expect("gem pick slot");
            sim.active_blockhead_mut().selected_slot = Some(slot);
            sim.world_mut().edit_tile(ore_pos.x, ore_pos.y, TileId::CopperOre);
            sim.tap_tile(ore_pos.x, ore_pos.y, TapMode::Action);
            for _ in 0..80 {
                sim.step(0.05, ManualInput::default());
            }
            assert_eq!(
                sim.active_blockhead().inventory.count(ItemId::CopperOre),
                expected_qty,
                "{pick:?} should yield {expected_qty}x ore"
            );
        }

        // 2. Gold Pickaxe/Spade deterministic bonus drop table
        let mut saw_bonus = false;
        for c in 0..100 {
            if gold_tool_bonus_drop(303, ore_pos, c).is_some() {
                saw_bonus = true;
                break;
            }
        }
        assert!(saw_bonus, "gold tool bonus table must produce deterministic bonuses");

        // 3. Machete foliage yield multiplier
        let crop_pos = TilePos::new(sp.x + 2, sp.y);
        sim.world_mut().edit_tile(crop_pos.x, crop_pos.y, TileId::FlaxCrop);
        sim.active_blockhead_mut().inventory.take_all_stacks();
        sim.active_blockhead_mut().inventory.add_item(ItemId::SteelMachete, 1);
        sim.tap_tile(crop_pos.x, crop_pos.y, TapMode::Action);
        for _ in 0..40 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(sim.active_blockhead().inventory.count(ItemId::Flax) >= 10);

        // 4. Crowbar clean rail removal vs rail destruction without Crowbar
        let rail_pos = TilePos::new(sp.x + 2, sp.y);
        sim.world_mut().edit_tile(rail_pos.x, rail_pos.y, TileId::Rail);
        sim.active_blockhead_mut().inventory.take_all_stacks();
        sim.active_blockhead_mut().inventory.add_item(ItemId::Crowbar, 1);
        sim.tap_tile(rail_pos.x, rail_pos.y, TapMode::Action);
        for _ in 0..40 {
            sim.step(0.05, ManualInput::default());
        }
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::Rail), 1);

        sim.world_mut().edit_tile(rail_pos.x, rail_pos.y, TileId::Rail);
        sim.active_blockhead_mut().inventory.take_all_stacks();
        sim.tap_tile(rail_pos.x, rail_pos.y, TapMode::Action);
        for _ in 0..120 {
            sim.step(0.05, ManualInput::default());
        }
        assert_eq!(sim.world().tile_at(rail_pos.x, rail_pos.y), TileId::Air);
        assert_eq!(
            sim.active_blockhead().inventory.count(ItemId::Rail),
            0,
            "mining rail without crowbar must destroy it"
        );

        // 5. Bow extended reach (6 tiles) & PoisonArrow consumption
        let dodo_id = CreatureId(9001);
        sim.creatures_mut().clear();
        let mut target_dodo = Creature::spawn(
            dodo_id,
            CreatureKind::Dodo,
            (sp.x + 5) as f32 + 0.5,
            (sp.y + 1) as f32,
            None,
        );
        target_dodo.wander_timer = 10.0;
        sim.creatures_mut().push(target_dodo);
        let bow_start_x = sp.x as f32 + 1.5;
        sim.active_blockhead_mut().x = bow_start_x;
        sim.active_blockhead_mut().y = (sp.y + 1) as f32;
        sim.active_blockhead_mut().inventory.take_all_stacks();
        sim.active_blockhead_mut().inventory.add_item(ItemId::GoldBow, 1);
        sim.active_blockhead_mut().inventory.add_item(ItemId::PoisonArrow, 3);
        sim.active_blockhead_mut()
            .action_queue
            .push_back(QueuedAction::Attack { creature_id: dodo_id });
        for _ in 0..25 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            !sim.creatures().iter().any(|c| c.id == dodo_id),
            "GoldBow + PoisonArrow defeats Dodo at 4-tile ranged distance"
        );
        assert!(
            (sim.active_blockhead().x - bow_start_x).abs() < 0.05,
            "ranged bow attack must fire without walking into melee range"
        );
        assert!(sim.active_blockhead().inventory.count(ItemId::PoisonArrow) < 3);

        // 6. Armor mitigation strictly monotonic across all tiers (raised cap 0.85)
        let eval_set = |items: &[ItemId]| -> f32 {
            let mut eq = crate::entities::EquipmentSlots::default();
            for &it in items {
                let slot = it.equip_slot().expect("equippable");
                *eq.get_mut(slot) = Some(ItemStack::new(it, 1));
            }
            eq.armor_mitigation()
        };
        let tiers = [
            eval_set(&[ItemId::LinenCap, ItemId::LinenTunic, ItemId::LinenPants]),
            eval_set(&[ItemId::LeatherJacket, ItemId::LeatherPants, ItemId::LeatherBoots]),
            eval_set(&[ItemId::FurHat, ItemId::FurCoat, ItemId::FurBoots]),
            eval_set(&[ItemId::TinHelmet, ItemId::TinChestplate, ItemId::TinLeggings, ItemId::TinBoots]),
            eval_set(&[ItemId::IceHelmet, ItemId::IceChestplate, ItemId::IceLeggings, ItemId::IceBoots]),
            eval_set(&[ItemId::IronHelmet, ItemId::IronChestplate, ItemId::IronLeggings, ItemId::IronBoots]),
            eval_set(&[ItemId::TitaniumHelmet, ItemId::TitaniumChestplate, ItemId::TitaniumLeggings, ItemId::TitaniumBoots]),
            eval_set(&[ItemId::CarbonFiberHelmet, ItemId::CarbonFiberChestplate, ItemId::CarbonFiberLeggings, ItemId::CarbonFiberBoots]),
        ];
        for pair in tiers.windows(2) {
            assert!(
                pair[0] < pair[1],
                "armor tier mitigation must be strictly monotonic: {} vs {}",
                pair[0],
                pair[1]
            );
        }
        assert!((tiers[6] - 0.74).abs() < 1e-4);
        assert!((tiers[7] - 0.82).abs() < 1e-4);

        // 7. Four cardinal relics are indestructible & NorthPoleHat prevents Polar freezing
        for relic in [
            ItemId::NorthPoleHat,
            ItemId::SunriseHat,
            ItemId::SouthPoleBoots,
            ItemId::SunsetSkirt,
        ] {
            assert_eq!(relic.max_durability(), None);
            assert_eq!(relic.max_stack(), 1);
            let stack = ItemStack::new(relic, 5);
            assert_eq!(stack.qty, 1);
            assert_eq!(stack.durability, None);
        }
        sim.active_blockhead_mut().equipment.head = Some(ItemStack::new(ItemId::NorthPoleHat, 1));
        let broken = sim.active_blockhead_mut().equipment.wear_armor_on_hit(50);
        assert!(broken.is_empty());
        assert!(sim.active_blockhead().equipment.has_north_pole_hat());
        // Place at North Pole (x = 0) at midnight -> NorthPoleHat keeps warmth comfortable (never freezes!)
        let np_sy = sim.world().origin_surface_y_at(0);
        sim.active_blockhead_mut().x = 0.5;
        sim.active_blockhead_mut().y = np_sy as f32;
        sim.set_time_of_day(0.0);
        for _ in 0..80 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            sim.active_blockhead().stats.warmth > 50.0,
            "NorthPoleHat must prevent polar freezing: warmth={}",
            sim.active_blockhead().stats.warmth
        );
    }

    #[test]
    fn m3_persistent_chests_doors_glass_windows_platforms_and_shelter() {
        let mut rules = CustomRules::standard();
        rules.world_size = crate::rules::WorldSize::Quarter;
        let mut sim = Simulation::new(404, rules);
        let sp = sim.world().spawn_portal_pos();

        // 1. Persistent chest_transfer preserving exact tool durability + TC deposit + chest-break loot drop
        let chest_pos = TilePos::new(sp.x + 2, sp.y);
        sim.world_mut().edit_tile(chest_pos.x, chest_pos.y, TileId::WoodChest);
        sim.active_blockhead_mut().x = sp.x as f32 + 1.5;
        sim.active_blockhead_mut().y = (sp.y + 1) as f32;
        sim.active_blockhead_mut().inventory.take_all_stacks();
        let worn_pick = ItemStack {
            item: ItemId::DiamondPickaxe,
            qty: 1,
            durability: Some(77),
        };
        assert!(sim.active_blockhead_mut().inventory.add_stack(worn_pick).is_none());
        sim.select_active_station(chest_pos).expect("open wood chest");
        sim.chest_transfer(0, true, 1).expect("transfer worn pick to chest");
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::DiamondPickaxe), 0);

        let snap = sim.chest_snapshot().expect("chest snapshot");
        assert_eq!(snap.slots.len(), 1);
        assert_eq!(snap.slots[0].durability, Some(77));

        // Withdraw back and verify durability preserved
        sim.chest_transfer(0, false, 1).expect("withdraw worn pick");
        let restored = sim.active_blockhead().inventory.slot(0).expect("restored stack");
        assert_eq!(restored.durability, Some(77));

        // Store item again and break chest -> drops into dropped_loot
        sim.chest_transfer(0, true, 1).expect("store again");
        sim.active_blockhead_mut().inventory.add_item(ItemId::TitaniumAxe, 1);
        sim.active_blockhead_mut().clear_queue();
        sim.active_blockhead_mut()
            .action_queue
            .push_back(QueuedAction::Mine { pos: chest_pos });
        sim.active_blockhead_mut().x = sp.x as f32 + 0.5;
        for _ in 0..80 {
            sim.step(0.05, ManualInput::default());
        }
        assert_eq!(sim.world().tile_at(chest_pos.x, chest_pos.y), TileId::Air);
        let picked_or_dropped = sim.active_blockhead().inventory.count(ItemId::DiamondPickaxe) > 0
            || sim
                .dropped_loot()
                .iter()
                .flat_map(|l| &l.stacks)
                .any(|s| s.item == ItemId::DiamondPickaxe && s.durability == Some(77));
        assert!(picked_or_dropped, "breaking non-empty chest must preserve its contents");

        // 2. Doors (WoodDoor & IronDoor): toggle, mob barrier, GlassWindow skylight & shelter warmth
        let door_pos = TilePos::new(sp.x + 3, sp.y);
        sim.world_mut().edit_tile(door_pos.x, door_pos.y, TileId::IronDoor);
        assert!(TileId::IronDoor.is_door_or_trapdoor());
        assert!(TileId::IronDoor.is_solid_for_creature());
        sim.active_blockhead_mut().x = sp.x as f32 + 1.5;
        assert!(sim.toggle_door_at(door_pos));
        assert!(
            sim.take_events()
                .iter()
                .any(|e| matches!(e, DomainEvent::DoorToggled { open: true, .. }))
        );

        let glass_pos = TilePos::new(sp.x + 4, sp.y - 2);
        sim.world_mut().edit_tile(glass_pos.x, glass_pos.y, TileId::GlassWindow);
        assert!(TileId::GlassWindow.is_solid());
        assert!(TileId::GlassWindow.transmits_full_skylight());
        assert!(sim.world().is_sheltered_at(glass_pos.x, sp.y));

        assert!(TileId::BlackGlass.is_solid());
        assert!(TileId::BlackGlass.transmits_full_skylight());
        assert!(TileId::WoodPlatform.is_platform());
    }

    #[test]
    fn m3_trade_portal_economy_25_percent_sell_coins_drift_and_free_trade() {
        use crate::crafting::sell_price_for_buy;

        // 1. Exact 25% sell formula invariant across edge values
        for (buy, expected_sell) in [
            (1_u64, 1_u64),
            (2, 1),
            (3, 1),
            (4, 1),
            (5, 1),
            (7, 1),
            (8, 2),
            (10, 2),
            (99, 24),
            (100, 25),
            (10_000, 2_500),
        ] {
            assert_eq!(sell_price_for_buy(buy), expected_sell);
        }

        let mut rules = CustomRules::standard();
        rules.world_size = crate::rules::WorldSize::Quarter;
        let mut sim = Simulation::new(505, rules);
        let sp = sim.world().spawn_portal_pos();

        let tp_a = TilePos::new(sp.x + 2, sp.y);
        let tp_b = TilePos::new(sp.x - 2, sp.y);
        sim.world_mut().edit_tile(tp_a.x, tp_a.y, TileId::TradePortal);
        sim.world_mut().edit_tile(tp_b.x, tp_b.y, TileId::TradePortal);

        sim.active_blockhead_mut().x = tp_a.x as f32 + 0.5;
        sim.active_blockhead_mut().y = (tp_a.y + 1) as f32;
        sim.select_active_station(tp_a).expect("open trade portal A");

        // Lv1 gates Lv6 items (Diamond)
        assert!(matches!(
            sim.trade_buy(ItemId::Diamond, 1),
            Err(TradeError::PortalLevelTooLow { required: 6, current: 1 })
        ));

        // 100:1 coin exchange & unified liquidity
        sim.active_blockhead_mut().inventory.take_all_stacks();
        sim.active_blockhead_mut().inventory.add_item(ItemId::CopperCoin, 100);
        sim.exchange_coins(CoinExchangeMode::CopperToGold, 1)
            .expect("100 copper -> 1 gold");
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::GoldCoin), 1);
        sim.active_blockhead_mut().inventory.add_item(ItemId::GoldCoin, 99);
        sim.exchange_coins(CoinExchangeMode::GoldToPlatinum, 1)
            .expect("100 gold -> 1 platinum");
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::PlatinumCoin), 1);

        // Upgrade Trade Portal A Lv1 -> Lv6 using coins
        sim.active_blockhead_mut().inventory.add_item(ItemId::PlatinumCoin, 10);
        for expected_lvl in 2..=6 {
            let lvl = sim.upgrade_active_station().expect("upgrade trade portal");
            assert_eq!(lvl, expected_lvl);
        }

        // Per-portal local supply/demand drift: buying at Portal A raises price at A without changing B
        let snap_a_before = sim.trade_snapshot().expect("snap A before");
        let coal_before = snap_a_before
            .listings
            .iter()
            .find(|l| l.item == ItemId::Coal)
            .expect("coal listing")
            .buy_copper;
        let spent = sim.trade_buy(ItemId::Coal, 10).expect("buy 10 coal");
        assert!(spent > 0);
        let snap_a_after = sim.trade_snapshot().expect("snap A after");
        let coal_after = snap_a_after
            .listings
            .iter()
            .find(|l| l.item == ItemId::Coal)
            .expect("coal listing")
            .buy_copper;
        assert!(coal_after > coal_before, "buying must increase local buy price");

        // Portal B remains unaffected at baseline multiplier 1.0
        sim.active_blockhead_mut().x = tp_b.x as f32 + 0.5;
        sim.select_active_station(tp_b).expect("open trade portal B");
        let snap_b = sim.trade_snapshot().expect("snap B");
        let coal_b = snap_b
            .listings
            .iter()
            .find(|l| l.item == ItemId::Coal)
            .expect("coal listing B");
        assert!((coal_b.price_multiplier - 1.0).abs() < 1e-4);

        // Selling credits exact 25% payout and lowers multiplier
        let payout = sim.trade_sell(ItemId::Coal, 5).expect("sell 5 coal");
        assert!(payout >= 5);
        let coal_b_after = sim
            .trade_snapshot()
            .expect("snap B after sell")
            .listings
            .into_iter()
            .find(|l| l.item == ItemId::Coal)
            .expect("coal B after");
        assert!(coal_b_after.price_multiplier < 1.0);

        // Custom Rules Free Trade -> 0 copper cost!
        let mut ft_rules = CustomRules::standard();
        ft_rules.free_trade = true;
        sim.apply_custom_rules(ft_rules);
        let free_cost = sim.trade_buy(ItemId::Apple, 3).expect("free trade buy");
        assert_eq!(free_cost, 0);
    }

    #[test]
    fn m3_electricity_wrap_seam_coexistence_solar_flywheel_and_zero_waste_steam() {
        let mut rules = CustomRules::standard();
        rules.world_size = crate::rules::WorldSize::Quarter;
        let mut sim = Simulation::new(606, rules);
        sim.creatures_mut().clear();
        let w = sim.world().width() as i32;
        let y = sim.world().surface_base_y - 6;

        // Clear sky above wrap seam columns
        for col in [w - 2, w - 1, 0, 1, 2] {
            for cy in 2..=y {
                sim.world_mut().set_tile(col, cy, TileId::Air);
            }
            sim.world_mut().set_tile(col, y + 1, TileId::Stone);
        }

        // 1. Wrap-seam Copper Wire: SolarPanel at w-1 -> Stone with concealed CopperWire at 0 -> ElectricFurnace at 1
        sim.world_mut().edit_tile(w - 1, y, TileId::SolarPanel);
        sim.world_mut().edit_tile(0, y, TileId::Stone);
        sim.world_mut().set_wire_at(0, y, true); // concealed wire inside Stone!
        sim.world_mut().edit_tile(1, y, TileId::ElectricFurnace);
        sim.world_mut().recompute_lighting_full();

        sim.set_time_of_day(0.5); // noon
        sim.step(0.05, ManualInput::default());
        assert_eq!(sim.world().tile_at(0, y), TileId::Stone);
        assert!(sim.world().has_wire_at(0, y));
        assert!(
            sim.world().wire_powered_at(1, y),
            "wrap-seam solar circuit through concealed wire must power ElectricFurnace at noon"
        );

        sim.set_time_of_day(0.0); // midnight, no flywheel
        sim.step(0.05, ManualInput::default());
        assert!(
            !sim.world().wire_powered_at(1, y),
            "solar-only circuit must lose power at midnight"
        );

        // 2. Solar + Flywheel night buffer
        sim.world_mut().edit_tile(w - 2, y, TileId::Flywheel);
        sim.set_time_of_day(0.5);
        for _ in 0..80 {
            sim.step(0.05, ManualInput::default());
        }
        let charged = sim
            .power_grid()
            .flywheels
            .get(&TilePos::new(w - 2, y))
            .expect("flywheel")
            .charge;
        assert!(charged > 10.0, "solar must charge flywheel: charge={charged}");

        sim.set_time_of_day(0.0); // midnight -> flywheel sustains circuit!
        sim.step(0.05, ManualInput::default());
        assert!(sim.world().wire_powered_at(1, y));

        // 3. Steam Generator STRICT ZERO-WASTE IDLE INVARIANT
        let gx = 40;
        let gy = sim.world().origin_surface_y_at(gx) - 1;
        for dx in 0..=2 {
            sim.world_mut().edit_tile(gx + dx, gy, TileId::Air);
            sim.world_mut().edit_tile(gx + dx, gy + 1, TileId::Stone);
        }
        let gen_pos = TilePos::new(gx, gy);
        let fw_pos = TilePos::new(gx + 1, gy);
        let ef_pos = TilePos::new(gx + 2, gy);
        sim.world_mut().edit_tile(gen_pos.x, gen_pos.y, TileId::SteamGenerator);
        sim.world_mut().edit_tile(fw_pos.x, fw_pos.y, TileId::Flywheel);
        sim.world_mut().edit_tile(ef_pos.x, ef_pos.y, TileId::ElectricFurnace);

        sim.active_blockhead_mut().x = gen_pos.x as f32 + 0.5;
        sim.active_blockhead_mut().y = (gen_pos.y + 1) as f32;
        sim.active_blockhead_mut().inventory.add_item(ItemId::Coal, 10);
        sim.load_steam_generator(gen_pos, ItemId::Coal, 5)
            .expect("load 5 coal into steam generator");

        // Step until Flywheel reaches full capacity (100.0)
        for _ in 0..200 {
            sim.step(0.05, ManualInput::default());
        }
        let fw_full = sim.power_grid().flywheels.get(&fw_pos).expect("fw").charge;
        assert!((fw_full - 100.0).abs() < 1e-2, "flywheel should be full: {fw_full}");

        let gen_snap = sim
            .power_grid()
            .steam_generators
            .get(&gen_pos)
            .expect("gen")
            .clone();
        // Step 200 more ticks with Flywheel FULL and ElectricFurnace IDLE -> ZERO fuel burned!
        for _ in 0..200 {
            sim.step(0.05, ManualInput::default());
        }
        let gen_after_idle = sim
            .power_grid()
            .steam_generators
            .get(&gen_pos)
            .expect("gen after idle");
        assert!(!gen_after_idle.is_running, "steam generator must idle when full & no load");
        assert_eq!(gen_after_idle.coal, gen_snap.coal);
        assert_eq!(gen_after_idle.charcoal, gen_snap.charcoal);
        assert_eq!(gen_after_idle.oil, gen_snap.oil);
        assert!(
            (gen_after_idle.burn_remaining - gen_snap.burn_remaining).abs() < 1e-6,
            "ZERO burn allowed during idle: before={} after={}",
            gen_snap.burn_remaining,
            gen_after_idle.burn_remaining
        );

        // Start active craft on ElectricFurnace -> Steam Generator burns fuel on demand!
        sim.active_blockhead_mut().x = ef_pos.x as f32 + 0.5;
        sim.active_blockhead_mut().inventory.add_item(ItemId::TitaniumOre, 4);
        sim.select_active_station(ef_pos).expect("open electric furnace");
        sim.craft("efn_titanium_ingot").expect("start active craft");
        for _ in 0..25 {
            sim.step(0.05, ManualInput::default());
        }
        let gen_after_load = sim
            .power_grid()
            .steam_generators
            .get(&gen_pos)
            .expect("gen after load");
        let energy_before = gen_snap.coal as f32 * 45.0 + gen_snap.burn_remaining;
        let energy_after = gen_after_load.coal as f32 * 45.0 + gen_after_load.burn_remaining;
        assert!(
            energy_after < energy_before - 1.0,
            "steam generator must burn fuel on active load: before={energy_before} after={energy_after}"
        );
    }

    #[test]
    fn m3_concealed_elevator_crossing_wire_isolation_and_unpowered_fallback() {
        let mut rules = CustomRules::standard();
        rules.world_size = crate::rules::WorldSize::Quarter;
        let mut sim = Simulation::new(707, rules);
        let sp = sim.world().spawn_portal_pos();
        let ex = sp.x + 5;
        let base_y = sp.y;

        // Build 2-story vertical shaft from base_y up to base_y - 4 passing through a SOLID Stone slab at base_y - 2!
        for dy in -5..=1 {
            sim.world_mut().set_tile(ex, base_y + dy, TileId::Air);
            sim.world_mut().set_tile(ex + 1, base_y + dy, TileId::Air);
            sim.world_mut().set_tile(ex - 1, base_y + dy, TileId::Air);
        }
        sim.world_mut().set_tile(ex, base_y + 1, TileId::Stone);
        sim.world_mut().set_tile(ex + 1, base_y + 1, TileId::Stone);
        sim.world_mut().set_tile(ex, base_y, TileId::ElevatorShaft);
        sim.world_mut().set_tile(ex, base_y - 1, TileId::ElevatorShaft);
        // Solid floor slab concealing elevator shaft!
        sim.world_mut().set_tile(ex, base_y - 2, TileId::Stone);
        sim.world_mut().set_elevator_shaft_at(ex, base_y - 2, true);
        sim.world_mut().set_tile(ex + 1, base_y - 2, TileId::Stone);
        sim.world_mut().set_tile(ex, base_y - 3, TileId::ElevatorShaft);
        sim.world_mut().set_tile(ex, base_y - 4, TileId::ElevatorMotor);

        // 1. Crossing powered horizontal wire at base_y - 1 must NOT falsely power unpowered elevator shaft!
        sim.world_mut().set_tile(ex - 1, base_y - 1, TileId::SolarPanel);
        sim.world_mut().set_wire_at(ex, base_y - 1, true);
        sim.world_mut().recompute_lighting_full();
        sim.set_time_of_day(0.5);
        sim.step(0.05, ManualInput::default());
        assert!(sim.world().wire_powered_at(ex, base_y - 1));
        assert!(
            !sim.world().elevator_powered_at(ex, base_y - 1),
            "crossing wire must NOT power elevator whose motor is disconnected"
        );
        assert!(!sim.world().elevator_powered_at(ex, base_y - 2));

        // Unpowered exposed shaft falls back to Ladder climb in A* (when slab is Air)
        sim.world_mut().set_tile(ex, base_y - 2, TileId::ElevatorShaft);
        let unpowered_path = find_path(
            sim.world(),
            ex,
            base_y,
            ex,
            base_y - 4,
            0,
            MoveCapabilities::blockhead_default(),
        )
        .expect("unpowered shaft ladder fallback");
        assert!(unpowered_path.iter().all(|s| s.mode == TraversalMode::Ladder));

        // Re-conceal slab behind Stone & power the ElevatorMotor!
        sim.world_mut().set_tile(ex, base_y - 2, TileId::Stone);
        sim.world_mut().set_elevator_shaft_at(ex, base_y - 2, true);
        sim.world_mut().set_tile(ex - 1, base_y - 4, TileId::SolarPanel);
        sim.world_mut().recompute_lighting_full();
        sim.step(0.05, ManualInput::default());
        assert!(sim.world().is_concealed_elevator_shaft_at(ex, base_y - 2));
        assert!(sim.world().elevator_powered_at(ex, base_y - 2));
        assert!(sim.world().elevator_powered_at(ex, base_y));

        // A* routes through concealed solid Stone slab using TraversalMode::Elevator!
        let powered_path = find_path(
            sim.world(),
            ex,
            base_y,
            ex + 1,
            base_y - 3,
            0,
            MoveCapabilities::blockhead_default(),
        )
        .expect("powered concealed elevator path");
        assert!(
            powered_path.iter().any(|s| s.mode == TraversalMode::Elevator),
            "expected Elevator traversal mode through concealed slab"
        );

        // Ride elevator through the concealed solid floor slab onto upper floor!
        sim.active_blockhead_mut().x = ex as f32 + 0.5;
        sim.active_blockhead_mut().y = (base_y + 1) as f32;
        sim.active_blockhead_mut().clear_queue();
        sim.tap_tile(ex + 1, base_y - 3, TapMode::Action);
        for _ in 0..80 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            sim.active_blockhead().y <= (base_y - 2) as f32 + 0.1,
            "blockhead should ride concealed elevator to upper floor: y={}",
            sim.active_blockhead().y
        );

        // Power cut mid-slab triggers anti-entrapment ejection cleanly out of solid Stone!
        sim.active_blockhead_mut().x = ex as f32 + 0.5;
        sim.active_blockhead_mut().y = (base_y - 1) as f32; // head overlaps solid slab at base_y - 2
        sim.active_blockhead_mut().activity = ActivityState::RidingElevator;
        sim.set_time_of_day(0.0); // midnight cuts solar power!
        sim.step(0.05, ManualInput::default());
        assert_ne!(sim.active_blockhead().activity, ActivityState::RidingElevator);
        assert!(
            !aabb_hits_solid(
                sim.world(),
                sim.active_blockhead().x,
                sim.active_blockhead().y
            ),
            "anti-entrapment must eject blockhead out of solid slab on power cut"
        );
    }

    #[test]
    fn m3_wrap_seam_rails_ramps_multi_bh_steam_train_boat_and_jetpack() {
        let mut rules = CustomRules::standard();
        rules.world_size = crate::rules::WorldSize::Quarter;
        let mut sim = Simulation::new(808, rules);
        let w = sim.world().width() as i32;
        let y = sim.world().surface_base_y - 5;

        // 1. Wrap-seam rails with auto-shaped ramp across x = w - 2 -> w - 1 -> 0 -> 1 -> 2
        for x in [w - 3, w - 2, w - 1, 0, 1, 2, 3] {
            for cy in (y - 4)..=(y + 2) {
                sim.world_mut().set_tile(x, cy, TileId::Air);
            }
            sim.world_mut().set_tile(x, y + 1, TileId::Stone);
        }
        // Build station A at (w - 2, y), rails across seam with 1-tile ramp up at x = 1 (y - 1), station B at (2, y - 1)
        let st_a = TilePos::new(w - 2, y);
        let st_b = TilePos::new(2, y - 1);
        sim.world_mut().set_tile(st_a.x, st_a.y, TileId::TrainStation);
        sim.world_mut().set_tile(w - 1, y, TileId::Rail);
        sim.world_mut().set_tile(0, y, TileId::Rail);
        sim.world_mut().set_tile(1, y - 1, TileId::Rail);
        sim.world_mut().set_tile(1, y, TileId::Stone);
        sim.world_mut().set_tile(st_b.x, st_b.y, TileId::TrainStation);
        sim.world_mut().set_tile(st_b.x, st_b.y + 1, TileId::Stone);
        sync_rail_orientations_around(sim.world_mut(), 0, y);
        assert_eq!(sim.world().tile_at(0, y), TileId::RailRampEast);

        sim.rename_train_station(st_a, "West Depot".to_owned())
            .expect("rename A");
        sim.rename_train_station(st_b, "East Summit".to_owned())
            .expect("rename B");

        // Warp a 2nd Blockhead so we test multi-BH passenger train!
        sim.add_time_crystals(50);
        sim.active_blockhead_mut().inventory.add_item(ItemId::Apple, 5);
        sim.warp_blockhead("Blockhead 2".to_owned(), 99)
            .expect("warp BH 2");

        // Deploy & board SteamLocomotive at st_a, couple PassengerCar + FreightCar, load cargo & Coal
        sim.select_blockhead(0);
        sim.active_blockhead_mut().x = st_a.x as f32 + 0.5;
        sim.active_blockhead_mut().y = (st_a.y + 1) as f32;
        sim.active_blockhead_mut().inventory.take_all_stacks();
        sim.active_blockhead_mut().inventory.add_item(ItemId::SteamLocomotive, 1);
        sim.active_blockhead_mut().inventory.add_item(ItemId::PassengerCar, 1);
        sim.active_blockhead_mut().inventory.add_item(ItemId::FreightCar, 1);
        sim.active_blockhead_mut().inventory.add_item(ItemId::Coal, 4);
        sim.active_blockhead_mut().inventory.add_item(ItemId::Diamond, 7);

        let VehicleAction::Boarded {
            vehicle_id: loco_id,
            kind: VehicleKind::SteamLocomotive,
        } = sim.try_board_or_exit_vehicle().expect("board locomotive")
        else {
            panic!("expected boarding steam locomotive");
        };
        sim.couple_train_car(loco_id, ItemId::PassengerCar)
            .expect("couple passenger car");
        sim.couple_train_car(loco_id, ItemId::FreightCar)
            .expect("couple freight car");
        let dia_slot = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::Diamond)
            .expect("dia slot");
        sim.train_cargo_transfer(loco_id, dia_slot, true, 7)
            .expect("load freight cargo");
        let fuel_after = sim
            .refuel_vehicle(loco_id, ItemId::Coal, 2)
            .expect("refuel locomotive");
        assert!((fuel_after - 50.0).abs() < 1e-3);

        // Board BH 2 into the same coupled train!
        sim.select_blockhead(1);
        sim.active_blockhead_mut().x = st_a.x as f32 + 0.6;
        sim.active_blockhead_mut().y = (st_a.y + 1) as f32;
        assert!(sim.board_or_exit_vehicle());
        assert_eq!(sim.active_blockhead().activity, ActivityState::RidingTrain);

        // Idle train burns ZERO fuel
        for _ in 0..20 {
            sim.step(0.05, ManualInput::default());
        }
        let idle_fuel = match sim.transport().vehicles[0].spec {
            VehicleSpec::SteamLocomotive { fuel, .. } => fuel,
            _ => 0.0,
        };
        assert!((idle_fuel - 50.0).abs() < 1e-5, "stopped train must burn zero fuel");

        // Dispatch across wrap seam & ramp to st_b -> both BHs arrive & fuel consumed!
        sim.select_blockhead(0);
        sim.dispatch_train_to_station(st_b)
            .expect("dispatch across wrap seam");
        for _ in 0..40 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            sim.world().shortest_dx(sim.blockheads()[0].x, st_b.x as f32 + 0.5).abs() < 0.35
                && (sim.blockheads()[0].y - (st_b.y + 1) as f32).abs() < 0.35,
            "BH 0 must arrive at East Summit across wrap seam"
        );
        assert!(
            sim.world().shortest_dx(sim.blockheads()[1].x, st_b.x as f32 + 0.5).abs() < 0.35,
            "BH 1 passenger must arrive together"
        );
        let post_fuel = match sim.transport().vehicles[0].spec {
            VehicleSpec::SteamLocomotive { fuel, .. } => fuel,
            _ => 0.0,
        };
        assert!(post_fuel < 50.0, "moving steam locomotive must burn fuel");
        // Exit train cleanly
        assert!(sim.board_or_exit_vehicle());
        sim.select_blockhead(1);
        assert!(sim.board_or_exit_vehicle());

        // 2. Wooden Boat: dry land rejected; Ocean sailing is Shark-safe & zero Air drain
        sim.select_blockhead(0);
        let dry_x = 50;
        let dry_y = sim.world().origin_surface_y_at(dry_x);
        for dx in -1..=1 {
            sim.world_mut().edit_tile(dry_x + dx, dry_y - 1, TileId::Air);
            sim.world_mut().edit_tile(dry_x + dx, dry_y, TileId::Stone);
        }
        sim.active_blockhead_mut().x = dry_x as f32 + 0.5;
        sim.active_blockhead_mut().y = dry_y as f32;
        sim.active_blockhead_mut().inventory.add_item(ItemId::WoodenBoat, 1);
        assert_eq!(
            sim.try_board_or_exit_vehicle(),
            Err(TransportError::WaterRequiredForBoat)
        );

        let ocean_y = sim.world().sea_level_y;
        for dx in 0..8 {
            let cx = sim.world().wrap_x(w - 3 + dx) as i32;
            sim.world_mut().edit_tile(cx, ocean_y - 1, TileId::Air);
            sim.world_mut().edit_tile(cx, ocean_y, TileId::Water);
            sim.world_mut().edit_tile(cx, ocean_y + 1, TileId::Water);
            sim.world_mut().edit_tile(cx, ocean_y + 2, TileId::Stone);
        }
        sim.active_blockhead_mut().x = (w - 2) as f32 + 0.5;
        sim.active_blockhead_mut().y = (ocean_y + 1) as f32;
        let boat_act = sim.try_board_or_exit_vehicle().expect("board boat on ocean");
        assert!(matches!(
            boat_act,
            VehicleAction::Boarded {
                kind: VehicleKind::WoodenBoat,
                ..
            }
        ));
        // Spawn Shark right next to boat
        sim.creatures_mut().clear();
        sim.creatures_mut().push(Creature::spawn(
            CreatureId(777),
            CreatureKind::Shark,
            (w - 1) as f32 + 0.5,
            (ocean_y + 1) as f32,
            None,
        ));
        sim.active_blockhead_mut().stats.health = 100.0;
        sim.active_blockhead_mut().stats.oxygen = 100.0;
        for _ in 0..20 {
            sim.step(
                0.05,
                ManualInput {
                    dx: 1.0,
                    ..ManualInput::default()
                },
            );
        }
        assert_eq!(sim.active_blockhead().activity, ActivityState::Boating);
        assert!((sim.active_blockhead().stats.oxygen - 100.0).abs() < 1e-4);
        assert!((sim.active_blockhead().stats.health - 100.0).abs() < 1e-4);
        assert!(sim.board_or_exit_vehicle()); // dismount boat

        // 3. Jetpack: MAX_JETPACK_FUEL = 10.0, free 2D flight into Space, Space Air STILL drains, durability wear & 0-fuel gravity fall!
        sim.active_blockhead_mut().x = 30.5;
        let ground_y = sim.world().origin_surface_y_at(30);
        for cy in 2..ground_y {
            sim.world_mut().set_tile(30, cy, TileId::Air);
        }
        sim.active_blockhead_mut().y = ground_y as f32;
        sim.active_blockhead_mut().equipment.torso = Some(ItemStack::new(ItemId::Jetpack, 1));
        sim.active_blockhead_mut().inventory.add_item(ItemId::Fuel, 15);
        for _ in 0..12 {
            let _ = sim.refuel_jetpack();
        }
        assert!((sim.active_blockhead().jetpack_fuel - MAX_JETPACK_FUEL).abs() < 1e-4);
        assert!(sim.try_toggle_jetpack_flight().expect("engage jetpack"));
        assert_eq!(sim.active_blockhead().activity, ActivityState::Flying);

        // Fly straight up into Space!
        let dur_before = sim
            .active_blockhead()
            .equipment
            .torso
            .and_then(|s| s.durability)
            .expect("jetpack dur");
        sim.active_blockhead_mut().y = (sim.world().space_altitude_y - 1) as f32;
        sim.active_blockhead_mut().stats.oxygen = 100.0;
        for _ in 0..40 {
            sim.step(
                0.05,
                ManualInput {
                    fly_up: true,
                    ..ManualInput::default()
                },
            );
        }
        assert!(
            sim.active_blockhead().stats.oxygen < 95.0,
            "Space Air bar MUST still drain during Jetpack flight: o2={}",
            sim.active_blockhead().stats.oxygen
        );
        let dur_after = sim
            .active_blockhead()
            .equipment
            .torso
            .and_then(|s| s.durability)
            .expect("jetpack dur after");
        assert!(dur_after < dur_before, "jetpack must wear durability during flight");

        // Drain fuel to 0 -> drops out of Flying and falls under gravity!
        sim.active_blockhead_mut().jetpack_fuel = 0.01;
        sim.active_blockhead_mut().y = (ground_y - 6) as f32;
        let y_before_fall = sim.active_blockhead().y;
        for _ in 0..10 {
            sim.step(
                0.05,
                ManualInput {
                    fly_up: true,
                    ..ManualInput::default()
                },
            );
        }
        assert_ne!(sim.active_blockhead().activity, ActivityState::Flying);
        assert!(
            sim.active_blockhead().y > y_before_fall + 0.5,
            "gravity must pull blockhead down when jetpack runs out of fuel"
        );
    }

    #[test]
    fn d1_d2_stationless_minting_remote_station_and_zero_waste_fuel_guards() {
        let mut rules = CustomRules::standard();
        rules.world_size = crate::rules::WorldSize::Quarter;
        let mut sim = Simulation::new(1001, rules);
        let sp = sim.world().spawn_portal_pos();

        // 1. Stationless & out-of-reach coin exchange rejected (D1)
        sim.active_blockhead_mut().inventory.add_item(ItemId::PlatinumIngot, 2);
        assert_eq!(
            sim.exchange_coins(CoinExchangeMode::PlatinumIngotToCoins, 1),
            Err(TradeError::NoActiveTradePortal)
        );
        let tp = TilePos::new(sp.x + 2, sp.y);
        sim.world_mut().edit_tile(tp.x, tp.y, TileId::TradePortal);
        sim.active_blockhead_mut().x = tp.x as f32 + 0.5;
        sim.active_blockhead_mut().y = (tp.y + 1) as f32;
        sim.select_active_station(tp).expect("open trade portal");
        sim.active_blockhead_mut().x = tp.x as f32 + 12.5;
        assert_eq!(
            sim.exchange_coins(CoinExchangeMode::PlatinumIngotToCoins, 1),
            Err(TradeError::PortalOutOfRange)
        );
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::PlatinumIngot), 2);

        // 2. Remote craft / upgrade / finish_craft_with_tc / teleport rejected (D2)
        let sec_portal = TilePos::new(sp.x + 20, sp.y);
        sim.world_mut().edit_tile(sec_portal.x, sec_portal.y, TileId::Portal);
        sim.active_blockhead_mut().x = sp.x as f32 + 0.5;
        sim.active_blockhead_mut().y = (sp.y + 1) as f32;
        sim.add_time_crystals(50);
        sim.active_blockhead_mut().inventory.add_item(ItemId::Amethyst, 1);
        sim.active_blockhead_mut().inventory.add_item(ItemId::Dirt, 5);
        sim.select_active_station(sp).expect("open spawn portal");
        sim.craft("portal_workbench").expect("queue workbench in reach");

        // Move 12 tiles away without clearing active_station
        sim.active_blockhead_mut().x = sp.x as f32 + 12.5;
        assert_eq!(sim.craft("portal_workbench"), Err(CraftError::StationOutOfRange));
        assert_eq!(sim.upgrade_active_station(), Err(CraftError::StationOutOfRange));
        assert_eq!(sim.finish_craft_with_tc(), Err(CraftError::StationOutOfRange));
        assert_eq!(
            sim.teleport_active_to_portal(sec_portal),
            Err(CraftError::StationOutOfRange)
        );

        // 3. Ghost stoking deleted remote Campfire rejected & zero phantom StationState resurrected
        let cf = TilePos::new(sp.x + 4, sp.y);
        sim.world_mut().edit_tile(cf.x, cf.y, TileId::Campfire);
        sim.active_blockhead_mut().x = cf.x as f32 + 0.5;
        sim.active_blockhead_mut().inventory.add_item(ItemId::Coal, 10);
        sim.select_active_station(cf).expect("open campfire");
        sim.world_mut().edit_tile(cf.x, cf.y, TileId::Air);
        sim.world_mut().stations.remove(&cf);
        sim.active_blockhead_mut().x = cf.x as f32 + 20.5;
        assert_eq!(
            sim.stoke_active_station(ItemId::Coal, 1),
            Err(CraftError::StationOutOfRange)
        );
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::Coal), 10);
        assert!(!sim.world().stations.contains_key(&cf));

        // 4. Zero-waste stoking at 195/200 and 200/200 fuel
        let fn_pos = TilePos::new(sp.x + 6, sp.y);
        sim.world_mut().edit_tile(fn_pos.x, fn_pos.y, TileId::Furnace);
        sim.active_blockhead_mut().x = fn_pos.x as f32 + 0.5;
        sim.select_active_station(fn_pos).expect("open furnace");
        sim.world_mut().ensure_station(fn_pos, StationKind::Furnace).fuel_units = 195.0;
        let coal_before = sim.active_blockhead().inventory.count(ItemId::Coal);
        let after_fuel = sim.stoke_active_station(ItemId::Coal, 10).expect("cap stoke");
        assert!((after_fuel - MAX_STATION_FUEL_UNITS).abs() < 1e-4);
        assert_eq!(
            sim.active_blockhead().inventory.count(ItemId::Coal),
            coal_before - 1,
            "stoking 195/200 with Coal (5.0 each) must consume only 1 Coal"
        );
        let at_full = sim.stoke_active_station(ItemId::Coal, 3).expect("stoke at full");
        assert!((at_full - MAX_STATION_FUEL_UNITS).abs() < 1e-4);
        assert_eq!(
            sim.active_blockhead().inventory.count(ItemId::Coal),
            coal_before - 1,
            "stoking already full station must consume 0 Coal"
        );

        // 5. refuel_vehicle reach enforcement & zero-waste cap when locomotive tank is full
        let r_pos = TilePos::new(sp.x + 8, sp.y);
        sim.world_mut().edit_tile(r_pos.x, r_pos.y, TileId::Rail);
        sim.active_blockhead_mut().x = r_pos.x as f32 + 0.5;
        sim.active_blockhead_mut().inventory.add_item(ItemId::SteamLocomotive, 1);
        let VehicleAction::Boarded {
            vehicle_id: loco_id,
            ..
        } = sim.try_board_or_exit_vehicle().expect("deploy loco")
        else {
            panic!("expected locomotive");
        };
        assert!(sim.board_or_exit_vehicle());
        sim.active_blockhead_mut().x = r_pos.x as f32 + 30.5;
        assert_eq!(
            sim.refuel_vehicle(loco_id, ItemId::Coal, 1),
            Err(TransportError::OutOfReach)
        );
        sim.active_blockhead_mut().x = r_pos.x as f32 + 0.5;
        let _ = sim.refuel_vehicle(loco_id, ItemId::Coal, 4).expect("fill tank");
        let coal_at_full = sim.active_blockhead().inventory.count(ItemId::Coal);
        let fuel_full = sim.refuel_vehicle(loco_id, ItemId::Coal, 3).expect("refuel full");
        assert!((fuel_full - 100.0).abs() < 1e-4);
        assert_eq!(
            sim.active_blockhead().inventory.count(ItemId::Coal),
            coal_at_full,
            "refueling already-full locomotive must consume 0 Coal"
        );
    }

    #[test]
    fn d3_d5_cave_troll_elevator_denial_deep_eject_and_no_wall_noclip() {
        let mut rules = CustomRules::standard();
        rules.world_size = crate::rules::WorldSize::Quarter;
        let mut sim = Simulation::new(1002, rules);
        sim.creatures_mut().clear();

        // 1. D3: Cave Troll denied on exposed (unpowered & powered) ElevatorShaft/Motor
        let tx = 30_i32;
        let base_y = 70_i32;
        for x in (tx - 3)..=(tx + 3) {
            for y in (base_y - 8)..=(base_y + 2) {
                sim.world_mut().set_tile(x, y, TileId::Air);
            }
            sim.world_mut().set_tile(x, base_y + 1, TileId::Stone);
            sim.world_mut().set_tile(x, base_y - 4, TileId::Stone);
        }
        for y in (base_y - 5)..=base_y {
            sim.world_mut().set_tile(tx, y, TileId::ElevatorShaft);
        }
        sim.world_mut().set_tile(tx, base_y - 6, TileId::ElevatorMotor);

        // Unpowered exposed shaft: Blockhead climbs as Ladder, Cave Troll CANNOT climb!
        let bh_unpowered = find_path(
            sim.world(),
            tx + 2,
            base_y,
            tx + 2,
            base_y - 5,
            0,
            MoveCapabilities::blockhead_default(),
        );
        assert!(bh_unpowered.is_some());
        if let Some(troll_path) = find_path(
            sim.world(),
            tx + 2,
            base_y,
            tx + 2,
            base_y - 5,
            0,
            MoveCapabilities::cave_troll(),
        ) {
            assert!(
                troll_path.iter().all(|s| s.y > base_y - 4),
                "cave troll must NOT climb unpowered exposed elevator shaft: {troll_path:?}"
            );
        }

        // Power the exposed shaft: Cave Troll STILL denied!
        for cy in 0..(base_y - 6) {
            sim.world_mut().set_tile(tx - 1, cy, TileId::Air);
        }
        sim.world_mut().set_tile(tx - 1, base_y - 6, TileId::SolarPanel);
        sim.world_mut().recompute_lighting_full();
        sim.set_time_of_day(0.5);
        sim.step(0.05, ManualInput::default());
        assert!(sim.world().elevator_powered_at(tx, base_y));
        if let Some(troll_path) = find_path(
            sim.world(),
            tx + 2,
            base_y,
            tx + 2,
            base_y - 5,
            0,
            MoveCapabilities::cave_troll(),
        ) {
            assert!(
                troll_path.iter().all(|s| s.y > base_y - 4),
                "cave troll must NOT climb powered exposed elevator shaft: {troll_path:?}"
            );
        }

        // 2. D5a: Deep 21-block concealed solid Stone shaft power cut at midpoint (>8 tiles from openings)
        let ex = 55_i32;
        for x in (ex - 3)..=(ex + 3) {
            for y in 45..=76 {
                sim.world_mut().set_tile(x, y, TileId::Air);
            }
            for y in 50..=70 {
                sim.world_mut().set_tile(x, y, TileId::Stone);
            }
            sim.world_mut().set_tile(x, 74, TileId::Stone);
        }
        for y in 49..=73 {
            if !(50..=70).contains(&y) {
                sim.world_mut().set_tile(ex, y, TileId::ElevatorShaft);
            }
            sim.world_mut().set_elevator_shaft_at(ex, y, true);
        }
        sim.world_mut().set_tile(ex, 48, TileId::ElevatorMotor);
        for cy in 0..48 {
            sim.world_mut().set_tile(ex + 1, cy, TileId::Air);
        }
        sim.world_mut().set_tile(ex + 1, 48, TileId::SolarPanel);
        sim.world_mut().recompute_lighting_full();
        sim.set_time_of_day(0.5);
        sim.step(0.05, ManualInput::default());
        assert!(sim.world().elevator_powered_at(ex, 62));

        // Position Blockhead deep inside solid rock (y=62, 12 tiles below top opening, 9 tiles above bottom)
        sim.active_blockhead_mut().x = ex as f32 + 0.5;
        sim.active_blockhead_mut().y = 62.0;
        sim.active_blockhead_mut().activity = ActivityState::RidingElevator;
        assert!(aabb_hits_solid(sim.world(), sim.active_blockhead().x, sim.active_blockhead().y));

        // Cut power -> must eject completely out of 21-block solid rock!
        sim.world_mut().edit_tile(ex + 1, 48, TileId::Air);
        sim.step(0.05, ManualInput::default());
        assert_eq!(sim.active_blockhead().activity, ActivityState::Idle);
        assert!(
            !aabb_hits_solid(sim.world(), sim.active_blockhead().x, sim.active_blockhead().y),
            "deep concealed shaft power cut must eject Blockhead out of solid Stone: pos=({}, {})",
            sim.active_blockhead().x,
            sim.active_blockhead().y
        );

        // 3. D5b: Manual dx while RidingElevator inside concealed slab must NEVER noclip horizontally into solid walls!
        sim.world_mut().edit_tile(ex + 1, 48, TileId::SolarPanel);
        sim.step(0.05, ManualInput::default());
        sim.active_blockhead_mut().x = ex as f32 + 0.5;
        sim.active_blockhead_mut().y = 60.6;
        sim.active_blockhead_mut().activity = ActivityState::RidingElevator;
        for _ in 0..5 {
            sim.step(
                0.05,
                ManualInput {
                    dx: 1.0,
                    ..ManualInput::default()
                },
            );
        }
        assert!(
            !aabb_hits_solid(sim.world(), sim.active_blockhead().x, sim.active_blockhead().y),
            "manual dx during concealed elevator ride must NEVER clip into solid walls: pos=({}, {})",
            sim.active_blockhead().x,
            sim.active_blockhead().y
        );
    }

    #[test]
    fn d6_d7_boat_tap_to_sail_train_sabotage_zero_fuel_vx_and_derailed_reboard() {
        let mut rules = CustomRules::standard();
        rules.world_size = crate::rules::WorldSize::Quarter;
        let mut sim = Simulation::new(1003, rules);
        sim.creatures_mut().clear();
        let w = sim.world().width() as i32;

        // 1. D6: Boat tap-to-sail across open ocean
        let ocean_y = sim.world().sea_level_y;
        for dx in 0..12 {
            let cx = 20 + dx;
            sim.world_mut().edit_tile(cx, ocean_y - 1, TileId::Air);
            sim.world_mut().edit_tile(cx, ocean_y, TileId::Water);
            sim.world_mut().edit_tile(cx, ocean_y + 1, TileId::Water);
            sim.world_mut().edit_tile(cx, ocean_y + 2, TileId::Stone);
        }
        sim.active_blockhead_mut().x = 22.5;
        sim.active_blockhead_mut().y = (ocean_y + 1) as f32;
        sim.active_blockhead_mut().inventory.add_item(ItemId::WoodenBoat, 1);
        sim.try_board_or_exit_vehicle().expect("board boat");
        assert_eq!(sim.active_blockhead().activity, ActivityState::Boating);

        sim.tap_tile(27, ocean_y, TapMode::Action);
        for _ in 0..40 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            (sim.active_blockhead().x - 27.5).abs() < 0.4,
            "tap_tile must sail WoodenBoat to target x=27.5, got x={}",
            sim.active_blockhead().x
        );
        assert!(sim.active_blockhead().action_queue.is_empty());
        assert!(sim.board_or_exit_vehicle());

        // 2. D7a: Sabotaged track (missing rail + 2-high Stone wall) halts dispatched train cleanly!
        let y = sim.world().surface_base_y - 6;
        for dx in -5..=6 {
            let cx = sim.world().wrap_x(dx) as i32;
            for cy in (y - 3)..=(y + 1) {
                sim.world_mut().set_tile(cx, cy, TileId::Air);
            }
            sim.world_mut().set_tile(cx, y + 1, TileId::Stone);
            sim.world_mut().set_tile(cx, y, TileId::Rail);
        }
        let st_a = TilePos::new(w - 5, y);
        let st_b = TilePos::new(5, y);
        sim.world_mut().set_tile(st_a.x, st_a.y, TileId::TrainStation);
        sim.world_mut().set_tile(st_b.x, st_b.y, TileId::TrainStation);

        sim.active_blockhead_mut().x = st_a.x as f32 + 0.5;
        sim.active_blockhead_mut().y = (st_a.y + 1) as f32;
        sim.active_blockhead_mut().inventory.add_item(ItemId::SteamLocomotive, 1);
        sim.active_blockhead_mut().inventory.add_item(ItemId::Coal, 2);
        let VehicleAction::Boarded {
            vehicle_id: loco_id,
            ..
        } = sim.try_board_or_exit_vehicle().expect("board loco")
        else {
            panic!("expected loco");
        };
        sim.refuel_vehicle(loco_id, ItemId::Coal, 2).expect("refuel loco");
        sim.dispatch_train_to_station(st_b).expect("dispatch across seam");

        // Sabotage rail at (0, y) and erect a 2-high solid Stone wall!
        sim.world_mut().edit_tile(0, y, TileId::Stone);
        sim.world_mut().edit_tile(0, y - 1, TileId::Stone);
        for _ in 0..60 {
            sim.step(0.05, ManualInput::default());
        }
        let loco = sim
            .transport()
            .vehicles
            .iter()
            .find(|v| v.id == loco_id)
            .expect("loco");
        assert!(loco.rail_path.is_empty(), "sabotaged track must clear rail_path");
        assert_eq!(loco.vx, 0.0, "sabotaged train must halt with vx == 0");
        assert!(
            sim.world().shortest_dx(st_a.x as f32, loco.x) < 4.9,
            "train must not fly through solid wall at x=0: x={}",
            loco.x
        );

        // 3. D7b: Exact zero-fuel tick zeroes vehicle.vx immediately!
        sim.world_mut().edit_tile(0, y, TileId::Rail);
        sim.world_mut().edit_tile(0, y - 1, TileId::Air);
        if let Some(v) = sim.transport.vehicle_mut(loco_id)
            && let VehicleSpec::SteamLocomotive { fuel, .. } = &mut v.spec
        {
            *fuel = 0.01;
        }
        sim.dispatch_train_to_station(st_b).expect("dispatch low fuel");
        sim.step(0.05, ManualInput::default());
        let loco_empty = sim
            .transport()
            .vehicles
            .iter()
            .find(|v| v.id == loco_id)
            .expect("loco empty");
        assert_eq!(
            loco_empty.vx, 0.0,
            "vehicle.vx must be 0.0 on the exact tick fuel depletes to 0"
        );
        assert!(sim.board_or_exit_vehicle());

        // 4. D7c: Derailed rail vehicle cannot be re-boarded on bare Air!
        let hx = 40_i32;
        let hy = sim.world().surface_base_y - 6;
        for cy in (hy - 2)..=hy {
            sim.world_mut().set_tile(hx, cy, TileId::Air);
        }
        sim.world_mut().set_tile(hx, hy + 1, TileId::Stone);
        sim.world_mut().set_tile(hx, hy, TileId::Rail);
        sim.active_blockhead_mut().x = hx as f32 + 0.5;
        sim.active_blockhead_mut().y = (hy + 1) as f32;
        sim.active_blockhead_mut().inventory.add_item(ItemId::Handcar, 1);
        sim.try_board_or_exit_vehicle().expect("board handcar");
        sim.world_mut().edit_tile(hx, hy, TileId::Air);
        sim.transport
            .dismount_vehicles_on_tile(&sim.world, TilePos::new(hx, hy), &mut sim.blockheads);
        assert_eq!(sim.active_blockhead().activity, ActivityState::Idle);
        assert_eq!(
            sim.try_board_or_exit_vehicle(),
            Err(TransportError::RailRequiredForTrain)
        );
    }

    #[test]
    fn d8_d9_overlay_reveal_non_solid_and_leather_flint_survival_reachability() {
        let mut rules = CustomRules::standard();
        rules.world_size = crate::rules::WorldSize::Quarter;
        let mut sim = Simulation::new(1004, rules);
        let sp = sim.world().spawn_portal_pos();

        // 1. D8a: Non-solid Workbench over CopperWire reveals CopperWire cleanly when mined!
        let p1 = TilePos::new(sp.x + 2, sp.y);
        sim.world_mut().edit_tile(p1.x, p1.y, TileId::CopperWire);
        sim.world_mut().set_wire_at(p1.x, p1.y, true);
        sim.world_mut().edit_tile(p1.x, p1.y, TileId::Workbench);
        sim.world_mut().set_wire_at(p1.x, p1.y, true);
        sim.active_blockhead_mut().x = sp.x as f32 + 1.5;
        sim.active_blockhead_mut().y = (sp.y + 1) as f32;
        sim.active_blockhead_mut().inventory.add_item(ItemId::DiamondPickaxe, 1);
        sim.active_blockhead_mut()
            .action_queue
            .push_back(QueuedAction::Mine { pos: p1 });
        for _ in 0..80 {
            sim.step(0.05, ManualInput::default());
        }
        assert_eq!(
            sim.world().tile_at(p1.x, p1.y),
            TileId::CopperWire,
            "mining non-solid Workbench over wire must reveal CopperWire"
        );
        // Mine revealed CopperWire -> clean Air with zero wire_flags!
        sim.active_blockhead_mut()
            .action_queue
            .push_back(QueuedAction::Mine { pos: p1 });
        for _ in 0..80 {
            sim.step(0.05, ManualInput::default());
        }
        assert_eq!(sim.world().tile_at(p1.x, p1.y), TileId::Air);
        assert!(!sim.world().has_wire_at(p1.x, p1.y));
        assert!(!sim.world().has_elevator_shaft_at(p1.x, p1.y));

        // 2. D8b: Double overlay (CopperWire + ElevatorShaft + Stone) peels Stone -> ElevatorShaft -> CopperWire -> Air(0)
        let p2 = TilePos::new(sp.x + 3, sp.y);
        sim.world_mut().edit_tile(p2.x, p2.y, TileId::Stone);
        sim.world_mut().set_wire_at(p2.x, p2.y, true);
        sim.world_mut().set_elevator_shaft_at(p2.x, p2.y, true);
        for expected_after in [TileId::ElevatorShaft, TileId::CopperWire, TileId::Air] {
            sim.active_blockhead_mut()
                .action_queue
                .push_back(QueuedAction::Mine { pos: p2 });
            for _ in 0..80 {
                sim.step(0.05, ManualInput::default());
            }
            assert_eq!(sim.world().tile_at(p2.x, p2.y), expected_after);
        }
        assert!(!sim.world().has_wire_at(p2.x, p2.y));
        assert!(!sim.world().has_elevator_shaft_at(p2.x, p2.y));

        // 3. D9: Survival reachability for Leather (Dodo/Dropbear loot + tl_leather) & Flint (Dirt/Gravel bonus + pr_flint)
        assert!(
            Creature::loot_drops(CreatureKind::Dodo)
                .iter()
                .any(|d| d.item == ItemId::Leather)
        );
        assert!(
            Creature::loot_drops(CreatureKind::Dropbear)
                .iter()
                .any(|d| d.item == ItemId::Leather)
        );
        assert!(find_recipe("tl_leather").is_some_and(|r| r.output == ItemId::Leather));
        assert!(find_recipe("pr_flint").is_some_and(|r| r.output == ItemId::Flint));

        let mut flint_from_dirt = 0_u32;
        let mut flint_from_gravel = 0_u32;
        for i in 0..40_u32 {
            if flint_bonus_drop(1004, TilePos::new(10 + i as i32, 60), i, TileId::Dirt).is_some() {
                flint_from_dirt += 1;
            }
            if flint_bonus_drop(1004, TilePos::new(10 + i as i32, 60), i, TileId::Gravel).is_some()
            {
                flint_from_gravel += 1;
            }
        }
        assert!(flint_from_dirt > 0, "mining Dirt must yield deterministic Flint bonus drops");
        assert!(flint_from_gravel > 0, "mining Gravel must yield deterministic Flint bonus drops");
    }

    #[test]
    fn d10_d13_d14_d15_custom_rules_portal_chest_basket_slot_jetpack_and_wattage() {
        let mut sim = Simulation::new(1005, CustomRules::standard());
        let sp = sim.world().spawn_portal_pos();

        // 1. D10: Live apply_custom_rules closes in-flight portal_portal_chest, station completed_outputs, and train cargo!
        sim.world_mut().set_station_level(sp, StationKind::Portal, 4);
        sim.active_blockhead_mut().x = sp.x as f32 + 0.5;
        sim.active_blockhead_mut().y = (sp.y + 1) as f32;
        sim.add_time_crystals(50);
        sim.active_blockhead_mut().inventory.add_item(ItemId::GoldChest, 1);
        sim.active_blockhead_mut().inventory.add_item(ItemId::Emerald, 1);
        sim.select_active_station(sp).expect("open portal");
        sim.craft("portal_portal_chest").expect("queue portal chest in standard mode");
        sim.world_mut()
            .ensure_station(sp, StationKind::Portal)
            .completed_outputs
            .push(ItemStack::new(ItemId::PortalChest, 1));
        let mut loco = Vehicle::new(VehicleId(1), VehicleKind::SteamLocomotive, 20.0, 50.0);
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
        sim.transport.vehicles.push(loco);

        let mut custom = CustomRules::standard();
        custom.free_trade = true;
        sim.apply_custom_rules(custom);
        for _ in 0..80 {
            sim.step(0.05, ManualInput::default());
        }
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::PortalChest), 0);
        assert!(
            sim.world()
                .stations
                .get(&sp)
                .is_some_and(|st| st.active_job.is_none()
                    && st
                        .completed_outputs
                        .iter()
                        .all(|s| s.item != ItemId::PortalChest))
        );
        if let VehicleSpec::SteamLocomotive { cargo, .. } = &sim.transport().vehicles[0].spec {
            assert_eq!(cargo[0].map(|s| s.item), Some(ItemId::GoldChest));
        }

        // 2. D13: Basket removal via chest_transfer clamps out-of-bounds selected_slot!
        let chest_pos = TilePos::new(sp.x + 2, sp.y);
        sim.world_mut().edit_tile(chest_pos.x, chest_pos.y, TileId::WoodChest);
        sim.active_blockhead_mut().x = chest_pos.x as f32 + 0.5;
        sim.active_blockhead_mut().inventory.take_all_stacks();
        sim.active_blockhead_mut().inventory.add_item(ItemId::Basket, 1);
        assert_eq!(sim.active_blockhead().inventory.slots().len(), 12);
        *sim.active_blockhead_mut().inventory.slot_mut(11).expect("slot 11") =
            Some(ItemStack::new(ItemId::Torch, 1));
        sim.active_blockhead_mut().selected_slot = Some(11);
        sim.select_active_station(chest_pos).expect("open chest");
        sim.chest_transfer(0, true, 1).expect("transfer basket to chest");
        assert_eq!(sim.active_blockhead().inventory.slots().len(), 8);
        assert_eq!(sim.active_blockhead().selected_slot, None);

        // 3. D14: equip_slot Jetpack swap immediately exits Flying (0 ticks), and exhaustion exits Flying!
        sim.active_blockhead_mut().equipment.torso = Some(ItemStack::new(ItemId::Jetpack, 1));
        sim.active_blockhead_mut().jetpack_fuel = 5.0;
        sim.active_blockhead_mut().inventory.add_item(ItemId::FurCoat, 1);
        let fur_slot = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::FurCoat)
            .expect("fur slot");
        assert!(sim.try_toggle_jetpack_flight().expect("engage flight"));
        assert_eq!(sim.active_blockhead().activity, ActivityState::Flying);
        sim.equip_slot(fur_slot).expect("swap torso to FurCoat");
        assert_eq!(
            sim.active_blockhead().activity,
            ActivityState::Idle,
            "swapping Jetpack out via equip_slot must exit Flying immediately"
        );

        // Re-equip Jetpack, fly, exhaust Blockhead -> next step drops out of Flying!
        let jp_slot = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::Jetpack)
            .expect("jp slot");
        sim.equip_slot(jp_slot).expect("re-equip jetpack");
        assert!(sim.try_toggle_jetpack_flight().expect("fly again"));
        sim.active_blockhead_mut().stats.energy = 0.0;
        sim.active_blockhead_mut().stats.happiness = 0.0;
        sim.step(
            0.05,
            ManualInput {
                fly_up: true,
                ..ManualInput::default()
            },
        );
        assert_ne!(
            sim.active_blockhead().activity,
            ActivityState::Flying,
            "exhausted Blockhead must drop out of Jetpack flight"
        );

        // 4. D15: Unified station_spec wattage == PowerGrid demand_w & compute_bench_tier TradePortal Lv4-6
        assert_eq!(station_spec(StationKind::ElectricFurnace).active_power_watts, 6.0);
        assert_eq!(station_spec(StationKind::ElectricSluice).active_power_watts, 8.0);
        assert_eq!(station_spec(StationKind::OilRefinery).active_power_watts, 8.0);
        assert_eq!(compute_bench_tier(StationKind::TradePortal, 4), 7);
        assert_eq!(compute_bench_tier(StationKind::TradePortal, 5), 8);
        assert_eq!(compute_bench_tier(StationKind::TradePortal, 6), 9);
    }

    #[test]
    fn i3_1_boat_tap_to_sail_converges_without_oscillation_across_distances_chains_and_wrap() {
        let mut rules = CustomRules::standard();
        rules.world_size = crate::rules::WorldSize::Quarter;
        let mut sim = Simulation::new(105, rules);
        let w = sim.world().width() as i32;
        let surf_y = 60_i32;

        // Open wrap-around ocean band with Air above and full Water below.
        for x in 0..w {
            for y in (surf_y - 4)..surf_y {
                sim.world_mut().edit_tile(x, y, TileId::Air);
                if let Some(idx) = sim.world().tile_index(x, y) {
                    sim.world_mut().fluid_level[idx] = 0;
                    sim.world_mut().frozen_fluid[idx] = 0;
                }
            }
            for y in surf_y..=(surf_y + 3) {
                sim.world_mut().edit_tile(x, y, TileId::Water);
                if let Some(idx) = sim.world().tile_index(x, y) {
                    sim.world_mut().fluid_level[idx] = crate::world::fluid::MAX_FLUID;
                    sim.world_mut().frozen_fluid[idx] = 0;
                }
            }
            sim.world_mut().edit_tile(x, surf_y + 4, TileId::Stone);
        }
        sim.world_mut().active_fluid_cells.clear();
        sim.set_time_of_day(0.5);

        sim.active_blockhead_mut().x = 4.5;
        sim.active_blockhead_mut().y = surf_y as f32 + 0.85;
        sim.active_blockhead_mut().inventory.add_item(ItemId::WoodenBoat, 1);
        let boat_slot = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::WoodenBoat)
            .expect("wooden boat slot");
        sim.select_slot(boat_slot);
        let action = sim.try_board_or_exit_vehicle().expect("deploy and board boat");
        let VehicleAction::Boarded {
            vehicle_id: boat_id,
            kind: VehicleKind::WoodenBoat,
        } = action
        else {
            panic!("expected boarded wooden boat, got {action:?}");
        };

        let reset_boat_x = |s: &mut Simulation, x: f32| {
            let v = s.transport.vehicle_mut(boat_id).expect("boat");
            v.x = x;
            v.y = surf_y as f32 + 0.85;
            v.vx = 0.0;
            let bh = s.active_blockhead_mut();
            bh.x = x;
            bh.y = surf_y as f32 + 0.85;
            bh.clear_queue();
        };

        // 1. 4-tile, 6-tile, and 12-tile sails at dt = 0.05 (previous overshoot trap dt).
        for target_x in [8_i32, 10, 16] {
            reset_boat_x(&mut sim, 4.5);
            sim.tap_tile(target_x, surf_y, TapMode::Action);
            for _ in 0..120 {
                sim.step(0.05, ManualInput::default());
            }
            let dist = sim
                .world()
                .shortest_dx(sim.active_blockhead().x, target_x as f32 + 0.5)
                .abs();
            assert!(
                dist < 0.05,
                "boat failed to reach x={target_x}.5 at dt=0.05 (actual x={}, dist={dist})",
                sim.active_blockhead().x
            );
            assert!(
                sim.active_blockhead().action_queue.is_empty(),
                "action_queue must empty after reaching x={target_x}"
            );
            assert!(
                sim.active_blockhead().active_path.is_empty(),
                "active_path must empty after reaching x={target_x}"
            );
        }

        // 2. Chained sail (4 -> 8 -> 20) at dt = 0.05.
        reset_boat_x(&mut sim, 4.5);
        sim.tap_tile(8, surf_y, TapMode::Action);
        sim.tap_tile(20, surf_y, TapMode::Action);
        for _ in 0..200 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            sim.world()
                .shortest_dx(sim.active_blockhead().x, 20.5)
                .abs()
                < 0.05,
            "chained boat sail must reach 20.5 (actual {})",
            sim.active_blockhead().x
        );
        assert!(sim.active_blockhead().action_queue.is_empty());

        // 3. Wrap-seam sail ((w - 4) -> 4) at dt = 0.05.
        reset_boat_x(&mut sim, (w - 4) as f32 + 0.5);
        sim.tap_tile(4, surf_y, TapMode::Action);
        for _ in 0..160 {
            sim.step(0.05, ManualInput::default());
        }
        assert!(
            sim.world()
                .shortest_dx(sim.active_blockhead().x, 4.5)
                .abs()
                < 0.05,
            "wrap-seam boat sail must reach 4.5 (actual {})",
            sim.active_blockhead().x
        );
        assert!(sim.active_blockhead().action_queue.is_empty());

        // 4. 60 FPS (dt = 0.016) and fine step (dt = 0.005) 12-tile sails.
        for dt in [0.016_f32, 0.005_f32] {
            reset_boat_x(&mut sim, 4.5);
            sim.tap_tile(16, surf_y, TapMode::Action);
            let ticks = (4.0 / dt).ceil() as usize;
            for _ in 0..ticks {
                sim.step(dt, ManualInput::default());
            }
            assert!(
                sim.world()
                    .shortest_dx(sim.active_blockhead().x, 16.5)
                    .abs()
                    < 0.05,
                "boat sail at dt={dt} must reach 16.5 (actual {})",
                sim.active_blockhead().x
            );
            assert!(sim.active_blockhead().action_queue.is_empty());
        }
    }

    #[test]
    fn i3_2_concealed_elevator_state_switches_exhaustion_and_dying_eject_cleanly() {
        let make_embedded_sim = || {
            let mut rules = CustomRules::standard();
            rules.world_size = crate::rules::WorldSize::Quarter;
            let mut sim = Simulation::new(106, rules);
            let col = 22_i32;

            // Open upper room (48..=53), solid concealed Stone slab (54..=62), lower room (63..=65), floor (66).
            for x in (col - 3)..=(col + 3) {
                for y in 48..=53 {
                    sim.world_mut().edit_tile(x, y, TileId::Air);
                    sim.world_mut().set_elevator_shaft_at(x, y, false);
                    sim.world_mut().set_wire_at(x, y, false);
                }
                for y in 54..=62 {
                    sim.world_mut().edit_tile(x, y, TileId::Stone);
                    sim.world_mut().set_elevator_shaft_at(x, y, false);
                    sim.world_mut().set_wire_at(x, y, false);
                }
                for y in 63..=65 {
                    sim.world_mut().edit_tile(x, y, TileId::Air);
                    sim.world_mut().set_elevator_shaft_at(x, y, false);
                    sim.world_mut().set_wire_at(x, y, false);
                }
                sim.world_mut().edit_tile(x, 66, TileId::Stone);
            }

            // Powered ElevatorMotor at (col, 50) + SolarPanel at (col + 1, 50) + shaft 51..=65 (concealed in 54..=62).
            sim.world_mut().edit_tile(col, 50, TileId::ElevatorMotor);
            sim.world_mut().set_elevator_shaft_at(col, 50, true);
            sim.world_mut().edit_tile(col + 1, 50, TileId::SolarPanel);
            sim.world_mut().set_wire_at(col, 50, true);
            sim.world_mut().set_wire_at(col + 1, 50, true);
            for y in 51..=65 {
                if !sim.world().tile_at(col, y).is_solid() {
                    sim.world_mut().edit_tile(col, y, TileId::ElevatorShaft);
                }
                sim.world_mut().set_elevator_shaft_at(col, y, true);
            }
            sim.set_time_of_day(0.5);
            sim.active_blockhead_mut().x = col as f32 + 0.5;
            sim.active_blockhead_mut().y = 66.0;
            sim.active_blockhead_mut().clear_queue();
            sim.step(0.05, ManualInput::default());

            // Ride upward into the concealed Stone slab.
            sim.tap_tile(col, 52, TapMode::Action);
            let mut embedded = false;
            for _ in 0..40 {
                sim.step(0.05, ManualInput::default());
                let bh = sim.active_blockhead();
                if bh.activity == ActivityState::RidingElevator
                    && aabb_hits_solid(sim.world(), bh.x, bh.y)
                    && bh.y <= 60.0
                {
                    embedded = true;
                    break;
                }
            }
            assert!(
                embedded,
                "precondition: blockhead must be RidingElevator inside concealed Stone slab"
            );
            sim
        };

        // 1. sleep_active() -> ejects cleanly, waking and walking never traps inside Stone.
        {
            let mut sim = make_embedded_sim();
            sim.sleep_active();
            assert!(
                !aabb_hits_solid(
                    sim.world(),
                    sim.active_blockhead().x,
                    sim.active_blockhead().y
                ),
                "sleep_active inside concealed elevator must eject out of solid Stone"
            );
            for _ in 0..15 {
                sim.step(
                    0.05,
                    ManualInput {
                        dx: 1.0,
                        ..ManualInput::default()
                    },
                );
                assert!(!aabb_hits_solid(
                    sim.world(),
                    sim.active_blockhead().x,
                    sim.active_blockhead().y
                ));
            }
        }

        // 2. meditate_active() -> ejects cleanly.
        {
            let mut sim = make_embedded_sim();
            sim.meditate_active();
            assert_eq!(sim.active_blockhead().activity, ActivityState::Meditating);
            assert!(
                !aabb_hits_solid(
                    sim.world(),
                    sim.active_blockhead().x,
                    sim.active_blockhead().y
                ),
                "meditate_active inside concealed elevator must eject out of solid Stone"
            );
            for _ in 0..10 {
                sim.step(0.05, ManualInput::default());
                assert!(!aabb_hits_solid(
                    sim.world(),
                    sim.active_blockhead().x,
                    sim.active_blockhead().y
                ));
            }
        }

        // 3. try_toggle_jetpack_flight() -> ejects cleanly and flies freely.
        {
            let mut sim = make_embedded_sim();
            sim.active_blockhead_mut().equipment.torso = Some(ItemStack::new(ItemId::Jetpack, 1));
            sim.active_blockhead_mut().jetpack_fuel = 5.0;
            assert!(
                sim.try_toggle_jetpack_flight()
                    .expect("toggle jetpack from concealed elevator")
            );
            assert_eq!(sim.active_blockhead().activity, ActivityState::Flying);
            assert!(
                !aabb_hits_solid(
                    sim.world(),
                    sim.active_blockhead().x,
                    sim.active_blockhead().y
                ),
                "jetpack flight toggle inside concealed elevator must eject out of solid Stone"
            );
            let start_x = sim.active_blockhead().x;
            for _ in 0..10 {
                sim.step(
                    0.05,
                    ManualInput {
                        dx: 1.0,
                        fly_up: true,
                        ..ManualInput::default()
                    },
                );
                assert!(!aabb_hits_solid(
                    sim.world(),
                    sim.active_blockhead().x,
                    sim.active_blockhead().y
                ));
            }
            assert!(
                (sim.active_blockhead().x - start_x).abs() > 0.2,
                "ejected jetpack flyer must be free to move"
            );
        }

        // 4. Exhaustion (energy == 0, happiness == 0) -> exits RidingElevator and ejects cleanly.
        {
            let mut sim = make_embedded_sim();
            sim.active_blockhead_mut().stats.energy = 0.0;
            sim.active_blockhead_mut().stats.happiness = 0.0;
            for _ in 0..10 {
                sim.step(0.05, ManualInput::default());
            }
            assert_ne!(
                sim.active_blockhead().activity,
                ActivityState::RidingElevator,
                "exhausted Blockhead must exit RidingElevator"
            );
            assert!(
                !aabb_hits_solid(
                    sim.world(),
                    sim.active_blockhead().x,
                    sim.active_blockhead().y
                ),
                "exhausted Blockhead must be ejected out of concealed Stone slab"
            );
        }

        // 5. Entering Dying while RidingElevator inside concealed Stone slab -> ejects cleanly.
        {
            let mut sim = make_embedded_sim();
            sim.active_blockhead_mut().stats.health = 0.05;
            sim.active_blockhead_mut().stats.hunger = 0.0;
            for _ in 0..20 {
                sim.step(0.05, ManualInput::default());
                if sim.active_blockhead().activity == ActivityState::Dying {
                    break;
                }
            }
            assert_eq!(sim.active_blockhead().activity, ActivityState::Dying);
            assert!(
                !aabb_hits_solid(
                    sim.world(),
                    sim.active_blockhead().x,
                    sim.active_blockhead().y
                ),
                "dying Blockhead must be ejected out of concealed Stone slab"
            );
        }
    }

    #[test]
    fn i3_3_ramp_stopped_rail_vehicle_reboard_dispatch_and_upper_rail_dismount() {
        let mut rules = CustomRules::standard();
        rules.world_size = crate::rules::WorldSize::Quarter;
        let mut sim = Simulation::new(107, rules);

        // Clear workspace and build ramp: flat rail (10..=15, 61), Stone step (16..=24, 61), upper rail (16..=24, 60).
        for x in 10..=24 {
            for y in 57..=62 {
                sim.world_mut().edit_tile(x, y, TileId::Air);
            }
            sim.world_mut().edit_tile(x, 62, TileId::Stone);
        }
        for x in 10..=15 {
            sim.world_mut().edit_tile(x, 61, TileId::Rail);
        }
        for x in 16..=24 {
            sim.world_mut().edit_tile(x, 61, TileId::Stone);
            sim.world_mut().edit_tile(x, 60, TileId::Rail);
        }
        sim.world_mut().edit_tile(22, 60, TileId::TrainStation);
        for x in 10..=24 {
            sync_rail_orientations_around(sim.world_mut(), x, 61);
            sync_rail_orientations_around(sim.world_mut(), x, 60);
        }
        assert_eq!(sim.world().tile_at(15, 61), TileId::RailRampEast);

        // Deploy & board Handcar at (15.5, 62.0), drive east at 60 FPS until stopped mid-ramp in col 16.
        sim.active_blockhead_mut().x = 15.5;
        sim.active_blockhead_mut().y = 62.0;
        sim.active_blockhead_mut().inventory.add_item(ItemId::Handcar, 1);
        let hc_slot = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::Handcar)
            .expect("handcar slot");
        sim.select_slot(hc_slot);
        let boarded = sim.try_board_or_exit_vehicle().expect("board handcar");
        let VehicleAction::Boarded {
            vehicle_id: hc_id,
            kind: VehicleKind::Handcar,
        } = boarded
        else {
            panic!("expected boarded handcar, got {boarded:?}");
        };

        let mut reached_mid_ramp = false;
        for _ in 0..30 {
            sim.step(
                0.016,
                ManualInput {
                    dx: 1.0,
                    ..ManualInput::default()
                },
            );
            let v = sim
                .transport()
                .vehicles
                .iter()
                .find(|v| v.id == hc_id)
                .expect("handcar");
            if v.x >= 16.02 && v.y > 61.1 {
                reached_mid_ramp = true;
                break;
            }
        }
        assert!(reached_mid_ramp, "handcar should reach mid-ramp in column 16");
        let v_mid = sim
            .transport()
            .vehicles
            .iter()
            .find(|v| v.id == hc_id)
            .expect("handcar");
        assert_eq!(
            vehicle_rail_tile(sim.world(), v_mid),
            Some(TilePos::new(16, 60)),
            "canonical helper must identify upper ramp rail (16, 60)"
        );

        // (a) Exit & immediately re-board mid-ramp Handcar -> succeeds cleanly!
        let exited = sim.try_board_or_exit_vehicle().expect("exit ramp handcar");
        assert!(matches!(exited, VehicleAction::Exited { .. }));
        let reboarded = sim
            .try_board_or_exit_vehicle()
            .expect("re-board ramp-stopped handcar");
        assert!(matches!(
            reboarded,
            VehicleAction::Boarded {
                kind: VehicleKind::Handcar,
                ..
            }
        ));

        // (b) Dispatch from ramp-stopped position to station (22, 60) succeeds cleanly!
        sim.dispatch_train_to_station(TilePos::new(22, 60))
            .expect("dispatch train from mid-ramp");
        sim.transport
            .vehicle_mut(hc_id)
            .expect("handcar")
            .rail_path
            .clear();

        // (c) Warp BH1 with Crowbar to mine upper ramp rail (16, 60) beneath occupied Handcar -> dismounts BH0!
        sim.add_time_crystals(50);
        sim.active_blockhead_mut().inventory.add_item(ItemId::Apple, 10);
        let bh1_idx = sim
            .warp_blockhead("Miner".to_owned(), 77)
            .expect("warp second blockhead");
        {
            let bh1 = &mut sim.blockheads_mut()[bh1_idx];
            bh1.x = 17.5;
            bh1.y = 61.0;
            bh1.inventory.add_item(ItemId::Crowbar, 1);
            bh1.clear_queue();
            bh1.action_queue.push_back(QueuedAction::Mine {
                pos: TilePos::new(16, 60),
            });
        }
        for _ in 0..80 {
            sim.step(0.05, ManualInput::default());
            if sim.world().tile_at(16, 60) == TileId::Air {
                break;
            }
        }
        assert_eq!(sim.world().tile_at(16, 60), TileId::Air);
        let v_after = sim
            .transport()
            .vehicles
            .iter()
            .find(|v| v.id == hc_id)
            .expect("handcar");
        assert!(
            v_after.occupants.is_empty(),
            "mining upper ramp rail must dismount all occupants"
        );
        assert_eq!(
            sim.blockheads()[0].activity,
            ActivityState::Idle,
            "dismounted rider must return to Idle"
        );
        assert_eq!(vehicle_rail_tile(sim.world(), v_after), None);
        assert!(sim.select_blockhead(0));
        assert_eq!(
            sim.try_board_or_exit_vehicle(),
            Err(TransportError::RailRequiredForTrain)
        );
    }

    #[test]
    fn i3_4_water_drain_reveals_underlying_wire_and_elevator_overlay() {
        let mut rules = CustomRules::standard();
        rules.world_size = crate::rules::WorldSize::Quarter;
        let mut sim = Simulation::new(108, rules);

        // Setup: SolarPanel (14, 60) with unobstructed sky above, Water (15, 60) over Stone (15, 61) with dry chamber below, ElectricFurnace (16, 60).
        for x in 13..=17 {
            for y in 0..=65 {
                sim.world_mut().edit_tile(x, y, TileId::Air);
                sim.world_mut().set_wire_at(x, y, false);
                sim.world_mut().set_elevator_shaft_at(x, y, false);
                if let Some(idx) = sim.world().tile_index(x, y) {
                    sim.world_mut().fluid_level[idx] = 0;
                    sim.world_mut().frozen_fluid[idx] = 0;
                }
            }
            sim.world_mut().edit_tile(x, 66, TileId::Stone);
        }
        sim.world_mut().edit_tile(14, 61, TileId::Stone);
        sim.world_mut().edit_tile(15, 61, TileId::Stone);
        sim.world_mut().edit_tile(16, 61, TileId::Stone);
        sim.world_mut().edit_tile(14, 60, TileId::SolarPanel);
        sim.world_mut().edit_tile(16, 60, TileId::ElectricFurnace);
        sim.world_mut().edit_tile(15, 60, TileId::Water);
        if let Some(idx) = sim.world().tile_index(15, 60) {
            sim.world_mut().fluid_level[idx] = crate::world::fluid::MAX_FLUID;
        }
        // Second water tile at (17, 60) with ElevatorShaft overlay to verify shaft reveal too.
        sim.world_mut().edit_tile(17, 61, TileId::Stone);
        sim.world_mut().edit_tile(17, 60, TileId::Water);
        if let Some(idx) = sim.world().tile_index(17, 60) {
            sim.world_mut().fluid_level[idx] = crate::world::fluid::MAX_FLUID;
        }
        sim.world_mut().set_elevator_shaft_at(17, 60, true);
        sim.world_mut().active_fluid_cells.clear();
        sim.world_mut().recompute_lighting_full();
        sim.set_time_of_day(0.5);

        // Place CopperWire onto Water at (15, 60) via TapMode::Place.
        sim.active_blockhead_mut().x = 14.5;
        sim.active_blockhead_mut().y = 60.0;
        sim.active_blockhead_mut().inventory.add_item(ItemId::CopperWire, 1);
        let wire_slot = sim
            .active_blockhead()
            .inventory
            .find_item_slot(ItemId::CopperWire)
            .expect("wire slot");
        sim.select_slot(wire_slot);
        sim.tap_tile(15, 60, TapMode::Place);
        for _ in 0..10 {
            sim.step(0.05, ManualInput::default());
        }
        assert_eq!(sim.world().tile_at(15, 60), TileId::Water);
        assert!(sim.world().has_wire_at(15, 60));

        // Drain both water tiles by removing floors (15, 61) and (17, 61) while checking strict volume conservation.
        let vol_before = sim.world().total_fluid_volume();
        sim.world_mut().edit_tile(15, 61, TileId::Air);
        sim.world_mut().edit_tile(17, 61, TileId::Air);
        for _ in 0..80 {
            sim.step(0.05, ManualInput::default());
        }
        assert_eq!(
            sim.world().total_fluid_volume(),
            vol_before,
            "draining water over overlays must strictly conserve fluid volume"
        );
        assert_eq!(sim.world().fluid_level_at(15, 60), 0);
        assert_eq!(
            sim.world().tile_at(15, 60),
            TileId::CopperWire,
            "drained water over CopperWire must reveal visible CopperWire"
        );
        assert!(sim.world().is_mineable_at(TilePos::new(15, 60)));
        assert!(sim.world().wire_powered_at(15, 60));
        assert!(sim.world().wire_powered_at(16, 60));

        assert_eq!(sim.world().fluid_level_at(17, 60), 0);
        assert_eq!(
            sim.world().tile_at(17, 60),
            TileId::ElevatorShaft,
            "drained water over ElevatorShaft overlay must reveal visible ElevatorShaft"
        );

        // Mining revealed CopperWire cleanly leaves Air with wire_flags == 0.
        sim.active_blockhead_mut().clear_queue();
        sim.active_blockhead_mut()
            .action_queue
            .push_back(QueuedAction::Mine {
                pos: TilePos::new(15, 60),
            });
        for _ in 0..80 {
            sim.step(0.05, ManualInput::default());
            if sim.world().tile_at(15, 60) == TileId::Air {
                break;
            }
        }
        assert_eq!(sim.world().tile_at(15, 60), TileId::Air);
        assert!(!sim.world().has_wire_at(15, 60));
        let idx = sim.world().tile_index(15, 60).expect("wire idx");
        assert_eq!(sim.world().wire_flags[idx], 0);
    }

    #[test]
    fn i3_5_trade_buy_rejects_absurd_quantity_in_o1_and_preserves_freed_coin_slot_atomicity() {
        let mut sim = Simulation::new(109, CustomRules::standard());
        let sp = sim.world().spawn_portal_pos();
        let tp = TilePos::new(sp.x + 2, sp.y);
        sim.world_mut().edit_tile(tp.x, tp.y, TileId::TradePortal);
        sim.world_mut()
            .set_station_level(tp, StationKind::TradePortal, 6);
        sim.active_blockhead_mut().x = tp.x as f32 + 0.5;
        sim.active_blockhead_mut().y = (tp.y + 1) as f32;
        sim.select_active_station(tp).expect("open trade portal");

        // 1. Adversarial u32::MAX quantity fails instantaneously in O(1) with InventoryFull (no quote loop!).
        assert_eq!(
            sim.trade_buy(ItemId::Dirt, u32::MAX),
            Err(TradeError::InventoryFull)
        );
        assert_eq!(
            sim.trade_buy(ItemId::Coal, u32::MAX),
            Err(TradeError::InventoryFull)
        );

        // 2. Freed-coin-slot atomicity still succeeds: full 8-slot inventory with 7 StonePickaxes + exact CopperCoins.
        sim.active_blockhead_mut().inventory.take_all_stacks();
        for _ in 0..7 {
            assert_eq!(
                sim.active_blockhead_mut()
                    .inventory
                    .add_item(ItemId::StonePickaxe, 1),
                0
            );
        }
        let dirt_cost = sim
            .trade_economy()
            .portal_market(tp)
            .and_then(|m| m.quote_buy_copper(ItemId::Dirt, 1, false))
            .unwrap_or_else(|| {
                crate::crafting::TradePortalMarket::default()
                    .quote_buy_copper(ItemId::Dirt, 1, false)
                    .expect("dirt quote")
            }) as u32;
        assert_eq!(
            sim.active_blockhead_mut()
                .inventory
                .add_item(ItemId::CopperCoin, dirt_cost),
            0
        );
        assert!(
            sim.active_blockhead()
                .inventory
                .slots()
                .iter()
                .all(Option::is_some),
            "inventory must be completely full before purchase"
        );
        let paid = sim
            .trade_buy(ItemId::Dirt, 1)
            .expect("spending all copper coins frees the slot for purchased Dirt");
        assert_eq!(paid, dirt_cost);
        assert_eq!(sim.active_blockhead().inventory.count(ItemId::Dirt), 1);
    }

    #[test]
    fn starter_resources_enable_immediate_second_warp_and_roundtrip_deterministically() {
        let mut sim = Simulation::new(42, CustomRules::standard());
        assert_eq!(sim.blockheads().len(), 1);
        assert_eq!(sim.time_crystals(), STARTER_TIME_CRYSTALS);
        assert_eq!(sim.blockheads()[0].inventory.count(ItemId::Apple), 5);

        let fresh_json = sim.to_save_json();
        let restored_fresh = Simulation::from_save_json(&fresh_json).expect("restore fresh save");
        assert_eq!(restored_fresh.time_crystals(), STARTER_TIME_CRYSTALS);
        assert_eq!(restored_fresh.blockheads()[0].inventory.count(ItemId::Apple), 5);

        let idx = sim
            .warp_blockhead("Scout".to_owned(), 7)
            .expect("second blockhead warp must succeed using starter resources");
        assert_eq!(idx, 1);
        assert_eq!(sim.blockheads().len(), 2);
        assert_eq!(sim.time_crystals(), 0);
        assert_eq!(sim.blockheads()[0].inventory.count(ItemId::Apple), 0);
        assert_eq!(sim.blockheads()[1].inventory.count(ItemId::Apple), 1);

        assert_eq!(
            sim.warp_blockhead("Builder".to_owned(), 8),
            Err(WarpError::InsufficientTimeCrystals {
                required: 100,
                have: 0,
            })
        );

        let post_warp_json = sim.to_save_json();
        let restored_post_warp =
            Simulation::from_save_json(&post_warp_json).expect("restore post-warp save");
        assert_eq!(restored_post_warp.time_crystals(), 0);
        assert_eq!(restored_post_warp.blockheads().len(), 2);
        assert_eq!(restored_post_warp.blockheads()[0].inventory.count(ItemId::Apple), 0);
        assert_eq!(restored_post_warp.blockheads()[1].inventory.count(ItemId::Apple), 1);

        let mut replay = Simulation::new(42, CustomRules::standard());
        assert_eq!(replay.to_save_json(), fresh_json);
        assert_eq!(replay.warp_blockhead("Scout".to_owned(), 7), Ok(1));
        assert_eq!(replay.to_save_json(), post_warp_json);
    }
}
