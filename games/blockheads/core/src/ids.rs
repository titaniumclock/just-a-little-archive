use serde::{Deserialize, Serialize};

use crate::types::{ArmorSpec, EquipSlot, FoodEffect, HeatSource, ThermalModifier, TileDrop, ToolKind, ToolSpec};
use crate::world::flora::PlantSpecies;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WrappedX(u16);

impl WrappedX {
    pub fn from_i32(x: i32, width: usize) -> Self {
        debug_assert!(width > 0 && width <= u16::MAX as usize);
        Self(x.rem_euclid(width as i32) as u16)
    }

    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }

    pub const fn as_i32(self) -> i32 {
        self.0 as i32
    }

    pub fn offset(self, dx: i32, width: usize) -> Self {
        debug_assert!(width > 0 && width <= u16::MAX as usize);
        Self((self.as_i32() as i64 + dx as i64).rem_euclid(width as i64) as u16)
    }

    pub fn shortest_delta_to(self, other: Self, width: usize) -> i32 {
        let w = width as i32;
        let mut d = (other.as_i32() - self.as_i32()).rem_euclid(w);
        if d > w / 2 {
            d -= w;
        }
        d
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ResolvedTilePos {
    pub x: WrappedX,
    pub y: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TilePos {
    pub x: i32,
    pub y: i32,
}

impl TilePos {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    pub fn resolve(self, width: usize, height: usize) -> Option<ResolvedTilePos> {
        if self.y < 0 || self.y >= height as i32 {
            return None;
        }
        Some(ResolvedTilePos {
            x: WrappedX::from_i32(self.x, width),
            y: self.y as usize,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BlockheadId(pub u8);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CreatureId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct VehicleId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BenchLevel(u8);

impl BenchLevel {
    pub const ONE: Self = Self(1);

    pub fn clamped(level: u8, max: u8) -> Self {
        Self(level.clamp(1, max.max(1)))
    }

    pub const fn get(self) -> u8 {
        self.0
    }

    pub fn next(self, max: u8) -> Option<Self> {
        if self.0 < max {
            Some(Self(self.0 + 1))
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Biome {
    Polar,
    Alpine,
    Temperate,
    Desert,
    Tropical,
    Ocean,
    SkyIsland,
    Space,
}

impl Biome {
    pub const fn id_str(self) -> &'static str {
        match self {
            Self::Polar => "polar",
            Self::Alpine => "alpine",
            Self::Temperate => "temperate",
            Self::Desert => "desert",
            Self::Tropical => "tropical",
            Self::Ocean => "ocean",
            Self::SkyIsland => "sky_island",
            Self::Space => "space",
        }
    }

    pub const fn base_temp_c(self) -> f32 {
        match self {
            Self::Space => -35.0,
            Self::Polar => -22.0,
            Self::Alpine => -8.0,
            Self::SkyIsland => 4.0,
            Self::Ocean => 14.0,
            Self::Temperate => 20.0,
            Self::Tropical => 31.0,
            Self::Desert => 42.0,
        }
    }

    pub const fn is_low_oxygen(self) -> bool {
        matches!(self, Self::Space)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GemKind {
    Amethyst,
    Sapphire,
    Emerald,
    Ruby,
    Diamond,
}

impl GemKind {
    pub const ALL: [Self; 5] = [
        Self::Amethyst,
        Self::Sapphire,
        Self::Emerald,
        Self::Ruby,
        Self::Diamond,
    ];

    pub const fn leaves_tile(self) -> TileId {
        match self {
            Self::Amethyst => TileId::AmethystLeaves,
            Self::Sapphire => TileId::SapphireLeaves,
            Self::Emerald => TileId::EmeraldLeaves,
            Self::Ruby => TileId::RubyLeaves,
            Self::Diamond => TileId::DiamondLeaves,
        }
    }

    pub const fn gem_item(self) -> ItemId {
        match self {
            Self::Amethyst => ItemId::Amethyst,
            Self::Sapphire => ItemId::Sapphire,
            Self::Emerald => ItemId::Emerald,
            Self::Ruby => ItemId::Ruby,
            Self::Diamond => ItemId::Diamond,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RailKind {
    Flat,
    RampEast,
    RampWest,
    Station,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TileId {
    Air = 0,
    Water = 1,
    Ice = 2,
    Magma = 3,
    Dirt = 4,
    Grass = 5,
    Clay = 6,
    Compost = 7,
    Sand = 8,
    BlackSand = 9,
    Snow = 10,
    Gravel = 11,
    Limestone = 12,
    Sandstone = 13,
    Stone = 14,
    Marble = 15,
    Bedrock = 16,
    CoalOre = 17,
    CopperOre = 18,
    TinOre = 19,
    IronOre = 20,
    GoldOre = 21,
    OilDeposit = 22,
    TitaniumOre = 23,
    PlatinumOre = 24,
    AmethystOre = 25,
    SapphireOre = 26,
    EmeraldOre = 27,
    RubyOre = 28,
    DiamondOre = 29,
    TimeCrystalOre = 30,
    WoodTrunk = 31,
    PalmTrunk = 32,
    Leaves = 33,
    AppleLeaves = 34,
    PineLeaves = 35,
    PalmLeaves = 36,
    AmethystLeaves = 37,
    SapphireLeaves = 38,
    EmeraldLeaves = 39,
    RubyLeaves = 40,
    DiamondLeaves = 41,
    Cactus = 42,
    Vine = 43,
    Kelp = 44,
    FlaxCrop = 45,
    CarrotCrop = 46,
    CoffeePlant = 47,
    AppleSapling = 48,
    PineSapling = 49,
    PalmSapling = 50,
    WoodPlank = 51,
    StoneBrick = 52,
    RedBrick = 53,
    MarbleBlock = 54,
    SteelBlock = 55,
    GlassWindow = 56,
    WoodDoor = 57,
    Trapdoor = 58,
    Stairs = 59,
    Column = 60,
    Ladder = 61,
    Torch = 62,
    IceTorch = 63,
    Portal = 64,
    TradePortal = 65,
    WoodBed = 66,
    SoftBed = 67,
    GoldenBed = 68,
    WoodChest = 69,
    GoldChest = 70,
    TreasureChest = 71,
    Workbench = 72,
    Campfire = 73,
    CraftBench = 74,
    WoodworkBench = 75,
    Kiln = 76,
    Furnace = 77,
    ToolBench = 78,
    TailorsBench = 79,
    ArmorBench = 80,
    MetalworkBench = 81,
    BuildersBench = 82,
    Press = 83,
    CompostBin = 84,
    OilRefinery = 85,
    TrainYard = 86,
    ElectricMetalworkBench = 87,
    ElectricKiln = 88,
    ElectricFurnace = 89,
    ElectricStove = 90,
    ElectricSluice = 91,
    SolarPanel = 92,
    SteamGenerator = 93,
    Flywheel = 94,
    CopperWire = 95,
    Rail = 96,
    RailRampEast = 97,
    RailRampWest = 98,
    TrainStation = 99,
    ElevatorShaft = 100,
    ElevatorMotor = 101,
    IronDoor = 102,
    Lantern = 103,
    OilLantern = 104,
    BlackGlass = 105,
    WoodPlatform = 106,
    CopperBlock = 107,
    BronzeBlock = 108,
    IronBlock = 109,
    GoldBlock = 110,
    TitaniumBlock = 111,
    PlatinumBlock = 112,
    PortalChest = 113,
}

impl TileId {
    pub const MAX_DISCRIMINANT: u8 = 113;

    pub const fn try_from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Air),
            1 => Some(Self::Water),
            2 => Some(Self::Ice),
            3 => Some(Self::Magma),
            4 => Some(Self::Dirt),
            5 => Some(Self::Grass),
            6 => Some(Self::Clay),
            7 => Some(Self::Compost),
            8 => Some(Self::Sand),
            9 => Some(Self::BlackSand),
            10 => Some(Self::Snow),
            11 => Some(Self::Gravel),
            12 => Some(Self::Limestone),
            13 => Some(Self::Sandstone),
            14 => Some(Self::Stone),
            15 => Some(Self::Marble),
            16 => Some(Self::Bedrock),
            17 => Some(Self::CoalOre),
            18 => Some(Self::CopperOre),
            19 => Some(Self::TinOre),
            20 => Some(Self::IronOre),
            21 => Some(Self::GoldOre),
            22 => Some(Self::OilDeposit),
            23 => Some(Self::TitaniumOre),
            24 => Some(Self::PlatinumOre),
            25 => Some(Self::AmethystOre),
            26 => Some(Self::SapphireOre),
            27 => Some(Self::EmeraldOre),
            28 => Some(Self::RubyOre),
            29 => Some(Self::DiamondOre),
            30 => Some(Self::TimeCrystalOre),
            31 => Some(Self::WoodTrunk),
            32 => Some(Self::PalmTrunk),
            33 => Some(Self::Leaves),
            34 => Some(Self::AppleLeaves),
            35 => Some(Self::PineLeaves),
            36 => Some(Self::PalmLeaves),
            37 => Some(Self::AmethystLeaves),
            38 => Some(Self::SapphireLeaves),
            39 => Some(Self::EmeraldLeaves),
            40 => Some(Self::RubyLeaves),
            41 => Some(Self::DiamondLeaves),
            42 => Some(Self::Cactus),
            43 => Some(Self::Vine),
            44 => Some(Self::Kelp),
            45 => Some(Self::FlaxCrop),
            46 => Some(Self::CarrotCrop),
            47 => Some(Self::CoffeePlant),
            48 => Some(Self::AppleSapling),
            49 => Some(Self::PineSapling),
            50 => Some(Self::PalmSapling),
            51 => Some(Self::WoodPlank),
            52 => Some(Self::StoneBrick),
            53 => Some(Self::RedBrick),
            54 => Some(Self::MarbleBlock),
            55 => Some(Self::SteelBlock),
            56 => Some(Self::GlassWindow),
            57 => Some(Self::WoodDoor),
            58 => Some(Self::Trapdoor),
            59 => Some(Self::Stairs),
            60 => Some(Self::Column),
            61 => Some(Self::Ladder),
            62 => Some(Self::Torch),
            63 => Some(Self::IceTorch),
            64 => Some(Self::Portal),
            65 => Some(Self::TradePortal),
            66 => Some(Self::WoodBed),
            67 => Some(Self::SoftBed),
            68 => Some(Self::GoldenBed),
            69 => Some(Self::WoodChest),
            70 => Some(Self::GoldChest),
            71 => Some(Self::TreasureChest),
            72 => Some(Self::Workbench),
            73 => Some(Self::Campfire),
            74 => Some(Self::CraftBench),
            75 => Some(Self::WoodworkBench),
            76 => Some(Self::Kiln),
            77 => Some(Self::Furnace),
            78 => Some(Self::ToolBench),
            79 => Some(Self::TailorsBench),
            80 => Some(Self::ArmorBench),
            81 => Some(Self::MetalworkBench),
            82 => Some(Self::BuildersBench),
            83 => Some(Self::Press),
            84 => Some(Self::CompostBin),
            85 => Some(Self::OilRefinery),
            86 => Some(Self::TrainYard),
            87 => Some(Self::ElectricMetalworkBench),
            88 => Some(Self::ElectricKiln),
            89 => Some(Self::ElectricFurnace),
            90 => Some(Self::ElectricStove),
            91 => Some(Self::ElectricSluice),
            92 => Some(Self::SolarPanel),
            93 => Some(Self::SteamGenerator),
            94 => Some(Self::Flywheel),
            95 => Some(Self::CopperWire),
            96 => Some(Self::Rail),
            97 => Some(Self::RailRampEast),
            98 => Some(Self::RailRampWest),
            99 => Some(Self::TrainStation),
            100 => Some(Self::ElevatorShaft),
            101 => Some(Self::ElevatorMotor),
            102 => Some(Self::IronDoor),
            103 => Some(Self::Lantern),
            104 => Some(Self::OilLantern),
            105 => Some(Self::BlackGlass),
            106 => Some(Self::WoodPlatform),
            107 => Some(Self::CopperBlock),
            108 => Some(Self::BronzeBlock),
            109 => Some(Self::IronBlock),
            110 => Some(Self::GoldBlock),
            111 => Some(Self::TitaniumBlock),
            112 => Some(Self::PlatinumBlock),
            113 => Some(Self::PortalChest),
            _ => None,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match Self::try_from_u8(v) {
            Some(tile) => tile,
            None => Self::Air,
        }
    }

    pub const fn is_solid(self) -> bool {
        matches!(
            self,
            Self::Ice
                | Self::Magma
                | Self::Dirt
                | Self::Grass
                | Self::Clay
                | Self::Compost
                | Self::Sand
                | Self::BlackSand
                | Self::Snow
                | Self::Gravel
                | Self::Limestone
                | Self::Sandstone
                | Self::Stone
                | Self::Marble
                | Self::Bedrock
                | Self::CoalOre
                | Self::CopperOre
                | Self::TinOre
                | Self::IronOre
                | Self::GoldOre
                | Self::OilDeposit
                | Self::TitaniumOre
                | Self::PlatinumOre
                | Self::AmethystOre
                | Self::SapphireOre
                | Self::EmeraldOre
                | Self::RubyOre
                | Self::DiamondOre
                | Self::TimeCrystalOre
                | Self::WoodPlank
                | Self::StoneBrick
                | Self::RedBrick
                | Self::MarbleBlock
                | Self::SteelBlock
                | Self::GlassWindow
                | Self::BlackGlass
                | Self::CopperBlock
                | Self::BronzeBlock
                | Self::IronBlock
                | Self::GoldBlock
                | Self::TitaniumBlock
                | Self::PlatinumBlock
        )
    }

    pub const fn is_door_or_trapdoor(self) -> bool {
        matches!(self, Self::WoodDoor | Self::IronDoor | Self::Trapdoor)
    }

    pub const fn is_trapdoor(self) -> bool {
        matches!(self, Self::Trapdoor)
    }

    pub const fn is_platform(self) -> bool {
        matches!(self, Self::WoodPlatform)
    }

    pub const fn is_solid_for_creature(self) -> bool {
        self.is_solid() || self.is_door_or_trapdoor()
    }

    pub const fn is_opaque(self) -> bool {
        self.is_solid() && !matches!(self, Self::GlassWindow | Self::BlackGlass | Self::Ice)
    }

    pub const fn transmits_full_skylight(self) -> bool {
        matches!(self, Self::Air | Self::GlassWindow | Self::BlackGlass)
    }

    pub const fn can_contain_fluid(self) -> bool {
        matches!(
            self,
            Self::Air
                | Self::Water
                | Self::Kelp
                | Self::Ladder
                | Self::Rail
                | Self::RailRampEast
                | Self::RailRampWest
        )
    }

    pub const fn is_fluid(self) -> bool {
        matches!(self, Self::Water)
    }

    pub const fn is_ladder_or_vine(self) -> bool {
        matches!(self, Self::Ladder | Self::Vine)
    }

    pub const fn is_elevator_tile(self) -> bool {
        matches!(self, Self::ElevatorShaft | Self::ElevatorMotor)
    }

    pub const fn is_climbable(self) -> bool {
        self.is_ladder_or_vine() || self.is_elevator_tile()
    }

    pub const fn is_stairs(self) -> bool {
        matches!(self, Self::Stairs)
    }

    pub const fn is_electrical_device(self) -> bool {
        matches!(
            self,
            Self::SolarPanel
                | Self::SteamGenerator
                | Self::Flywheel
                | Self::ElectricMetalworkBench
                | Self::ElectricKiln
                | Self::ElectricFurnace
                | Self::ElectricStove
                | Self::ElectricSluice
                | Self::OilRefinery
                | Self::ElevatorMotor
        )
    }

    pub const fn is_power_consumer(self) -> bool {
        matches!(
            self,
            Self::ElectricMetalworkBench
                | Self::ElectricKiln
                | Self::ElectricFurnace
                | Self::ElectricStove
                | Self::ElectricSluice
                | Self::OilRefinery
                | Self::ElevatorMotor
        )
    }

    pub const fn affects_power_grid(self) -> bool {
        self.is_electrical_device() || matches!(self, Self::CopperWire | Self::ElevatorShaft)
    }

    pub const fn rail_kind(self) -> Option<RailKind> {
        match self {
            Self::Rail => Some(RailKind::Flat),
            Self::RailRampEast => Some(RailKind::RampEast),
            Self::RailRampWest => Some(RailKind::RampWest),
            Self::TrainStation => Some(RailKind::Station),
            _ => None,
        }
    }

    pub const fn is_rail(self) -> bool {
        self.rail_kind().is_some()
    }

    pub const fn is_foliage(self) -> bool {
        matches!(
            self,
            Self::Leaves
                | Self::AppleLeaves
                | Self::PineLeaves
                | Self::PalmLeaves
                | Self::AmethystLeaves
                | Self::SapphireLeaves
                | Self::EmeraldLeaves
                | Self::RubyLeaves
                | Self::DiamondLeaves
                | Self::Vine
                | Self::Kelp
                | Self::FlaxCrop
                | Self::CarrotCrop
                | Self::CoffeePlant
                | Self::AppleSapling
                | Self::PineSapling
                | Self::PalmSapling
        )
    }

    pub const fn is_ore(self) -> bool {
        matches!(
            self,
            Self::CoalOre
                | Self::CopperOre
                | Self::TinOre
                | Self::IronOre
                | Self::GoldOre
                | Self::OilDeposit
                | Self::TitaniumOre
                | Self::PlatinumOre
                | Self::AmethystOre
                | Self::SapphireOre
                | Self::EmeraldOre
                | Self::RubyOre
                | Self::DiamondOre
                | Self::TimeCrystalOre
        )
    }

    pub const fn is_rock(self) -> bool {
        matches!(
            self,
            Self::Limestone
                | Self::Sandstone
                | Self::Stone
                | Self::Marble
                | Self::StoneBrick
                | Self::RedBrick
                | Self::MarbleBlock
                | Self::SteelBlock
                | Self::IronDoor
                | Self::CopperBlock
                | Self::BronzeBlock
                | Self::IronBlock
                | Self::GoldBlock
                | Self::TitaniumBlock
                | Self::PlatinumBlock
                | Self::Magma
        ) || self.is_ore()
    }

    pub const fn is_soil(self) -> bool {
        matches!(
            self,
            Self::Dirt
                | Self::Grass
                | Self::Clay
                | Self::Compost
                | Self::Sand
                | Self::BlackSand
                | Self::Snow
                | Self::Gravel
        )
    }

    pub const fn is_wood(self) -> bool {
        matches!(
            self,
            Self::WoodTrunk
                | Self::PalmTrunk
                | Self::WoodPlank
                | Self::WoodDoor
                | Self::Trapdoor
                | Self::WoodPlatform
                | Self::Stairs
                | Self::Ladder
                | Self::WoodChest
                | Self::WoodBed
                | Self::Workbench
                | Self::CraftBench
                | Self::WoodworkBench
                | Self::ToolBench
                | Self::TailorsBench
                | Self::CompostBin
        )
    }

    pub const fn is_plantable_soil(self) -> bool {
        matches!(self, Self::Dirt | Self::Grass | Self::Compost)
    }

    pub const fn is_mineable(self) -> bool {
        !matches!(self, Self::Air | Self::Water | Self::Bedrock)
    }

    pub const fn light_emission(self) -> u8 {
        match self {
            Self::Lantern | Self::OilLantern => 15,
            Self::Portal | Self::TradePortal | Self::Torch | Self::Campfire => 14,
            Self::IceTorch
            | Self::Furnace
            | Self::Kiln
            | Self::ElectricFurnace
            | Self::ElectricKiln
            | Self::ElectricStove => 13,
            Self::Magma => 11,
            Self::TimeCrystalOre => 10,
            Self::PortalChest => 8,
            Self::AmethystOre
            | Self::SapphireOre
            | Self::EmeraldOre
            | Self::RubyOre
            | Self::DiamondOre
            | Self::AmethystLeaves
            | Self::SapphireLeaves
            | Self::EmeraldLeaves
            | Self::RubyLeaves
            | Self::DiamondLeaves => 4,
            _ => 0,
        }
    }

    pub const fn is_cool_light(self) -> bool {
        matches!(
            self,
            Self::IceTorch
                | Self::Portal
                | Self::TradePortal
                | Self::TimeCrystalOre
                | Self::PortalChest
        )
    }

    pub const fn heat_source(self) -> Option<HeatSource> {
        match self {
            Self::Campfire => Some(HeatSource {
                radius: 7.0,
                delta_temp_c: 28.0,
            }),
            Self::Magma => Some(HeatSource {
                radius: 6.0,
                delta_temp_c: 32.0,
            }),
            Self::Furnace | Self::Kiln => Some(HeatSource {
                radius: 6.0,
                delta_temp_c: 22.0,
            }),
            Self::ElectricFurnace | Self::ElectricKiln | Self::ElectricStove => Some(HeatSource {
                radius: 5.0,
                delta_temp_c: 16.0,
            }),
            Self::Portal | Self::TradePortal => Some(HeatSource {
                radius: 5.0,
                delta_temp_c: 10.0,
            }),
            Self::OilLantern => Some(HeatSource {
                radius: 5.5,
                delta_temp_c: 8.0,
            }),
            Self::Lantern => Some(HeatSource {
                radius: 4.0,
                delta_temp_c: 6.0,
            }),
            Self::Torch => Some(HeatSource {
                radius: 3.5,
                delta_temp_c: 6.0,
            }),
            Self::IceTorch => Some(HeatSource {
                radius: 6.0,
                delta_temp_c: -22.0,
            }),
            _ => None,
        }
    }

    pub const fn hardness(self) -> f32 {
        match self {
            Self::Air | Self::Water => 0.1,
            Self::Leaves
            | Self::AppleLeaves
            | Self::PineLeaves
            | Self::PalmLeaves
            | Self::AmethystLeaves
            | Self::SapphireLeaves
            | Self::EmeraldLeaves
            | Self::RubyLeaves
            | Self::DiamondLeaves
            | Self::Vine
            | Self::Kelp
            | Self::FlaxCrop
            | Self::CarrotCrop
            | Self::CoffeePlant
            | Self::AppleSapling
            | Self::PineSapling
            | Self::PalmSapling
            | Self::Torch
            | Self::IceTorch
            | Self::CopperWire => 0.45,
            Self::Lantern => 0.6,
            Self::OilLantern => 0.7,
            Self::Snow | Self::Sand | Self::BlackSand | Self::Dirt | Self::Grass | Self::Clay | Self::Compost | Self::Gravel => 0.9,
            Self::Ice | Self::Cactus | Self::GlassWindow | Self::WoodPlatform => 1.0,
            Self::WoodTrunk | Self::PalmTrunk | Self::WoodPlank | Self::Ladder | Self::WoodDoor | Self::Trapdoor | Self::Stairs | Self::Column => 1.25,
            Self::BlackGlass => 1.4,
            Self::Limestone | Self::Sandstone | Self::Stone | Self::Marble | Self::CoalOre | Self::StoneBrick | Self::RedBrick | Self::MarbleBlock => 1.9,
            Self::CopperOre | Self::TinOre | Self::OilDeposit | Self::PortalChest => 2.2,
            Self::IronDoor | Self::CopperBlock | Self::BronzeBlock => 2.6,
            Self::IronOre | Self::AmethystOre | Self::SapphireOre | Self::Portal => 2.8,
            Self::IronBlock => 3.0,
            Self::GoldOre | Self::EmeraldOre | Self::RubyOre | Self::SteelBlock | Self::GoldBlock => 3.4,
            Self::TitaniumBlock => 4.2,
            Self::TitaniumOre | Self::PlatinumOre | Self::DiamondOre | Self::TimeCrystalOre | Self::Magma => 4.4,
            Self::PlatinumBlock => 4.8,
            Self::Bedrock => 999.0,
            _ => 1.6,
        }
    }

    pub const fn station_kind(self) -> Option<StationKind> {
        match self {
            Self::Portal => Some(StationKind::Portal),
            Self::TradePortal => Some(StationKind::TradePortal),
            Self::Workbench => Some(StationKind::Workbench),
            Self::Campfire => Some(StationKind::Campfire),
            Self::WoodBed | Self::SoftBed | Self::GoldenBed => Some(StationKind::Bed),
            Self::WoodChest | Self::GoldChest | Self::TreasureChest | Self::PortalChest => {
                Some(StationKind::Chest)
            }
            Self::CraftBench => Some(StationKind::CraftBench),
            Self::WoodworkBench => Some(StationKind::WoodworkBench),
            Self::Kiln => Some(StationKind::Kiln),
            Self::Furnace => Some(StationKind::Furnace),
            Self::ToolBench => Some(StationKind::ToolBench),
            Self::TailorsBench => Some(StationKind::TailorsBench),
            Self::ArmorBench => Some(StationKind::ArmorBench),
            Self::MetalworkBench => Some(StationKind::MetalworkBench),
            Self::BuildersBench => Some(StationKind::BuildersBench),
            Self::Press => Some(StationKind::Press),
            Self::CompostBin => Some(StationKind::CompostBin),
            Self::OilRefinery => Some(StationKind::OilRefinery),
            Self::TrainYard => Some(StationKind::TrainYard),
            Self::ElectricMetalworkBench => Some(StationKind::ElectricMetalworkBench),
            Self::ElectricKiln => Some(StationKind::ElectricKiln),
            Self::ElectricFurnace => Some(StationKind::ElectricFurnace),
            Self::ElectricStove => Some(StationKind::ElectricStove),
            Self::ElectricSluice => Some(StationKind::ElectricSluice),
            _ => None,
        }
    }

    pub const fn drop_item(self) -> Option<TileDrop> {
        let (item, qty) = match self {
            Self::Air | Self::Water | Self::Bedrock => return None,
            Self::Portal => (ItemId::Portal, 1),
            Self::Ice => (ItemId::Ice, 1),
            Self::Magma => (ItemId::Stone, 1),
            Self::Dirt | Self::Grass => (ItemId::Dirt, 1),
            Self::Clay => (ItemId::Clay, 1),
            Self::Compost => (ItemId::Compost, 1),
            Self::Sand => (ItemId::Sand, 1),
            Self::BlackSand => (ItemId::BlackSand, 1),
            Self::Snow => (ItemId::Ice, 1),
            Self::Gravel => (ItemId::Gravel, 1),
            Self::Limestone => (ItemId::Limestone, 1),
            Self::Sandstone => (ItemId::Sandstone, 1),
            Self::Stone => (ItemId::Stone, 1),
            Self::Marble => (ItemId::Marble, 1),
            Self::CoalOre => (ItemId::Coal, 2),
            Self::CopperOre => (ItemId::CopperOre, 1),
            Self::TinOre => (ItemId::TinOre, 1),
            Self::IronOre => (ItemId::IronOre, 1),
            Self::GoldOre => (ItemId::GoldOre, 1),
            Self::OilDeposit => (ItemId::Oil, 1),
            Self::TitaniumOre => (ItemId::TitaniumOre, 1),
            Self::PlatinumOre => (ItemId::PlatinumOre, 1),
            Self::AmethystOre => (ItemId::Amethyst, 1),
            Self::SapphireOre => (ItemId::Sapphire, 1),
            Self::EmeraldOre => (ItemId::Emerald, 1),
            Self::RubyOre => (ItemId::Ruby, 1),
            Self::DiamondOre => (ItemId::Diamond, 1),
            Self::TimeCrystalOre => (ItemId::TimeCrystal, 5),
            Self::WoodTrunk => (ItemId::Wood, 2),
            Self::PalmTrunk => (ItemId::PalmWood, 2),
            Self::Leaves | Self::PineLeaves | Self::PalmLeaves => (ItemId::Stick, 1),
            Self::AppleLeaves => (ItemId::Apple, 1),
            Self::AmethystLeaves => (ItemId::Amethyst, 1),
            Self::SapphireLeaves => (ItemId::Sapphire, 1),
            Self::EmeraldLeaves => (ItemId::Emerald, 1),
            Self::RubyLeaves => (ItemId::Ruby, 1),
            Self::DiamondLeaves => (ItemId::Diamond, 1),
            Self::Cactus => (ItemId::Stick, 2),
            Self::Vine => (ItemId::Vine, 1),
            Self::Kelp => (ItemId::Kelp, 1),
            Self::FlaxCrop => (ItemId::Flax, 2),
            Self::CarrotCrop => (ItemId::Carrot, 2),
            Self::CoffeePlant => (ItemId::CoffeeCherry, 2),
            Self::AppleSapling => (ItemId::AppleSapling, 1),
            Self::PineSapling => (ItemId::PineSapling, 1),
            Self::PalmSapling => (ItemId::PalmSapling, 1),
            Self::WoodPlank => (ItemId::Plank, 1),
            Self::StoneBrick => (ItemId::StoneBrick, 1),
            Self::RedBrick => (ItemId::RedBrick, 1),
            Self::MarbleBlock => (ItemId::MarbleBlock, 1),
            Self::SteelBlock => (ItemId::SteelBlock, 1),
            Self::GlassWindow => (ItemId::GlassWindow, 1),
            Self::WoodDoor => (ItemId::WoodDoor, 1),
            Self::Trapdoor => (ItemId::Trapdoor, 1),
            Self::Stairs => (ItemId::Stairs, 1),
            Self::Column => (ItemId::Column, 1),
            Self::Ladder => (ItemId::Ladder, 1),
            Self::Torch => (ItemId::Torch, 1),
            Self::IceTorch => (ItemId::IceTorch, 1),
            Self::TradePortal => (ItemId::TradePortal, 1),
            Self::WoodBed => (ItemId::WoodBed, 1),
            Self::SoftBed => (ItemId::SoftBed, 1),
            Self::GoldenBed => (ItemId::GoldenBed, 1),
            Self::WoodChest | Self::TreasureChest => (ItemId::WoodChest, 1),
            Self::GoldChest => (ItemId::GoldChest, 1),
            Self::Workbench => (ItemId::Workbench, 1),
            Self::Campfire => (ItemId::Campfire, 1),
            Self::CraftBench => (ItemId::CraftBench, 1),
            Self::WoodworkBench => (ItemId::WoodworkBench, 1),
            Self::Kiln => (ItemId::Kiln, 1),
            Self::Furnace => (ItemId::Furnace, 1),
            Self::ToolBench => (ItemId::ToolBench, 1),
            Self::TailorsBench => (ItemId::TailorsBench, 1),
            Self::ArmorBench => (ItemId::ArmorBench, 1),
            Self::MetalworkBench => (ItemId::MetalworkBench, 1),
            Self::BuildersBench => (ItemId::BuildersBench, 1),
            Self::Press => (ItemId::Press, 1),
            Self::CompostBin => (ItemId::CompostBin, 1),
            Self::OilRefinery => (ItemId::OilRefinery, 1),
            Self::TrainYard => (ItemId::TrainYard, 1),
            Self::ElectricMetalworkBench => (ItemId::ElectricMetalworkBench, 1),
            Self::ElectricKiln => (ItemId::ElectricKiln, 1),
            Self::ElectricFurnace => (ItemId::ElectricFurnace, 1),
            Self::ElectricStove => (ItemId::ElectricStove, 1),
            Self::ElectricSluice => (ItemId::ElectricSluice, 1),
            Self::SolarPanel => (ItemId::SolarPanel, 1),
            Self::SteamGenerator => (ItemId::SteamGenerator, 1),
            Self::Flywheel => (ItemId::Flywheel, 1),
            Self::CopperWire => (ItemId::CopperWire, 1),
            Self::Rail | Self::RailRampEast | Self::RailRampWest => (ItemId::Rail, 1),
            Self::TrainStation => (ItemId::TrainStation, 1),
            Self::ElevatorShaft => (ItemId::ElevatorShaft, 1),
            Self::ElevatorMotor => (ItemId::ElevatorMotor, 1),
            Self::IronDoor => (ItemId::IronDoor, 1),
            Self::Lantern => (ItemId::Lantern, 1),
            Self::OilLantern => (ItemId::OilLantern, 1),
            Self::BlackGlass => (ItemId::BlackGlass, 1),
            Self::WoodPlatform => (ItemId::WoodPlatform, 1),
            Self::CopperBlock => (ItemId::CopperBlock, 1),
            Self::BronzeBlock => (ItemId::BronzeBlock, 1),
            Self::IronBlock => (ItemId::IronBlock, 1),
            Self::GoldBlock => (ItemId::GoldBlock, 1),
            Self::TitaniumBlock => (ItemId::TitaniumBlock, 1),
            Self::PlatinumBlock => (ItemId::PlatinumBlock, 1),
            Self::PortalChest => (ItemId::PortalChest, 1),
        };
        Some(TileDrop { item, qty })
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackwallId {
    None = 0,
    CaveDirt = 1,
    CaveStone = 2,
    CaveSand = 3,
    CaveLimestone = 4,
    CaveMarble = 5,
    WoodWall = 6,
    StoneWall = 7,
    BrickWall = 8,
    MarbleWall = 9,
    GlassWall = 10,
    SteelWall = 11,
}

impl BackwallId {
    pub const fn try_from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::None),
            1 => Some(Self::CaveDirt),
            2 => Some(Self::CaveStone),
            3 => Some(Self::CaveSand),
            4 => Some(Self::CaveLimestone),
            5 => Some(Self::CaveMarble),
            6 => Some(Self::WoodWall),
            7 => Some(Self::StoneWall),
            8 => Some(Self::BrickWall),
            9 => Some(Self::MarbleWall),
            10 => Some(Self::GlassWall),
            11 => Some(Self::SteelWall),
            _ => None,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match Self::try_from_u8(v) {
            Some(bw) => bw,
            None => Self::None,
        }
    }

    pub const fn provides_shelter(self) -> bool {
        matches!(
            self,
            Self::WoodWall
                | Self::StoneWall
                | Self::BrickWall
                | Self::MarbleWall
                | Self::GlassWall
                | Self::SteelWall
        )
    }

    pub const fn transmits_full_skylight(self) -> bool {
        matches!(self, Self::None | Self::GlassWall)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StationKind {
    Portal,
    TradePortal,
    Workbench,
    Campfire,
    Bed,
    Chest,
    CraftBench,
    WoodworkBench,
    Kiln,
    Furnace,
    ToolBench,
    TailorsBench,
    ArmorBench,
    MetalworkBench,
    BuildersBench,
    Press,
    CompostBin,
    OilRefinery,
    TrainYard,
    ElectricMetalworkBench,
    ElectricKiln,
    ElectricFurnace,
    ElectricStove,
    ElectricSluice,
}

impl StationKind {
    pub const fn id_str(self) -> &'static str {
        match self {
            Self::Portal => "portal",
            Self::TradePortal => "trade_portal",
            Self::Workbench => "workbench",
            Self::Campfire => "campfire",
            Self::Bed => "bed",
            Self::Chest => "chest",
            Self::CraftBench => "craft_bench",
            Self::WoodworkBench => "woodwork_bench",
            Self::Kiln => "kiln",
            Self::Furnace => "furnace",
            Self::ToolBench => "tool_bench",
            Self::TailorsBench => "tailors_bench",
            Self::ArmorBench => "armor_bench",
            Self::MetalworkBench => "metalwork_bench",
            Self::BuildersBench => "builders_bench",
            Self::Press => "press",
            Self::CompostBin => "compost_bin",
            Self::OilRefinery => "oil_refinery",
            Self::TrainYard => "train_yard",
            Self::ElectricMetalworkBench => "electric_metalwork_bench",
            Self::ElectricKiln => "electric_kiln",
            Self::ElectricFurnace => "electric_furnace",
            Self::ElectricStove => "electric_stove",
            Self::ElectricSluice => "electric_sluice",
        }
    }

    pub const fn max_level(self) -> u8 {
        match self {
            Self::Portal | Self::TradePortal => 6,
            Self::Workbench | Self::CraftBench | Self::ToolBench => 4,
            Self::MetalworkBench | Self::BuildersBench => 2,
            _ => 1,
        }
    }

    pub const fn requires_fuel(self) -> bool {
        matches!(self, Self::Campfire | Self::Kiln | Self::Furnace)
    }

    pub const fn requires_electricity(self) -> bool {
        matches!(
            self,
            Self::ElectricMetalworkBench
                | Self::ElectricKiln
                | Self::ElectricFurnace
                | Self::ElectricStove
                | Self::ElectricSluice
                | Self::OilRefinery
        )
    }

    pub const fn score_tier(self) -> u32 {
        match self {
            Self::Portal | Self::Bed | Self::Chest => 0,
            Self::Workbench | Self::Campfire => 1,
            Self::CraftBench | Self::WoodworkBench | Self::CompostBin => 2,
            Self::Kiln | Self::ToolBench | Self::TailorsBench => 3,
            Self::Furnace | Self::Press | Self::BuildersBench => 4,
            Self::ArmorBench | Self::MetalworkBench => 5,
            Self::TradePortal => 6,
            Self::TrainYard => 7,
            Self::ElectricMetalworkBench | Self::ElectricKiln | Self::ElectricStove => 8,
            Self::ElectricFurnace | Self::ElectricSluice => 9,
            Self::OilRefinery => 10,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemId {
    // Natural & Terrain
    Dirt,
    Clay,
    Compost,
    Sand,
    BlackSand,
    Gravel,
    Limestone,
    Sandstone,
    Stone,
    Marble,
    Ice,
    Flint,
    Wood,
    PalmWood,
    Stick,
    Plank,
    Flax,
    FlaxSeed,
    Linen,
    #[serde(rename = "string")]
    StringItem,
    Leather,
    Fur,
    Feather,
    Vine,
    Kelp,
    Oil,
    Dye,
    EmptyBucket,
    WaterBucket,
    OilBucket,
    Charcoal,
    Coal,
    // Ores, Gems & Crystals
    CopperOre,
    TinOre,
    IronOre,
    GoldOre,
    TitaniumOre,
    PlatinumOre,
    Amethyst,
    Sapphire,
    Emerald,
    Ruby,
    Diamond,
    TimeCrystal,
    // Ingots & Processed
    CopperIngot,
    TinIngot,
    BronzeIngot,
    IronIngot,
    PigIron,
    SteelIngot,
    GoldIngot,
    TitaniumIngot,
    PlatinumIngot,
    SiliconIngot,
    SiliconWafer,
    Epoxy,
    CarbonFiber,
    CarbonFiberSheet,
    Glass,
    BlackGlass,
    RedBrick,
    StoneBrick,
    MarbleBlock,
    CopperBlock,
    BronzeBlock,
    IronBlock,
    SteelBlock,
    GoldBlock,
    TitaniumBlock,
    PlatinumBlock,
    CopperWire,
    ClayCup,
    IronPot,
    Magnet,
    SteamEngine,
    ElectricMotor,
    CarbonFiberWing,
    JetpackChassis,
    JetEngine,
    Fuel,
    // Food, Crops & Saplings
    Apple,
    Coconut,
    CoffeeCherry,
    RoastedCoffee,
    CoffeeCup,
    Espresso,
    Carrot,
    PineCone,
    RawMeat,
    CookedMeat,
    RawFish,
    CookedFish,
    FishCurry,
    RoastDodoFeast,
    FishCurryDeluxe,
    AppleSapling,
    PineSapling,
    PalmSapling,
    // Trade Coins
    CopperCoin,
    GoldCoin,
    PlatinumCoin,
    // Four Cardinal Relics (North Pole, East Equator, South Pole, West Equator)
    NorthPoleHat,
    SunriseHat,
    SouthPoleBoots,
    SunsetSkirt,
    // Architecture & Lighting
    WoodBackwall,
    StoneBackwall,
    BrickBackwall,
    MarbleBackwall,
    GlassBackwall,
    SteelBackwall,
    GlassWindow,
    WoodDoor,
    IronDoor,
    Trapdoor,
    WoodPlatform,
    Stairs,
    Column,
    Ladder,
    Torch,
    IceTorch,
    Lantern,
    OilLantern,
    // Stations, Storage, Power & Vehicles
    Portal,
    TradePortal,
    Workbench,
    Campfire,
    CraftBench,
    WoodworkBench,
    Kiln,
    Furnace,
    ToolBench,
    TailorsBench,
    ArmorBench,
    MetalworkBench,
    BuildersBench,
    Press,
    CompostBin,
    OilRefinery,
    TrainYard,
    ElectricMetalworkBench,
    ElectricKiln,
    ElectricFurnace,
    ElectricStove,
    ElectricSluice,
    WoodBed,
    SoftBed,
    GoldenBed,
    WoodChest,
    GoldChest,
    PortalChest,
    Basket,
    SolarPanel,
    SteamGenerator,
    Flywheel,
    Rail,
    TrainStation,
    ElevatorShaft,
    ElevatorMotor,
    WoodenBoat,
    Handcar,
    SteamLocomotive,
    PassengerCar,
    FreightCar,
    // Tools & Weapons
    StonePickaxe,
    CopperPickaxe,
    BronzePickaxe,
    IronPickaxe,
    SteelPickaxe,
    GoldPickaxe,
    TitaniumPickaxe,
    AmethystPickaxe,
    SapphirePickaxe,
    EmeraldPickaxe,
    RubyPickaxe,
    DiamondPickaxe,
    FlintSpade,
    StoneSpade,
    TinSpade,
    CopperSpade,
    BronzeSpade,
    IronSpade,
    SteelSpade,
    GoldSpade,
    TitaniumSpade,
    FlintAxe,
    StoneAxe,
    CopperAxe,
    IronAxe,
    SteelAxe,
    TitaniumAxe,
    FlintMachete,
    BronzeMachete,
    IronMachete,
    SteelMachete,
    Crowbar,
    FlintSpear,
    CopperSword,
    BronzeSword,
    IronSword,
    SteelSword,
    TitaniumSword,
    WoodBow,
    CopperBow,
    GoldBow,
    Arrow,
    PoisonArrow,
    // Clothing, Armor & Jetpack
    LinenCap,
    LinenTunic,
    LinenPants,
    LeatherJacket,
    LeatherPants,
    LeatherBoots,
    FurCoat,
    FurHat,
    FurBoots,
    TinHelmet,
    TinChestplate,
    TinLeggings,
    TinBoots,
    IronHelmet,
    IronChestplate,
    IronLeggings,
    IronBoots,
    IceHelmet,
    IceChestplate,
    IceLeggings,
    IceBoots,
    TitaniumHelmet,
    TitaniumChestplate,
    TitaniumLeggings,
    TitaniumBoots,
    CarbonFiberHelmet,
    CarbonFiberChestplate,
    CarbonFiberLeggings,
    CarbonFiberBoots,
    Jetpack,
}

impl ItemId {
    pub fn id_str(self) -> &'static str {
        match self {
            Self::Dirt => "dirt",
            Self::Clay => "clay",
            Self::Compost => "compost",
            Self::Sand => "sand",
            Self::BlackSand => "black_sand",
            Self::Gravel => "gravel",
            Self::Limestone => "limestone",
            Self::Sandstone => "sandstone",
            Self::Stone => "stone",
            Self::Marble => "marble",
            Self::Ice => "ice",
            Self::Flint => "flint",
            Self::Wood => "wood",
            Self::PalmWood => "palm_wood",
            Self::Stick => "stick",
            Self::Plank => "plank",
            Self::Flax => "flax",
            Self::FlaxSeed => "flax_seed",
            Self::Linen => "linen",
            Self::StringItem => "string",
            Self::Leather => "leather",
            Self::Fur => "fur",
            Self::Feather => "feather",
            Self::Vine => "vine",
            Self::Kelp => "kelp",
            Self::Oil => "oil",
            Self::Dye => "dye",
            Self::EmptyBucket => "empty_bucket",
            Self::WaterBucket => "water_bucket",
            Self::OilBucket => "oil_bucket",
            Self::Charcoal => "charcoal",
            Self::Coal => "coal",
            Self::CopperOre => "copper_ore",
            Self::TinOre => "tin_ore",
            Self::IronOre => "iron_ore",
            Self::GoldOre => "gold_ore",
            Self::TitaniumOre => "titanium_ore",
            Self::PlatinumOre => "platinum_ore",
            Self::Amethyst => "amethyst",
            Self::Sapphire => "sapphire",
            Self::Emerald => "emerald",
            Self::Ruby => "ruby",
            Self::Diamond => "diamond",
            Self::TimeCrystal => "time_crystal",
            Self::CopperIngot => "copper_ingot",
            Self::TinIngot => "tin_ingot",
            Self::BronzeIngot => "bronze_ingot",
            Self::IronIngot => "iron_ingot",
            Self::PigIron => "pig_iron",
            Self::SteelIngot => "steel_ingot",
            Self::GoldIngot => "gold_ingot",
            Self::TitaniumIngot => "titanium_ingot",
            Self::PlatinumIngot => "platinum_ingot",
            Self::SiliconIngot => "silicon_ingot",
            Self::SiliconWafer => "silicon_wafer",
            Self::Epoxy => "epoxy",
            Self::CarbonFiber => "carbon_fiber",
            Self::CarbonFiberSheet => "carbon_fiber_sheet",
            Self::Glass => "glass",
            Self::BlackGlass => "black_glass",
            Self::RedBrick => "red_brick",
            Self::StoneBrick => "stone_brick",
            Self::MarbleBlock => "marble_block",
            Self::CopperBlock => "copper_block",
            Self::BronzeBlock => "bronze_block",
            Self::IronBlock => "iron_block",
            Self::SteelBlock => "steel_block",
            Self::GoldBlock => "gold_block",
            Self::TitaniumBlock => "titanium_block",
            Self::PlatinumBlock => "platinum_block",
            Self::CopperWire => "copper_wire",
            Self::ClayCup => "clay_cup",
            Self::IronPot => "iron_pot",
            Self::Magnet => "magnet",
            Self::SteamEngine => "steam_engine",
            Self::ElectricMotor => "electric_motor",
            Self::CarbonFiberWing => "carbon_fiber_wing",
            Self::JetpackChassis => "jetpack_chassis",
            Self::JetEngine => "jet_engine",
            Self::Fuel => "fuel",
            Self::Apple => "apple",
            Self::Coconut => "coconut",
            Self::CoffeeCherry => "coffee_cherry",
            Self::RoastedCoffee => "roasted_coffee",
            Self::CoffeeCup => "coffee_cup",
            Self::Espresso => "espresso",
            Self::Carrot => "carrot",
            Self::PineCone => "pine_cone",
            Self::RawMeat => "raw_meat",
            Self::CookedMeat => "cooked_meat",
            Self::RawFish => "raw_fish",
            Self::CookedFish => "cooked_fish",
            Self::FishCurry => "fish_curry",
            Self::RoastDodoFeast => "roast_dodo_feast",
            Self::FishCurryDeluxe => "fish_curry_deluxe",
            Self::AppleSapling => "apple_sapling",
            Self::PineSapling => "pine_sapling",
            Self::PalmSapling => "palm_sapling",
            Self::CopperCoin => "copper_coin",
            Self::GoldCoin => "gold_coin",
            Self::PlatinumCoin => "platinum_coin",
            Self::NorthPoleHat => "north_pole_hat",
            Self::SunriseHat => "sunrise_hat",
            Self::SouthPoleBoots => "south_pole_boots",
            Self::SunsetSkirt => "sunset_skirt",
            Self::WoodBackwall => "wood_backwall",
            Self::StoneBackwall => "stone_backwall",
            Self::BrickBackwall => "brick_backwall",
            Self::MarbleBackwall => "marble_backwall",
            Self::GlassBackwall => "glass_backwall",
            Self::SteelBackwall => "steel_backwall",
            Self::GlassWindow => "glass_window",
            Self::WoodDoor => "wood_door",
            Self::IronDoor => "iron_door",
            Self::Trapdoor => "trapdoor",
            Self::WoodPlatform => "wood_platform",
            Self::Stairs => "stairs",
            Self::Column => "column",
            Self::Ladder => "ladder",
            Self::Torch => "torch",
            Self::IceTorch => "ice_torch",
            Self::Lantern => "lantern",
            Self::OilLantern => "oil_lantern",
            Self::Portal => "portal",
            Self::TradePortal => "trade_portal",
            Self::Workbench => "workbench",
            Self::Campfire => "campfire",
            Self::CraftBench => "craft_bench",
            Self::WoodworkBench => "woodwork_bench",
            Self::Kiln => "kiln",
            Self::Furnace => "furnace",
            Self::ToolBench => "tool_bench",
            Self::TailorsBench => "tailors_bench",
            Self::ArmorBench => "armor_bench",
            Self::MetalworkBench => "metalwork_bench",
            Self::BuildersBench => "builders_bench",
            Self::Press => "press",
            Self::CompostBin => "compost_bin",
            Self::OilRefinery => "oil_refinery",
            Self::TrainYard => "train_yard",
            Self::ElectricMetalworkBench => "electric_metalwork_bench",
            Self::ElectricKiln => "electric_kiln",
            Self::ElectricFurnace => "electric_furnace",
            Self::ElectricStove => "electric_stove",
            Self::ElectricSluice => "electric_sluice",
            Self::WoodBed => "wood_bed",
            Self::SoftBed => "soft_bed",
            Self::GoldenBed => "golden_bed",
            Self::WoodChest => "wood_chest",
            Self::GoldChest => "gold_chest",
            Self::PortalChest => "portal_chest",
            Self::Basket => "basket",
            Self::SolarPanel => "solar_panel",
            Self::SteamGenerator => "steam_generator",
            Self::Flywheel => "flywheel",
            Self::Rail => "rail",
            Self::TrainStation => "train_station",
            Self::ElevatorShaft => "elevator_shaft",
            Self::ElevatorMotor => "elevator_motor",
            Self::WoodenBoat => "wooden_boat",
            Self::Handcar => "handcar",
            Self::SteamLocomotive => "steam_locomotive",
            Self::PassengerCar => "passenger_car",
            Self::FreightCar => "freight_car",
            Self::StonePickaxe => "stone_pickaxe",
            Self::CopperPickaxe => "copper_pickaxe",
            Self::BronzePickaxe => "bronze_pickaxe",
            Self::IronPickaxe => "iron_pickaxe",
            Self::SteelPickaxe => "steel_pickaxe",
            Self::GoldPickaxe => "gold_pickaxe",
            Self::TitaniumPickaxe => "titanium_pickaxe",
            Self::AmethystPickaxe => "amethyst_pickaxe",
            Self::SapphirePickaxe => "sapphire_pickaxe",
            Self::EmeraldPickaxe => "emerald_pickaxe",
            Self::RubyPickaxe => "ruby_pickaxe",
            Self::DiamondPickaxe => "diamond_pickaxe",
            Self::FlintSpade => "flint_spade",
            Self::StoneSpade => "stone_spade",
            Self::TinSpade => "tin_spade",
            Self::CopperSpade => "copper_spade",
            Self::BronzeSpade => "bronze_spade",
            Self::IronSpade => "iron_spade",
            Self::SteelSpade => "steel_spade",
            Self::GoldSpade => "gold_spade",
            Self::TitaniumSpade => "titanium_spade",
            Self::FlintAxe => "flint_axe",
            Self::StoneAxe => "stone_axe",
            Self::CopperAxe => "copper_axe",
            Self::IronAxe => "iron_axe",
            Self::SteelAxe => "steel_axe",
            Self::TitaniumAxe => "titanium_axe",
            Self::FlintMachete => "flint_machete",
            Self::BronzeMachete => "bronze_machete",
            Self::IronMachete => "iron_machete",
            Self::SteelMachete => "steel_machete",
            Self::Crowbar => "crowbar",
            Self::FlintSpear => "flint_spear",
            Self::CopperSword => "copper_sword",
            Self::BronzeSword => "bronze_sword",
            Self::IronSword => "iron_sword",
            Self::SteelSword => "steel_sword",
            Self::TitaniumSword => "titanium_sword",
            Self::WoodBow => "wood_bow",
            Self::CopperBow => "copper_bow",
            Self::GoldBow => "gold_bow",
            Self::Arrow => "arrow",
            Self::PoisonArrow => "poison_arrow",
            Self::LinenCap => "linen_cap",
            Self::LinenTunic => "linen_tunic",
            Self::LinenPants => "linen_pants",
            Self::LeatherJacket => "leather_jacket",
            Self::LeatherPants => "leather_pants",
            Self::LeatherBoots => "leather_boots",
            Self::FurCoat => "fur_coat",
            Self::FurHat => "fur_hat",
            Self::FurBoots => "fur_boots",
            Self::TinHelmet => "tin_helmet",
            Self::TinChestplate => "tin_chestplate",
            Self::TinLeggings => "tin_leggings",
            Self::TinBoots => "tin_boots",
            Self::IronHelmet => "iron_helmet",
            Self::IronChestplate => "iron_chestplate",
            Self::IronLeggings => "iron_leggings",
            Self::IronBoots => "iron_boots",
            Self::IceHelmet => "ice_helmet",
            Self::IceChestplate => "ice_chestplate",
            Self::IceLeggings => "ice_leggings",
            Self::IceBoots => "ice_boots",
            Self::TitaniumHelmet => "titanium_helmet",
            Self::TitaniumChestplate => "titanium_chestplate",
            Self::TitaniumLeggings => "titanium_leggings",
            Self::TitaniumBoots => "titanium_boots",
            Self::CarbonFiberHelmet => "carbon_fiber_helmet",
            Self::CarbonFiberChestplate => "carbon_fiber_chestplate",
            Self::CarbonFiberLeggings => "carbon_fiber_leggings",
            Self::CarbonFiberBoots => "carbon_fiber_boots",
            Self::Jetpack => "jetpack",
        }
    }

    pub fn from_id_str(raw: &str) -> Option<Self> {
        serde_json::from_str::<Self>(&format!("\"{raw}\"")).ok()
    }

    pub const fn place_tile(self) -> Option<TileId> {
        match self {
            Self::Dirt => Some(TileId::Dirt),
            Self::Clay => Some(TileId::Clay),
            Self::Compost => Some(TileId::Compost),
            Self::Sand => Some(TileId::Sand),
            Self::BlackSand => Some(TileId::BlackSand),
            Self::Gravel => Some(TileId::Gravel),
            Self::Limestone => Some(TileId::Limestone),
            Self::Sandstone => Some(TileId::Sandstone),
            Self::Stone => Some(TileId::Stone),
            Self::Marble => Some(TileId::Marble),
            Self::Ice => Some(TileId::Ice),
            Self::Wood => Some(TileId::WoodTrunk),
            Self::PalmWood => Some(TileId::PalmTrunk),
            Self::Plank => Some(TileId::WoodPlank),
            Self::StoneBrick => Some(TileId::StoneBrick),
            Self::RedBrick => Some(TileId::RedBrick),
            Self::MarbleBlock => Some(TileId::MarbleBlock),
            Self::CopperBlock => Some(TileId::CopperBlock),
            Self::BronzeBlock => Some(TileId::BronzeBlock),
            Self::IronBlock => Some(TileId::IronBlock),
            Self::SteelBlock => Some(TileId::SteelBlock),
            Self::GoldBlock => Some(TileId::GoldBlock),
            Self::TitaniumBlock => Some(TileId::TitaniumBlock),
            Self::PlatinumBlock => Some(TileId::PlatinumBlock),
            Self::GlassWindow => Some(TileId::GlassWindow),
            Self::BlackGlass => Some(TileId::BlackGlass),
            Self::WoodDoor => Some(TileId::WoodDoor),
            Self::IronDoor => Some(TileId::IronDoor),
            Self::Trapdoor => Some(TileId::Trapdoor),
            Self::WoodPlatform => Some(TileId::WoodPlatform),
            Self::Stairs => Some(TileId::Stairs),
            Self::Column => Some(TileId::Column),
            Self::Ladder => Some(TileId::Ladder),
            Self::Torch => Some(TileId::Torch),
            Self::IceTorch => Some(TileId::IceTorch),
            Self::Lantern => Some(TileId::Lantern),
            Self::OilLantern => Some(TileId::OilLantern),
            Self::Portal => Some(TileId::Portal),
            Self::TradePortal => Some(TileId::TradePortal),
            Self::Workbench => Some(TileId::Workbench),
            Self::Campfire => Some(TileId::Campfire),
            Self::CraftBench => Some(TileId::CraftBench),
            Self::WoodworkBench => Some(TileId::WoodworkBench),
            Self::Kiln => Some(TileId::Kiln),
            Self::Furnace => Some(TileId::Furnace),
            Self::ToolBench => Some(TileId::ToolBench),
            Self::TailorsBench => Some(TileId::TailorsBench),
            Self::ArmorBench => Some(TileId::ArmorBench),
            Self::MetalworkBench => Some(TileId::MetalworkBench),
            Self::BuildersBench => Some(TileId::BuildersBench),
            Self::Press => Some(TileId::Press),
            Self::CompostBin => Some(TileId::CompostBin),
            Self::OilRefinery => Some(TileId::OilRefinery),
            Self::TrainYard => Some(TileId::TrainYard),
            Self::ElectricMetalworkBench => Some(TileId::ElectricMetalworkBench),
            Self::ElectricKiln => Some(TileId::ElectricKiln),
            Self::ElectricFurnace => Some(TileId::ElectricFurnace),
            Self::ElectricStove => Some(TileId::ElectricStove),
            Self::ElectricSluice => Some(TileId::ElectricSluice),
            Self::WoodBed => Some(TileId::WoodBed),
            Self::SoftBed => Some(TileId::SoftBed),
            Self::GoldenBed => Some(TileId::GoldenBed),
            Self::WoodChest => Some(TileId::WoodChest),
            Self::GoldChest => Some(TileId::GoldChest),
            Self::PortalChest => Some(TileId::PortalChest),
            Self::SolarPanel => Some(TileId::SolarPanel),
            Self::SteamGenerator => Some(TileId::SteamGenerator),
            Self::Flywheel => Some(TileId::Flywheel),
            Self::CopperWire => Some(TileId::CopperWire),
            Self::Rail => Some(TileId::Rail),
            Self::TrainStation => Some(TileId::TrainStation),
            Self::ElevatorShaft => Some(TileId::ElevatorShaft),
            Self::ElevatorMotor => Some(TileId::ElevatorMotor),
            Self::Vine => Some(TileId::Vine),
            Self::AppleSapling => Some(TileId::AppleSapling),
            Self::PineSapling => Some(TileId::PineSapling),
            Self::PalmSapling => Some(TileId::PalmSapling),
            _ => None,
        }
    }

    pub const fn place_backwall(self) -> Option<BackwallId> {
        match self {
            Self::WoodBackwall => Some(BackwallId::WoodWall),
            Self::StoneBackwall => Some(BackwallId::StoneWall),
            Self::BrickBackwall => Some(BackwallId::BrickWall),
            Self::MarbleBackwall => Some(BackwallId::MarbleWall),
            Self::GlassBackwall => Some(BackwallId::GlassWall),
            Self::SteelBackwall => Some(BackwallId::SteelWall),
            _ => None,
        }
    }

    pub const fn plant_species(self) -> Option<PlantSpecies> {
        match self {
            Self::AppleSapling => Some(PlantSpecies::AppleTree),
            Self::PineSapling => Some(PlantSpecies::PineTree),
            Self::PalmSapling => Some(PlantSpecies::PalmTree),
            Self::FlaxSeed => Some(PlantSpecies::Flax),
            Self::Carrot => Some(PlantSpecies::Carrot),
            Self::CoffeeCherry => Some(PlantSpecies::Coffee),
            Self::Kelp => Some(PlantSpecies::Kelp),
            _ => None,
        }
    }

    pub const fn is_placeable(self) -> bool {
        self.place_tile().is_some()
            || self.place_backwall().is_some()
            || self.plant_species().is_some()
            || self.is_vehicle()
            || matches!(self, Self::EmptyBucket)
    }

    pub const fn is_fruit(self) -> bool {
        matches!(self, Self::Apple | Self::Coconut | Self::CoffeeCherry)
    }

    pub const fn is_relic(self) -> bool {
        matches!(
            self,
            Self::NorthPoleHat | Self::SunriseHat | Self::SouthPoleBoots | Self::SunsetSkirt
        )
    }

    pub const fn is_basket(self) -> bool {
        matches!(self, Self::Basket)
    }

    pub const fn is_vehicle(self) -> bool {
        matches!(
            self,
            Self::WoodenBoat
                | Self::Handcar
                | Self::SteamLocomotive
                | Self::PassengerCar
                | Self::FreightCar
        )
    }

    pub const fn fuel_units(self) -> f32 {
        match self {
            Self::Stick => 0.5,
            Self::Wood | Self::PalmWood | Self::Plank => 1.5,
            Self::Charcoal => 3.5,
            Self::Coal => 5.0,
            Self::Oil => 8.0,
            _ => 0.0,
        }
    }

    pub const fn coin_copper_value(self) -> Option<u64> {
        match self {
            Self::CopperCoin => Some(1),
            Self::GoldCoin => Some(100),
            Self::PlatinumCoin => Some(10_000),
            _ => None,
        }
    }

    pub const fn food_effect(self) -> Option<FoodEffect> {
        match self {
            Self::Apple => Some(FoodEffect {
                hunger: 26.0,
                health: 8.0,
                happiness: 6.0,
                energy: 4.0,
                warmth: 0.0,
                oxygen: 0.0,
                speed_buff_secs: 0.0,
            }),
            Self::Coconut => Some(FoodEffect {
                hunger: 24.0,
                health: 6.0,
                happiness: 5.0,
                energy: 6.0,
                warmth: -2.0,
                oxygen: 0.0,
                speed_buff_secs: 0.0,
            }),
            Self::Carrot => Some(FoodEffect {
                hunger: 22.0,
                health: 7.0,
                happiness: 5.0,
                energy: 4.0,
                warmth: 0.0,
                oxygen: 0.0,
                speed_buff_secs: 0.0,
            }),
            Self::CoffeeCherry => Some(FoodEffect {
                hunger: 10.0,
                health: 2.0,
                happiness: 4.0,
                energy: 14.0,
                warmth: 2.0,
                oxygen: 0.0,
                speed_buff_secs: 15.0,
            }),
            Self::CoffeeCup => Some(FoodEffect {
                hunger: 12.0,
                health: 4.0,
                happiness: 14.0,
                energy: 42.0,
                warmth: 10.0,
                oxygen: 0.0,
                speed_buff_secs: 60.0,
            }),
            Self::Espresso => Some(FoodEffect {
                hunger: 10.0,
                health: 4.0,
                happiness: 16.0,
                energy: 100.0,
                warmth: 12.0,
                oxygen: 0.0,
                speed_buff_secs: 120.0,
            }),
            Self::Kelp => Some(FoodEffect {
                hunger: 10.0,
                health: 2.0,
                happiness: 2.0,
                energy: 2.0,
                warmth: 0.0,
                oxygen: 65.0,
                speed_buff_secs: 0.0,
            }),
            Self::RawMeat => Some(FoodEffect {
                hunger: 16.0,
                health: 2.0,
                happiness: -4.0,
                energy: 0.0,
                warmth: 0.0,
                oxygen: 0.0,
                speed_buff_secs: 0.0,
            }),
            Self::CookedMeat => Some(FoodEffect {
                hunger: 48.0,
                health: 24.0,
                happiness: 14.0,
                energy: 10.0,
                warmth: 6.0,
                oxygen: 0.0,
                speed_buff_secs: 0.0,
            }),
            Self::RawFish => Some(FoodEffect {
                hunger: 14.0,
                health: 2.0,
                happiness: -2.0,
                energy: 0.0,
                warmth: 0.0,
                oxygen: 0.0,
                speed_buff_secs: 0.0,
            }),
            Self::CookedFish => Some(FoodEffect {
                hunger: 40.0,
                health: 20.0,
                happiness: 12.0,
                energy: 10.0,
                warmth: 4.0,
                oxygen: 0.0,
                speed_buff_secs: 0.0,
            }),
            Self::FishCurry => Some(FoodEffect {
                hunger: 60.0,
                health: 25.0,
                happiness: 18.0,
                energy: 12.0,
                warmth: 8.0,
                oxygen: 0.0,
                speed_buff_secs: 0.0,
            }),
            Self::RoastDodoFeast => Some(FoodEffect {
                hunger: 80.0,
                health: 35.0,
                happiness: 28.0,
                energy: 16.0,
                warmth: 8.0,
                oxygen: 0.0,
                speed_buff_secs: 0.0,
            }),
            Self::FishCurryDeluxe => Some(FoodEffect {
                hunger: 95.0,
                health: 45.0,
                happiness: 35.0,
                energy: 20.0,
                warmth: 10.0,
                oxygen: 0.0,
                speed_buff_secs: 0.0,
            }),
            _ => None,
        }
    }

    pub const fn tool_spec(self) -> Option<ToolSpec> {
        const fn base(
            kind: ToolKind,
            mining_speed: f32,
            attack_damage: f32,
            max_durability: u16,
        ) -> ToolSpec {
            ToolSpec {
                kind,
                mining_speed,
                attack_damage,
                max_durability,
                ore_yield_multiplier: 1,
                foliage_yield_multiplier: 1,
                gold_bonus_drops: false,
                attack_reach_tiles: 2,
                requires_ammo: false,
            }
        }
        const fn with_ore(mut s: ToolSpec, mult: u32) -> ToolSpec {
            s.ore_yield_multiplier = mult;
            s
        }
        const fn with_foliage(mut s: ToolSpec, mult: u32) -> ToolSpec {
            s.foliage_yield_multiplier = mult;
            s
        }
        const fn with_gold(mut s: ToolSpec) -> ToolSpec {
            s.gold_bonus_drops = true;
            s
        }
        const fn with_reach(mut s: ToolSpec, reach: u8) -> ToolSpec {
            s.attack_reach_tiles = reach;
            s
        }
        const fn with_ammo(mut s: ToolSpec) -> ToolSpec {
            s.requires_ammo = true;
            s
        }
        let spec = match self {
            Self::StonePickaxe => base(ToolKind::Pickaxe, 1.8, 8.0, 48),
            Self::CopperPickaxe => base(ToolKind::Pickaxe, 2.4, 10.0, 80),
            Self::BronzePickaxe => base(ToolKind::Pickaxe, 2.8, 11.0, 110),
            Self::IronPickaxe => base(ToolKind::Pickaxe, 3.3, 13.0, 150),
            Self::SteelPickaxe => base(ToolKind::Pickaxe, 4.0, 15.0, 220),
            Self::GoldPickaxe => with_gold(with_ore(base(ToolKind::Pickaxe, 3.8, 12.0, 120), 2)),
            Self::TitaniumPickaxe => base(ToolKind::Pickaxe, 5.2, 18.0, 340),
            Self::AmethystPickaxe => with_ore(base(ToolKind::Pickaxe, 3.6, 13.0, 180), 2),
            Self::SapphirePickaxe => with_ore(base(ToolKind::Pickaxe, 4.0, 14.0, 220), 3),
            Self::EmeraldPickaxe => with_ore(base(ToolKind::Pickaxe, 4.4, 15.0, 260), 4),
            Self::RubyPickaxe => with_ore(base(ToolKind::Pickaxe, 4.8, 16.0, 300), 5),
            Self::DiamondPickaxe => with_ore(base(ToolKind::Pickaxe, 5.5, 18.0, 380), 6),
            Self::FlintSpade => base(ToolKind::Spade, 1.5, 6.5, 36),
            Self::StoneSpade => base(ToolKind::Spade, 1.9, 7.0, 48),
            Self::TinSpade => base(ToolKind::Spade, 2.2, 7.5, 64),
            Self::CopperSpade => base(ToolKind::Spade, 2.5, 8.0, 80),
            Self::BronzeSpade => base(ToolKind::Spade, 2.9, 9.0, 110),
            Self::IronSpade => base(ToolKind::Spade, 3.4, 10.0, 150),
            Self::SteelSpade => base(ToolKind::Spade, 4.0, 12.0, 220),
            Self::GoldSpade => with_gold(base(ToolKind::Spade, 3.8, 10.0, 120)),
            Self::TitaniumSpade => base(ToolKind::Spade, 5.0, 14.0, 340),
            Self::FlintAxe => base(ToolKind::Axe, 1.5, 8.0, 36),
            Self::StoneAxe => base(ToolKind::Axe, 1.9, 9.0, 48),
            Self::CopperAxe => base(ToolKind::Axe, 2.5, 11.0, 80),
            Self::IronAxe => base(ToolKind::Axe, 3.4, 14.0, 150),
            Self::SteelAxe => base(ToolKind::Axe, 4.1, 16.0, 220),
            Self::TitaniumAxe => base(ToolKind::Axe, 5.0, 19.0, 340),
            Self::FlintMachete => with_foliage(base(ToolKind::Machete, 2.2, 10.0, 60), 2),
            Self::BronzeMachete => with_foliage(base(ToolKind::Machete, 2.8, 13.0, 110), 3),
            Self::IronMachete => with_foliage(base(ToolKind::Machete, 3.5, 16.0, 160), 4),
            Self::SteelMachete => with_foliage(base(ToolKind::Machete, 4.2, 19.0, 220), 5),
            Self::Crowbar => base(ToolKind::Crowbar, 5.0, 12.0, 180),
            Self::FlintSpear => with_reach(base(ToolKind::Spear, 1.1, 14.0, 75), 3),
            Self::CopperSword => base(ToolKind::Sword, 1.2, 20.0, 90),
            Self::BronzeSword => base(ToolKind::Sword, 1.2, 24.0, 120),
            Self::IronSword => base(ToolKind::Sword, 1.2, 32.0, 180),
            Self::SteelSword => base(ToolKind::Sword, 1.2, 44.0, 250),
            Self::TitaniumSword => base(ToolKind::Sword, 1.2, 60.0, 380),
            Self::WoodBow => with_ammo(with_reach(base(ToolKind::Bow, 1.0, 16.0, 90), 6)),
            Self::CopperBow => with_ammo(with_reach(base(ToolKind::Bow, 1.0, 22.0, 130), 6)),
            Self::GoldBow => with_ammo(with_reach(base(ToolKind::Bow, 1.0, 34.0, 160), 6)),
            _ => return None,
        };
        Some(spec)
    }

    pub const fn armor_spec(self) -> Option<ArmorSpec> {
        const fn mk(
            slot: EquipSlot,
            defense: f32,
            cold_insulation: f32,
            heat_cooling: f32,
            max_durability: Option<u16>,
            move_speed_mult: f32,
        ) -> ArmorSpec {
            ArmorSpec {
                slot,
                defense,
                thermal: ThermalModifier {
                    cold_insulation,
                    heat_cooling,
                },
                max_durability,
                move_speed_mult,
            }
        }
        let spec = match self {
            Self::LinenCap => mk(EquipSlot::Head, 0.02, 2.0, 6.0, Some(80), 1.0),
            Self::LinenTunic => mk(EquipSlot::Torso, 0.04, 3.0, 12.0, Some(80), 1.0),
            Self::LinenPants => mk(EquipSlot::Legs, 0.04, 3.0, 10.0, Some(80), 1.0),
            Self::LeatherJacket => mk(EquipSlot::Torso, 0.10, 12.0, 2.0, Some(120), 1.0),
            Self::LeatherPants => mk(EquipSlot::Legs, 0.08, 10.0, 2.0, Some(120), 1.0),
            Self::LeatherBoots => mk(EquipSlot::Feet, 0.06, 8.0, 2.0, Some(120), 1.10),
            Self::FurCoat => mk(EquipSlot::Torso, 0.12, 26.0, 0.0, Some(140), 1.0),
            Self::FurHat => mk(EquipSlot::Head, 0.08, 18.0, 0.0, Some(140), 1.0),
            Self::FurBoots => mk(EquipSlot::Feet, 0.08, 16.0, 0.0, Some(140), 1.0),
            Self::NorthPoleHat => mk(EquipSlot::Head, 0.12, 45.0, 10.0, None, 1.0),
            Self::SunriseHat => mk(EquipSlot::Head, 0.12, 12.0, 30.0, None, 1.0),
            Self::SouthPoleBoots => mk(EquipSlot::Feet, 0.12, 30.0, 10.0, None, 1.25),
            Self::SunsetSkirt => mk(EquipSlot::Legs, 0.12, 12.0, 30.0, None, 1.0),
            Self::TinHelmet => mk(EquipSlot::Head, 0.10, 4.0, 4.0, Some(140), 1.0),
            Self::TinChestplate => mk(EquipSlot::Torso, 0.14, 4.0, 4.0, Some(140), 1.0),
            Self::TinLeggings => mk(EquipSlot::Legs, 0.10, 4.0, 4.0, Some(140), 1.0),
            Self::TinBoots => mk(EquipSlot::Feet, 0.06, 4.0, 4.0, Some(140), 1.0),
            Self::IronHelmet => mk(EquipSlot::Head, 0.14, 5.0, 4.0, Some(200), 1.0),
            Self::IronChestplate => mk(EquipSlot::Torso, 0.18, 5.0, 4.0, Some(200), 1.0),
            Self::IronLeggings => mk(EquipSlot::Legs, 0.14, 5.0, 4.0, Some(200), 1.0),
            Self::IronBoots => mk(EquipSlot::Feet, 0.10, 5.0, 4.0, Some(200), 1.0),
            Self::IceHelmet => mk(EquipSlot::Head, 0.14, 0.0, 24.0, Some(180), 1.0),
            Self::IceChestplate => mk(EquipSlot::Torso, 0.18, 0.0, 28.0, Some(180), 1.0),
            Self::IceLeggings => mk(EquipSlot::Legs, 0.10, 0.0, 20.0, Some(180), 1.0),
            Self::IceBoots => mk(EquipSlot::Feet, 0.08, 0.0, 20.0, Some(180), 1.0),
            Self::TitaniumHelmet => mk(EquipSlot::Head, 0.18, 8.0, 8.0, Some(320), 1.0),
            Self::TitaniumChestplate => mk(EquipSlot::Torso, 0.24, 8.0, 8.0, Some(320), 1.0),
            Self::TitaniumLeggings => mk(EquipSlot::Legs, 0.18, 8.0, 8.0, Some(320), 1.0),
            Self::TitaniumBoots => mk(EquipSlot::Feet, 0.14, 8.0, 8.0, Some(320), 1.0),
            Self::CarbonFiberHelmet => mk(EquipSlot::Head, 0.20, 10.0, 12.0, Some(380), 1.0),
            Self::CarbonFiberChestplate => mk(EquipSlot::Torso, 0.26, 10.0, 12.0, Some(380), 1.0),
            Self::CarbonFiberLeggings => mk(EquipSlot::Legs, 0.20, 10.0, 12.0, Some(380), 1.0),
            Self::CarbonFiberBoots => mk(EquipSlot::Feet, 0.16, 10.0, 12.0, Some(380), 1.05),
            Self::Jetpack => mk(EquipSlot::Torso, 0.16, 8.0, 8.0, Some(300), 1.0),
            _ => return None,
        };
        Some(spec)
    }

    pub const fn max_durability(self) -> Option<u16> {
        if let Some(tool) = self.tool_spec() {
            return Some(tool.max_durability);
        }
        if let Some(armor) = self.armor_spec() {
            return armor.max_durability;
        }
        None
    }

    pub const fn max_stack(self) -> u16 {
        if self.max_durability().is_some()
            || self.is_relic()
            || self.is_basket()
            || self.is_vehicle()
            || matches!(self, Self::WaterBucket | Self::OilBucket)
        {
            1
        } else {
            99
        }
    }

    pub const fn equip_slot(self) -> Option<EquipSlot> {
        match self.armor_spec() {
            Some(spec) => Some(spec.slot),
            None => None,
        }
    }

    pub const fn mining_speed_for(self, tile: TileId) -> f32 {
        let Some(spec) = self.tool_spec() else {
            return 1.0;
        };
        match spec.kind {
            ToolKind::Pickaxe if tile.is_rock() => spec.mining_speed,
            ToolKind::Spade if tile.is_soil() => spec.mining_speed,
            ToolKind::Axe if tile.is_wood() => spec.mining_speed,
            ToolKind::Machete if tile.is_foliage() || tile.is_wood() => spec.mining_speed,
            ToolKind::Crowbar if tile.is_rail() || tile.station_kind().is_some() => {
                spec.mining_speed
            }
            _ => 1.0,
        }
    }

    pub const fn attack_damage(self) -> f32 {
        match self.tool_spec() {
            Some(spec) => spec.attack_damage,
            None => 6.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HitboxSize {
    pub half_w: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CreatureKind {
    Dodo,
    Dropbear,
    Shark,
    Fish,
    Scorpion,
    CaveTroll,
}

impl CreatureKind {
    pub const fn id_str(self) -> &'static str {
        match self {
            Self::Dodo => "dodo",
            Self::Dropbear => "dropbear",
            Self::Shark => "shark",
            Self::Fish => "fish",
            Self::Scorpion => "scorpion",
            Self::CaveTroll => "cave_troll",
        }
    }

    pub const fn max_hp(self) -> f32 {
        match self {
            Self::Dodo => 20.0,
            Self::Dropbear => 36.0,
            Self::Shark => 55.0,
            Self::Fish => 10.0,
            Self::Scorpion => 34.0,
            Self::CaveTroll => 85.0,
        }
    }

    pub const fn is_hostile(self) -> bool {
        matches!(
            self,
            Self::Dropbear | Self::Shark | Self::Scorpion | Self::CaveTroll
        )
    }

    pub const fn is_aquatic(self) -> bool {
        matches!(self, Self::Shark | Self::Fish)
    }

    pub const fn attack_damage(self) -> f32 {
        match self {
            Self::Dodo | Self::Fish => 0.0,
            Self::Scorpion => 10.0,
            Self::Dropbear => 11.0,
            Self::CaveTroll => 15.0,
            Self::Shark => 18.0,
        }
    }

    pub const fn hitbox_size(self) -> HitboxSize {
        match self {
            Self::Dodo => HitboxSize {
                half_w: 0.38,
                height: 0.85,
            },
            Self::Dropbear => HitboxSize {
                half_w: 0.42,
                height: 0.90,
            },
            Self::Shark => HitboxSize {
                half_w: 0.70,
                height: 0.70,
            },
            Self::Fish => HitboxSize {
                half_w: 0.34,
                height: 0.45,
            },
            Self::Scorpion => HitboxSize {
                half_w: 0.42,
                height: 0.55,
            },
            Self::CaveTroll => HitboxSize {
                half_w: 0.48,
                height: 1.75,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn d4_all_237_item_ids_round_trip_id_str_and_serde() {
        const ALL_ITEMS: &[ItemId] = &[
            ItemId::Dirt,
            ItemId::Clay,
            ItemId::Compost,
            ItemId::Sand,
            ItemId::BlackSand,
            ItemId::Gravel,
            ItemId::Limestone,
            ItemId::Sandstone,
            ItemId::Stone,
            ItemId::Marble,
            ItemId::Ice,
            ItemId::Flint,
            ItemId::Wood,
            ItemId::PalmWood,
            ItemId::Stick,
            ItemId::Plank,
            ItemId::Flax,
            ItemId::FlaxSeed,
            ItemId::Linen,
            ItemId::StringItem,
            ItemId::Leather,
            ItemId::Fur,
            ItemId::Feather,
            ItemId::Vine,
            ItemId::Kelp,
            ItemId::Oil,
            ItemId::Dye,
            ItemId::EmptyBucket,
            ItemId::WaterBucket,
            ItemId::OilBucket,
            ItemId::Charcoal,
            ItemId::Coal,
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
            ItemId::TimeCrystal,
            ItemId::CopperIngot,
            ItemId::TinIngot,
            ItemId::BronzeIngot,
            ItemId::IronIngot,
            ItemId::PigIron,
            ItemId::SteelIngot,
            ItemId::GoldIngot,
            ItemId::TitaniumIngot,
            ItemId::PlatinumIngot,
            ItemId::SiliconIngot,
            ItemId::SiliconWafer,
            ItemId::Epoxy,
            ItemId::CarbonFiber,
            ItemId::CarbonFiberSheet,
            ItemId::Glass,
            ItemId::BlackGlass,
            ItemId::RedBrick,
            ItemId::StoneBrick,
            ItemId::MarbleBlock,
            ItemId::CopperBlock,
            ItemId::BronzeBlock,
            ItemId::IronBlock,
            ItemId::SteelBlock,
            ItemId::GoldBlock,
            ItemId::TitaniumBlock,
            ItemId::PlatinumBlock,
            ItemId::CopperWire,
            ItemId::ClayCup,
            ItemId::IronPot,
            ItemId::Magnet,
            ItemId::SteamEngine,
            ItemId::ElectricMotor,
            ItemId::CarbonFiberWing,
            ItemId::JetpackChassis,
            ItemId::JetEngine,
            ItemId::Fuel,
            ItemId::Apple,
            ItemId::Coconut,
            ItemId::CoffeeCherry,
            ItemId::RoastedCoffee,
            ItemId::CoffeeCup,
            ItemId::Espresso,
            ItemId::Carrot,
            ItemId::PineCone,
            ItemId::RawMeat,
            ItemId::CookedMeat,
            ItemId::RawFish,
            ItemId::CookedFish,
            ItemId::FishCurry,
            ItemId::RoastDodoFeast,
            ItemId::FishCurryDeluxe,
            ItemId::AppleSapling,
            ItemId::PineSapling,
            ItemId::PalmSapling,
            ItemId::CopperCoin,
            ItemId::GoldCoin,
            ItemId::PlatinumCoin,
            ItemId::NorthPoleHat,
            ItemId::SunriseHat,
            ItemId::SouthPoleBoots,
            ItemId::SunsetSkirt,
            ItemId::WoodBackwall,
            ItemId::StoneBackwall,
            ItemId::BrickBackwall,
            ItemId::MarbleBackwall,
            ItemId::GlassBackwall,
            ItemId::SteelBackwall,
            ItemId::GlassWindow,
            ItemId::WoodDoor,
            ItemId::IronDoor,
            ItemId::Trapdoor,
            ItemId::WoodPlatform,
            ItemId::Stairs,
            ItemId::Column,
            ItemId::Ladder,
            ItemId::Torch,
            ItemId::IceTorch,
            ItemId::Lantern,
            ItemId::OilLantern,
            ItemId::Portal,
            ItemId::TradePortal,
            ItemId::Workbench,
            ItemId::Campfire,
            ItemId::CraftBench,
            ItemId::WoodworkBench,
            ItemId::Kiln,
            ItemId::Furnace,
            ItemId::ToolBench,
            ItemId::TailorsBench,
            ItemId::ArmorBench,
            ItemId::MetalworkBench,
            ItemId::BuildersBench,
            ItemId::Press,
            ItemId::CompostBin,
            ItemId::OilRefinery,
            ItemId::TrainYard,
            ItemId::ElectricMetalworkBench,
            ItemId::ElectricKiln,
            ItemId::ElectricFurnace,
            ItemId::ElectricStove,
            ItemId::ElectricSluice,
            ItemId::WoodBed,
            ItemId::SoftBed,
            ItemId::GoldenBed,
            ItemId::WoodChest,
            ItemId::GoldChest,
            ItemId::PortalChest,
            ItemId::Basket,
            ItemId::SolarPanel,
            ItemId::SteamGenerator,
            ItemId::Flywheel,
            ItemId::Rail,
            ItemId::TrainStation,
            ItemId::ElevatorShaft,
            ItemId::ElevatorMotor,
            ItemId::WoodenBoat,
            ItemId::Handcar,
            ItemId::SteamLocomotive,
            ItemId::PassengerCar,
            ItemId::FreightCar,
            ItemId::StonePickaxe,
            ItemId::CopperPickaxe,
            ItemId::BronzePickaxe,
            ItemId::IronPickaxe,
            ItemId::SteelPickaxe,
            ItemId::GoldPickaxe,
            ItemId::TitaniumPickaxe,
            ItemId::AmethystPickaxe,
            ItemId::SapphirePickaxe,
            ItemId::EmeraldPickaxe,
            ItemId::RubyPickaxe,
            ItemId::DiamondPickaxe,
            ItemId::FlintSpade,
            ItemId::StoneSpade,
            ItemId::TinSpade,
            ItemId::CopperSpade,
            ItemId::BronzeSpade,
            ItemId::IronSpade,
            ItemId::SteelSpade,
            ItemId::GoldSpade,
            ItemId::TitaniumSpade,
            ItemId::FlintAxe,
            ItemId::StoneAxe,
            ItemId::CopperAxe,
            ItemId::IronAxe,
            ItemId::SteelAxe,
            ItemId::TitaniumAxe,
            ItemId::FlintMachete,
            ItemId::BronzeMachete,
            ItemId::IronMachete,
            ItemId::SteelMachete,
            ItemId::Crowbar,
            ItemId::FlintSpear,
            ItemId::CopperSword,
            ItemId::BronzeSword,
            ItemId::IronSword,
            ItemId::SteelSword,
            ItemId::TitaniumSword,
            ItemId::WoodBow,
            ItemId::CopperBow,
            ItemId::GoldBow,
            ItemId::Arrow,
            ItemId::PoisonArrow,
            ItemId::LinenCap,
            ItemId::LinenTunic,
            ItemId::LinenPants,
            ItemId::LeatherJacket,
            ItemId::LeatherPants,
            ItemId::LeatherBoots,
            ItemId::FurCoat,
            ItemId::FurHat,
            ItemId::FurBoots,
            ItemId::TinHelmet,
            ItemId::TinChestplate,
            ItemId::TinLeggings,
            ItemId::TinBoots,
            ItemId::IronHelmet,
            ItemId::IronChestplate,
            ItemId::IronLeggings,
            ItemId::IronBoots,
            ItemId::IceHelmet,
            ItemId::IceChestplate,
            ItemId::IceLeggings,
            ItemId::IceBoots,
            ItemId::TitaniumHelmet,
            ItemId::TitaniumChestplate,
            ItemId::TitaniumLeggings,
            ItemId::TitaniumBoots,
            ItemId::CarbonFiberHelmet,
            ItemId::CarbonFiberChestplate,
            ItemId::CarbonFiberLeggings,
            ItemId::CarbonFiberBoots,
            ItemId::Jetpack,
        ];
        assert_eq!(ALL_ITEMS.len(), 237);
        assert_eq!(ItemId::StringItem.id_str(), "string");
        assert_eq!(ItemId::from_id_str("string"), Some(ItemId::StringItem));

        let mut seen = std::collections::BTreeSet::new();
        for &item in ALL_ITEMS {
            assert!(seen.insert(item), "duplicate item {item:?} in ALL_ITEMS");
            let id = item.id_str();
            assert_eq!(
                ItemId::from_id_str(id),
                Some(item),
                "ItemId::from_id_str({id:?}) failed for {item:?}"
            );
            let serialized = serde_json::to_string(&item).expect("serialize item");
            assert_eq!(serialized, format!("\"{id}\""));
        }
    }
}
