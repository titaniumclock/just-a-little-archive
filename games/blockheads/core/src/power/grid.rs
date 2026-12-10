use std::collections::{BTreeMap, VecDeque};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::ids::{ItemId, TileId, TilePos};
use crate::types::{ItemStack, MAX_STACK_SIZE, PowerHudSummary};
use crate::world::{
    OVERLAY_ELEVATOR_POWERED, WIRE_POWERED, World, lighting,
};

pub const SOLAR_MAX_POWER_PER_SEC: f32 = 10.0;
pub const STEAM_GEN_POWER_PER_SEC: f32 = 14.0;
pub const FLYWHEEL_CAPACITY: f32 = 100.0;
pub const BENCH_ACTIVE_DRAW_PER_SEC: f32 =
    crate::crafting::stations::station_spec(crate::ids::StationKind::ElectricFurnace)
        .active_power_watts;
pub const SLUICE_ACTIVE_DRAW_PER_SEC: f32 =
    crate::crafting::stations::station_spec(crate::ids::StationKind::ElectricSluice)
        .active_power_watts;
pub const REFINERY_ACTIVE_DRAW_PER_SEC: f32 =
    crate::crafting::stations::station_spec(crate::ids::StationKind::OilRefinery)
        .active_power_watts;
pub const ELEVATOR_ACTIVE_DRAW_PER_SEC: f32 = 5.0;
pub const MAX_STEAM_GEN_FUEL_PER_KIND: u32 = 999;

