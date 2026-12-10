use std::collections::VecDeque;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::entities::pathfind::PathStep;
use crate::ids::{BlockheadId, CreatureId, ItemId, StationKind, TileId, TilePos};
use crate::rules::CustomRules;
use crate::types::{
    DamageSource, DomainEvent, EquipSlot, FoodEffect, ItemStack, MAX_STACK_SIZE, MeditationDrop,
    SoundCue, ThermalModifier,
};
use crate::world::{World, splitmix32};

pub const MAX_BLOCKHEADS: usize = 5;
pub const MAX_ACTION_QUEUE: usize = 12;
pub const BASE_INVENTORY_SLOTS: usize = 8;
pub const BASKET_BONUS_SLOTS: usize = 4;
pub const MAX_EFFECTIVE_BASKETS: usize = 4;
pub const MAX_INVENTORY_SLOTS: usize =
    BASE_INVENTORY_SLOTS + MAX_EFFECTIVE_BASKETS * BASKET_BONUS_SLOTS;

pub const BLOCKHEAD_HALF_W: f32 = 0.30;
pub const BLOCKHEAD_HEIGHT: f32 = 1.65;

pub const WALK_SPEED: f32 = 4.6;
pub const CLIMB_SPEED: f32 = 3.8;
pub const SWIM_SPEED: f32 = 2.9;
pub const COFFEE_MOVE_MULT: f32 = 1.45;
pub const COFFEE_WORK_MULT: f32 = 1.35;
pub const COFFEE_BUFF_SECS: f32 = 60.0;
pub const MAX_SPEED_BUFF_SECS: f32 = 120.0;

pub const MEDITATION_CYCLE_SECS: f32 = 18.0;
pub const DEATH_BAR_DURATION_SECS: f32 = 45.0;
pub const REGEN_DURATION_SECS: f32 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WarpCost {
    pub time_crystals: u32,
    pub fruit: u32,
}

pub const WARP_COSTS: [WarpCost; MAX_BLOCKHEADS - 1] = [
    WarpCost {
        time_crystals: 50,
        fruit: 5,
    },
    WarpCost {
        time_crystals: 100,
        fruit: 5,
    },
    WarpCost {
        time_crystals: 150,
        fruit: 5,
    },
    WarpCost {
        time_crystals: 200,
        fruit: 5,
    },
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WarpError {
    RosterFull,
    InvalidName,
    InsufficientTimeCrystals { required: u32, have: u32 },
    InsufficientFruit { required: u32, have: u32 },
}

impl fmt::Display for WarpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RosterFull => write!(f, "maximum of {MAX_BLOCKHEADS} blockheads reached"),
            Self::InvalidName => write!(f, "blockhead name must be non-empty"),
            Self::InsufficientTimeCrystals { required, have } => {
                write!(f, "need {required} time crystals, have {have}")
            }
            Self::InsufficientFruit { required, have } => {
                write!(f, "need {required} fruit, have {have}")
            }
        }
    }
}

impl std::error::Error for WarpError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquipError {
    InvalidSlot,
    NotEquippable,
    SlotEmpty,
    InventoryFull,
    BlockheadUnavailable,
}

impl fmt::Display for EquipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSlot => write!(f, "invalid inventory slot"),
            Self::NotEquippable => write!(f, "item is not equippable"),
            Self::SlotEmpty => write!(f, "equipment slot is empty"),
            Self::InventoryFull => write!(f, "inventory is full"),
            Self::BlockheadUnavailable => write!(f, "blockhead unavailable"),
        }
    }
}

impl std::error::Error for EquipError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ActivityState {
    Idle,
    Moving,
    Mining { tx: i32, ty: i32 },
    Placing { tx: i32, ty: i32 },
    Crafting { station: StationKind },
    Sleeping { on_bed: bool },
    Meditating,
    Swimming,
    Boating,
    RidingTrain,
    RidingElevator,
    Flying,
    Dying,
    Regenerating,
}

impl ActivityState {
    /// Returns true for every state except `Regenerating`.
    /// `Dying` counts as living so 6x sleep speed cannot silently kill a dying Blockhead.
    pub const fn is_living(self) -> bool {
        !matches!(self, Self::Regenerating)
    }

    pub const fn is_sleeping(self) -> bool {
        matches!(self, Self::Sleeping { .. })
    }

