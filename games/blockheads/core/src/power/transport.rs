use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::entities::{ActivityState, Blockhead, PathStep};
use crate::ids::{BlockheadId, ItemId, TileId, TilePos, VehicleId};
use crate::types::{ItemStack, MAX_STACK_SIZE, ManualInput, SoundCue, VehicleHudView};
use crate::world::World;

pub const BOAT_SPEED: f32 = 10.5;
pub const HANDCAR_SPEED: f32 = 9.5;
pub const STEAM_LOCOMOTIVE_SPEED: f32 = 16.0;
pub const ELEVATOR_SPEED: f32 = 12.0;
pub const JETPACK_SPEED: f32 = 8.5;

pub const MAX_JETPACK_FUEL: f32 = 10.0;
pub const JETPACK_HOVER_BURN_PER_SEC: f32 = 0.25;
pub const JETPACK_THRUST_BURN_PER_SEC: f32 = 0.45;
pub const JETPACK_WEAR_PER_FUEL: f32 = 4.0;

pub const LOCOMOTIVE_MAX_FUEL: f32 = 100.0;
pub const LOCOMOTIVE_FUEL_PER_SEC: f32 = 1.5;
pub const MAX_PASSENGER_CARS: u8 = 4;
pub const MAX_FREIGHT_CARS: u8 = 4;
pub const FREIGHT_SLOTS_PER_CAR: usize = 8;
pub const MAX_VEHICLES: usize = 128;

