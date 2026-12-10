use serde::{Deserialize, Serialize};

use crate::crafting::{ChestSnapshot, CoinBreakdown, RecipeView, StationSnapshot, TradeSnapshot};
use crate::ids::{Biome, BlockheadId, CreatureKind, ItemId, StationKind, TilePos, VehicleId};
use crate::power::VehicleKind;

pub const DAY_DURATION_SECS: f32 = 180.0;
pub const MAX_STACK_SIZE: u16 = 99;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoodEffect {
    pub hunger: f32,
    pub health: f32,
    pub happiness: f32,
    pub energy: f32,
    pub warmth: f32,
    pub oxygen: f32,
    pub speed_buff_secs: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeatSource {
    pub radius: f32,
    pub delta_temp_c: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ThermalModifier {
    pub cold_insulation: f32,
    pub heat_cooling: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileDrop {
    pub item: ItemId,
    pub qty: u32,
}

impl TileDrop {
    pub const fn new(item: ItemId, qty: u32) -> Self {
        Self { item, qty }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    Pickaxe,
    Spade,
    Axe,
    Machete,
    Crowbar,
    Sword,
    Spear,
    Bow,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToolSpec {
    pub kind: ToolKind,
    pub mining_speed: f32,
    pub attack_damage: f32,
    pub max_durability: u16,
    pub ore_yield_multiplier: u32,
    pub foliage_yield_multiplier: u32,
    pub gold_bonus_drops: bool,
    pub attack_reach_tiles: u8,
    pub requires_ammo: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EquipSlot {
    Head,
    Torso,
    Legs,
    Feet,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArmorSpec {
    pub slot: EquipSlot,
    pub defense: f32,
    pub thermal: ThermalModifier,
    pub max_durability: Option<u16>,
    pub move_speed_mult: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemStack {
    pub item: ItemId,
    pub qty: u16,
    pub durability: Option<u16>,
}

impl ItemStack {
    pub fn new(item: ItemId, qty: u16) -> Self {
        let max_d = item.max_durability();
        let clamped_qty = if max_d.is_some() || item.max_stack() == 1 {
            1
        } else {
            qty.clamp(1, item.max_stack().min(MAX_STACK_SIZE))
        };
        Self {
            item,
            qty: clamped_qty,
            durability: max_d,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct DoorState {
    pub open: bool,
    pub manual_open: bool,
    pub auto_close_timer: f32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ManualInput {
    pub dx: f32,
    pub dy: f32,
    pub jump: bool,
    pub fly_up: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TapMode {
    Action,
    Place,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DamageSource {
    Creature(CreatureKind),
    Drowning,
    Asphyxiation,
    Starvation,
    Freezing,
    Heatstroke,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MeditationDrop {
    TimeCrystals { amount: u32 },
    Item { item: ItemId, qty: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DomainEvent {
    WorldStarted { seed: u32 },
    WorldLoaded,
    NewDay { day: u32 },
    BlockheadWarped { blockhead_id: BlockheadId, name: String },
    BlockheadWoke { blockhead_id: BlockheadId },
    BlockheadDying { blockhead_id: BlockheadId },
    BlockheadRevived { blockhead_id: BlockheadId },
    BlockheadRegenerating { blockhead_id: BlockheadId },
    BlockheadRegenerated { blockhead_id: BlockheadId },
    BlockheadExhausted { blockhead_id: BlockheadId },
    MeditationReward { blockhead_id: BlockheadId, reward: MeditationDrop },
    ToolBroken { blockhead_id: BlockheadId, item: ItemId },
    FoodConsumed { blockhead_id: BlockheadId, item: ItemId },
    EquipmentChanged { blockhead_id: BlockheadId, slot: EquipSlot, item: Option<ItemId> },
    CraftQueued { blockhead_id: BlockheadId, station: StationKind, recipe_id: String },
    ItemCrafted { blockhead_id: BlockheadId, item: ItemId, qty: u32 },
    StationOpened { blockhead_id: BlockheadId, station: StationKind },
    StationUpgraded { blockhead_id: BlockheadId, station: StationKind, level: u8 },
    BlockheadTeleported { blockhead_id: BlockheadId, from: TilePos, to: TilePos },
    ChestTransferred { blockhead_id: BlockheadId, pos: TilePos, item: ItemId, qty: u32, to_chest: bool },
    PortalChestsConverted { count: u32 },
    TradeExecuted { blockhead_id: BlockheadId, item: ItemId, qty: u32, bought: bool, copper_total: u64 },
    SluiceExtracted { pos: TilePos, item: ItemId, qty: u32 },
    DoorToggled { pos: TilePos, open: bool },
    ActionQueueFull { blockhead_id: BlockheadId },
    TargetUnreachable { blockhead_id: BlockheadId },
    InventoryFull { blockhead_id: BlockheadId },
    CreatureDefeated { blockhead_id: BlockheadId, creature: CreatureKind },
    BlockheadHurt { blockhead_id: BlockheadId, source: DamageSource },
    RelicDiscovered { item: ItemId },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundCue {
    Step,
    Swim,
    Splash,
    MineWood,
    MineStone,
    Break,
    ToolBreak,
    Place,
    DoorOpen,
    Craft,
    Eat,
    Sleep,
    Meditate,
    MeditationReward,
    Warp,
    HitMob,
    Hurt,
    Dying,
    Revive,
    Coin,
    Elevator,
    Train,
    Jetpack,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Particle {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub life: f32,
    pub max_life: f32,
    pub color: [f32; 3],
    pub size: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunCounters {
    pub days_survived: u32,
    pub blocks_mined: u32,
    pub ores_smelted: u32,
    pub items_crafted: u32,
    pub deepest_depth: u32,
    pub mobs_defeated: u32,
    pub bench_tier: u32,
}

impl Default for RunCounters {
    fn default() -> Self {
        Self {
            days_survived: 1,
            blocks_mined: 0,
            ores_smelted: 0,
            items_crafted: 0,
            deepest_depth: 0,
            mobs_defeated: 0,
            bench_tier: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Season {
    Spring,
    Summer,
    Autumn,
    Winter,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InventorySlotView {
    pub slot: usize,
    pub item: ItemId,
    pub qty: u16,
    pub durability: Option<u16>,
    pub max_durability: Option<u16>,
    pub placeable: bool,
    pub edible: bool,
    pub equippable: bool,
    pub selected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EquipmentSlotView {
    pub slot: EquipSlot,
    pub item: ItemId,
    pub durability: Option<u16>,
    pub max_durability: Option<u16>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct PowerHudSummary {
    pub generation_w: f32,
    pub demand_w: f32,
    pub stored_energy: f32,
    pub stored_capacity: f32,
    pub active_station_powered: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SteamGeneratorHudView {
    pub x: i32,
    pub y: i32,
    pub coal: u16,
    pub charcoal: u16,
    pub oil: u16,
    pub is_running: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VehicleHudView {
    pub id: VehicleId,
    pub kind: VehicleKind,
    pub fuel: f32,
    pub max_fuel: f32,
    pub passenger_cars: u8,
    pub freight_cars: u8,
    pub rider_count: usize,
    #[serde(default)]
    pub cargo_slots: Vec<Option<ItemStack>>,
    #[serde(default)]
    pub cargo_capacity: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockheadHudView {
    pub id: BlockheadId,
    pub name: String,
    pub style_seed: u32,
    pub activity: crate::entities::ActivityState,
    pub stats: crate::entities::SurvivalStats,
    pub queue_len: usize,
    pub work_progress: f32,
    pub jetpack_fuel: f32,
    pub jetpack_equipped: bool,
    pub jetpack_max_fuel: f32,
    pub vehicle_kind: Option<VehicleKind>,
    pub armor_defense: f32,
    pub x: f32,
    pub y: f32,
    pub biome: Biome,
    pub depth_m: i32,
    pub selected_slot: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HudSnapshot {
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub is_daytime: bool,
    pub time_scale: f32,
    pub season: Season,
    pub biome: Biome,
    pub depth_m: i32,
    pub active_blockhead: usize,
    pub blockheads: Vec<BlockheadHudView>,
    pub time_crystals: u32,
    pub can_warp_more: bool,
    pub next_warp_tc_cost: Option<u32>,
    pub active_station: Option<StationKind>,
    pub active_station_level: u8,
    pub active_station_state: Option<StationSnapshot>,
    pub active_chest: Option<ChestSnapshot>,
    pub trade_snapshot: Option<TradeSnapshot>,
    pub power_summary: PowerHudSummary,
    #[serde(default)]
    pub nearby_steam_generator: Option<SteamGeneratorHudView>,
    pub active_vehicle: Option<VehicleHudView>,
    #[serde(default)]
    pub nearby_vehicle: Option<VehicleHudView>,
    pub coin_wallet: CoinBreakdown,
    pub portal_destinations: Vec<TilePos>,
    pub equipment: Vec<EquipmentSlotView>,
    pub recipes: Vec<RecipeView>,
    pub inventory: Vec<InventorySlotView>,
    pub selected_slot: Option<usize>,
    pub counters: RunCounters,
    pub custom_rules_enabled: bool,
    pub ranked_eligible: bool,
    pub score_preview: Option<u32>,
    pub world_width: usize,
    pub world_height: usize,
    pub camera_x: f32,
    pub camera_y: f32,
    pub zoom: f32,
    pub recent_events: Vec<DomainEvent>,
}