pub const fn steam_fuel_energy(item: ItemId) -> Option<f32> {
    match item {
        ItemId::Charcoal => Some(25.0),
        ItemId::Coal => Some(45.0),
        ItemId::Oil => Some(60.0),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FlywheelState {
    pub charge: f32,
    pub capacity: f32,
}

impl Default for FlywheelState {
    fn default() -> Self {
        Self {
            charge: 0.0,
            capacity: FLYWHEEL_CAPACITY,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SteamGeneratorState {
    pub coal: u32,
    pub charcoal: u32,
    pub oil: u32,
    /// Unburned energy remaining from the currently lit fuel item.
    /// Decrements only when connected active demand exceeds solar output or a connected flywheel
    /// is below capacity.
    pub burn_remaining: f32,
    pub is_running: bool,
}

impl SteamGeneratorState {
    pub fn has_fuel_or_buffer(&self) -> bool {
        self.burn_remaining > 1e-4 || self.coal > 0 || self.charcoal > 0 || self.oil > 0
    }

    pub fn total_fuel_items(&self) -> u32 {
        self.coal
            .saturating_add(self.charcoal)
            .saturating_add(self.oil)
    }

    pub fn load_fuel(&mut self, item: ItemId, qty: u32) -> Result<u32, PowerError> {
        if qty == 0 {
            return Err(PowerError::InsufficientFuel);
        }
        let slot = match item {
            ItemId::Coal => &mut self.coal,
            ItemId::Charcoal => &mut self.charcoal,
            ItemId::Oil => &mut self.oil,
            other => return Err(PowerError::InvalidFuel(other)),
        };
        let room = MAX_STEAM_GEN_FUEL_PER_KIND.saturating_sub(*slot);
        if room == 0 {
            return Err(PowerError::GeneratorFull);
        }
        let added = qty.min(room);
        *slot += added;
        Ok(added)
    }

    pub fn draw_energy(&mut self, max_needed: f32) -> f32 {
        if max_needed <= 1e-6 {
            self.is_running = false;
            return 0.0;
        }
        let mut delivered = 0.0_f32;
        if self.burn_remaining > 0.0 {
            let take = self.burn_remaining.min(max_needed);
            self.burn_remaining -= take;
            delivered += take;
        }
        while delivered + 1e-6 < max_needed {
            let next_energy = if self.charcoal > 0 {
                self.charcoal -= 1;
                steam_fuel_energy(ItemId::Charcoal).unwrap_or(25.0)
            } else if self.coal > 0 {
                self.coal -= 1;
                steam_fuel_energy(ItemId::Coal).unwrap_or(45.0)
            } else if self.oil > 0 {
                self.oil -= 1;
                steam_fuel_energy(ItemId::Oil).unwrap_or(60.0)
            } else {
                break;
            };
            self.burn_remaining += next_energy;
            let take = self.burn_remaining.min(max_needed - delivered);
            self.burn_remaining -= take;
            delivered += take;
        }
        if self.burn_remaining < 1e-6 {
            self.burn_remaining = 0.0;
        }
        self.is_running = delivered > 1e-6;
        delivered
    }

    pub fn drain_all_fuel(&mut self) -> Vec<ItemStack> {
        let mut out = Vec::new();
        let pairs = [
            (ItemId::Coal, std::mem::take(&mut self.coal)),
            (ItemId::Charcoal, std::mem::take(&mut self.charcoal)),
            (ItemId::Oil, std::mem::take(&mut self.oil)),
        ];
        for (item, mut qty) in pairs {
            while qty > 0 {
                let take = qty.min(MAX_STACK_SIZE as u32) as u16;
                out.push(ItemStack::new(item, take));
                qty -= take as u32;
            }
        }
        self.burn_remaining = 0.0;
        self.is_running = false;
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PowerError {
    NotAGenerator,
    InvalidFuel(ItemId),
    OutOfReach,
    InsufficientFuel,
    GeneratorFull,
    BlockheadUnavailable,
}

impl fmt::Display for PowerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAGenerator => write!(f, "target tile is not a steam generator"),
            Self::InvalidFuel(item) => write!(f, "{item:?} cannot fuel a steam generator"),
            Self::OutOfReach => write!(f, "generator is out of reach"),
            Self::InsufficientFuel => write!(f, "not enough fuel in inventory"),
            Self::GeneratorFull => write!(f, "steam generator fuel hopper is full"),
            Self::BlockheadUnavailable => write!(f, "blockhead cannot refuel generator right now"),
        }
    }
}

impl std::error::Error for PowerError {}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CircuitSummary {
    pub component_id: u16,
    pub solar_rate: f32,
    pub steam_rate: f32,
    pub active_demand_rate: f32,
    pub flywheel_charge: f32,
    pub flywheel_capacity: f32,
    pub has_steam_fuel: bool,
    pub is_powered: bool,
}

pub struct ActivePowerLoads<'a> {
    pub active_stations: &'a [TilePos],
    pub active_elevator_riders: &'a [TilePos],
}

#[derive(Debug, Clone, Default)]
struct CircuitComponent {
    cells: Vec<TilePos>,
    solar_panels: Vec<TilePos>,
    steam_generators: Vec<TilePos>,
    flywheels: Vec<TilePos>,
    stations: Vec<TilePos>,
    elevator_motors: Vec<TilePos>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PowerGrid {
    pub flywheels: BTreeMap<TilePos, FlywheelState>,
    pub steam_generators: BTreeMap<TilePos, SteamGeneratorState>,
    #[serde(skip)]
    components: Vec<CircuitComponent>,
    #[serde(skip)]
    cell_to_component: BTreeMap<TilePos, u16>,
    #[serde(skip)]
    summaries: Vec<CircuitSummary>,
    #[serde(skip)]
    elevator_motor_to_shaft: BTreeMap<TilePos, Vec<TilePos>>,
}

impl PowerGrid {
    pub fn from_persisted(
        flywheels: BTreeMap<TilePos, FlywheelState>,
        steam_generators: BTreeMap<TilePos, SteamGeneratorState>,
    ) -> Self {
        Self {
            flywheels,
            steam_generators,
            components: Vec::new(),
            cell_to_component: BTreeMap::new(),
            summaries: Vec::new(),
            elevator_motor_to_shaft: BTreeMap::new(),
        }
    }

    pub fn rebuild_if_dirty(&mut self, world: &mut World) {
        if !world.power_dirty {
            return;
        }
        self.rebuild_topology(world);
        world.power_dirty = false;
    }

    fn rebuild_topology(&mut self, world: &World) {
        self.components.clear();
        self.cell_to_component.clear();
        self.elevator_motor_to_shaft.clear();

        let w = world.width();
        let h = world.height();
        let mut visited = vec![false; w * h];
        let mut queue = VecDeque::new();
        let mut valid_flywheels = Vec::new();
        let mut valid_steam_gens = Vec::new();

        for y in 0..h {
            for x in 0..w {
                let idx = y * w + x;
                if visited[idx] {
                    continue;
                }
                let tx = x as i32;
                let ty = y as i32;
                if !is_conductive_cell(world, tx, ty) {
                    continue;
                }

                let comp_id = self.components.len() as u16;
                let mut comp = CircuitComponent::default();
                visited[idx] = true;
                queue.push_back(TilePos::new(tx, ty));

                while let Some(pos) = queue.pop_front() {
                    comp.cells.push(pos);
                    self.cell_to_component.insert(pos, comp_id);
                    let tile = world.tile_at(pos.x, pos.y);
                    match tile {
                        TileId::SolarPanel => comp.solar_panels.push(pos),
                        TileId::SteamGenerator => {
                            comp.steam_generators.push(pos);
                            valid_steam_gens.push(pos);
                        }
                        TileId::Flywheel => {
                            comp.flywheels.push(pos);
                            valid_flywheels.push(pos);
                        }
                        TileId::ElevatorMotor => {
                            comp.elevator_motors.push(pos);
                            let shaft_cells = trace_elevator_shaft(world, pos);
                            self.elevator_motor_to_shaft.insert(pos, shaft_cells);
                        }
                        _ if tile.is_power_consumer() => comp.stations.push(pos),
                        _ => {}
                    }

                    for (dx, dy) in [(-1_i32, 0_i32), (1, 0), (0, -1), (0, 1)] {
                        let ny = pos.y + dy;
                        if ny < 0 || ny >= h as i32 {
                            continue;
                        }
                        let nx = world.wrap_x(pos.x + dx) as i32;
                        let nidx = ny as usize * w + nx as usize;
                        if !visited[nidx] && is_conductive_cell(world, nx, ny) {
                            visited[nidx] = true;
                            queue.push_back(TilePos::new(nx, ny));
                        }
                    }
                }

                self.components.push(comp);
            }
        }

        for &pos in &valid_flywheels {
            self.flywheels.entry(pos).or_default();
        }
        self.flywheels
            .retain(|pos, _| world.tile_at(pos.x, pos.y) == TileId::Flywheel);

        for &pos in &valid_steam_gens {
            self.steam_generators.entry(pos).or_default();
        }
        self.steam_generators
            .retain(|pos, _| world.tile_at(pos.x, pos.y) == TileId::SteamGenerator);
    }

    pub fn step(
        &mut self,
        world: &mut World,
        day_brightness: f32,
        scaled_dt: f32,
        loads: &ActivePowerLoads<'_>,
    ) {
        self.rebuild_if_dirty(world);

        for flag in &mut world.wire_flags {
            *flag &= !(WIRE_POWERED | OVERLAY_ELEVATOR_POWERED);
        }
        self.summaries.clear();

        let day_curve = if day_brightness < 0.20 {
            0.0
        } else {
            ((day_brightness - 0.20) / 0.80).clamp(0.0, 1.0)
        };

        let dt = scaled_dt.max(0.0);

        for (comp_idx, comp) in self.components.iter().enumerate() {
            let mut total_solar_rate = 0.0_f32;
            for &pos in &comp.solar_panels {
                let sky = world.sky_light_at(pos.x, pos.y) as f32 / lighting::MAX_LIGHT as f32;
                total_solar_rate += SOLAR_MAX_POWER_PER_SEC * sky * day_curve;
            }
            let solar_energy = total_solar_rate * dt;

            let mut active_demand_rate = 0.0_f32;
            for &pos in &comp.stations {
                if loads.active_stations.contains(&pos) {
                    active_demand_rate += station_draw_rate(world.tile_at(pos.x, pos.y));
                }
            }
            for &motor_pos in &comp.elevator_motors {
                if let Some(shaft_cells) = self.elevator_motor_to_shaft.get(&motor_pos)
                    && loads
                        .active_elevator_riders
                        .iter()
                        .any(|rider| shaft_cells.contains(rider))
                {
                    active_demand_rate += ELEVATOR_ACTIVE_DRAW_PER_SEC;
                }
            }
            let demand_energy = active_demand_rate * dt;

            // Step A: Solar first -> active load, surplus into flywheels.
            let solar_to_load = solar_energy.min(demand_energy);
            let mut rem_demand = (demand_energy - solar_to_load).max(0.0);
            let solar_surplus = (solar_energy - solar_to_load).max(0.0);
            if solar_surplus > 1e-6 {
                deposit_into_flywheels(&mut self.flywheels, &comp.flywheels, solar_surplus);
            }

            let fw_deficit: f32 = comp
                .flywheels
                .iter()
                .filter_map(|p| self.flywheels.get(p))
                .map(|fw| (fw.capacity - fw.charge).max(0.0))
                .sum();

            // Step B: Steam Generators run STRICTLY on demand (active deficit or flywheel below capacity).
            // When flywheel is full and no connected load is active, steam_needed == 0.0 => ZERO fuel burned.
            let mut steam_needed = rem_demand + fw_deficit;
            let mut steam_energy_delivered = 0.0_f32;
            if steam_needed <= 1e-6 {
                for &gen_pos in &comp.steam_generators {
                    if let Some(gen_state) = self.steam_generators.get_mut(&gen_pos) {
                        gen_state.is_running = false;
                    }
                }
            } else {
                let per_gen_cap = STEAM_GEN_POWER_PER_SEC * dt;
                for &gen_pos in &comp.steam_generators {
                    let Some(gen_state) = self.steam_generators.get_mut(&gen_pos) else {
                        continue;
                    };
                    if steam_needed <= 1e-6 {
                        gen_state.is_running = false;
                        continue;
                    }
                    let take = steam_needed.min(per_gen_cap);
                    let got = gen_state.draw_energy(take);
                    steam_energy_delivered += got;
                    steam_needed = (steam_needed - got).max(0.0);
                }
                let steam_to_load = steam_energy_delivered.min(rem_demand);
                rem_demand = (rem_demand - steam_to_load).max(0.0);
                let steam_to_fw = (steam_energy_delivered - steam_to_load).max(0.0);
                if steam_to_fw > 1e-6 {
                    deposit_into_flywheels(&mut self.flywheels, &comp.flywheels, steam_to_fw);
                }
            }

            // Step C: Flywheel discharge covers remaining night/peak demand.
            if rem_demand > 1e-6 {
                let drawn = withdraw_from_flywheels(&mut self.flywheels, &comp.flywheels, rem_demand);
                rem_demand = (rem_demand - drawn).max(0.0);
            }

            let any_steam_ready = comp
                .steam_generators
                .iter()
                .filter_map(|p| self.steam_generators.get(p))
                .any(SteamGeneratorState::has_fuel_or_buffer);
            let fw_charge_after: f32 = comp
                .flywheels
                .iter()
                .filter_map(|p| self.flywheels.get(p))
                .map(|fw| fw.charge)
                .sum();
            let fw_cap_total: f32 = comp
                .flywheels
                .iter()
                .filter_map(|p| self.flywheels.get(p))
                .map(|fw| fw.capacity)
                .sum();

            let circuit_powered = if demand_energy > 1e-6 {
                rem_demand <= 1e-4
            } else {
                total_solar_rate > 1e-4 || fw_charge_after > 1e-4 || any_steam_ready
            };

            if circuit_powered {
                for &pos in &comp.cells {
                    if let Some(idx) = world.tile_index(pos.x, pos.y) {
                        world.wire_flags[idx] |= WIRE_POWERED;
                    }
                }
                for &motor_pos in &comp.elevator_motors {
                    if let Some(shaft_cells) = self.elevator_motor_to_shaft.get(&motor_pos) {
                        for &spos in shaft_cells {
                            if let Some(idx) = world.tile_index(spos.x, spos.y) {
                                world.wire_flags[idx] |= OVERLAY_ELEVATOR_POWERED;
                            }
                        }
                    }
                }
            }

            let steam_rate = if dt > 1e-6 {
                steam_energy_delivered / dt
            } else {
                0.0
            };

            self.summaries.push(CircuitSummary {
                component_id: comp_idx as u16,
                solar_rate: total_solar_rate,
                steam_rate,
                active_demand_rate,
                flywheel_charge: fw_charge_after,
                flywheel_capacity: fw_cap_total,
                has_steam_fuel: any_steam_ready,
                is_powered: circuit_powered,
            });
        }
    }

    pub fn is_station_powered(&self, world: &World, pos: TilePos) -> bool {
        world.wire_powered_at(pos.x, pos.y)
    }

    pub fn circuit_summary_at(&self, world: &World, pos: TilePos) -> Option<CircuitSummary> {
        let key = TilePos::new(world.wrap_x(pos.x) as i32, pos.y);
        let &comp_id = self.cell_to_component.get(&key)?;
        self.summaries.get(comp_id as usize).copied()
    }

    pub fn hud_summary(&self, active_station_pos: Option<TilePos>, world: &World) -> PowerHudSummary {
        let mut generation_w = 0.0_f32;
        let mut demand_w = 0.0_f32;
        let mut stored_energy = 0.0_f32;
        let mut stored_capacity = 0.0_f32;
        for summary in &self.summaries {
            generation_w += summary.solar_rate + summary.steam_rate;
            demand_w += summary.active_demand_rate;
            stored_energy += summary.flywheel_charge;
            stored_capacity += summary.flywheel_capacity;
        }
        let active_station_powered =
            active_station_pos.is_some_and(|pos| world.wire_powered_at(pos.x, pos.y));
        PowerHudSummary {
            generation_w,
            demand_w,
            stored_energy,
            stored_capacity,
            active_station_powered,
        }
    }

    pub fn handle_tile_mined(&mut self, world: &World, pos: TilePos) -> Vec<ItemStack> {
        let key = TilePos::new(world.wrap_x(pos.x) as i32, pos.y);
        self.flywheels.remove(&key);
        if let Some(mut gen_state) = self.steam_generators.remove(&key) {
            return gen_state.drain_all_fuel();
        }
        Vec::new()
    }
}

fn is_conductive_cell(world: &World, x: i32, y: i32) -> bool {
    world.has_wire_at(x, y) || world.tile_at(x, y).is_electrical_device()
}

fn trace_elevator_shaft(world: &World, motor_pos: TilePos) -> Vec<TilePos> {
    let h = world.height() as i32;
    let mx = world.wrap_x(motor_pos.x) as i32;
    let mut cells = vec![TilePos::new(mx, motor_pos.y)];

    let mut y = motor_pos.y - 1;
    while y >= 1 && world.has_elevator_shaft_at(mx, y) {
        cells.push(TilePos::new(mx, y));
        y -= 1;
    }

    let mut y = motor_pos.y + 1;
    while y < h - 1 && world.has_elevator_shaft_at(mx, y) {
        cells.push(TilePos::new(mx, y));
        y += 1;
    }

    cells
}

const fn station_draw_rate(tile: TileId) -> f32 {
    match tile.station_kind() {
        Some(kind) => crate::crafting::stations::station_spec(kind).active_power_watts,
        None => 0.0,
    }
}

fn deposit_into_flywheels(
    flywheels: &mut BTreeMap<TilePos, FlywheelState>,
    positions: &[TilePos],
    mut energy: f32,
) {
    if energy <= 1e-6 || positions.is_empty() {
        return;
    }
    let total_room: f32 = positions
        .iter()
        .filter_map(|p| flywheels.get(p))
        .map(|fw| (fw.capacity - fw.charge).max(0.0))
        .sum();
    if total_room <= 1e-6 {
        return;
    }
    let ratio = (energy / total_room).min(1.0);
    for &pos in positions {
        if let Some(fw) = flywheels.get_mut(&pos) {
            let room = (fw.capacity - fw.charge).max(0.0);
            let add = (room * ratio).min(energy);
            fw.charge = (fw.charge + add).min(fw.capacity);
            energy = (energy - add).max(0.0);
        }
    }
}

fn withdraw_from_flywheels(
    flywheels: &mut BTreeMap<TilePos, FlywheelState>,
    positions: &[TilePos],
    mut needed: f32,
) -> f32 {
    if needed <= 1e-6 || positions.is_empty() {
        return 0.0;
    }
    let total_avail: f32 = positions
        .iter()
        .filter_map(|p| flywheels.get(p))
        .map(|fw| fw.charge.max(0.0))
        .sum();
    if total_avail <= 1e-6 {
        return 0.0;
    }
    let ratio = (needed / total_avail).min(1.0);
    let mut drawn = 0.0_f32;
    for &pos in positions {
        if let Some(fw) = flywheels.get_mut(&pos) {
            let take = (fw.charge * ratio).min(needed);
            fw.charge = (fw.charge - take).max(0.0);
            drawn += take;
            needed = (needed - take).max(0.0);
        }
    }
    drawn
}