pub const fn locomotive_fuel_energy(item: ItemId) -> Option<f32> {
    match item {
        ItemId::Wood | ItemId::PalmWood | ItemId::Plank => Some(8.0),
        ItemId::Charcoal => Some(15.0),
        ItemId::Coal => Some(25.0),
        ItemId::Oil => Some(35.0),
        ItemId::Fuel => Some(50.0),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VehicleKind {
    WoodenBoat,
    Handcar,
    SteamLocomotive,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VehicleSpec {
    WoodenBoat,
    Handcar,
    SteamLocomotive {
        fuel: f32,
        max_fuel: f32,
        passenger_cars: u8,
        freight_cars: u8,
        cargo: Vec<Option<ItemStack>>,
        target_station: Option<TilePos>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Vehicle {
    pub id: VehicleId,
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub facing: f32,
    pub spec: VehicleSpec,
    /// Single source of truth for vehicle occupancy.
    pub occupants: Vec<BlockheadId>,
    #[serde(skip)]
    pub rail_path: Vec<PathStep>,
    #[serde(skip)]
    pub sound_accum: f32,
}

impl Vehicle {
    pub fn new(id: VehicleId, kind: VehicleKind, x: f32, y: f32) -> Self {
        let spec = match kind {
            VehicleKind::WoodenBoat => VehicleSpec::WoodenBoat,
            VehicleKind::Handcar => VehicleSpec::Handcar,
            VehicleKind::SteamLocomotive => VehicleSpec::SteamLocomotive {
                fuel: 0.0,
                max_fuel: LOCOMOTIVE_MAX_FUEL,
                passenger_cars: 0,
                freight_cars: 0,
                cargo: Vec::new(),
                target_station: None,
            },
        };
        Self {
            id,
            x,
            y,
            vx: 0.0,
            facing: 1.0,
            spec,
            occupants: Vec::new(),
            rail_path: Vec::new(),
            sound_accum: 0.0,
        }
    }

    pub const fn kind(&self) -> VehicleKind {
        match self.spec {
            VehicleSpec::WoodenBoat => VehicleKind::WoodenBoat,
            VehicleSpec::Handcar => VehicleKind::Handcar,
            VehicleSpec::SteamLocomotive { .. } => VehicleKind::SteamLocomotive,
        }
    }

    pub const fn seat_capacity(&self) -> usize {
        match self.spec {
            VehicleSpec::WoodenBoat | VehicleSpec::Handcar => 1,
            VehicleSpec::SteamLocomotive { passenger_cars, .. } => 1 + passenger_cars as usize,
        }
    }

    pub const fn is_rail_vehicle(&self) -> bool {
        matches!(self.spec, VehicleSpec::Handcar | VehicleSpec::SteamLocomotive { .. })
    }

    pub fn add_cargo_stack(&mut self, mut stack: ItemStack) -> Option<ItemStack> {
        let VehicleSpec::SteamLocomotive { cargo, .. } = &mut self.spec else {
            return Some(stack);
        };
        if stack.qty == 0 {
            return None;
        }
        let max_stack = stack.item.max_stack().min(MAX_STACK_SIZE);
        if stack.durability.is_none() && max_stack > 1 {
            for existing in cargo.iter_mut().flatten() {
                if existing.item == stack.item
                    && existing.durability.is_none()
                    && existing.qty < max_stack
                {
                    let space = max_stack - existing.qty;
                    let add = stack.qty.min(space);
                    existing.qty += add;
                    stack.qty -= add;
                    if stack.qty == 0 {
                        return None;
                    }
                }
            }
        }
        for slot in cargo.iter_mut() {
            if slot.is_none() {
                let take = stack.qty.min(max_stack);
                *slot = Some(ItemStack {
                    item: stack.item,
                    qty: take,
                    durability: stack.durability,
                });
                stack.qty -= take;
                if stack.qty == 0 {
                    return None;
                }
            }
        }
        Some(stack)
    }

    pub const fn cargo_capacity(&self) -> usize {
        match self.spec {
            VehicleSpec::WoodenBoat | VehicleSpec::Handcar => 0,
            VehicleSpec::SteamLocomotive { freight_cars, .. } => {
                (freight_cars as usize) * FREIGHT_SLOTS_PER_CAR
            }
        }
    }

    pub fn hud_view(&self) -> VehicleHudView {
        let (fuel, max_fuel, passenger_cars, freight_cars, cargo_slots) = match &self.spec {
            VehicleSpec::WoodenBoat | VehicleSpec::Handcar => (0.0, 0.0, 0, 0, Vec::new()),
            VehicleSpec::SteamLocomotive {
                fuel,
                max_fuel,
                passenger_cars,
                freight_cars,
                cargo,
                ..
            } => (
                *fuel,
                *max_fuel,
                *passenger_cars,
                *freight_cars,
                cargo.clone(),
            ),
        };
        VehicleHudView {
            id: self.id,
            kind: self.kind(),
            fuel,
            max_fuel,
            passenger_cars,
            freight_cars,
            rider_count: self.occupants.len(),
            cargo_slots,
            cargo_capacity: self.cargo_capacity() as u16,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrainStationMeta {
    pub name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TransportSystem {
    pub vehicles: Vec<Vehicle>,
    pub next_vehicle_id: u32,
    pub train_stations: BTreeMap<TilePos, TrainStationMeta>,
}

impl TransportSystem {
    pub fn allocate_id(&mut self) -> VehicleId {
        self.next_vehicle_id = self.next_vehicle_id.saturating_add(1).max(1);
        VehicleId(self.next_vehicle_id)
    }

    pub fn vehicle_for_blockhead(&self, bh_id: BlockheadId) -> Option<&Vehicle> {
        self.vehicles
            .iter()
            .find(|v| v.occupants.contains(&bh_id))
    }

    pub fn vehicle_index_for_blockhead(&self, bh_id: BlockheadId) -> Option<usize> {
        self.vehicles
            .iter()
            .position(|v| v.occupants.contains(&bh_id))
    }

    pub fn vehicle_mut(&mut self, id: VehicleId) -> Option<&mut Vehicle> {
        self.vehicles.iter_mut().find(|v| v.id == id)
    }

    pub fn remove_occupant(&mut self, bh_id: BlockheadId) -> Option<VehicleAction> {
        for v in &mut self.vehicles {
            if let Some(pos) = v.occupants.iter().position(|&id| id == bh_id) {
                v.occupants.remove(pos);
                return Some(VehicleAction::Exited {
                    vehicle_id: v.id,
                    kind: v.kind(),
                });
            }
        }
        None
    }

    pub fn dismount_vehicles_on_tile(
        &mut self,
        world: &World,
        pos: TilePos,
        blockheads: &mut [Blockhead],
    ) {
        let wrapped_pos = TilePos::new(world.wrap_x(pos.x) as i32, pos.y);
        for v in &mut self.vehicles {
            if !v.is_rail_vehicle() {
                continue;
            }
            let support = vehicle_rail_tile(world, v);
            let vx = world.wrap_x(v.x.floor() as i32) as i32;
            let raw_ty = (v.y - 0.1).floor() as i32;
            let over_mined_tile = vx == wrapped_pos.x
                && (raw_ty == wrapped_pos.y
                    || (raw_ty - 1 == wrapped_pos.y && (v.y - raw_ty as f32).abs() < 0.75));
            if support == Some(wrapped_pos) || (support.is_none() && over_mined_tile) {
                v.rail_path.clear();
                v.vx = 0.0;
                for bh_id in v.occupants.drain(..) {
                    if let Some(bh) = blockheads.iter_mut().find(|b| b.id == bh_id)
                        && bh.activity == ActivityState::RidingTrain
                    {
                        bh.activity = ActivityState::Idle;
                    }
                }
            }
        }
    }

    pub fn step_vehicles(
        &mut self,
        world: &World,
        blockheads: &mut [Blockhead],
        active_bh_idx: usize,
        active_input: ManualInput,
        dt: f32,
        sounds: &mut Vec<SoundCue>,
    ) {
        let active_id = blockheads.get(active_bh_idx).map(|b| b.id);

        for vehicle in &mut self.vehicles {
            vehicle.occupants.retain(|&bh_id| {
                blockheads.iter().any(|b| {
                    b.id == bh_id
                        && !matches!(
                            b.activity,
                            ActivityState::Dying | ActivityState::Regenerating
                        )
                })
            });
            let driver_is_active =
                active_id.is_some_and(|aid| vehicle.occupants.contains(&aid));
            let manual_dx = if driver_is_active && active_input.dx.abs() > 0.05 {
                active_input.dx.clamp(-1.0, 1.0)
            } else {
                0.0
            };

            match vehicle.kind() {
                VehicleKind::WoodenBoat => {
                    step_boat(world, vehicle, blockheads, manual_dx, dt, sounds);
                }
                VehicleKind::Handcar | VehicleKind::SteamLocomotive => {
                    step_rail_vehicle(world, vehicle, blockheads, manual_dx, dt, sounds);
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VehicleAction {
    Boarded {
        vehicle_id: VehicleId,
        kind: VehicleKind,
    },
    Exited {
        vehicle_id: VehicleId,
        kind: VehicleKind,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    BlockheadUnavailable,
    WaterRequiredForBoat,
    RailRequiredForTrain,
    VehicleFull,
    VehicleNotFound,
    OutOfReach,
    VehicleLimitReached,
    NoValidVehicleOrSurface,
    NotInTrain,
    InvalidTrainStation,
    TrackUnreachable,
    OutOfFuel,
    InvalidFuel(ItemId),
    CarLimitReached,
    NotALocomotive,
    NoJetpackEquipped,
    InVehicle,
    InvalidStationName,
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BlockheadUnavailable => write!(f, "blockhead cannot perform transport action"),
            Self::WaterRequiredForBoat => write!(f, "wooden boat requires open water surface"),
            Self::RailRequiredForTrain => write!(f, "rail vehicle requires steel rails"),
            Self::VehicleFull => write!(f, "vehicle has no free passenger seats"),
            Self::VehicleNotFound => write!(f, "vehicle not found"),
            Self::OutOfReach => write!(f, "vehicle is out of reach"),
            Self::VehicleLimitReached => write!(f, "maximum world vehicle count reached"),
            Self::NoValidVehicleOrSurface => write!(f, "no vehicle or valid surface nearby"),
            Self::NotInTrain => write!(f, "blockhead is not aboard a rail vehicle"),
            Self::InvalidTrainStation => write!(f, "target tile is not a train station"),
            Self::TrackUnreachable => write!(f, "target train station is not connected by rail"),
            Self::OutOfFuel => write!(f, "out of fuel"),
            Self::InvalidFuel(item) => write!(f, "{item:?} is not valid vehicle fuel"),
            Self::CarLimitReached => write!(f, "train car coupling limit reached"),
            Self::NotALocomotive => write!(f, "only steam locomotives can couple cars or refuel"),
            Self::NoJetpackEquipped => write!(f, "jetpack must be equipped in the torso slot"),
            Self::InVehicle => write!(f, "exit vehicle before engaging jetpack"),
            Self::InvalidStationName => write!(f, "train station name must be 1 to 48 characters"),
        }
    }
}

impl std::error::Error for TransportError {}

pub fn find_boat_water_surface_y(world: &World, tx: i32, ty: i32) -> Option<i32> {
    let h = world.height() as i32;
    for dy in [0_i32, 1, -1, 2] {
        let sy = ty + dy;
        if sy < 2 || sy >= h - 1 {
            continue;
        }
        if world.is_water_at(tx, sy)
            && !world.is_water_at(tx, sy - 1)
            && !world.tile_at(tx, sy).is_solid()
            && !world.tile_at(tx, sy - 1).is_solid()
        {
            return Some(sy);
        }
    }
    None
}

pub fn sync_rail_orientations_around(world: &mut World, tx: i32, ty: i32) {
    let h = world.height() as i32;
    for dx in -1_i32..=1 {
        let cx = world.wrap_x(tx + dx) as i32;
        for dy in -1_i32..=1 {
            let cy = ty + dy;
            if cy < 1 || cy >= h - 1 {
                continue;
            }
            let cur = world.tile_at(cx, cy);
            if !matches!(
                cur,
                TileId::Rail | TileId::RailRampEast | TileId::RailRampWest
            ) {
                continue;
            }
            let has_east_up = world.rail_at(cx + 1, cy - 1).is_some();
            let has_west_up = world.rail_at(cx - 1, cy - 1).is_some();
            let has_east_flat = world.rail_at(cx + 1, cy).is_some();
            let has_west_flat = world.rail_at(cx - 1, cy).is_some();
            let desired = if has_east_up && !has_east_flat {
                TileId::RailRampEast
            } else if has_west_up && !has_west_flat {
                TileId::RailRampWest
            } else {
                TileId::Rail
            };
            if desired != cur {
                world.edit_tile(cx, cy, desired);
            }
        }
    }
}

pub fn vehicle_rail_tile(world: &World, vehicle: &Vehicle) -> Option<TilePos> {
    let vx = world.wrap_x(vehicle.x.floor() as i32) as i32;
    let raw_ty = (vehicle.y - 0.1).floor() as i32;
    if world.rail_at(vx, raw_ty).is_some() {
        Some(TilePos::new(vx, raw_ty))
    } else if world.rail_at(vx, raw_ty - 1).is_some() && (vehicle.y - raw_ty as f32).abs() < 0.75 {
        Some(TilePos::new(vx, raw_ty - 1))
    } else {
        None
    }
}

fn can_boat_sail_tile(world: &World, tx: i32, surf_y: i32) -> bool {
    world.is_water_at(tx, surf_y)
        && !world.tile_at(tx, surf_y).is_solid()
        && !world.tile_at(tx, surf_y - 1).is_solid()
}

fn step_boat(
    world: &World,
    vehicle: &mut Vehicle,
    blockheads: &mut [Blockhead],
    manual_dx: f32,
    dt: f32,
    sounds: &mut Vec<SoundCue>,
) {
    let surf_y = (vehicle.y - 0.1).floor() as i32;

    if manual_dx.abs() > 0.05 {
        vehicle.facing = if manual_dx > 0.0 { 1.0 } else { -1.0 };
        vehicle.vx = manual_dx * BOAT_SPEED;
        let next_x = world.wrap_x_f32(vehicle.x + vehicle.vx * dt);
        let probe_tx = world
            .wrap_x_f32(next_x + vehicle.facing * 0.4)
            .floor() as i32;
        if can_boat_sail_tile(world, probe_tx, surf_y) {
            let dist = world.shortest_dx(vehicle.x, next_x).abs();
            vehicle.x = next_x;
            vehicle.y = surf_y as f32 + 0.85;
            vehicle.sound_accum += dist;
            if vehicle.sound_accum >= 2.2 {
                vehicle.sound_accum -= 2.2;
                sounds.push(SoundCue::Swim);
            }
        } else {
            vehicle.vx = 0.0;
            if let Some(&driver_id) = vehicle.occupants.first()
                && let Some(driver) = blockheads.iter_mut().find(|b| b.id == driver_id)
            {
                driver.active_path.clear();
            }
        }
    } else if let Some(&driver_id) = vehicle.occupants.first()
        && let Some(driver) = blockheads.iter_mut().find(|b| b.id == driver_id)
        && let Some(&step) = driver.active_path.first()
    {
        if step.mode != crate::entities::TraversalMode::Boat {
            driver.active_path.clear();
            vehicle.vx = 0.0;
        } else {
            let target_x = step.x as f32 + 0.5;
            let dx = world.shortest_dx(vehicle.x, target_x);
            let max_step = BOAT_SPEED * dt;
            if dx.abs() > 1e-4 {
                vehicle.facing = if dx > 0.0 { 1.0 } else { -1.0 };
            }
            if dx.abs() <= max_step.max(0.15) {
                let snapped_x = world.wrap_x_f32(target_x);
                let probe_tx = world.wrap_x(snapped_x.floor() as i32) as i32;
                if can_boat_sail_tile(world, probe_tx, surf_y) {
                    let dist = dx.abs();
                    vehicle.x = snapped_x;
                    vehicle.y = surf_y as f32 + 0.85;
                    vehicle.vx = 0.0;
                    vehicle.sound_accum += dist;
                    if vehicle.sound_accum >= 2.2 {
                        vehicle.sound_accum -= 2.2;
                        sounds.push(SoundCue::Swim);
                    }
                    driver.active_path.remove(0);
                } else {
                    driver.active_path.clear();
                    vehicle.vx = 0.0;
                }
            } else {
                let dir = if dx > 0.0 { 1.0 } else { -1.0 };
                let next_x = world.wrap_x_f32(vehicle.x + dir * max_step);
                let probe_tx = world.wrap_x_f32(next_x + dir * 0.4).floor() as i32;
                if can_boat_sail_tile(world, probe_tx, surf_y) {
                    vehicle.x = next_x;
                    vehicle.y = surf_y as f32 + 0.85;
                    vehicle.vx = dir * BOAT_SPEED;
                    vehicle.sound_accum += max_step;
                    if vehicle.sound_accum >= 2.2 {
                        vehicle.sound_accum -= 2.2;
                        sounds.push(SoundCue::Swim);
                    }
                } else {
                    driver.active_path.clear();
                    vehicle.vx = 0.0;
                }
            }
        }
    } else {
        vehicle.vx = 0.0;
    }

    vehicle.occupants.retain(|&bh_id| {
        let Some(bh) = blockheads.iter_mut().find(|b| b.id == bh_id) else {
            return false;
        };
        if matches!(
            bh.activity,
            ActivityState::Dying | ActivityState::Regenerating
        ) {
            return false;
        }
        bh.x = vehicle.x;
        bh.y = vehicle.y;
        bh.vx = 0.0;
        bh.vy = 0.0;
        bh.facing = vehicle.facing;
        bh.activity = ActivityState::Boating;
        true
    });
}

fn step_rail_vehicle(
    world: &World,
    vehicle: &mut Vehicle,
    blockheads: &mut [Blockhead],
    manual_dx: f32,
    dt: f32,
    sounds: &mut Vec<SoundCue>,
) {
    let is_locomotive = matches!(vehicle.spec, VehicleSpec::SteamLocomotive { .. });
    let has_fuel = match &vehicle.spec {
        VehicleSpec::SteamLocomotive { fuel, .. } => *fuel > 1e-4,
        _ => true,
    };

    if is_locomotive && !has_fuel {
        vehicle.vx = 0.0;
        sync_train_occupants(vehicle, blockheads);
        return;
    }

    let speed = if is_locomotive {
        STEAM_LOCOMOTIVE_SPEED
    } else {
        HANDCAR_SPEED
    };

    if manual_dx.abs() > 0.05 {
        vehicle.rail_path.clear();
        if let VehicleSpec::SteamLocomotive { target_station, .. } = &mut vehicle.spec {
            *target_station = None;
        }
    }

    let mut moved_dist = 0.0_f32;

    if let Some(&step) = vehicle.rail_path.first() {
        let cur_tx = world.wrap_x(vehicle.x.floor() as i32) as i32;
        let cur_ty = (vehicle.y - 0.1).floor() as i32;
        let on_ramp_transition = (step.y as f32 + 1.0 - vehicle.y).abs() > 0.05;
        let cur_supported = vehicle_rail_tile(world, vehicle).is_some()
            || (on_ramp_transition
                && (world.rail_at(cur_tx, cur_ty - 1).is_some()
                    || world.rail_at(cur_tx, cur_ty + 1).is_some()));
        if !cur_supported
            || world.rail_at(step.x, step.y).is_none()
            || world.tile_at(step.x, step.y - 1).is_solid()
        {
            vehicle.rail_path.clear();
            if let VehicleSpec::SteamLocomotive { target_station, .. } = &mut vehicle.spec {
                *target_station = None;
            }
            vehicle.vx = 0.0;
            sync_train_occupants(vehicle, blockheads);
            return;
        }
        let target_x = step.x as f32 + 0.5;
        let target_y = step.y as f32 + 1.0;
        let dx = world.shortest_dx(vehicle.x, target_x);
        let dy = target_y - vehicle.y;
        let dist = (dx * dx + dy * dy).sqrt();
        let max_step = speed * dt;

        if dx.abs() > 0.01 {
            vehicle.facing = if dx > 0.0 { 1.0 } else { -1.0 };
        }

        if dist <= max_step {
            vehicle.x = world.wrap_x_f32(target_x);
            vehicle.y = target_y;
            moved_dist = dist;
            vehicle.rail_path.remove(0);
            if vehicle.rail_path.is_empty() {
                vehicle.vx = 0.0;
                if let VehicleSpec::SteamLocomotive { target_station, .. } = &mut vehicle.spec {
                    *target_station = None;
                }
            }
        } else {
            let ratio = max_step / dist;
            vehicle.x = world.wrap_x_f32(vehicle.x + dx * ratio);
            vehicle.y += dy * ratio;
            vehicle.vx = (dx / dist) * speed;
            moved_dist = max_step;
        }
    } else if manual_dx.abs() > 0.05 {
        let dir = if manual_dx > 0.0 { 1_i32 } else { -1_i32 };
        vehicle.facing = dir as f32;
        let Some(rail_pos) = vehicle_rail_tile(world, vehicle) else {
            vehicle.vx = 0.0;
            sync_train_occupants(vehicle, blockheads);
            return;
        };
        let cur_tx = rail_pos.x;
        let cur_ty = rail_pos.y;
        let next_rail = find_adjacent_rail(world, cur_tx, cur_ty, dir);

        if let Some((nx, ny)) = next_rail {
            let target_x = nx as f32 + 0.5;
            let target_y = ny as f32 + 1.0;
            let dx = world.shortest_dx(vehicle.x, target_x);
            let dy = target_y - vehicle.y;
            let dist = (dx * dx + dy * dy).sqrt().max(0.001);
            let step_len = (speed * dt).min(dist);
            let ratio = step_len / dist;
            vehicle.x = world.wrap_x_f32(vehicle.x + dx * ratio);
            vehicle.y += dy * ratio;
            vehicle.vx = (dx / dist) * speed;
            moved_dist = step_len;
        } else {
            let center_x = cur_tx as f32 + 0.5;
            let dx = world.shortest_dx(vehicle.x, center_x);
            if dx * (dir as f32) > 0.02 {
                let step_len = (speed * dt).min(dx.abs());
                vehicle.x = world.wrap_x_f32(vehicle.x + (dir as f32) * step_len);
                moved_dist = step_len;
            } else {
                vehicle.vx = 0.0;
            }
        }
    } else {
        vehicle.vx = 0.0;
    }

    if moved_dist > 0.001 {
        if let VehicleSpec::SteamLocomotive { fuel, .. } = &mut vehicle.spec {
            *fuel = (*fuel - LOCOMOTIVE_FUEL_PER_SEC * dt).max(0.0);
            if *fuel <= 1e-4 {
                vehicle.vx = 0.0;
            }
        }
        vehicle.sound_accum += moved_dist;
        if vehicle.sound_accum >= 2.5 {
            vehicle.sound_accum -= 2.5;
            sounds.push(SoundCue::Train);
        }
    }

    sync_train_occupants(vehicle, blockheads);
}

fn find_adjacent_rail(world: &World, cur_tx: i32, cur_ty: i32, dir: i32) -> Option<(i32, i32)> {
    let nx = world.wrap_x(cur_tx + dir) as i32;
    let h = world.height() as i32;
    for dy in [0_i32, -1, 1] {
        let ny = cur_ty + dy;
        if ny >= 2
            && ny < h - 1
            && world.rail_at(nx, ny).is_some()
            && !world.tile_at(nx, ny - 1).is_solid()
        {
            return Some((nx, ny));
        }
    }
    None
}

fn sync_train_occupants(vehicle: &mut Vehicle, blockheads: &mut [Blockhead]) {
    vehicle.occupants.retain(|&bh_id| {
        let Some(bh) = blockheads.iter_mut().find(|b| b.id == bh_id) else {
            return false;
        };
        if matches!(
            bh.activity,
            ActivityState::Dying | ActivityState::Regenerating
        ) {
            return false;
        }
        bh.x = vehicle.x;
        bh.y = vehicle.y;
        bh.vx = 0.0;
        bh.vy = 0.0;
        bh.facing = vehicle.facing;
        bh.activity = ActivityState::RidingTrain;
        true
    });
}
