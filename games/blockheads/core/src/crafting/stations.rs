use std::collections::VecDeque;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::crafting::recipes::{Ingredient, IngredientView};
use crate::ids::{BlockheadId, ItemId, StationKind, TileId, TilePos};
use crate::scoring::MAX_BENCH_TIER;
use crate::types::{ItemStack, MAX_STACK_SIZE};

pub const MAX_STATION_QUEUE: usize = 8;
pub const MAX_STATION_OUTPUT_SLOTS: usize = 16;
pub const CHEST_SLOTS: usize = 16;
pub const GOLD_CHEST_SLOTS: usize = 24;
pub const MAX_STATION_FUEL_UNITS: f32 = 200.0;

pub const ALL_CRAFT_STATIONS: [StationKind; 21] = [
    StationKind::Portal,
    StationKind::Workbench,
    StationKind::Campfire,
    StationKind::CraftBench,
    StationKind::WoodworkBench,
    StationKind::Kiln,
    StationKind::Furnace,
    StationKind::ToolBench,
    StationKind::TailorsBench,
    StationKind::ArmorBench,
    StationKind::MetalworkBench,
    StationKind::BuildersBench,
    StationKind::Press,
    StationKind::CompostBin,
    StationKind::OilRefinery,
    StationKind::TrainYard,
    StationKind::ElectricKiln,
    StationKind::ElectricFurnace,
    StationKind::ElectricMetalworkBench,
    StationKind::ElectricStove,
    StationKind::ElectricSluice,
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StationSpec {
    pub kind: StationKind,
    pub max_level: u8,
    pub requires_fuel: bool,
    pub requires_electricity: bool,
    pub active_power_watts: f32,
    pub base_bench_tier: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StationUpgradeCost {
    pub target_level: u8,
    pub inputs: &'static [Ingredient],
    pub tc_cost: u32,
    pub coin_copper_cost: u64,
    pub bench_tier_unlock: u32,
}

const fn ing(item: ItemId, qty: u32) -> Ingredient {
    Ingredient { item, qty }
}

pub const fn station_spec(kind: StationKind) -> StationSpec {
    let active_power_watts = match kind {
        StationKind::ElectricKiln
        | StationKind::ElectricStove
        | StationKind::ElectricFurnace
        | StationKind::ElectricMetalworkBench => 6.0,
        StationKind::ElectricSluice | StationKind::OilRefinery => 8.0,
        _ => 0.0,
    };
    StationSpec {
        kind,
        max_level: kind.max_level(),
        requires_fuel: kind.requires_fuel(),
        requires_electricity: kind.requires_electricity(),
        active_power_watts,
        base_bench_tier: kind.score_tier(),
    }
}

const PORTAL_L2_IN: &[Ingredient] = &[ing(ItemId::Amethyst, 1)];
const PORTAL_L3_IN: &[Ingredient] = &[ing(ItemId::Sapphire, 1)];
const PORTAL_L4_IN: &[Ingredient] = &[ing(ItemId::Emerald, 1)];
const PORTAL_L5_IN: &[Ingredient] = &[ing(ItemId::Ruby, 1)];
const PORTAL_L6_IN: &[Ingredient] = &[ing(ItemId::Diamond, 1)];
const WB_L2_IN: &[Ingredient] = &[ing(ItemId::Stone, 5)];
const WB_L3_IN: &[Ingredient] = &[ing(ItemId::BronzeIngot, 5)];
const WB_L4_IN: &[Ingredient] = &[ing(ItemId::SteelIngot, 5)];
const CB_L2_IN: &[Ingredient] = &[ing(ItemId::BronzeIngot, 3), ing(ItemId::Linen, 2)];
const CB_L3_IN: &[Ingredient] = &[ing(ItemId::SteelIngot, 5), ing(ItemId::Epoxy, 2)];
const CB_L4_IN: &[Ingredient] = &[
    ing(ItemId::TitaniumIngot, 3),
    ing(ItemId::CarbonFiberSheet, 2),
];
const TB_L2_IN: &[Ingredient] = &[ing(ItemId::CopperIngot, 3), ing(ItemId::TinIngot, 2)];
const TB_L3_IN: &[Ingredient] = &[ing(ItemId::IronIngot, 5)];
const TB_L4_IN: &[Ingredient] = &[ing(ItemId::SteelIngot, 5), ing(ItemId::TitaniumIngot, 1)];
const MW_L2_IN: &[Ingredient] = &[ing(ItemId::SteelIngot, 5)];
const BB_L2_IN: &[Ingredient] = &[ing(ItemId::SteelIngot, 3), ing(ItemId::Marble, 3)];

pub const fn station_upgrade_cost(
    kind: StationKind,
    current_level: u8,
) -> Option<StationUpgradeCost> {
    match (kind, current_level) {
        // Spawn Portal Lv1 -> Lv6 (Amethyst -> Sapphire -> Emerald -> Ruby -> Diamond + TC)
        (StationKind::Portal, 1) => Some(StationUpgradeCost {
            target_level: 2,
            inputs: PORTAL_L2_IN,
            tc_cost: 20,
            coin_copper_cost: 0,
            bench_tier_unlock: 2,
        }),
        (StationKind::Portal, 2) => Some(StationUpgradeCost {
            target_level: 3,
            inputs: PORTAL_L3_IN,
            tc_cost: 40,
            coin_copper_cost: 0,
            bench_tier_unlock: 3,
        }),
        (StationKind::Portal, 3) => Some(StationUpgradeCost {
            target_level: 4,
            inputs: PORTAL_L4_IN,
            tc_cost: 60,
            coin_copper_cost: 0,
            bench_tier_unlock: 4,
        }),
        (StationKind::Portal, 4) => Some(StationUpgradeCost {
            target_level: 5,
            inputs: PORTAL_L5_IN,
            tc_cost: 80,
            coin_copper_cost: 0,
            bench_tier_unlock: 5,
        }),
        (StationKind::Portal, 5) => Some(StationUpgradeCost {
            target_level: 6,
            inputs: PORTAL_L6_IN,
            tc_cost: 100,
            coin_copper_cost: 0,
            bench_tier_unlock: 8,
        }),
        // Workbench Lv1 -> Lv4
        (StationKind::Workbench, 1) => Some(StationUpgradeCost {
            target_level: 2,
            inputs: WB_L2_IN,
            tc_cost: 0,
            coin_copper_cost: 0,
            bench_tier_unlock: 2,
        }),
        (StationKind::Workbench, 2) => Some(StationUpgradeCost {
            target_level: 3,
            inputs: WB_L3_IN,
            tc_cost: 0,
            coin_copper_cost: 0,
            bench_tier_unlock: 3,
        }),
        (StationKind::Workbench, 3) => Some(StationUpgradeCost {
            target_level: 4,
            inputs: WB_L4_IN,
            tc_cost: 0,
            coin_copper_cost: 0,
            bench_tier_unlock: 5,
        }),
        // Craft Bench Lv1 -> Lv4 (Jetpack unlocked at Lv4)
        (StationKind::CraftBench, 1) => Some(StationUpgradeCost {
            target_level: 2,
            inputs: CB_L2_IN,
            tc_cost: 0,
            coin_copper_cost: 0,
            bench_tier_unlock: 4,
        }),
        (StationKind::CraftBench, 2) => Some(StationUpgradeCost {
            target_level: 3,
            inputs: CB_L3_IN,
            tc_cost: 0,
            coin_copper_cost: 0,
            bench_tier_unlock: 8,
        }),
        (StationKind::CraftBench, 3) => Some(StationUpgradeCost {
            target_level: 4,
            inputs: CB_L4_IN,
            tc_cost: 0,
            coin_copper_cost: 0,
            bench_tier_unlock: 10,
        }),
        // Tool Bench Lv1 -> Lv4
        (StationKind::ToolBench, 1) => Some(StationUpgradeCost {
            target_level: 2,
            inputs: TB_L2_IN,
            tc_cost: 0,
            coin_copper_cost: 0,
            bench_tier_unlock: 3,
        }),
        (StationKind::ToolBench, 2) => Some(StationUpgradeCost {
            target_level: 3,
            inputs: TB_L3_IN,
            tc_cost: 0,
            coin_copper_cost: 0,
            bench_tier_unlock: 5,
        }),
        (StationKind::ToolBench, 3) => Some(StationUpgradeCost {
            target_level: 4,
            inputs: TB_L4_IN,
            tc_cost: 0,
            coin_copper_cost: 0,
            bench_tier_unlock: 9,
        }),
        // Metalwork Bench Lv1 -> Lv2
        (StationKind::MetalworkBench, 1) => Some(StationUpgradeCost {
            target_level: 2,
            inputs: MW_L2_IN,
            tc_cost: 0,
            coin_copper_cost: 0,
            bench_tier_unlock: 6,
        }),
        // Builder's Bench Lv1 -> Lv2
        (StationKind::BuildersBench, 1) => Some(StationUpgradeCost {
            target_level: 2,
            inputs: BB_L2_IN,
            tc_cost: 0,
            coin_copper_cost: 0,
            bench_tier_unlock: 5,
        }),
        // Trade Portal Lv1 -> Lv6 (coins in copper units: 1 Gold, 5 Gold, 25 Gold, 1 Plat, 5 Plat)
        (StationKind::TradePortal, 1) => Some(StationUpgradeCost {
            target_level: 2,
            inputs: &[],
            tc_cost: 0,
            coin_copper_cost: 100,
            bench_tier_unlock: 6,
        }),
        (StationKind::TradePortal, 2) => Some(StationUpgradeCost {
            target_level: 3,
            inputs: &[],
            tc_cost: 0,
            coin_copper_cost: 500,
            bench_tier_unlock: 6,
        }),
        (StationKind::TradePortal, 3) => Some(StationUpgradeCost {
            target_level: 4,
            inputs: &[],
            tc_cost: 0,
            coin_copper_cost: 2_500,
            bench_tier_unlock: 7,
        }),
        (StationKind::TradePortal, 4) => Some(StationUpgradeCost {
            target_level: 5,
            inputs: &[],
            tc_cost: 0,
            coin_copper_cost: 10_000,
            bench_tier_unlock: 8,
        }),
        (StationKind::TradePortal, 5) => Some(StationUpgradeCost {
            target_level: 6,
            inputs: &[],
            tc_cost: 0,
            coin_copper_cost: 50_000,
            bench_tier_unlock: 9,
        }),
        _ => None,
    }
}

pub fn compute_bench_tier(kind: StationKind, level: u8) -> u32 {
    let tier = match kind {
        StationKind::Portal => match level {
            0 | 1 => 0,
            2 => 2,
            3 => 3,
            4 => 4,
            5 => 5,
            _ => 8,
        },
        StationKind::Workbench => match level {
            0 | 1 => 1,
            2 => 2,
            3 => 3,
            _ => 5,
        },
        StationKind::CraftBench => match level {
            0 | 1 => 2,
            2 => 4,
            3 => 8,
            _ => 10,
        },
        StationKind::ToolBench => match level {
            0 | 1 => 2,
            2 => 3,
            3 => 5,
            _ => 9,
        },
        StationKind::MetalworkBench => {
            if level >= 2 {
                6
            } else {
                4
            }
        }
        StationKind::BuildersBench => {
            if level >= 2 {
                5
            } else {
                3
            }
        }
        StationKind::TradePortal => match level {
            0..=3 => 6,
            4 => 7,
            5 => 8,
            _ => 9,
        },
        other => other.score_tier(),
    };
    tier.min(MAX_BENCH_TIER)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActiveCraftJob {
    pub recipe_id: String,
    pub owner: BlockheadId,
    pub total_secs: f32,
    pub remaining_secs: f32,
    #[serde(default)]
    pub paused_no_power: bool,
    #[serde(default)]
    pub paused_no_fuel: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedStationCraft {
    pub recipe_id: String,
    pub owner: BlockheadId,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StationState {
    pub kind: StationKind,
    pub level: u8,
    #[serde(default)]
    pub fuel_units: f32,
    #[serde(default)]
    pub active_job: Option<ActiveCraftJob>,
    #[serde(default)]
    pub queue: VecDeque<QueuedStationCraft>,
    #[serde(default)]
    pub completed_outputs: Vec<ItemStack>,
    #[serde(default)]
    pub sluice_counter: u32,
}

impl StationState {
    pub fn new(kind: StationKind) -> Self {
        Self {
            kind,
            level: 1,
            fuel_units: 0.0,
            active_job: None,
            queue: VecDeque::new(),
            completed_outputs: Vec::new(),
            sluice_counter: 0,
        }
    }

    pub fn with_level(kind: StationKind, level: u8) -> Self {
        let mut st = Self::new(kind);
        st.level = level.clamp(1, kind.max_level());
        st
    }

    pub fn is_drawing_power(&self) -> bool {
        self.kind.requires_electricity() && self.active_job.is_some()
    }

    pub fn push_completed_output(&mut self, item: ItemId, qty: u32) -> u32 {
        let max_stack = item.max_stack().min(MAX_STACK_SIZE);
        let mut remaining = qty;
        if item.max_durability().is_none() && max_stack > 1 {
            for stack in &mut self.completed_outputs {
                if stack.item == item && stack.qty < max_stack {
                    let space = (max_stack - stack.qty) as u32;
                    let add = remaining.min(space);
                    stack.qty += add as u16;
                    remaining -= add;
                    if remaining == 0 {
                        return 0;
                    }
                }
            }
        }
        while remaining > 0 && self.completed_outputs.len() < MAX_STATION_OUTPUT_SLOTS {
            let take = remaining.min(max_stack as u32) as u16;
            self.completed_outputs.push(ItemStack::new(item, take));
            remaining -= take as u32;
        }
        remaining
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpgradeView {
    pub target_level: u8,
    pub ingredients: Vec<IngredientView>,
    pub tc_cost: u32,
    pub coin_copper_cost: u64,
    pub can_upgrade: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StationSnapshot {
    pub pos: TilePos,
    pub kind: StationKind,
    pub level: u8,
    pub max_level: u8,
    pub requires_fuel: bool,
    pub fuel_units: f32,
    pub requires_electricity: bool,
    pub powered: bool,
    pub active_job: Option<ActiveCraftJob>,
    pub queue_len: usize,
    pub completed_outputs: Vec<ItemStack>,
    pub upgrade: Option<UpgradeView>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChestKind {
    Wooden,
    Gold,
    Treasure,
    Portal,
}

impl ChestKind {
    pub const fn from_tile(tile: TileId) -> Option<Self> {
        match tile {
            TileId::WoodChest => Some(Self::Wooden),
            TileId::GoldChest => Some(Self::Gold),
            TileId::TreasureChest => Some(Self::Treasure),
            TileId::PortalChest => Some(Self::Portal),
            _ => None,
        }
    }

    pub const fn capacity(self) -> usize {
        match self {
            Self::Gold => GOLD_CHEST_SLOTS,
            Self::Wooden | Self::Treasure | Self::Portal => CHEST_SLOTS,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChestState {
    pub kind: ChestKind,
    pub slots: Vec<Option<ItemStack>>,
}

impl Default for ChestState {
    fn default() -> Self {
        Self::new(ChestKind::Portal)
    }
}

impl ChestState {
    pub fn new(kind: ChestKind) -> Self {
        Self {
            kind,
            slots: vec![None; kind.capacity()],
        }
    }

    pub fn from_stacks(kind: ChestKind, stacks: Vec<ItemStack>) -> Self {
        let mut chest = Self::new(kind);
        for stack in stacks {
            let _ = chest.add_stack(stack);
        }
        chest
    }

    pub fn iter(&self) -> impl Iterator<Item = &ItemStack> {
        self.slots.iter().filter_map(Option::as_ref)
    }

    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    pub fn add_stack(&mut self, mut stack: ItemStack) -> Option<ItemStack> {
        if stack.qty == 0 {
            return None;
        }
        let max_stack = stack.item.max_stack().min(MAX_STACK_SIZE);
        if stack.durability.is_none() && max_stack > 1 {
            for existing in self.slots.iter_mut().flatten() {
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
        for slot in &mut self.slots {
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

    pub fn drain_all(&mut self) -> Vec<ItemStack> {
        let mut drained = Vec::new();
        for slot in &mut self.slots {
            if let Some(stack) = slot.take() {
                drained.push(stack);
            }
        }
        drained
    }

    pub fn snapshot(&self, pos: TilePos, is_portal_chest: bool) -> ChestSnapshot {
        let slots = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(slot, maybe)| {
                let stack = (*maybe)?;
                Some(ChestSlotView {
                    slot,
                    item: stack.item,
                    qty: stack.qty,
                    durability: stack.durability,
                    max_durability: stack.item.max_durability(),
                })
            })
            .collect();
        ChestSnapshot {
            pos,
            kind: self.kind,
            capacity: self.slots.len(),
            is_portal_chest,
            slots,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChestSlotView {
    pub slot: usize,
    pub item: ItemId,
    pub qty: u16,
    pub durability: Option<u16>,
    pub max_durability: Option<u16>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChestSnapshot {
    pub pos: TilePos,
    pub kind: ChestKind,
    pub capacity: usize,
    pub is_portal_chest: bool,
    pub slots: Vec<ChestSlotView>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageError {
    NoActiveChest,
    InvalidSlot,
    EmptySlot,
    ZeroQuantity,
    ChestFull,
    InventoryFull,
    OutOfReach,
    BlockheadUnavailable,
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoActiveChest => write!(f, "no active chest is open"),
            Self::InvalidSlot => write!(f, "invalid storage slot index"),
            Self::EmptySlot => write!(f, "storage slot is empty"),
            Self::ZeroQuantity => write!(f, "transfer quantity must be at least 1"),
            Self::ChestFull => write!(f, "chest has no space for this item"),
            Self::InventoryFull => write!(f, "inventory has no space for this item"),
            Self::OutOfReach => write!(f, "storage container is out of reach"),
            Self::BlockheadUnavailable => write!(f, "blockhead cannot transfer items right now"),
        }
    }
}

impl std::error::Error for StorageError {}
