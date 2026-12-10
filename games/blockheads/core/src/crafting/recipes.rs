use std::fmt;

use serde::{Deserialize, Serialize};

use crate::ids::{ItemId, StationKind, TileId, TilePos};
use crate::types::TileDrop;
use crate::world::splitmix32;

pub const V16_CRAFT_SPEED_MULT: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ingredient {
    pub item: ItemId,
    pub qty: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct Recipe {
    pub id: &'static str,
    pub station: StationKind,
    pub min_station_level: u8,
    pub output: ItemId,
    pub output_qty: u32,
    pub inputs: &'static [Ingredient],
    pub returned_items: &'static [Ingredient],
    pub tc_cost: u32,
    pub fuel_cost: f32,
    pub requires_electricity: bool,
    pub base_craft_secs: f32,
    pub bench_tier_unlock: u32,
    pub is_smelt: bool,
    pub is_sluice: bool,
    pub disabled_under_custom_rules: bool,
}

impl Recipe {
    pub const fn effective_craft_secs(&self) -> f32 {
        self.base_craft_secs / V16_CRAFT_SPEED_MULT
    }

    pub fn instant_tc_cost(remaining_secs: f32) -> u32 {
        (remaining_secs.max(0.0) / 6.0).ceil().max(1.0) as u32
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CraftStatus {
    Queued {
        remaining_secs: f32,
        queue_position: usize,
    },
    Completed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CraftOutcome {
    pub recipe_id: String,
    pub output: ItemId,
    pub qty: u32,
    pub returned_items: Vec<Ingredient>,
    pub is_smelt: bool,
    pub bench_tier_unlock: u32,
    pub status: CraftStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CraftError {
    UnknownRecipe,
    WrongStation {
        required: StationKind,
        active: Option<StationKind>,
    },
    StationOutOfRange,
    StationLevelTooLow {
        required: u8,
        current: u8,
    },
    MissingIngredient {
        item: ItemId,
        required: u32,
        have: u32,
    },
    InsufficientTimeCrystals {
        required: u32,
        have: u32,
    },
    InsufficientCoins {
        required_copper: u64,
        have_copper: u64,
    },
    InsufficientFuel {
        required_units: u32,
    },
    InsufficientPower,
    DisabledByCustomRules,
    StationQueueFull,
    NoActiveCraftJob,
    AlreadyAtMaxLevel,
    NotUpgradable,
    InvalidPortalTarget,
    InventoryFull,
    BlockheadUnavailable,
}

impl fmt::Display for CraftError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownRecipe => write!(f, "unknown recipe"),
            Self::WrongStation { required, active } => {
                write!(f, "recipe requires {required:?}, active station is {active:?}")
            }
            Self::StationOutOfRange => write!(f, "active station is out of reach or removed"),
            Self::StationLevelTooLow { required, current } => {
                write!(f, "station level {current} is below required level {required}")
            }
            Self::MissingIngredient {
                item,
                required,
                have,
            } => write!(f, "missing {item:?}: need {required}, have {have}"),
            Self::InsufficientTimeCrystals { required, have } => {
                write!(f, "need {required} time crystals, have {have}")
            }
            Self::InsufficientCoins {
                required_copper,
                have_copper,
            } => write!(f, "need {required_copper} copper coins, have {have_copper}"),
            Self::InsufficientFuel { required_units } => {
                write!(f, "station requires {required_units} fuel units")
            }
            Self::InsufficientPower => write!(f, "station requires electricity"),
            Self::DisabledByCustomRules => write!(f, "recipe is disabled under custom rules"),
            Self::StationQueueFull => write!(f, "station crafting queue is full"),
            Self::NoActiveCraftJob => write!(f, "station has no active craft job"),
            Self::AlreadyAtMaxLevel => write!(f, "station is already at maximum level"),
            Self::NotUpgradable => write!(f, "station cannot be upgraded"),
            Self::InvalidPortalTarget => write!(f, "invalid destination portal"),
            Self::InventoryFull => write!(f, "inventory is full"),
            Self::BlockheadUnavailable => write!(f, "blockhead cannot craft in current state"),
        }
    }
}

impl std::error::Error for CraftError {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IngredientView {
    pub item: ItemId,
    pub need: u32,
    pub have: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecipeView {
    pub id: String,
    pub station: StationKind,
    pub min_station_level: u8,
    pub output: ItemId,
    pub output_qty: u32,
    pub craft_secs: f32,
    pub tc_cost: u32,
    pub fuel_cost: f32,
    pub requires_electricity: bool,
    pub returned_items: Vec<Ingredient>,
    pub can_craft: bool,
    pub ingredients: Vec<IngredientView>,
}

const fn ing(item: ItemId, qty: u32) -> Ingredient {
    Ingredient { item, qty }
}

const EMPTY_INGS: &[Ingredient] = &[];
const RETURN_BUCKET: &[Ingredient] = &[ing(ItemId::EmptyBucket, 1)];

const fn out(item: ItemId, qty: u32) -> Ingredient {
    Ingredient { item, qty }
}

const fn std_recipe(
    id: &'static str,
    station: StationKind,
    min_station_level: u8,
    output: Ingredient,
    inputs: &'static [Ingredient],
    base_craft_secs: f32,
    bench_tier_unlock: u32,
) -> Recipe {
    Recipe {
        id,
        station,
        min_station_level,
        output: output.item,
        output_qty: output.qty,
        inputs,
        returned_items: EMPTY_INGS,
        tc_cost: 0,
        fuel_cost: 0.0,
        requires_electricity: station.requires_electricity(),
        base_craft_secs,
        bench_tier_unlock,
        is_smelt: false,
        is_sluice: false,
        disabled_under_custom_rules: false,
    }
}

const fn fuel_recipe(
    id: &'static str,
    station: StationKind,
    output: Ingredient,
    inputs: &'static [Ingredient],
    fuel_cost: f32,
    base_craft_secs: f32,
    bench_tier_unlock: u32,
) -> Recipe {
    Recipe {
        id,
        station,
        min_station_level: 1,
        output: output.item,
        output_qty: output.qty,
        inputs,
        returned_items: EMPTY_INGS,
        tc_cost: 0,
        fuel_cost,
        requires_electricity: false,
        base_craft_secs,
        bench_tier_unlock,
        is_smelt: false,
        is_sluice: false,
        disabled_under_custom_rules: false,
    }
}

const fn electric_recipe(
    id: &'static str,
    station: StationKind,
    output: Ingredient,
    inputs: &'static [Ingredient],
    base_craft_secs: f32,
    bench_tier_unlock: u32,
    is_smelt: bool,
) -> Recipe {
    Recipe {
        id,
        station,
        min_station_level: 1,
        output: output.item,
        output_qty: output.qty,
        inputs,
        returned_items: EMPTY_INGS,
        tc_cost: 0,
        fuel_cost: 0.0,
        requires_electricity: true,
        base_craft_secs,
        bench_tier_unlock,
        is_smelt,
        is_sluice: false,
        disabled_under_custom_rules: false,
    }
}

const fn as_smelt(mut r: Recipe) -> Recipe {
    r.is_smelt = true;
    r
}

pub const RECIPES: &[Recipe] = &[
    // =========================================================================
    // 1. PORTAL (Lv1 - Lv6)
    // =========================================================================
    std_recipe("portal_workbench", StationKind::Portal, 1, out(ItemId::Workbench, 1), &[ing(ItemId::Dirt, 1)], 2.0, 1),
    std_recipe("portal_torch", StationKind::Portal, 1, out(ItemId::Torch, 4), &[ing(ItemId::Wood, 1)], 1.6, 0),
    Recipe {
        id: "portal_trade_portal",
        station: StationKind::Portal,
        min_station_level: 1,
        output: ItemId::TradePortal,
        output_qty: 1,
        inputs: &[ing(ItemId::Portal, 1), ing(ItemId::GoldCoin, 1)],
        returned_items: EMPTY_INGS,
        tc_cost: 50,
        fuel_cost: 0.0,
        requires_electricity: false,
        base_craft_secs: 6.0,
        bench_tier_unlock: 6,
        is_smelt: false,
        is_sluice: false,
        disabled_under_custom_rules: false,
    },
    std_recipe("portal_amethyst_pickaxe", StationKind::Portal, 2, out(ItemId::AmethystPickaxe, 1), &[ing(ItemId::Amethyst, 3), ing(ItemId::StonePickaxe, 1)], 4.0, 2),
    std_recipe("portal_sapphire_pickaxe", StationKind::Portal, 3, out(ItemId::SapphirePickaxe, 1), &[ing(ItemId::Sapphire, 3), ing(ItemId::CopperPickaxe, 1)], 4.5, 3),
    std_recipe("portal_emerald_pickaxe", StationKind::Portal, 4, out(ItemId::EmeraldPickaxe, 1), &[ing(ItemId::Emerald, 3), ing(ItemId::BronzePickaxe, 1)], 5.0, 4),
    Recipe {
        id: "portal_portal_chest",
        station: StationKind::Portal,
        min_station_level: 4,
        output: ItemId::PortalChest,
        output_qty: 1,
        inputs: &[ing(ItemId::GoldChest, 1), ing(ItemId::Emerald, 1)],
        returned_items: EMPTY_INGS,
        tc_cost: 20,
        fuel_cost: 0.0,
        requires_electricity: false,
        base_craft_secs: 6.0,
        bench_tier_unlock: 5,
        is_smelt: false,
        is_sluice: false,
        disabled_under_custom_rules: true,
    },
    std_recipe("portal_ruby_pickaxe", StationKind::Portal, 5, out(ItemId::RubyPickaxe, 1), &[ing(ItemId::Ruby, 3), ing(ItemId::IronPickaxe, 1)], 5.5, 6),
    std_recipe("portal_diamond_pickaxe", StationKind::Portal, 6, out(ItemId::DiamondPickaxe, 1), &[ing(ItemId::Diamond, 3), ing(ItemId::SteelPickaxe, 1)], 6.0, 8),
    Recipe {
        id: "portal_golden_bed",
        station: StationKind::Portal,
        min_station_level: 6,
        output: ItemId::GoldenBed,
        output_qty: 1,
        inputs: &[ing(ItemId::GoldBlock, 1), ing(ItemId::Fur, 5)],
        returned_items: EMPTY_INGS,
        tc_cost: 100,
        fuel_cost: 0.0,
        requires_electricity: false,
        base_craft_secs: 8.0,
        bench_tier_unlock: 8,
        is_smelt: false,
        is_sluice: false,
        disabled_under_custom_rules: false,
    },

    // =========================================================================
    // 2. WORKBENCH (Lv1 - Lv4)
    // =========================================================================
    std_recipe("wb_campfire", StationKind::Workbench, 1, out(ItemId::Campfire, 1), &[ing(ItemId::Wood, 3), ing(ItemId::Stone, 3)], 2.4, 1),
    std_recipe("wb_woodwork_bench", StationKind::Workbench, 1, out(ItemId::WoodworkBench, 1), &[ing(ItemId::Wood, 4)], 3.0, 2),
    std_recipe("wb_craft_bench", StationKind::Workbench, 1, out(ItemId::CraftBench, 1), &[ing(ItemId::Wood, 3), ing(ItemId::Flax, 2)], 3.0, 2),
    std_recipe("wb_tool_bench", StationKind::Workbench, 1, out(ItemId::ToolBench, 1), &[ing(ItemId::Wood, 3), ing(ItemId::Stone, 4)], 3.0, 2),
    std_recipe("wb_tailors_bench", StationKind::Workbench, 2, out(ItemId::TailorsBench, 1), &[ing(ItemId::Plank, 4), ing(ItemId::Flax, 3)], 3.5, 3),
    std_recipe("wb_kiln", StationKind::Workbench, 2, out(ItemId::Kiln, 1), &[ing(ItemId::Clay, 4), ing(ItemId::Stone, 4)], 4.0, 3),
    std_recipe("wb_furnace", StationKind::Workbench, 2, out(ItemId::Furnace, 1), &[ing(ItemId::Stone, 8), ing(ItemId::Coal, 2)], 4.0, 4),
    std_recipe("wb_press", StationKind::Workbench, 2, out(ItemId::Press, 1), &[ing(ItemId::Stone, 6), ing(ItemId::Plank, 4)], 4.0, 4),
    std_recipe("wb_compost_bin", StationKind::Workbench, 2, out(ItemId::CompostBin, 1), &[ing(ItemId::Plank, 4), ing(ItemId::Dirt, 4)], 3.0, 2),
    std_recipe("wb_builders_bench", StationKind::Workbench, 2, out(ItemId::BuildersBench, 1), &[ing(ItemId::StoneBrick, 4), ing(ItemId::Plank, 4)], 4.0, 4),
    Recipe {
        id: "wb_secondary_portal",
        station: StationKind::Workbench,
        min_station_level: 2,
        output: ItemId::Portal,
        output_qty: 1,
        inputs: &[ing(ItemId::Stone, 1)],
        returned_items: EMPTY_INGS,
        tc_cost: 100,
        fuel_cost: 0.0,
        requires_electricity: false,
        base_craft_secs: 8.0,
        bench_tier_unlock: 4,
        is_smelt: false,
        is_sluice: false,
        disabled_under_custom_rules: false,
    },
    std_recipe("wb_metalwork_bench", StationKind::Workbench, 3, out(ItemId::MetalworkBench, 1), &[ing(ItemId::BronzeIngot, 4), ing(ItemId::IronIngot, 4)], 5.0, 5),
    std_recipe("wb_armor_bench", StationKind::Workbench, 3, out(ItemId::ArmorBench, 1), &[ing(ItemId::IronIngot, 5), ing(ItemId::Leather, 2)], 5.0, 5),
    std_recipe("wb_train_yard", StationKind::Workbench, 4, out(ItemId::TrainYard, 1), &[ing(ItemId::SteelIngot, 5), ing(ItemId::Plank, 6)], 6.0, 7),
    std_recipe("wb_steam_generator", StationKind::Workbench, 4, out(ItemId::SteamGenerator, 1), &[ing(ItemId::SteamEngine, 1), ing(ItemId::SteelBlock, 1), ing(ItemId::CopperWire, 5)], 6.0, 8),
    std_recipe("wb_flywheel", StationKind::Workbench, 4, out(ItemId::Flywheel, 1), &[ing(ItemId::SteelIngot, 5), ing(ItemId::Magnet, 2), ing(ItemId::CopperWire, 5)], 6.0, 8),
    std_recipe("wb_solar_panel", StationKind::Workbench, 4, out(ItemId::SolarPanel, 1), &[ing(ItemId::SiliconWafer, 4), ing(ItemId::Glass, 2), ing(ItemId::CopperWire, 5)], 6.0, 8),
    std_recipe("wb_electric_kiln", StationKind::Workbench, 4, out(ItemId::ElectricKiln, 1), &[ing(ItemId::Kiln, 1), ing(ItemId::ElectricMotor, 1), ing(ItemId::CopperWire, 5)], 6.0, 8),
    std_recipe("wb_electric_furnace", StationKind::Workbench, 4, out(ItemId::ElectricFurnace, 1), &[ing(ItemId::Furnace, 1), ing(ItemId::ElectricMotor, 1), ing(ItemId::CopperWire, 5)], 6.0, 9),
    std_recipe("wb_electric_metalwork_bench", StationKind::Workbench, 4, out(ItemId::ElectricMetalworkBench, 1), &[ing(ItemId::MetalworkBench, 1), ing(ItemId::ElectricMotor, 1), ing(ItemId::CopperWire, 5)], 6.0, 8),
    std_recipe("wb_electric_stove", StationKind::Workbench, 4, out(ItemId::ElectricStove, 1), &[ing(ItemId::SteelBlock, 1), ing(ItemId::IronPot, 1), ing(ItemId::CopperWire, 5)], 6.0, 8),
    std_recipe("wb_electric_sluice", StationKind::Workbench, 4, out(ItemId::ElectricSluice, 1), &[ing(ItemId::SteelBlock, 1), ing(ItemId::ElectricMotor, 1), ing(ItemId::CopperWire, 5)], 6.0, 9),
    std_recipe("wb_oil_refinery", StationKind::Workbench, 4, out(ItemId::OilRefinery, 1), &[ing(ItemId::SteelBlock, 2), ing(ItemId::ElectricMotor, 1), ing(ItemId::CopperWire, 5)], 6.0, 10),

    // =========================================================================
    // 3. CAMPFIRE (Fuel)
    // =========================================================================
    fuel_recipe("cf_cooked_meat", StationKind::Campfire, out(ItemId::CookedMeat, 1), &[ing(ItemId::RawMeat, 1)], 0.5, 3.0, 1),
    fuel_recipe("cf_cooked_fish", StationKind::Campfire, out(ItemId::CookedFish, 1), &[ing(ItemId::RawFish, 1)], 0.5, 3.0, 1),
    fuel_recipe("cf_fish_curry", StationKind::Campfire, out(ItemId::FishCurry, 1), &[ing(ItemId::RawFish, 1), ing(ItemId::Coconut, 1), ing(ItemId::Carrot, 1)], 0.5, 4.0, 2),
    fuel_recipe("cf_roast_coffee", StationKind::Campfire, out(ItemId::RoastedCoffee, 1), &[ing(ItemId::CoffeeCherry, 2)], 0.5, 3.0, 1),
    Recipe {
        id: "cf_brew_coffee",
        station: StationKind::Campfire,
        min_station_level: 1,
        output: ItemId::CoffeeCup,
        output_qty: 1,
        inputs: &[ing(ItemId::ClayCup, 1), ing(ItemId::RoastedCoffee, 1), ing(ItemId::WaterBucket, 1)],
        returned_items: RETURN_BUCKET,
        tc_cost: 0,
        fuel_cost: 0.5,
        requires_electricity: false,
        base_craft_secs: 3.0,
        bench_tier_unlock: 2,
        is_smelt: false,
        is_sluice: false,
        disabled_under_custom_rules: false,
    },
    as_smelt(fuel_recipe("cf_charcoal", StationKind::Campfire, out(ItemId::Charcoal, 2), &[ing(ItemId::Wood, 2)], 0.5, 3.0, 1)),
    std_recipe("cf_torch", StationKind::Campfire, 1, out(ItemId::Torch, 4), &[ing(ItemId::Stick, 2), ing(ItemId::Charcoal, 1)], 1.6, 1),

    // =========================================================================
    // 4. CRAFT BENCH (Lv1 - Lv4)
    // =========================================================================
    std_recipe("cb_basket", StationKind::CraftBench, 1, out(ItemId::Basket, 1), &[ing(ItemId::Stick, 4)], 2.4, 2),
    std_recipe("cb_string", StationKind::CraftBench, 1, out(ItemId::StringItem, 2), &[ing(ItemId::Flax, 1)], 1.6, 2),
    std_recipe("cb_torch_coal", StationKind::CraftBench, 1, out(ItemId::Torch, 6), &[ing(ItemId::Stick, 2), ing(ItemId::Coal, 1)], 1.6, 2),
    std_recipe("cb_lantern", StationKind::CraftBench, 1, out(ItemId::Lantern, 1), &[ing(ItemId::Glass, 2), ing(ItemId::Torch, 1)], 2.4, 2),
    Recipe {
        id: "cb_clay_mix",
        station: StationKind::CraftBench,
        min_station_level: 1,
        output: ItemId::Clay,
        output_qty: 2,
        inputs: &[ing(ItemId::Dirt, 2), ing(ItemId::WaterBucket, 1)],
        returned_items: RETURN_BUCKET,
        tc_cost: 0,
        fuel_cost: 0.0,
        requires_electricity: false,
        base_craft_secs: 2.0,
        bench_tier_unlock: 2,
        is_smelt: false,
        is_sluice: false,
        disabled_under_custom_rules: false,
    },
    Recipe {
        id: "cb_dye",
        station: StationKind::CraftBench,
        min_station_level: 1,
        output: ItemId::Dye,
        output_qty: 2,
        inputs: &[ing(ItemId::Flax, 2), ing(ItemId::WaterBucket, 1)],
        returned_items: RETURN_BUCKET,
        tc_cost: 0,
        fuel_cost: 0.0,
        requires_electricity: false,
        base_craft_secs: 2.0,
        bench_tier_unlock: 2,
        is_smelt: false,
        is_sluice: false,
        disabled_under_custom_rules: false,
    },
    std_recipe("cb_soft_bed", StationKind::CraftBench, 2, out(ItemId::SoftBed, 1), &[ing(ItemId::WoodBed, 1), ing(ItemId::Linen, 3), ing(ItemId::Feather, 4)], 4.0, 4),
    std_recipe("cb_ice_torch", StationKind::CraftBench, 2, out(ItemId::IceTorch, 4), &[ing(ItemId::Stick, 2), ing(ItemId::Ice, 2)], 2.0, 4),
    std_recipe("cb_oil_lantern", StationKind::CraftBench, 2, out(ItemId::OilLantern, 1), &[ing(ItemId::Lantern, 1), ing(ItemId::Oil, 2), ing(ItemId::IronIngot, 1)], 3.0, 4),
    std_recipe("cb_carbon_fiber_wing", StationKind::CraftBench, 3, out(ItemId::CarbonFiberWing, 1), &[ing(ItemId::CarbonFiberSheet, 3), ing(ItemId::TitaniumIngot, 2)], 6.0, 8),
    std_recipe("cb_jetpack_chassis", StationKind::CraftBench, 3, out(ItemId::JetpackChassis, 1), &[ing(ItemId::TitaniumIngot, 4), ing(ItemId::CarbonFiberSheet, 2), ing(ItemId::Epoxy, 2)], 6.0, 8),
    std_recipe("cb_jetpack", StationKind::CraftBench, 4, out(ItemId::Jetpack, 1), &[ing(ItemId::CarbonFiberWing, 2), ing(ItemId::JetpackChassis, 1), ing(ItemId::JetEngine, 2), ing(ItemId::Fuel, 10)], 10.0, 10),

    // =========================================================================
    // 5. WOODWORK BENCH
    // =========================================================================
    std_recipe("ww_stick", StationKind::WoodworkBench, 1, out(ItemId::Stick, 4), &[ing(ItemId::Wood, 1)], 1.2, 2),
    std_recipe("ww_plank", StationKind::WoodworkBench, 1, out(ItemId::Plank, 4), &[ing(ItemId::Wood, 2)], 1.6, 2),
    std_recipe("ww_wood_backwall", StationKind::WoodworkBench, 1, out(ItemId::WoodBackwall, 6), &[ing(ItemId::Plank, 2)], 1.6, 2),
    std_recipe("ww_wood_chest", StationKind::WoodworkBench, 1, out(ItemId::WoodChest, 1), &[ing(ItemId::Plank, 4)], 2.4, 2),
    std_recipe("ww_wood_door", StationKind::WoodworkBench, 1, out(ItemId::WoodDoor, 1), &[ing(ItemId::Plank, 3)], 2.0, 2),
    std_recipe("ww_trapdoor", StationKind::WoodworkBench, 1, out(ItemId::Trapdoor, 1), &[ing(ItemId::Plank, 2)], 2.0, 2),
    std_recipe("ww_wood_bed", StationKind::WoodworkBench, 1, out(ItemId::WoodBed, 1), &[ing(ItemId::Plank, 4), ing(ItemId::Stick, 2)], 3.0, 2),
    std_recipe("ww_ladder", StationKind::WoodworkBench, 1, out(ItemId::Ladder, 6), &[ing(ItemId::Stick, 4)], 1.6, 2),
    std_recipe("ww_wood_platform", StationKind::WoodworkBench, 1, out(ItemId::WoodPlatform, 4), &[ing(ItemId::Plank, 2)], 1.6, 2),
    std_recipe("ww_wooden_boat", StationKind::WoodworkBench, 1, out(ItemId::WoodenBoat, 1), &[ing(ItemId::Plank, 8), ing(ItemId::Stick, 2)], 4.0, 2),

    // =========================================================================
    // 6. KILN (Fuel)
    // =========================================================================
    as_smelt(fuel_recipe("kl_charcoal", StationKind::Kiln, out(ItemId::Charcoal, 3), &[ing(ItemId::Wood, 2)], 1.0, 3.0, 3)),
    as_smelt(fuel_recipe("kl_red_brick", StationKind::Kiln, out(ItemId::RedBrick, 4), &[ing(ItemId::Clay, 4)], 1.0, 3.0, 3)),
    as_smelt(fuel_recipe("kl_glass", StationKind::Kiln, out(ItemId::Glass, 2), &[ing(ItemId::Sand, 2)], 1.0, 3.0, 3)),
    fuel_recipe("kl_glass_window", StationKind::Kiln, out(ItemId::GlassWindow, 4), &[ing(ItemId::Glass, 2), ing(ItemId::Plank, 1)], 1.0, 3.0, 3),
    as_smelt(fuel_recipe("kl_black_glass", StationKind::Kiln, out(ItemId::BlackGlass, 2), &[ing(ItemId::BlackSand, 2)], 1.0, 3.4, 3)),
    fuel_recipe("kl_clay_cup", StationKind::Kiln, out(ItemId::ClayCup, 2), &[ing(ItemId::Clay, 1)], 1.0, 2.4, 3),
    fuel_recipe("kl_stone_brick", StationKind::Kiln, out(ItemId::StoneBrick, 4), &[ing(ItemId::Stone, 4)], 1.0, 3.0, 3),

    // =========================================================================
    // 7. FURNACE (Fuel)
    // =========================================================================
    as_smelt(fuel_recipe("fn_copper_ingot", StationKind::Furnace, out(ItemId::CopperIngot, 1), &[ing(ItemId::CopperOre, 2)], 1.5, 4.0, 4)),
    as_smelt(fuel_recipe("fn_tin_ingot", StationKind::Furnace, out(ItemId::TinIngot, 1), &[ing(ItemId::TinOre, 2)], 1.5, 4.0, 4)),
    as_smelt(fuel_recipe("fn_bronze_ingot", StationKind::Furnace, out(ItemId::BronzeIngot, 2), &[ing(ItemId::CopperIngot, 1), ing(ItemId::TinIngot, 1)], 1.5, 4.5, 4)),
    as_smelt(fuel_recipe("fn_iron_ingot", StationKind::Furnace, out(ItemId::IronIngot, 1), &[ing(ItemId::IronOre, 2)], 1.5, 5.0, 4)),
    as_smelt(fuel_recipe("fn_pig_iron", StationKind::Furnace, out(ItemId::PigIron, 1), &[ing(ItemId::IronOre, 2), ing(ItemId::Coal, 1)], 1.5, 5.0, 4)),
    as_smelt(fuel_recipe("fn_steel_ingot", StationKind::Furnace, out(ItemId::SteelIngot, 1), &[ing(ItemId::IronIngot, 1), ing(ItemId::Coal, 2)], 1.5, 5.5, 5)),
    as_smelt(fuel_recipe("fn_gold_ingot", StationKind::Furnace, out(ItemId::GoldIngot, 1), &[ing(ItemId::GoldOre, 2)], 1.5, 5.5, 5)),
    as_smelt(fuel_recipe("fn_copper_coin", StationKind::Furnace, out(ItemId::CopperCoin, 20), &[ing(ItemId::CopperIngot, 1)], 1.5, 3.0, 4)),
    as_smelt(fuel_recipe("fn_gold_coin", StationKind::Furnace, out(ItemId::GoldCoin, 1), &[ing(ItemId::GoldIngot, 1)], 1.5, 4.0, 5)),
    as_smelt(fuel_recipe("fn_glass", StationKind::Furnace, out(ItemId::Glass, 2), &[ing(ItemId::Sand, 2)], 1.5, 3.0, 4)),

    // =========================================================================
    // 8. TOOL BENCH (Lv1 - Lv4)
    // =========================================================================
    std_recipe("tb_flint_spade", StationKind::ToolBench, 1, out(ItemId::FlintSpade, 1), &[ing(ItemId::Flint, 2), ing(ItemId::Stick, 1)], 2.0, 2),
    std_recipe("tb_stone_spade", StationKind::ToolBench, 1, out(ItemId::StoneSpade, 1), &[ing(ItemId::Stone, 2), ing(ItemId::Stick, 1)], 2.4, 2),
    std_recipe("tb_stone_pickaxe", StationKind::ToolBench, 1, out(ItemId::StonePickaxe, 1), &[ing(ItemId::Stone, 3), ing(ItemId::Stick, 2)], 2.6, 2),
    std_recipe("tb_flint_axe", StationKind::ToolBench, 1, out(ItemId::FlintAxe, 1), &[ing(ItemId::Flint, 2), ing(ItemId::Stick, 1)], 2.0, 2),
    std_recipe("tb_stone_axe", StationKind::ToolBench, 1, out(ItemId::StoneAxe, 1), &[ing(ItemId::Stone, 2), ing(ItemId::Stick, 2)], 2.4, 2),
    std_recipe("tb_flint_machete", StationKind::ToolBench, 1, out(ItemId::FlintMachete, 1), &[ing(ItemId::Flint, 2), ing(ItemId::Stick, 1)], 2.4, 2),
    std_recipe("tb_flint_spear", StationKind::ToolBench, 1, out(ItemId::FlintSpear, 1), &[ing(ItemId::Flint, 1), ing(ItemId::Stick, 2)], 2.4, 2),
    std_recipe("tb_wood_bow", StationKind::ToolBench, 1, out(ItemId::WoodBow, 1), &[ing(ItemId::Stick, 3), ing(ItemId::StringItem, 2)], 3.0, 2),

    std_recipe("tb_tin_spade", StationKind::ToolBench, 2, out(ItemId::TinSpade, 1), &[ing(ItemId::TinIngot, 2), ing(ItemId::Stick, 1)], 3.0, 3),
    std_recipe("tb_copper_spade", StationKind::ToolBench, 2, out(ItemId::CopperSpade, 1), &[ing(ItemId::CopperIngot, 2), ing(ItemId::Stick, 1)], 3.0, 3),
    std_recipe("tb_bronze_spade", StationKind::ToolBench, 2, out(ItemId::BronzeSpade, 1), &[ing(ItemId::BronzeIngot, 2), ing(ItemId::Stick, 1)], 3.2, 3),
    std_recipe("tb_copper_pickaxe", StationKind::ToolBench, 2, out(ItemId::CopperPickaxe, 1), &[ing(ItemId::CopperIngot, 3), ing(ItemId::Stick, 2)], 3.2, 3),
    std_recipe("tb_bronze_pickaxe", StationKind::ToolBench, 2, out(ItemId::BronzePickaxe, 1), &[ing(ItemId::BronzeIngot, 3), ing(ItemId::Stick, 2)], 3.4, 3),
    std_recipe("tb_copper_axe", StationKind::ToolBench, 2, out(ItemId::CopperAxe, 1), &[ing(ItemId::CopperIngot, 2), ing(ItemId::Stick, 2)], 3.2, 3),
    std_recipe("tb_bronze_machete", StationKind::ToolBench, 2, out(ItemId::BronzeMachete, 1), &[ing(ItemId::BronzeIngot, 2), ing(ItemId::Stick, 1)], 3.4, 3),
    std_recipe("tb_copper_sword", StationKind::ToolBench, 2, out(ItemId::CopperSword, 1), &[ing(ItemId::CopperIngot, 2), ing(ItemId::Stick, 1)], 3.2, 3),
    std_recipe("tb_bronze_sword", StationKind::ToolBench, 2, out(ItemId::BronzeSword, 1), &[ing(ItemId::BronzeIngot, 2), ing(ItemId::Stick, 1)], 3.4, 3),
    std_recipe("tb_copper_bow", StationKind::ToolBench, 2, out(ItemId::CopperBow, 1), &[ing(ItemId::CopperIngot, 2), ing(ItemId::StringItem, 2)], 3.4, 3),
    std_recipe("tb_arrow", StationKind::ToolBench, 2, out(ItemId::Arrow, 10), &[ing(ItemId::Stick, 2), ing(ItemId::Flint, 1), ing(ItemId::Feather, 1)], 2.0, 3),

    std_recipe("tb_iron_spade", StationKind::ToolBench, 3, out(ItemId::IronSpade, 1), &[ing(ItemId::IronIngot, 2), ing(ItemId::Stick, 1)], 3.6, 5),
    std_recipe("tb_iron_pickaxe", StationKind::ToolBench, 3, out(ItemId::IronPickaxe, 1), &[ing(ItemId::IronIngot, 3), ing(ItemId::Stick, 2)], 4.0, 5),
    std_recipe("tb_iron_axe", StationKind::ToolBench, 3, out(ItemId::IronAxe, 1), &[ing(ItemId::IronIngot, 2), ing(ItemId::Stick, 2)], 3.8, 5),
    std_recipe("tb_iron_machete", StationKind::ToolBench, 3, out(ItemId::IronMachete, 1), &[ing(ItemId::IronIngot, 2), ing(ItemId::Stick, 1)], 3.8, 5),
    std_recipe("tb_iron_sword", StationKind::ToolBench, 3, out(ItemId::IronSword, 1), &[ing(ItemId::IronIngot, 3), ing(ItemId::Stick, 1)], 4.0, 5),
    std_recipe("tb_gold_spade", StationKind::ToolBench, 3, out(ItemId::GoldSpade, 1), &[ing(ItemId::GoldIngot, 2), ing(ItemId::Stick, 1)], 4.0, 5),
    std_recipe("tb_gold_pickaxe", StationKind::ToolBench, 3, out(ItemId::GoldPickaxe, 1), &[ing(ItemId::GoldIngot, 3), ing(ItemId::Stick, 2)], 4.4, 5),
    std_recipe("tb_gold_bow", StationKind::ToolBench, 3, out(ItemId::GoldBow, 1), &[ing(ItemId::GoldIngot, 2), ing(ItemId::StringItem, 2)], 4.2, 5),
    std_recipe("tb_poison_arrow", StationKind::ToolBench, 3, out(ItemId::PoisonArrow, 10), &[ing(ItemId::Arrow, 10), ing(ItemId::Oil, 1)], 2.4, 5),
    std_recipe("tb_crowbar", StationKind::ToolBench, 3, out(ItemId::Crowbar, 1), &[ing(ItemId::IronIngot, 3)], 3.6, 5),

    std_recipe("tb_steel_spade", StationKind::ToolBench, 4, out(ItemId::SteelSpade, 1), &[ing(ItemId::SteelIngot, 2), ing(ItemId::Stick, 1)], 4.4, 8),
    std_recipe("tb_steel_pickaxe", StationKind::ToolBench, 4, out(ItemId::SteelPickaxe, 1), &[ing(ItemId::SteelIngot, 3), ing(ItemId::Stick, 2)], 4.8, 8),
    std_recipe("tb_steel_axe", StationKind::ToolBench, 4, out(ItemId::SteelAxe, 1), &[ing(ItemId::SteelIngot, 2), ing(ItemId::Stick, 2)], 4.6, 8),
    std_recipe("tb_steel_machete", StationKind::ToolBench, 4, out(ItemId::SteelMachete, 1), &[ing(ItemId::SteelIngot, 2), ing(ItemId::Stick, 1)], 4.6, 8),
    std_recipe("tb_steel_sword", StationKind::ToolBench, 4, out(ItemId::SteelSword, 1), &[ing(ItemId::SteelIngot, 3), ing(ItemId::Stick, 1)], 4.8, 8),
    std_recipe("tb_titanium_spade", StationKind::ToolBench, 4, out(ItemId::TitaniumSpade, 1), &[ing(ItemId::TitaniumIngot, 2), ing(ItemId::Stick, 1)], 5.2, 9),
    std_recipe("tb_titanium_pickaxe", StationKind::ToolBench, 4, out(ItemId::TitaniumPickaxe, 1), &[ing(ItemId::TitaniumIngot, 3), ing(ItemId::Stick, 2)], 5.6, 9),
    std_recipe("tb_titanium_axe", StationKind::ToolBench, 4, out(ItemId::TitaniumAxe, 1), &[ing(ItemId::TitaniumIngot, 2), ing(ItemId::Stick, 2)], 5.4, 9),
    std_recipe("tb_titanium_sword", StationKind::ToolBench, 4, out(ItemId::TitaniumSword, 1), &[ing(ItemId::TitaniumIngot, 3), ing(ItemId::Stick, 1)], 5.6, 9),

    // =========================================================================
    // 9. TAILOR'S BENCH
    // =========================================================================
    std_recipe("tl_linen", StationKind::TailorsBench, 1, out(ItemId::Linen, 2), &[ing(ItemId::Flax, 3)], 2.0, 3),
    std_recipe("tl_leather", StationKind::TailorsBench, 1, out(ItemId::Leather, 1), &[ing(ItemId::Fur, 2)], 2.4, 3),
    std_recipe("tl_linen_cap", StationKind::TailorsBench, 1, out(ItemId::LinenCap, 1), &[ing(ItemId::Linen, 2)], 2.6, 3),
    std_recipe("tl_linen_tunic", StationKind::TailorsBench, 1, out(ItemId::LinenTunic, 1), &[ing(ItemId::Linen, 3)], 3.0, 3),
    std_recipe("tl_linen_pants", StationKind::TailorsBench, 1, out(ItemId::LinenPants, 1), &[ing(ItemId::Linen, 3)], 3.0, 3),
    std_recipe("tl_leather_jacket", StationKind::TailorsBench, 1, out(ItemId::LeatherJacket, 1), &[ing(ItemId::Leather, 4)], 3.6, 3),
    std_recipe("tl_leather_pants", StationKind::TailorsBench, 1, out(ItemId::LeatherPants, 1), &[ing(ItemId::Leather, 3)], 3.4, 3),
    std_recipe("tl_leather_boots", StationKind::TailorsBench, 1, out(ItemId::LeatherBoots, 1), &[ing(ItemId::Leather, 2)], 3.0, 3),
    std_recipe("tl_fur_hat", StationKind::TailorsBench, 1, out(ItemId::FurHat, 1), &[ing(ItemId::Fur, 2), ing(ItemId::Flax, 1)], 3.2, 3),
    std_recipe("tl_fur_coat", StationKind::TailorsBench, 1, out(ItemId::FurCoat, 1), &[ing(ItemId::Fur, 4), ing(ItemId::Flax, 2)], 4.0, 3),
    std_recipe("tl_fur_boots", StationKind::TailorsBench, 1, out(ItemId::FurBoots, 1), &[ing(ItemId::Fur, 2), ing(ItemId::Leather, 1)], 3.4, 3),

    // =========================================================================
    // 10. ARMOR BENCH
    // =========================================================================
    std_recipe("ab_tin_helmet", StationKind::ArmorBench, 1, out(ItemId::TinHelmet, 1), &[ing(ItemId::TinIngot, 3)], 3.6, 5),
    std_recipe("ab_tin_chestplate", StationKind::ArmorBench, 1, out(ItemId::TinChestplate, 1), &[ing(ItemId::TinIngot, 5)], 4.0, 5),
    std_recipe("ab_tin_leggings", StationKind::ArmorBench, 1, out(ItemId::TinLeggings, 1), &[ing(ItemId::TinIngot, 4)], 3.8, 5),
    std_recipe("ab_tin_boots", StationKind::ArmorBench, 1, out(ItemId::TinBoots, 1), &[ing(ItemId::TinIngot, 2)], 3.4, 5),
    std_recipe("ab_iron_helmet", StationKind::ArmorBench, 1, out(ItemId::IronHelmet, 1), &[ing(ItemId::IronIngot, 3)], 4.0, 5),
    std_recipe("ab_iron_chestplate", StationKind::ArmorBench, 1, out(ItemId::IronChestplate, 1), &[ing(ItemId::IronIngot, 5)], 4.6, 5),
    std_recipe("ab_iron_leggings", StationKind::ArmorBench, 1, out(ItemId::IronLeggings, 1), &[ing(ItemId::IronIngot, 4)], 4.4, 5),
    std_recipe("ab_iron_boots", StationKind::ArmorBench, 1, out(ItemId::IronBoots, 1), &[ing(ItemId::IronIngot, 2)], 3.8, 5),
    std_recipe("ab_ice_helmet", StationKind::ArmorBench, 1, out(ItemId::IceHelmet, 1), &[ing(ItemId::Ice, 4), ing(ItemId::Linen, 2)], 4.0, 5),
    std_recipe("ab_ice_chestplate", StationKind::ArmorBench, 1, out(ItemId::IceChestplate, 1), &[ing(ItemId::Ice, 6), ing(ItemId::Linen, 2)], 4.6, 5),
    std_recipe("ab_ice_leggings", StationKind::ArmorBench, 1, out(ItemId::IceLeggings, 1), &[ing(ItemId::Ice, 5), ing(ItemId::Linen, 2)], 4.4, 5),
    std_recipe("ab_ice_boots", StationKind::ArmorBench, 1, out(ItemId::IceBoots, 1), &[ing(ItemId::Ice, 3), ing(ItemId::Linen, 1)], 3.8, 5),
    std_recipe("ab_titanium_helmet", StationKind::ArmorBench, 1, out(ItemId::TitaniumHelmet, 1), &[ing(ItemId::TitaniumIngot, 3)], 5.0, 9),
    std_recipe("ab_titanium_chestplate", StationKind::ArmorBench, 1, out(ItemId::TitaniumChestplate, 1), &[ing(ItemId::TitaniumIngot, 5)], 5.6, 9),
    std_recipe("ab_titanium_leggings", StationKind::ArmorBench, 1, out(ItemId::TitaniumLeggings, 1), &[ing(ItemId::TitaniumIngot, 4)], 5.4, 9),
    std_recipe("ab_titanium_boots", StationKind::ArmorBench, 1, out(ItemId::TitaniumBoots, 1), &[ing(ItemId::TitaniumIngot, 2)], 4.8, 9),
    std_recipe("ab_carbon_fiber_helmet", StationKind::ArmorBench, 1, out(ItemId::CarbonFiberHelmet, 1), &[ing(ItemId::CarbonFiberSheet, 3)], 5.4, 10),
    std_recipe("ab_carbon_fiber_chestplate", StationKind::ArmorBench, 1, out(ItemId::CarbonFiberChestplate, 1), &[ing(ItemId::CarbonFiberSheet, 5)], 6.0, 10),
    std_recipe("ab_carbon_fiber_leggings", StationKind::ArmorBench, 1, out(ItemId::CarbonFiberLeggings, 1), &[ing(ItemId::CarbonFiberSheet, 4)], 5.8, 10),
    std_recipe("ab_carbon_fiber_boots", StationKind::ArmorBench, 1, out(ItemId::CarbonFiberBoots, 1), &[ing(ItemId::CarbonFiberSheet, 2)], 5.2, 10),

    // =========================================================================
    // 11. METALWORK BENCH (Lv1 - Lv2)
    // =========================================================================
    std_recipe("mw_copper_block", StationKind::MetalworkBench, 1, out(ItemId::CopperBlock, 1), &[ing(ItemId::CopperIngot, 5)], 3.0, 5),
    std_recipe("mw_bronze_block", StationKind::MetalworkBench, 1, out(ItemId::BronzeBlock, 1), &[ing(ItemId::BronzeIngot, 5)], 3.0, 5),
    std_recipe("mw_iron_block", StationKind::MetalworkBench, 1, out(ItemId::IronBlock, 1), &[ing(ItemId::IronIngot, 5)], 3.2, 5),
    std_recipe("mw_steel_block", StationKind::MetalworkBench, 1, out(ItemId::SteelBlock, 1), &[ing(ItemId::SteelIngot, 5)], 3.6, 5),
    std_recipe("mw_gold_block", StationKind::MetalworkBench, 1, out(ItemId::GoldBlock, 1), &[ing(ItemId::GoldIngot, 5)], 3.6, 5),
    std_recipe("mw_copper_wire", StationKind::MetalworkBench, 1, out(ItemId::CopperWire, 10), &[ing(ItemId::CopperIngot, 1)], 2.0, 5),
    std_recipe("mw_empty_bucket", StationKind::MetalworkBench, 1, out(ItemId::EmptyBucket, 1), &[ing(ItemId::TinIngot, 3)], 2.4, 5),
    std_recipe("mw_iron_pot", StationKind::MetalworkBench, 1, out(ItemId::IronPot, 1), &[ing(ItemId::IronIngot, 3)], 3.0, 5),
    std_recipe("mw_iron_door", StationKind::MetalworkBench, 1, out(ItemId::IronDoor, 1), &[ing(ItemId::IronIngot, 4)], 3.0, 5),
    std_recipe("mw_gold_chest", StationKind::MetalworkBench, 1, out(ItemId::GoldChest, 1), &[ing(ItemId::GoldIngot, 5), ing(ItemId::WoodChest, 1)], 4.0, 5),
    std_recipe("mw_magnet", StationKind::MetalworkBench, 1, out(ItemId::Magnet, 1), &[ing(ItemId::IronIngot, 2), ing(ItemId::CopperWire, 2)], 3.0, 5),
    std_recipe("mw_steam_engine", StationKind::MetalworkBench, 2, out(ItemId::SteamEngine, 1), &[ing(ItemId::SteelIngot, 4), ing(ItemId::CopperIngot, 3), ing(ItemId::IronPot, 1)], 5.0, 6),
    std_recipe("mw_electric_motor", StationKind::MetalworkBench, 2, out(ItemId::ElectricMotor, 1), &[ing(ItemId::SteelIngot, 3), ing(ItemId::Magnet, 2), ing(ItemId::CopperWire, 5)], 5.0, 6),
    std_recipe("mw_elevator_shaft", StationKind::MetalworkBench, 2, out(ItemId::ElevatorShaft, 5), &[ing(ItemId::SteelIngot, 1), ing(ItemId::CopperWire, 2)], 3.0, 6),
    std_recipe("mw_elevator_motor", StationKind::MetalworkBench, 2, out(ItemId::ElevatorMotor, 1), &[ing(ItemId::ElectricMotor, 1), ing(ItemId::SteelIngot, 3)], 5.0, 6),

    // =========================================================================
    // 12. BUILDER'S BENCH (Lv1 - Lv2)
    // =========================================================================
    std_recipe("bb_stairs", StationKind::BuildersBench, 1, out(ItemId::Stairs, 4), &[ing(ItemId::Plank, 2)], 1.8, 4),
    std_recipe("bb_column", StationKind::BuildersBench, 1, out(ItemId::Column, 4), &[ing(ItemId::Stone, 2)], 1.8, 4),
    std_recipe("bb_stone_backwall", StationKind::BuildersBench, 1, out(ItemId::StoneBackwall, 6), &[ing(ItemId::Stone, 2)], 1.8, 4),
    std_recipe("bb_brick_backwall", StationKind::BuildersBench, 1, out(ItemId::BrickBackwall, 6), &[ing(ItemId::RedBrick, 2)], 1.8, 4),
    std_recipe("bb_marble_backwall", StationKind::BuildersBench, 1, out(ItemId::MarbleBackwall, 6), &[ing(ItemId::Marble, 2)], 2.0, 4),
    std_recipe("bb_glass_backwall", StationKind::BuildersBench, 1, out(ItemId::GlassBackwall, 6), &[ing(ItemId::Glass, 2)], 2.0, 4),
    std_recipe("bb_marble_block", StationKind::BuildersBench, 1, out(ItemId::MarbleBlock, 4), &[ing(ItemId::Marble, 4)], 2.4, 4),
    std_recipe("bb_steel_backwall", StationKind::BuildersBench, 2, out(ItemId::SteelBackwall, 6), &[ing(ItemId::SteelIngot, 2)], 2.4, 5),
    std_recipe("bb_steel_stairs", StationKind::BuildersBench, 2, out(ItemId::Stairs, 4), &[ing(ItemId::SteelIngot, 2)], 2.4, 5),
    std_recipe("bb_steel_column", StationKind::BuildersBench, 2, out(ItemId::Column, 4), &[ing(ItemId::SteelIngot, 2)], 2.4, 5),

    // =========================================================================
    // 13. PRESS
    // =========================================================================
    std_recipe("pr_gravel", StationKind::Press, 1, out(ItemId::Gravel, 2), &[ing(ItemId::Stone, 1)], 2.0, 4),
    std_recipe("pr_flint", StationKind::Press, 1, out(ItemId::Flint, 1), &[ing(ItemId::Gravel, 2)], 2.0, 4),
    std_recipe("pr_sandstone", StationKind::Press, 1, out(ItemId::Sandstone, 1), &[ing(ItemId::Sand, 2)], 2.0, 4),
    std_recipe("pr_carbon_fiber_sheet", StationKind::Press, 1, out(ItemId::CarbonFiberSheet, 1), &[ing(ItemId::CarbonFiber, 2)], 4.0, 9),

    // =========================================================================
    // 14. COMPOST BIN
    // =========================================================================
    std_recipe("cp_compost", StationKind::CompostBin, 1, out(ItemId::Compost, 2), &[ing(ItemId::Dirt, 2), ing(ItemId::Apple, 2), ing(ItemId::Flax, 2)], 3.0, 2),

    // =========================================================================
    // 15. OIL REFINERY (Electric)
    // =========================================================================
    electric_recipe("ref_fuel", StationKind::OilRefinery, out(ItemId::Fuel, 1), &[ing(ItemId::Oil, 10)], 5.0, 10, true),
    electric_recipe("ref_epoxy", StationKind::OilRefinery, out(ItemId::Epoxy, 1), &[ing(ItemId::Oil, 5), ing(ItemId::Coal, 2)], 5.0, 10, true),
    electric_recipe("ref_carbon_fiber", StationKind::OilRefinery, out(ItemId::CarbonFiber, 1), &[ing(ItemId::Oil, 5), ing(ItemId::Coal, 5), ing(ItemId::Epoxy, 1)], 6.0, 10, true),

    // =========================================================================
    // 16. TRAIN YARD
    // =========================================================================
    std_recipe("ty_rail", StationKind::TrainYard, 1, out(ItemId::Rail, 10), &[ing(ItemId::SteelIngot, 1), ing(ItemId::Wood, 1)], 3.0, 7),
    std_recipe("ty_handcar", StationKind::TrainYard, 1, out(ItemId::Handcar, 1), &[ing(ItemId::SteelIngot, 3), ing(ItemId::Plank, 4)], 5.0, 7),
    std_recipe("ty_steam_locomotive", StationKind::TrainYard, 1, out(ItemId::SteamLocomotive, 1), &[ing(ItemId::SteamEngine, 1), ing(ItemId::SteelBlock, 2), ing(ItemId::CopperIngot, 4)], 8.0, 7),
    std_recipe("ty_passenger_car", StationKind::TrainYard, 1, out(ItemId::PassengerCar, 1), &[ing(ItemId::SteelIngot, 4), ing(ItemId::Plank, 4), ing(ItemId::Glass, 2)], 6.0, 7),
    std_recipe("ty_freight_car", StationKind::TrainYard, 1, out(ItemId::FreightCar, 1), &[ing(ItemId::SteelIngot, 4), ing(ItemId::WoodChest, 2)], 6.0, 7),
    std_recipe("ty_train_station", StationKind::TrainYard, 1, out(ItemId::TrainStation, 1), &[ing(ItemId::SteelIngot, 2), ing(ItemId::Rail, 2), ing(ItemId::Plank, 2)], 4.0, 7),

    // =========================================================================
    // 17. ELECTRIC KILN (Electric)
    // =========================================================================
    electric_recipe("ekl_glass_window", StationKind::ElectricKiln, out(ItemId::GlassWindow, 6), &[ing(ItemId::Glass, 2), ing(ItemId::Plank, 1)], 1.6, 8, false),
    electric_recipe("ekl_black_glass", StationKind::ElectricKiln, out(ItemId::BlackGlass, 4), &[ing(ItemId::BlackSand, 2)], 2.0, 8, true),
    electric_recipe("ekl_red_brick", StationKind::ElectricKiln, out(ItemId::RedBrick, 6), &[ing(ItemId::Clay, 4)], 1.6, 8, true),
    electric_recipe("ekl_stone_brick", StationKind::ElectricKiln, out(ItemId::StoneBrick, 6), &[ing(ItemId::Stone, 4)], 1.6, 8, false),

    // =========================================================================
    // 18. ELECTRIC FURNACE (Electric)
    // =========================================================================
    electric_recipe("efn_silicon_ingot", StationKind::ElectricFurnace, out(ItemId::SiliconIngot, 1), &[ing(ItemId::Sand, 3), ing(ItemId::BlackSand, 1)], 3.6, 9, true),
    electric_recipe("efn_silicon_wafer", StationKind::ElectricFurnace, out(ItemId::SiliconWafer, 2), &[ing(ItemId::SiliconIngot, 1)], 3.6, 9, true),
    electric_recipe("efn_steel_ingot_fast", StationKind::ElectricFurnace, out(ItemId::SteelIngot, 2), &[ing(ItemId::IronIngot, 2), ing(ItemId::Coal, 2)], 2.4, 9, true),
    electric_recipe("efn_titanium_ingot", StationKind::ElectricFurnace, out(ItemId::TitaniumIngot, 1), &[ing(ItemId::TitaniumOre, 2)], 4.4, 9, true),
    electric_recipe("efn_platinum_ingot", StationKind::ElectricFurnace, out(ItemId::PlatinumIngot, 1), &[ing(ItemId::PlatinumOre, 2)], 4.8, 9, true),
    electric_recipe("efn_platinum_coin", StationKind::ElectricFurnace, out(ItemId::PlatinumCoin, 1), &[ing(ItemId::PlatinumIngot, 1)], 4.0, 9, true),

    // =========================================================================
    // 19. ELECTRIC METALWORK BENCH (Electric)
    // =========================================================================
    electric_recipe("emw_titanium_block", StationKind::ElectricMetalworkBench, out(ItemId::TitaniumBlock, 1), &[ing(ItemId::TitaniumIngot, 5)], 3.6, 9, false),
    electric_recipe("emw_platinum_block", StationKind::ElectricMetalworkBench, out(ItemId::PlatinumBlock, 1), &[ing(ItemId::PlatinumIngot, 5)], 4.0, 9, false),
    electric_recipe("emw_jet_engine", StationKind::ElectricMetalworkBench, out(ItemId::JetEngine, 1), &[ing(ItemId::TitaniumIngot, 3), ing(ItemId::ElectricMotor, 1), ing(ItemId::SteelIngot, 3)], 6.0, 10, false),
    electric_recipe("emw_elevator_motor_fast", StationKind::ElectricMetalworkBench, out(ItemId::ElevatorMotor, 1), &[ing(ItemId::ElectricMotor, 1), ing(ItemId::SteelIngot, 2)], 2.6, 8, false),

    // =========================================================================
    // 20. ELECTRIC STOVE (Electric)
    // =========================================================================
    electric_recipe("est_roast_dodo_feast", StationKind::ElectricStove, out(ItemId::RoastDodoFeast, 1), &[ing(ItemId::RawMeat, 2), ing(ItemId::Carrot, 2), ing(ItemId::Apple, 1)], 3.6, 8, false),
    electric_recipe("est_fish_curry_deluxe", StationKind::ElectricStove, out(ItemId::FishCurryDeluxe, 1), &[ing(ItemId::RawFish, 2), ing(ItemId::Coconut, 2), ing(ItemId::Carrot, 1)], 3.6, 8, false),
    Recipe {
        id: "est_espresso",
        station: StationKind::ElectricStove,
        min_station_level: 1,
        output: ItemId::Espresso,
        output_qty: 1,
        inputs: &[ing(ItemId::ClayCup, 1), ing(ItemId::RoastedCoffee, 2), ing(ItemId::WaterBucket, 1)],
        returned_items: RETURN_BUCKET,
        tc_cost: 0,
        fuel_cost: 0.0,
        requires_electricity: true,
        base_craft_secs: 2.4,
        bench_tier_unlock: 8,
        is_smelt: false,
        is_sluice: false,
        disabled_under_custom_rules: false,
    },

    // =========================================================================
    // 21. ELECTRIC SLUICE (Electric, deterministic seeded gravel -> ore/gem)
    // =========================================================================
    Recipe {
        id: "esl_sluice_gravel",
        station: StationKind::ElectricSluice,
        min_station_level: 1,
        output: ItemId::CopperOre,
        output_qty: 1,
        inputs: &[ing(ItemId::Gravel, 1)],
        returned_items: EMPTY_INGS,
        tc_cost: 0,
        fuel_cost: 0.0,
        requires_electricity: true,
        base_craft_secs: 2.0,
        bench_tier_unlock: 9,
        is_smelt: true,
        is_sluice: true,
        disabled_under_custom_rules: false,
    },
];

pub fn find_recipe(id: &str) -> Option<&'static Recipe> {
    RECIPES.iter().find(|r| r.id == id)
}

pub fn recipes_for_station(station: StationKind) -> impl Iterator<Item = &'static Recipe> {
    RECIPES.iter().filter(move |r| r.station == station)
}

pub fn sluice_roll_gravel(world_seed: u32, pos: TilePos, counter: u32) -> TileDrop {
    let roll = splitmix32(
        world_seed
            ^ (pos.x as u32).wrapping_mul(0x9E37_79B9)
            ^ (pos.y as u32).wrapping_mul(0x85EB_CA6B)
            ^ counter.wrapping_mul(0xC2B2_AE35),
    ) % 1000;
    match roll {
        0..=219 => TileDrop::new(ItemId::CopperOre, 1),
        220..=419 => TileDrop::new(ItemId::TinOre, 1),
        420..=619 => TileDrop::new(ItemId::IronOre, 1),
        620..=739 => TileDrop::new(ItemId::Coal, 2),
        740..=829 => TileDrop::new(ItemId::GoldOre, 1),
        830..=889 => TileDrop::new(ItemId::TitaniumOre, 1),
        890..=924 => TileDrop::new(ItemId::PlatinumOre, 1),
        925..=944 => TileDrop::new(ItemId::Amethyst, 1),
        945..=962 => TileDrop::new(ItemId::Sapphire, 1),
        963..=977 => TileDrop::new(ItemId::Emerald, 1),
        978..=989 => TileDrop::new(ItemId::Ruby, 1),
        _ => TileDrop::new(ItemId::Diamond, 1),
    }
}

pub fn gold_tool_bonus_drop(world_seed: u32, pos: TilePos, blocks_mined: u32) -> Option<TileDrop> {
    let roll = splitmix32(
        world_seed
            ^ (pos.x as u32).wrapping_mul(0x27D4_EB2D)
            ^ (pos.y as u32).wrapping_mul(0x1656_67B1)
            ^ blocks_mined.wrapping_mul(0x9E37_79B9),
    ) % 100;
    match roll {
        0..=4 => Some(TileDrop::new(ItemId::TimeCrystal, 1 + (roll % 2))),
        5..=8 => Some(TileDrop::new(ItemId::GoldOre, 1)),
        9..=11 => Some(TileDrop::new(ItemId::Amethyst, 1)),
        12..=13 => Some(TileDrop::new(ItemId::Sapphire, 1)),
        14..=15 => Some(TileDrop::new(ItemId::Emerald, 1)),
        16..=17 => Some(TileDrop::new(ItemId::Ruby, 1)),
        18..=19 => Some(TileDrop::new(ItemId::Diamond, 1)),
        _ => None,
    }
}

pub fn flint_bonus_drop(
    world_seed: u32,
    pos: TilePos,
    blocks_mined: u32,
    tile: TileId,
) -> Option<TileDrop> {
    let threshold = match tile {
        TileId::Dirt => 25,
        TileId::Gravel => 40,
        _ => return None,
    };
    let roll = splitmix32(
        world_seed
            ^ (pos.x as u32).wrapping_mul(0x85EB_CA6B)
            ^ (pos.y as u32).wrapping_mul(0xC2B2_AE35)
            ^ blocks_mined.wrapping_mul(0x27D4_EB2D),
    ) % 100;
    if roll < threshold {
        Some(TileDrop::new(ItemId::Flint, 1))
    } else {
        None
    }
}