    pub const fn can_accept_commands(self) -> bool {
        !matches!(self, Self::Dying | Self::Regenerating)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct SurvivalStats {
    pub health: f32,
    pub hunger: f32,
    pub energy: f32,
    pub happiness: f32,
    pub warmth: f32,
    pub oxygen: f32,
    pub death_bar: f32,
    pub ambient_temp_c: f32,
}

impl Default for SurvivalStats {
    fn default() -> Self {
        Self {
            health: 100.0,
            hunger: 96.0,
            energy: 98.0,
            happiness: 85.0,
            warmth: 74.0,
            oxygen: 100.0,
            death_bar: 100.0,
            ambient_temp_c: 20.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolWearResult {
    Intact { remaining: u16 },
    Broken { item: ItemId },
    NotDurable,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SelectedTool {
    pub slot: usize,
    pub item: ItemId,
    pub mining_speed: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SelectedWeapon {
    pub slot: usize,
    pub item: ItemId,
    pub attack_damage: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EquippedItem {
    pub slot: EquipSlot,
    pub item: ItemId,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EatOutcome {
    pub item: ItemId,
    pub effect: FoodEffect,
    pub revived: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveStation {
    pub kind: StationKind,
    pub pos: TilePos,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Inventory {
    slots: Vec<Option<ItemStack>>,
}

impl Default for Inventory {
    fn default() -> Self {
        Self::new()
    }
}

impl Inventory {
    pub fn new() -> Self {
        Self {
            slots: vec![None; BASE_INVENTORY_SLOTS],
        }
    }

    pub fn from_slots(mut slots: Vec<Option<ItemStack>>) -> Self {
        if slots.len() < BASE_INVENTORY_SLOTS {
            slots.resize(BASE_INVENTORY_SLOTS, None);
        }
        let mut inv = Self { slots };
        inv.sync_capacity();
        inv
    }

    pub fn slots(&self) -> &[Option<ItemStack>] {
        &self.slots
    }

    pub fn slot(&self, idx: usize) -> Option<ItemStack> {
        self.slots.get(idx).copied().flatten()
    }

    pub fn slot_mut(&mut self, idx: usize) -> Option<&mut Option<ItemStack>> {
        self.slots.get_mut(idx)
    }

    pub fn effective_baskets(&self) -> usize {
        self.slots
            .iter()
            .flatten()
            .filter(|stack| stack.item == ItemId::Basket)
            .count()
            .min(MAX_EFFECTIVE_BASKETS)
    }

    pub fn capacity(&self) -> usize {
        BASE_INVENTORY_SLOTS + self.effective_baskets() * BASKET_BONUS_SLOTS
    }

    pub fn sync_capacity(&mut self) {
        let cap = self.capacity();
        if self.slots.len() < cap {
            self.slots.resize(cap, None);
        } else if self.slots.len() > cap {
            // Relocate occupied tail entries into earlier empty slots before trimming.
            for tail_idx in cap..self.slots.len() {
                if let Some(stack) = self.slots[tail_idx]
                    && let Some(free_idx) = self.slots[..cap].iter().position(Option::is_none)
                {
                    self.slots[free_idx] = Some(stack);
                    self.slots[tail_idx] = None;
                }
            }
            while self.slots.len() > cap && self.slots.last().is_some_and(Option::is_none) {
                self.slots.pop();
            }
        }
    }

    pub fn add_stack(&mut self, stack: ItemStack) -> Option<ItemStack> {
        if stack.durability.is_some() || stack.item.max_stack() == 1 {
            self.sync_capacity();
            let cap = self.capacity().min(self.slots.len());
            let Some(free) = self.slots[..cap].iter_mut().find(|s| s.is_none()) else {
                return Some(stack);
            };
            *free = Some(stack);
            if stack.item == ItemId::Basket {
                self.sync_capacity();
            }
            return None;
        }
        let rem = self.add_item(stack.item, stack.qty as u32);
        if rem == 0 {
            None
        } else {
            Some(ItemStack::new(stack.item, rem as u16))
        }
    }

    pub fn add_item(&mut self, item: ItemId, qty: u32) -> u32 {
        if qty == 0 {
            return 0;
        }
        self.sync_capacity();
        let max_stack = item.max_stack().min(MAX_STACK_SIZE);
        let mut remaining = qty;

        if item.max_durability().is_some() || max_stack == 1 {
            while remaining > 0 {
                let cap = self.capacity().min(self.slots.len());
                let Some(free_idx) = self.slots[..cap].iter().position(Option::is_none) else {
                    break;
                };
                self.slots[free_idx] = Some(ItemStack::new(item, 1));
                remaining -= 1;
                if item == ItemId::Basket {
                    self.sync_capacity();
                }
            }
            return remaining;
        }

        // Top up existing partial stacks first (does not allocate new slots).
        for stack in self.slots.iter_mut().flatten() {
            if remaining == 0 {
                break;
            }
            if stack.item == item && stack.qty < max_stack {
                let space = (max_stack - stack.qty) as u32;
                let add = space.min(remaining);
                stack.qty += add as u16;
                remaining -= add;
            }
        }

        // Allocate fresh empty slots strictly within effective capacity.
        let cap = self.capacity().min(self.slots.len());
        for slot in &mut self.slots[..cap] {
            if remaining == 0 {
                break;
            }
            if slot.is_none() {
                let add = remaining.min(max_stack as u32);
                *slot = Some(ItemStack::new(item, add as u16));
                remaining -= add;
            }
        }

        remaining
    }

    pub fn count(&self, item: ItemId) -> u32 {
        self.slots
            .iter()
            .flatten()
            .filter(|s| s.item == item)
            .map(|s| s.qty as u32)
            .sum()
    }

    pub fn count_fruit(&self) -> u32 {
        self.slots
            .iter()
            .flatten()
            .filter(|s| s.item.is_fruit())
            .map(|s| s.qty as u32)
            .sum()
    }

    pub fn consume_item(&mut self, item: ItemId, qty: u32) -> bool {
        if self.count(item) < qty {
            return false;
        }
        let mut remaining = qty;
        let mut emptied_slot = false;
        for slot in &mut self.slots {
            if remaining == 0 {
                break;
            }
            let Some(stack) = slot else {
                continue;
            };
            if stack.item != item {
                continue;
            }
            let take = (stack.qty as u32).min(remaining);
            stack.qty -= take as u16;
            remaining -= take;
            if stack.qty == 0 {
                *slot = None;
                emptied_slot = true;
            }
        }
        if emptied_slot || item == ItemId::Basket {
            self.sync_capacity();
        }
        true
    }

    pub fn consume_fruit(&mut self, qty: u32) -> bool {
        if self.count_fruit() < qty {
            return false;
        }
        let mut remaining = qty;
        let mut emptied_slot = false;
        for slot in &mut self.slots {
            if remaining == 0 {
                break;
            }
            let Some(stack) = slot else {
                continue;
            };
            if !stack.item.is_fruit() {
                continue;
            }
            let take = (stack.qty as u32).min(remaining);
            stack.qty -= take as u16;
            remaining -= take;
            if stack.qty == 0 {
                *slot = None;
                emptied_slot = true;
            }
        }
        if emptied_slot {
            self.sync_capacity();
        }
        true
    }

    pub fn consume_one_from_slot(&mut self, slot_idx: usize) -> Option<ItemId> {
        let slot = self.slots.get_mut(slot_idx)?;
        let stack = slot.as_mut()?;
        let item = stack.item;
        stack.qty = stack.qty.saturating_sub(1);
        if stack.qty == 0 {
            *slot = None;
            self.sync_capacity();
        }
        Some(item)
    }

    pub fn take_from_slot(&mut self, slot_idx: usize, qty: u32) -> Option<ItemStack> {
        if qty == 0 {
            return None;
        }
        let slot = self.slots.get_mut(slot_idx)?;
        let stack = slot.as_mut()?;
        let take = (stack.qty as u32).min(qty) as u16;
        let out = ItemStack {
            item: stack.item,
            qty: take,
            durability: stack.durability,
        };
        stack.qty = stack.qty.saturating_sub(take);
        if stack.qty == 0 {
            *slot = None;
            self.sync_capacity();
        }
        Some(out)
    }

    pub fn best_mining_tool(&self, tile: TileId) -> Option<SelectedTool> {
        self.best_mining_tool_with_preference(tile, None)
    }

    pub fn best_mining_tool_with_preference(
        &self,
        tile: TileId,
        selected_slot: Option<usize>,
    ) -> Option<SelectedTool> {
        if let Some(sel) = selected_slot
            && let Some(stack) = self.slot(sel)
        {
            let speed = stack.item.mining_speed_for(tile);
            if speed > 1.0 {
                return Some(SelectedTool {
                    slot: sel,
                    item: stack.item,
                    mining_speed: speed,
                });
            }
        }
        let mut best: Option<(SelectedTool, u16)> = None;
        for (idx, slot) in self.slots.iter().enumerate() {
            let Some(stack) = slot else {
                continue;
            };
            let speed = stack.item.mining_speed_for(tile);
            if speed <= 1.0 {
                continue;
            }
            let dur = stack.durability.unwrap_or(u16::MAX);
            let better = match best {
                None => true,
                Some((best_tool, best_dur)) => {
                    speed > best_tool.mining_speed + 1e-4
                        || ((speed - best_tool.mining_speed).abs() <= 1e-4 && dur < best_dur)
                }
            };
            if better {
                best = Some((
                    SelectedTool {
                        slot: idx,
                        item: stack.item,
                        mining_speed: speed,
                    },
                    dur,
                ));
            }
        }
        best.map(|(tool, _)| tool)
    }

    pub fn has_bow_ammo(&self) -> bool {
        self.count(ItemId::PoisonArrow) > 0 || self.count(ItemId::Arrow) > 0
    }

    pub fn best_weapon(&self) -> Option<SelectedWeapon> {
        self.best_weapon_with_preference(None)
    }

    pub fn best_weapon_with_preference(
        &self,
        selected_slot: Option<usize>,
    ) -> Option<SelectedWeapon> {
        let has_ammo = self.has_bow_ammo();
        let usable = |item: ItemId| -> Option<f32> {
            let spec = item.tool_spec()?;
            if spec.requires_ammo && !has_ammo {
                return None;
            }
            if spec.attack_damage > 6.0 {
                Some(spec.attack_damage)
            } else {
                None
            }
        };
        if let Some(sel) = selected_slot
            && let Some(stack) = self.slot(sel)
            && let Some(dmg) = usable(stack.item)
        {
            return Some(SelectedWeapon {
                slot: sel,
                item: stack.item,
                attack_damage: dmg,
            });
        }
        let mut best: Option<SelectedWeapon> = None;
        for (idx, slot) in self.slots.iter().enumerate() {
            let Some(stack) = slot else {
                continue;
            };
            let Some(dmg) = usable(stack.item) else {
                continue;
            };
            if best.is_none_or(|b| dmg > b.attack_damage) {
                best = Some(SelectedWeapon {
                    slot: idx,
                    item: stack.item,
                    attack_damage: dmg,
                });
            }
        }
        best
    }

    pub fn wear_tool(&mut self, slot_idx: usize, wear: u16) -> ToolWearResult {
        let Some(stack) = self.slots.get_mut(slot_idx).and_then(Option::as_mut) else {
            return ToolWearResult::NotDurable;
        };
        let Some(dur) = &mut stack.durability else {
            return ToolWearResult::NotDurable;
        };
        *dur = dur.saturating_sub(wear);
        if *dur == 0 {
            let broken = stack.item;
            self.slots[slot_idx] = None;
            self.sync_capacity();
            ToolWearResult::Broken { item: broken }
        } else {
            ToolWearResult::Intact { remaining: *dur }
        }
    }

    pub fn take_all_stacks(&mut self) -> Vec<ItemStack> {
        let mut dropped = Vec::new();
        for slot in &mut self.slots {
            if let Some(stack) = slot.take() {
                dropped.push(stack);
            }
        }
        self.slots.resize(BASE_INVENTORY_SLOTS, None);
        dropped
    }

    pub fn find_item_slot(&self, item: ItemId) -> Option<usize> {
        self.slots
            .iter()
            .position(|slot| slot.is_some_and(|s| s.item == item))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EquipmentSlots {
    pub head: Option<ItemStack>,
    pub torso: Option<ItemStack>,
    pub legs: Option<ItemStack>,
    pub feet: Option<ItemStack>,
}

impl EquipmentSlots {
    pub fn get(&self, slot: EquipSlot) -> Option<&ItemStack> {
        match slot {
            EquipSlot::Head => self.head.as_ref(),
            EquipSlot::Torso => self.torso.as_ref(),
            EquipSlot::Legs => self.legs.as_ref(),
            EquipSlot::Feet => self.feet.as_ref(),
        }
    }

    pub fn get_mut(&mut self, slot: EquipSlot) -> &mut Option<ItemStack> {
        match slot {
            EquipSlot::Head => &mut self.head,
            EquipSlot::Torso => &mut self.torso,
            EquipSlot::Legs => &mut self.legs,
            EquipSlot::Feet => &mut self.feet,
        }
    }

    pub fn iter_equipped(&self) -> impl Iterator<Item = ItemStack> {
        [self.head, self.torso, self.legs, self.feet]
            .into_iter()
            .flatten()
    }

    pub fn armor_mitigation(&self) -> f32 {
        let total: f32 = self
            .iter_equipped()
            .filter_map(|s| s.item.armor_spec())
            .map(|spec| spec.defense)
            .sum();
        total.clamp(0.0, 0.85)
    }

    pub fn move_speed_multiplier(&self) -> f32 {
        self.feet
            .and_then(|s| s.item.armor_spec())
            .map_or(1.0, |spec| spec.move_speed_mult)
    }

    pub fn thermal_totals(&self) -> ThermalModifier {
        let mut totals = ThermalModifier::default();
        for stack in self.iter_equipped() {
            if let Some(spec) = stack.item.armor_spec() {
                totals.cold_insulation += spec.thermal.cold_insulation;
                totals.heat_cooling += spec.thermal.heat_cooling;
            }
        }
        totals
    }

    pub fn has_jetpack(&self) -> bool {
        self.torso.is_some_and(|s| s.item == ItemId::Jetpack)
    }

    pub fn has_warm_coat(&self) -> bool {
        self.torso
            .is_some_and(|s| matches!(s.item, ItemId::FurCoat | ItemId::LeatherJacket))
            || self.head.is_some_and(|s| s.item == ItemId::NorthPoleHat)
    }

    pub fn has_north_pole_hat(&self) -> bool {
        self.head.is_some_and(|s| s.item == ItemId::NorthPoleHat)
    }

    pub fn has_south_pole_boots(&self) -> bool {
        self.feet.is_some_and(|s| s.item == ItemId::SouthPoleBoots)
    }

    pub fn has_sunrise_hat(&self) -> bool {
        self.head.is_some_and(|s| s.item == ItemId::SunriseHat)
    }

    pub fn has_sunset_skirt(&self) -> bool {
        self.legs.is_some_and(|s| s.item == ItemId::SunsetSkirt)
    }

    pub fn wear_torso_durability(&mut self, wear: u16) -> Option<ItemId> {
        let stack = self.torso.as_mut()?;
        let dur = stack.durability.as_mut()?;
        *dur = dur.saturating_sub(wear);
        if *dur == 0 {
            let item = stack.item;
            self.torso = None;
            Some(item)
        } else {
            None
        }
    }

    pub fn wear_armor_on_hit(&mut self, wear: u16) -> Vec<EquippedItem> {
        let mut broken = Vec::new();
        let slots = [
            EquipSlot::Head,
            EquipSlot::Torso,
            EquipSlot::Legs,
            EquipSlot::Feet,
        ];
        for slot in slots {
            let entry = self.get_mut(slot);
            let Some(stack) = entry.as_mut() else {
                continue;
            };
            let Some(dur) = &mut stack.durability else {
                continue;
            };
            *dur = dur.saturating_sub(wear);
            if *dur == 0 {
                let item = stack.item;
                *entry = None;
                broken.push(EquippedItem { slot, item });
            }
        }
        broken
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockheadAppearance {
    pub skin_rgb: [u8; 3],
    pub hair_rgb: [u8; 3],
    pub tunic_rgb: [u8; 3],
    pub pants_rgb: [u8; 3],
}

impl BlockheadAppearance {
    pub fn from_seed(style_seed: u32) -> Self {
        const SKINS: &[[u8; 3]] = &[
            [242, 196, 154],
            [228, 174, 128],
            [196, 138, 96],
            [148, 96, 66],
        ];
        const HAIRS: &[[u8; 3]] = &[
            [62, 42, 28],
            [28, 24, 24],
            [168, 118, 52],
            [142, 54, 34],
            [196, 184, 152],
        ];
        const TUNICS: &[[u8; 3]] = &[
            [62, 122, 198],
            [194, 72, 64],
            [56, 148, 92],
            [184, 136, 46],
            [132, 82, 178],
        ];
        const PANTS: &[[u8; 3]] = &[
            [72, 82, 102],
            [88, 72, 56],
            [58, 72, 64],
            [64, 62, 76],
        ];
        let h = splitmix32(style_seed);
        Self {
            skin_rgb: SKINS[(h as usize) % SKINS.len()],
            hair_rgb: HAIRS[((h >> 4) as usize) % HAIRS.len()],
            tunic_rgb: TUNICS[((h >> 8) as usize) % TUNICS.len()],
            pants_rgb: PANTS[((h >> 12) as usize) % PANTS.len()],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum QueuedAction {
    Move { pos: TilePos },
    Mine { pos: TilePos },
    Place { pos: TilePos, item: ItemId },
    UseStation { pos: TilePos, station: StationKind },
    Attack { creature_id: CreatureId },
    Sleep { bed_pos: Option<TilePos> },
    Meditate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Blockhead {
    pub id: BlockheadId,
    pub name: String,
    pub style_seed: u32,
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub facing: f32,
    pub anim_phase: f32,
    pub swing_phase: f32,
    pub step_sound_accum: f32,
    pub activity: ActivityState,
    pub stats: SurvivalStats,
    pub inventory: Inventory,
    pub equipment: EquipmentSlots,
    pub selected_slot: Option<usize>,
    pub action_queue: VecDeque<QueuedAction>,
    #[serde(skip)]
    pub active_path: Vec<PathStep>,
    pub work_progress: f32,
    pub work_target: Option<TilePos>,
    pub meditation_timer: f32,
    pub meditation_cycles: u32,
    pub regen_timer: f32,
    pub coffee_buff_timer: f32,
    pub jetpack_fuel: f32,
    #[serde(default)]
    pub jetpack_wear_accum: f32,
    pub active_station: Option<ActiveStation>,
    pub was_exhausted: bool,
    #[serde(skip)]
    pub repath_cooldown: f32,
}

pub struct PhysiologyContext<'a> {
    pub world: &'a World,
    pub rules: &'a CustomRules,
    pub day_brightness: f32,
    pub axial_tilt: f32,
    pub dt: f32,
    pub time_scale: f32,
}

impl Blockhead {
    pub fn spawn_starter(
        id: BlockheadId,
        name: String,
        style_seed: u32,
        x: f32,
        y: f32,
    ) -> Self {
        let mut inventory = Inventory::new();
        let selected_slot = if id.0 == 0 {
            inventory.add_item(ItemId::Apple, 5);
            inventory.add_item(ItemId::Torch, 4);
            inventory.add_item(ItemId::Wood, 4);
            inventory.add_item(ItemId::Dirt, 4);
            inventory.find_item_slot(ItemId::Torch)
        } else {
            inventory.add_item(ItemId::Apple, 1);
            Some(0)
        };

        Self {
            id,
            name,
            style_seed,
            x,
            y,
            vx: 0.0,
            vy: 0.0,
            facing: 1.0,
            anim_phase: 0.0,
            swing_phase: 0.0,
            step_sound_accum: 0.0,
            activity: ActivityState::Idle,
            stats: SurvivalStats::default(),
            inventory,
            equipment: EquipmentSlots::default(),
            selected_slot,
            action_queue: VecDeque::new(),
            active_path: Vec::new(),
            work_progress: 0.0,
            work_target: None,
            meditation_timer: 0.0,
            meditation_cycles: 0,
            regen_timer: 0.0,
            coffee_buff_timer: 0.0,
            jetpack_fuel: 0.0,
            jetpack_wear_accum: 0.0,
            active_station: None,
            was_exhausted: false,
            repath_cooldown: 0.0,
        }
    }

    pub fn appearance(&self) -> BlockheadAppearance {
        BlockheadAppearance::from_seed(self.style_seed)
    }

    pub fn is_exhausted(&self, rules: &CustomRules) -> bool {
        !rules.no_energy_drain()
            && !rules.always_happy()
            && self.stats.energy <= 0.0
            && self.stats.happiness <= 0.0
    }

    pub fn effective_move_speed(&self, in_water: bool) -> f32 {
        let base = if in_water { SWIM_SPEED } else { WALK_SPEED };
        let coffee_mult = if self.coffee_buff_timer > 0.0 {
            COFFEE_MOVE_MULT
        } else {
            1.0
        };
        let boot_mult = self.equipment.move_speed_multiplier();
        let fatigue_mult = if self.stats.energy < 15.0 { 0.70 } else { 1.0 };
        base * coffee_mult * boot_mult * fatigue_mult
    }

    pub fn effective_work_speed(&self, tool_speed: f32) -> f32 {
        let happiness_mult = 0.65 + (self.stats.happiness / 100.0) * 0.55;
        let energy_mult = if self.stats.energy < 15.0 { 0.55 } else { 1.0 };
        let coffee_mult = if self.coffee_buff_timer > 0.0 {
            COFFEE_WORK_MULT
        } else {
            1.0
        };
        tool_speed * happiness_mult * energy_mult * coffee_mult
    }

    pub fn clear_queue(&mut self) {
        self.action_queue.clear();
        self.active_path.clear();
        self.work_progress = 0.0;
        self.work_target = None;
        if matches!(
            self.activity,
            ActivityState::Mining { .. } | ActivityState::Placing { .. }
        ) {
            self.activity = ActivityState::Idle;
        }
        if self.activity == ActivityState::RidingElevator {
            self.vy = 0.0;
        }
    }

    pub fn sanitize_selected_slot(&mut self) {
        if let Some(slot) = self.selected_slot
            && (slot >= self.inventory.slots().len() || self.inventory.slot(slot).is_none())
        {
            self.selected_slot = None;
        }
    }

    pub fn selected_item(&self) -> Option<ItemId> {
        self.selected_slot
            .and_then(|idx| self.inventory.slot(idx))
            .map(|stack| stack.item)
    }

    pub fn eat_from_slot(&mut self, slot_idx: usize) -> Option<EatOutcome> {
        if self.activity == ActivityState::Regenerating {
            return None;
        }
        let stack = self.inventory.slot(slot_idx)?;
        let effect = stack.item.food_effect()?;
        let item = self.inventory.consume_one_from_slot(slot_idx)?;
        self.sanitize_selected_slot();

        self.stats.hunger = (self.stats.hunger + effect.hunger).clamp(0.0, 100.0);
        self.stats.health = (self.stats.health + effect.health).clamp(0.0, 100.0);
        self.stats.happiness = (self.stats.happiness + effect.happiness).clamp(0.0, 100.0);
        self.stats.energy = (self.stats.energy + effect.energy).clamp(0.0, 100.0);
        self.stats.warmth = (self.stats.warmth + effect.warmth).clamp(0.0, 100.0);
        self.stats.oxygen = (self.stats.oxygen + effect.oxygen).clamp(0.0, 100.0);

        if effect.speed_buff_secs > 0.0 {
            self.coffee_buff_timer = self
                .coffee_buff_timer
                .max(effect.speed_buff_secs)
                .min(MAX_SPEED_BUFF_SECS);
        }

        let mut revived = false;
        if self.activity == ActivityState::Dying && self.stats.health > 0.0 {
            self.activity = ActivityState::Idle;
            self.stats.death_bar = 100.0;
            revived = true;
        }
        Some(EatOutcome {
            item,
            effect,
            revived,
        })
    }

    pub fn equip_from_slot(&mut self, slot_idx: usize) -> Result<EquippedItem, EquipError> {
        if !self.activity.can_accept_commands() {
            return Err(EquipError::BlockheadUnavailable);
        }
        let Some(stack) = self.inventory.slot(slot_idx) else {
            return Err(EquipError::InvalidSlot);
        };
        let Some(slot) = stack.item.equip_slot() else {
            return Err(EquipError::NotEquippable);
        };
        let prev = self.equipment.get_mut(slot).replace(stack);
        if let Some(inv_slot) = self.inventory.slot_mut(slot_idx) {
            *inv_slot = prev;
        }
        if prev.is_none() {
            self.inventory.sync_capacity();
        }
        self.sanitize_selected_slot();
        Ok(EquippedItem {
            slot,
            item: stack.item,
        })
    }

    pub fn unequip(&mut self, slot: EquipSlot) -> Result<ItemId, EquipError> {
        if !self.activity.can_accept_commands() {
            return Err(EquipError::BlockheadUnavailable);
        }
        let Some(equipped) = self.equipment.get_mut(slot).take() else {
            return Err(EquipError::SlotEmpty);
        };
        if let Some(overflow) = self.inventory.add_stack(equipped) {
            *self.equipment.get_mut(slot) = Some(overflow);
            return Err(EquipError::InventoryFull);
        }
        Ok(equipped.item)
    }

    /// Advances physiology for one simulation step. Returns `Some(dropped_stacks)` on the exact
    /// tick `death_bar` expires and transitions `Dying -> Regenerating`.
    pub fn step_physiology(
        &mut self,
        ctx: &PhysiologyContext<'_>,
        events: &mut Vec<DomainEvent>,
        sounds: &mut Vec<SoundCue>,
    ) -> Option<Vec<ItemStack>> {
        let scaled = ctx.dt * ctx.time_scale;
        let portal = ctx.world.spawn_portal_pos();

        if self.activity == ActivityState::Regenerating {
            self.regen_timer -= scaled;
            if self.regen_timer <= 0.0 {
                self.regen_timer = 0.0;
                self.x = portal.x as f32 + 0.5;
                self.y = portal.y as f32 + 1.0;
                self.vx = 0.0;
                self.vy = 0.0;
                self.stats = SurvivalStats::default();
                self.activity = ActivityState::Idle;
                self.was_exhausted = false;
                events.push(DomainEvent::BlockheadRegenerated {
                    blockhead_id: self.id,
                });
                sounds.push(SoundCue::Revive);
            }
            return None;
        }

        if self.activity == ActivityState::Dying {
            self.stats.death_bar =
                (self.stats.death_bar - (100.0 / DEATH_BAR_DURATION_SECS) * scaled).max(0.0);
            if self.stats.death_bar <= 0.0 {
                let dropped = self.inventory.take_all_stacks();
                self.clear_queue();
                self.active_station = None;
                self.selected_slot = None;
                self.activity = ActivityState::Regenerating;
                self.regen_timer = REGEN_DURATION_SECS;
                self.x = portal.x as f32 + 0.5;
                self.y = portal.y as f32 + 1.0;
                self.vx = 0.0;
                self.vy = 0.0;
                events.push(DomainEvent::BlockheadRegenerating {
                    blockhead_id: self.id,
                });
                return Some(dropped);
            }
            return None;
        }

        self.coffee_buff_timer = (self.coffee_buff_timer - scaled).max(0.0);

        // Hunger
        let hunger_scale = ctx.rules.hunger_mode.drain_scale();
        if hunger_scale == 0.0 || self.equipment.has_sunrise_hat() {
            self.stats.hunger = 100.0;
        } else {
            let rest_mult = if matches!(
                self.activity,
                ActivityState::Sleeping { .. } | ActivityState::Meditating
            ) {
                0.5
            } else {
                1.0
            };
            self.stats.hunger =
                (self.stats.hunger - 0.24 * hunger_scale * rest_mult * scaled).max(0.0);
        }

        // Energy (Meditating has strictly ZERO energy drain!)
        let energy_scale = ctx.rules.energy_mode.drain_scale();
        if energy_scale == 0.0 {
            self.stats.energy = 100.0;
        } else if let ActivityState::Sleeping { on_bed } = self.activity {
            let rate = if on_bed { 7.2 } else { 4.8 };
            self.stats.energy = (self.stats.energy + rate * scaled).min(100.0);
            if self.stats.energy >= 99.5 {
                self.stats.energy = 100.0;
                self.activity = ActivityState::Idle;
                events.push(DomainEvent::BlockheadWoke {
                    blockhead_id: self.id,
                });
            }
        } else if self.activity == ActivityState::Meditating {
            // Classic v1.6.x rule: Meditation never drains energy.
        } else {
            let rate = if matches!(
                self.activity,
                ActivityState::Moving
                    | ActivityState::Mining { .. }
                    | ActivityState::Placing { .. }
                    | ActivityState::Swimming
                    | ActivityState::Flying
            ) {
                0.22
            } else {
                0.08
            };
            self.stats.energy = (self.stats.energy - rate * energy_scale * scaled).max(0.0);
        }

        // Environment & Warmth
        let tx = self.x.floor() as i32;
        let ty = (self.y - 0.5).floor() as i32;
        let ambient = ctx.world.ambient_temperature_c(
            tx,
            ty,
            ctx.day_brightness,
            ctx.axial_tilt,
            ctx.rules,
        );
        self.stats.ambient_temp_c = ambient;

        if ctx.rules.benign_environment() {
            self.stats.warmth = 74.0;
        } else {
            let thermal = self.equipment.thermal_totals();
            let shelter = if ctx.world.is_sheltered_at(tx, ty) {
                8.0
            } else {
                0.0
            };
            let mut effective_temp = ambient;
            if effective_temp < 20.0 {
                effective_temp = (effective_temp + thermal.cold_insulation + shelter).min(20.0);
            } else if effective_temp > 24.0 {
                effective_temp = (effective_temp - thermal.heat_cooling).max(24.0);
            }
            if self.equipment.has_north_pole_hat() {
                effective_temp = effective_temp.max(18.0);
            }
            // Map 20°C -> warmth 70; -20°C -> ~10; +45°C -> ~98.
            let target_warmth = (70.0 + (effective_temp - 20.0) * 1.4).clamp(0.0, 100.0);
            let env_scale = ctx.rules.environment_mode.drain_scale();
            let blend = (0.35 * env_scale * scaled).clamp(0.0, 1.0);
            self.stats.warmth += (target_warmth - self.stats.warmth) * blend;
        }

        // Oxygen (underwater & Space)
        let submerged_head = ctx.world.is_submerged_head(self.x, self.y)
            && !matches!(self.activity, ActivityState::Boating);
        let in_space = ctx.world.is_in_space(self.y - 1.35);

        if ctx.world.has_kelp_oxygen(self.x, self.y) {
            self.stats.oxygen = (self.stats.oxygen + 30.0 * scaled).min(100.0);
        } else if submerged_head {
            self.stats.oxygen = (self.stats.oxygen - 10.0 * scaled).max(0.0);
        } else if in_space {
            self.stats.oxygen = (self.stats.oxygen - 7.5 * scaled).max(0.0);
        } else {
            self.stats.oxygen = (self.stats.oxygen + 35.0 * scaled).min(100.0);
        }

        // Happiness
        if ctx.rules.always_happy() || self.equipment.has_sunset_skirt() {
            self.stats.happiness = 100.0;
        } else if self.activity == ActivityState::Meditating {
            self.stats.happiness = (self.stats.happiness + 3.5 * scaled).min(100.0);
        } else if let ActivityState::Sleeping { on_bed } = self.activity {
            let gain = if on_bed { 2.0 } else { 1.2 };
            self.stats.happiness = (self.stats.happiness + gain * scaled).min(100.0);
        } else if self.stats.energy <= 0.0 {
            let hap_scale = ctx.rules.happiness_mode.drain_scale();
            self.stats.happiness = (self.stats.happiness - 1.5 * hap_scale * scaled).max(0.0);
        } else {
            let thermal_comfort = if self.stats.warmth < 20.0 {
                self.stats.warmth * 3.0
            } else if self.stats.warmth > 90.0 {
                (100.0 - self.stats.warmth) * 6.0
            } else {
                88.0
            };
            let target = (self.stats.hunger * 0.35
                + self.stats.energy * 0.35
                + thermal_comfort * 0.30)
                .clamp(0.0, 100.0);
            let hap_scale = ctx.rules.happiness_mode.drain_scale();
            let blend = (0.12 * hap_scale * scaled).clamp(0.0, 1.0);
            self.stats.happiness += (target - self.stats.happiness) * blend;
        }

        // Health & Dying transition
        if ctx.rules.infinite_health() {
            self.stats.health = 100.0;
        } else {
            if self.stats.health <= 0.0 {
                self.enter_dying(events, sounds);
                return None;
            }
            let dmg_mult = ctx.rules.damage_multiplier();
            let mut took_env_damage = false;
            if self.stats.oxygen <= 0.0 {
                self.stats.health = (self.stats.health - 8.0 * dmg_mult * scaled).max(0.0);
                took_env_damage = true;
            }
            if self.stats.hunger <= 1.0 {
                self.stats.health = (self.stats.health - 1.4 * dmg_mult * scaled).max(0.0);
                took_env_damage = true;
            }
            if self.stats.warmth <= 12.0 || self.stats.warmth >= 94.0 {
                self.stats.health = (self.stats.health - 1.3 * dmg_mult * scaled).max(0.0);
                took_env_damage = true;
            }
            if !took_env_damage
                && self.stats.health > 0.0
                && self.stats.hunger > 55.0
                && (35.0..=85.0).contains(&self.stats.warmth)
                && self.stats.oxygen > 50.0
            {
                let rate = if self.activity.is_sleeping() {
                    1.6
                } else {
                    0.45
                };
                self.stats.health = (self.stats.health + rate * scaled).min(100.0);
            }

            if self.stats.health <= 0.0 {
                self.enter_dying(events, sounds);
                return None;
            }
        }

        // Exhaustion edge-trigger event
        let now_exhausted = self.is_exhausted(ctx.rules);
        if now_exhausted && !self.was_exhausted {
            events.push(DomainEvent::BlockheadExhausted {
                blockhead_id: self.id,
            });
        }
        self.was_exhausted = now_exhausted;

        None
    }

    pub fn apply_damage(
        &mut self,
        raw_damage: f32,
        source: DamageSource,
        rules: &CustomRules,
        events: &mut Vec<DomainEvent>,
        sounds: &mut Vec<SoundCue>,
    ) {
        if !self.activity.is_living() || self.activity == ActivityState::Dying {
            return;
        }
        if rules.infinite_health() {
            return;
        }
        let mitigation = self.equipment.armor_mitigation();
        let actual = (raw_damage * rules.damage_multiplier() * (1.0 - mitigation)).max(1.0);
        self.stats.health = (self.stats.health - actual).max(0.0);

        let broken_armor = self.equipment.wear_armor_on_hit(1);
        for broken in broken_armor {
            sounds.push(SoundCue::ToolBreak);
            events.push(DomainEvent::ToolBroken {
                blockhead_id: self.id,
                item: broken.item,
            });
        }

        if self.activity.is_sleeping() || self.activity == ActivityState::Meditating {
            self.activity = ActivityState::Idle;
        }
        sounds.push(SoundCue::Hurt);
        events.push(DomainEvent::BlockheadHurt {
            blockhead_id: self.id,
            source,
        });

        if self.stats.health <= 0.0 {
            self.enter_dying(events, sounds);
        }
    }

    fn enter_dying(&mut self, events: &mut Vec<DomainEvent>, sounds: &mut Vec<SoundCue>) {
        self.stats.health = 0.0;
        self.stats.death_bar = 100.0;
        self.activity = ActivityState::Dying;
        self.clear_queue();
        self.active_station = None;
        sounds.push(SoundCue::Dying);
        events.push(DomainEvent::BlockheadDying {
            blockhead_id: self.id,
        });
    }
}

pub fn deterministic_meditation_reward(
    world_seed: u32,
    bh_id: BlockheadId,
    cycle: u32,
) -> MeditationDrop {
    let roll = splitmix32(
        world_seed
            ^ (bh_id.0 as u32).wrapping_mul(0x9E37_79B9)
            ^ cycle.wrapping_mul(0x85EB_CA6B),
    );
    if roll % 10 < 3 {
        MeditationDrop::TimeCrystals {
            amount: 1 + (roll % 3),
        }
    } else {
        const TABLE: &[(ItemId, u32)] = &[
            (ItemId::Apple, 2),
            (ItemId::Coal, 2),
            (ItemId::CopperOre, 2),
            (ItemId::FlaxSeed, 2),
            (ItemId::CoffeeCherry, 2),
            (ItemId::IronOre, 1),
            (ItemId::Kelp, 2),
        ];
        let (item, qty) = TABLE[(roll as usize) % TABLE.len()];
        MeditationDrop::Item { item, qty }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basket_removal_denies_phantom_slots_and_compacts_tail() {
        let mut inv = Inventory::new();
        assert_eq!(inv.add_item(ItemId::Basket, 1), 0);
        assert_eq!(inv.capacity(), 12);
        assert_eq!(inv.slots().len(), 12);

        let distinct = [
            ItemId::Dirt,
            ItemId::Clay,
            ItemId::Sand,
            ItemId::Stone,
            ItemId::Marble,
            ItemId::Coal,
            ItemId::CopperOre,
            ItemId::TinOre,
            ItemId::IronOre,
            ItemId::GoldOre,
            ItemId::Diamond,
        ];
        for item in distinct {
            assert_eq!(inv.add_item(item, 1), 0);
        }

        // Remove Basket -> slot 8 is relocated into slot 0, leaving slots 9..12 occupied and slot 8 empty.
        assert!(inv.consume_item(ItemId::Basket, 1));
        assert_eq!(inv.capacity(), 8);
        assert_eq!(inv.slots().len(), 12);
        assert!(inv.slot(8).is_none());
        for item in distinct {
            assert_eq!(inv.count(item), 1, "item {item:?} must not be silently deleted");
        }

        // Fresh allocations MUST NOT use phantom slot 8 above capacity() == 8.
        assert_eq!(inv.add_item(ItemId::Emerald, 1), 1);
        assert!(inv.add_stack(ItemStack::new(ItemId::CopperPickaxe, 1)).is_some());
        assert!(inv.slot(8).is_none());

        // Consuming an in-cap item compacts a tail item into 0..8 and shrinks trailing empty slots.
        let in_cap_item = inv.slot(1).expect("slot 1 occupied").item;
        assert!(inv.consume_item(in_cap_item, 1));
        assert!(inv.slot(1).is_some(), "tail item should compact into freed in-cap slot");

        // Consuming remaining tail items trims slots back down to base capacity == 8.
        while inv.slots().len() > inv.capacity() {
            let tail_item = inv
                .slots()
                .iter()
                .rev()
                .flatten()
                .next()
                .expect("tail item")
                .item;
            assert!(inv.consume_item(tail_item, 1));
        }
        assert_eq!(inv.slots().len(), 8);
        assert_eq!(inv.capacity(), 8);
    }
}
