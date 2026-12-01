use serde::{Deserialize, Serialize};

pub const WORLD_W: usize = 256;
pub const WORLD_H: usize = 96;
pub const SURFACE_BASE: i32 = 34;
pub const SPAWN_X: i32 = 128;
pub const MAX_ACTION_QUEUE: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Biome {
    Temperate,
    Desert,
    Alpine,
}

impl Biome {
    pub fn display_name_ko(self) -> &'static str {
        match self {
            Self::Temperate => "온대 숲",
            Self::Desert => "사막",
            Self::Alpine => "설산",
        }
    }

    pub fn base_temp_offset(self) -> f32 {
        match self {
            Self::Temperate => 0.0,
            Self::Desert => 16.0,
            Self::Alpine => -26.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum TileId {
    Air = 0,
    Dirt = 1,
    Grass = 2,
    Sand = 3,
    Snow = 4,
    Stone = 5,
    Limestone = 6,
    Bedrock = 7,
    Magma = 8,
    CoalOre = 9,
    CopperOre = 10,
    TinOre = 11,
    IronOre = 12,
    GoldOre = 13,
    DiamondOre = 14,
    WoodTrunk = 15,
    Leaves = 16,
    AppleLeaves = 17,
    PineLeaves = 18,
    Cactus = 19,
    WoodPlank = 20,
    StoneBrick = 21,
    Ladder = 22,
    Torch = 23,
    Portal = 24,
    Workbench = 25,
    Campfire = 26,
    WoodBed = 27,
    Furnace = 28,
}

impl TileId {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Dirt,
            2 => Self::Grass,
            3 => Self::Sand,
            4 => Self::Snow,
            5 => Self::Stone,
            6 => Self::Limestone,
            7 => Self::Bedrock,
            8 => Self::Magma,
            9 => Self::CoalOre,
            10 => Self::CopperOre,
            11 => Self::TinOre,
            12 => Self::IronOre,
            13 => Self::GoldOre,
            14 => Self::DiamondOre,
            15 => Self::WoodTrunk,
            16 => Self::Leaves,
            17 => Self::AppleLeaves,
            18 => Self::PineLeaves,
            19 => Self::Cactus,
            20 => Self::WoodPlank,
            21 => Self::StoneBrick,
            22 => Self::Ladder,
            23 => Self::Torch,
            24 => Self::Portal,
            25 => Self::Workbench,
            26 => Self::Campfire,
            27 => Self::WoodBed,
            28 => Self::Furnace,
            _ => Self::Air,
        }
    }

    pub fn is_solid(self) -> bool {
        !matches!(
            self,
            Self::Air
                | Self::WoodTrunk
                | Self::Leaves
                | Self::AppleLeaves
                | Self::PineLeaves
                | Self::Cactus
                | Self::Ladder
                | Self::Torch
                | Self::Portal
                | Self::Workbench
                | Self::Campfire
                | Self::WoodBed
                | Self::Furnace
        )
    }

    pub fn is_opaque(self) -> bool {
        self.is_solid()
    }

    pub fn is_climbable(self) -> bool {
        matches!(self, Self::Ladder)
    }

    pub fn is_mineable(self) -> bool {
        !matches!(self, Self::Air | Self::Bedrock | Self::Portal)
    }

    pub fn station_kind(self) -> Option<StationKind> {
        match self {
            Self::Portal => Some(StationKind::Portal),
            Self::Workbench => Some(StationKind::Workbench),
            Self::Campfire => Some(StationKind::Campfire),
            Self::WoodBed => Some(StationKind::Bed),
            Self::Furnace => Some(StationKind::Furnace),
            _ => None,
        }
    }

    pub fn light_emission(self) -> u8 {
        match self {
            Self::Portal => 14,
            Self::Torch => 14,
            Self::Campfire => 14,
            Self::Furnace => 13,
            Self::Magma => 10,
            _ => 0,
        }
    }

    pub fn heat_radius(self) -> Option<(f32, f32)> {
        match self {
            Self::Campfire => Some((7.0, 34.0)),
            Self::Furnace => Some((6.0, 28.0)),
            Self::Portal => Some((5.0, 14.0)),
            Self::Torch => Some((3.5, 8.0)),
            Self::Magma => Some((5.0, 26.0)),
            _ => None,
        }
    }

    pub fn hardness(self) -> f32 {
        match self {
            Self::Air | Self::Bedrock | Self::Portal => f32::INFINITY,
            Self::Leaves | Self::AppleLeaves | Self::PineLeaves | Self::Torch | Self::Ladder => 0.35,
            Self::Dirt | Self::Grass | Self::Sand | Self::Snow | Self::Cactus => 0.75,
            Self::WoodTrunk | Self::WoodPlank | Self::Workbench | Self::Campfire | Self::WoodBed => 1.0,
            Self::Stone | Self::Limestone | Self::StoneBrick | Self::Furnace | Self::CoalOre => 1.5,
            Self::CopperOre | Self::TinOre => 1.85,
            Self::IronOre => 2.2,
            Self::GoldOre => 2.6,
            Self::DiamondOre | Self::Magma => 3.2,
        }
    }

    pub fn is_soil(self) -> bool {
        matches!(self, Self::Dirt | Self::Grass | Self::Sand | Self::Snow)
    }

    pub fn is_rock(self) -> bool {
        matches!(
            self,
            Self::Stone
                | Self::Limestone
                | Self::StoneBrick
                | Self::CoalOre
                | Self::CopperOre
                | Self::TinOre
                | Self::IronOre
                | Self::GoldOre
                | Self::DiamondOre
                | Self::Magma
                | Self::Furnace
        )
    }

    pub fn drop_item(self) -> Option<(ItemId, u32)> {
        match self {
            Self::Dirt | Self::Grass | Self::Snow => Some((ItemId::Dirt, 1)),
            Self::Sand => Some((ItemId::Sand, 1)),
            Self::Stone | Self::Limestone => Some((ItemId::Stone, 1)),
            Self::StoneBrick => Some((ItemId::StoneBrick, 1)),
            Self::CoalOre => Some((ItemId::Coal, 2)),
            Self::CopperOre => Some((ItemId::CopperOre, 1)),
            Self::TinOre => Some((ItemId::TinOre, 1)),
            Self::IronOre => Some((ItemId::IronOre, 1)),
            Self::GoldOre => Some((ItemId::GoldOre, 1)),
            Self::DiamondOre => Some((ItemId::Diamond, 1)),
            Self::Magma => Some((ItemId::Coal, 1)),
            Self::WoodTrunk => Some((ItemId::Wood, 2)),
            Self::Leaves | Self::PineLeaves => Some((ItemId::Stick, 1)),
            Self::AppleLeaves => Some((ItemId::Apple, 2)),
            Self::Cactus => Some((ItemId::Apple, 1)),
            Self::WoodPlank => Some((ItemId::Plank, 1)),
            Self::Ladder => Some((ItemId::Ladder, 1)),
            Self::Torch => Some((ItemId::Torch, 1)),
            Self::Workbench => Some((ItemId::Workbench, 1)),
            Self::Campfire => Some((ItemId::Campfire, 1)),
            Self::WoodBed => Some((ItemId::WoodBed, 1)),
            Self::Furnace => Some((ItemId::Furnace, 1)),
            Self::Air | Self::Bedrock | Self::Portal => None,
        }
    }

    pub fn display_name_ko(self) -> &'static str {
        match self {
            Self::Air => "공기",
            Self::Dirt => "흙",
            Self::Grass => "잔디 흙",
            Self::Sand => "모래",
            Self::Snow => "눈 덮인 흙",
            Self::Stone => "돌",
            Self::Limestone => "석회암",
            Self::Bedrock => "기반암",
            Self::Magma => "마그마",
            Self::CoalOre => "석탄 광맥",
            Self::CopperOre => "구리 광맥",
            Self::TinOre => "주석 광맥",
            Self::IronOre => "철 광맥",
            Self::GoldOre => "금 광맥",
            Self::DiamondOre => "다이아몬드 광맥",
            Self::WoodTrunk => "나무 줄기",
            Self::Leaves => "나뭇잎",
            Self::AppleLeaves => "사과나무 잎",
            Self::PineLeaves => "소나무 잎",
            Self::Cactus => "선인장",
            Self::WoodPlank => "나무 판자",
            Self::StoneBrick => "석재 벽돌",
            Self::Ladder => "사다리",
            Self::Torch => "횃불",
            Self::Portal => "스폰 포털",
            Self::Workbench => "작업대",
            Self::Campfire => "모닥불",
            Self::WoodBed => "나무 침대",
            Self::Furnace => "용광로",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum BackwallId {
    None = 0,
    CaveDirt = 1,
    CaveStone = 2,
    WoodWall = 3,
    StoneWall = 4,
}

impl BackwallId {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::CaveDirt,
            2 => Self::CaveStone,
            3 => Self::WoodWall,
            4 => Self::StoneWall,
            _ => Self::None,
        }
    }

    pub fn provides_shelter(self) -> bool {
        matches!(self, Self::WoodWall | Self::StoneWall)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StationKind {
    Portal,
    Workbench,
    Campfire,
    Bed,
    Furnace,
}

impl StationKind {
    pub fn display_name_ko(self) -> &'static str {
        match self {
            Self::Portal => "스폰 포털",
            Self::Workbench => "작업대",
            Self::Campfire => "모닥불",
            Self::Bed => "나무 침대",
            Self::Furnace => "용광로",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemId {
    Dirt,
    Sand,
    Stone,
    Wood,
    Stick,
    Plank,
    Apple,
    RawMeat,
    CookedMeat,
    Feather,
    Coal,
    CopperOre,
    TinOre,
    IronOre,
    GoldOre,
    Diamond,
    CopperIngot,
    BronzeIngot,
    IronIngot,
    GoldIngot,
    Torch,
    Ladder,
    WoodBackwall,
    StoneBrick,
    Workbench,
    Campfire,
    WoodBed,
    Furnace,
    StonePickaxe,
    StoneSpade,
    CopperPickaxe,
    BronzePickaxe,
    IronPickaxe,
    DiamondPickaxe,
    CopperSword,
    IronSword,
    FurCoat,
}

impl ItemId {
    pub fn all() -> &'static [ItemId] {
        use ItemId::*;
        &[
            Wood, Stick, Plank, Dirt, Sand, Stone, StoneBrick, WoodBackwall,
            Torch, Ladder, Workbench, Campfire, WoodBed, Furnace,
            Apple, RawMeat, CookedMeat, Feather,
            Coal, CopperOre, TinOre, IronOre, GoldOre, Diamond,
            CopperIngot, BronzeIngot, IronIngot, GoldIngot,
            StonePickaxe, StoneSpade, CopperPickaxe, BronzePickaxe, IronPickaxe, DiamondPickaxe,
            CopperSword, IronSword, FurCoat,
        ]
    }

    pub fn id_str(self) -> &'static str {
        match self {
            Self::Dirt => "dirt",
            Self::Sand => "sand",
            Self::Stone => "stone",
            Self::Wood => "wood",
            Self::Stick => "stick",
            Self::Plank => "plank",
            Self::Apple => "apple",
            Self::RawMeat => "raw_meat",
            Self::CookedMeat => "cooked_meat",
            Self::Feather => "feather",
            Self::Coal => "coal",
            Self::CopperOre => "copper_ore",
            Self::TinOre => "tin_ore",
            Self::IronOre => "iron_ore",
            Self::GoldOre => "gold_ore",
            Self::Diamond => "diamond",
            Self::CopperIngot => "copper_ingot",
            Self::BronzeIngot => "bronze_ingot",
            Self::IronIngot => "iron_ingot",
            Self::GoldIngot => "gold_ingot",
            Self::Torch => "torch",
            Self::Ladder => "ladder",
            Self::WoodBackwall => "wood_backwall",
            Self::StoneBrick => "stone_brick",
            Self::Workbench => "workbench",
            Self::Campfire => "campfire",
            Self::WoodBed => "wood_bed",
            Self::Furnace => "furnace",
            Self::StonePickaxe => "stone_pickaxe",
            Self::StoneSpade => "stone_spade",
            Self::CopperPickaxe => "copper_pickaxe",
            Self::BronzePickaxe => "bronze_pickaxe",
            Self::IronPickaxe => "iron_pickaxe",
            Self::DiamondPickaxe => "diamond_pickaxe",
            Self::CopperSword => "copper_sword",
            Self::IronSword => "iron_sword",
            Self::FurCoat => "fur_coat",
        }
    }

    pub fn from_id_str(raw: &str) -> Option<Self> {
        Self::all().iter().copied().find(|item| item.id_str() == raw)
    }

    pub fn display_name_ko(self) -> &'static str {
        match self {
            Self::Dirt => "흙",
            Self::Sand => "모래",
            Self::Stone => "돌",
            Self::Wood => "통나무",
            Self::Stick => "나뭇가지",
            Self::Plank => "나무 판자",
            Self::Apple => "사과",
            Self::RawMeat => "생 도도고기",
            Self::CookedMeat => "구운 도도고기",
            Self::Feather => "도도 깃털",
            Self::Coal => "석탄",
            Self::CopperOre => "구리 원석",
            Self::TinOre => "주석 원석",
            Self::IronOre => "철 원석",
            Self::GoldOre => "금 원석",
            Self::Diamond => "다이아몬드",
            Self::CopperIngot => "구리 주괴",
            Self::BronzeIngot => "청동 주괴",
            Self::IronIngot => "철 주괴",
            Self::GoldIngot => "금 주괴",
            Self::Torch => "횃불",
            Self::Ladder => "사다리",
            Self::WoodBackwall => "나무 뒷벽",
            Self::StoneBrick => "석재 벽돌",
            Self::Workbench => "작업대",
            Self::Campfire => "모닥불",
            Self::WoodBed => "나무 침대",
            Self::Furnace => "용광로",
            Self::StonePickaxe => "돌 곡괭이",
            Self::StoneSpade => "돌 삽",
            Self::CopperPickaxe => "구리 곡괭이",
            Self::BronzePickaxe => "청동 곡괭이",
            Self::IronPickaxe => "철 곡괭이",
            Self::DiamondPickaxe => "다이아 곡괭이",
            Self::CopperSword => "구리 검",
            Self::IronSword => "철 검",
            Self::FurCoat => "모피 외투",
        }
    }

    pub fn place_tile(self) -> Option<TileId> {
        match self {
            Self::Dirt => Some(TileId::Dirt),
            Self::Sand => Some(TileId::Sand),
            Self::Stone => Some(TileId::Stone),
            Self::Plank => Some(TileId::WoodPlank),
            Self::StoneBrick => Some(TileId::StoneBrick),
            Self::Torch => Some(TileId::Torch),
            Self::Ladder => Some(TileId::Ladder),
            Self::Workbench => Some(TileId::Workbench),
            Self::Campfire => Some(TileId::Campfire),
            Self::WoodBed => Some(TileId::WoodBed),
            Self::Furnace => Some(TileId::Furnace),
            _ => None,
        }
    }

    pub fn place_backwall(self) -> Option<BackwallId> {
        match self {
            Self::WoodBackwall => Some(BackwallId::WoodWall),
            _ => None,
        }
    }

    pub fn is_placeable(self) -> bool {
        self.place_tile().is_some() || self.place_backwall().is_some()
    }

    pub fn food_restore(self) -> Option<(f32, f32, f32)> {
        // (hunger, health, happiness)
        match self {
            Self::Apple => Some((24.0, 5.0, 4.0)),
            Self::RawMeat => Some((14.0, -4.0, -3.0)),
            Self::CookedMeat => Some((48.0, 18.0, 12.0)),
            _ => None,
        }
    }

    pub fn mining_speed_for(self, tile: TileId) -> f32 {
        match self {
            Self::StoneSpade if tile.is_soil() => 2.5,
            Self::StonePickaxe if tile.is_rock() => 1.8,
            Self::CopperPickaxe if tile.is_rock() => 2.4,
            Self::BronzePickaxe if tile.is_rock() => 3.1,
            Self::IronPickaxe if tile.is_rock() => 4.0,
            Self::DiamondPickaxe => 5.5,
            Self::StonePickaxe | Self::CopperPickaxe | Self::BronzePickaxe | Self::IronPickaxe => 1.25,
            _ => 1.0,
        }
    }

    pub fn attack_damage(self) -> f32 {
        match self {
            Self::IronSword => 32.0,
            Self::CopperSword => 22.0,
            Self::DiamondPickaxe => 20.0,
            Self::IronPickaxe => 16.0,
            Self::BronzePickaxe => 13.0,
            Self::CopperPickaxe => 11.0,
            Self::StonePickaxe => 9.0,
            _ => 6.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CreatureKind {
    Dodo,
    Scorpion,
    CaveTroll,
}

impl CreatureKind {
    pub fn max_hp(self) -> f32 {
        match self {
            Self::Dodo => 20.0,
            Self::Scorpion => 34.0,
            Self::CaveTroll => 72.0,
        }
    }

    pub fn is_hostile(self) -> bool {
        !matches!(self, Self::Dodo)
    }

    pub fn display_name_ko(self) -> &'static str {
        match self {
            Self::Dodo => "도도새",
            Self::Scorpion => "사막 전갈",
            Self::CaveTroll => "동굴 트롤",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Creature {
    pub id: u32,
    pub kind: CreatureKind,
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub facing: f32,
    pub hp: f32,
    pub wander_timer: f32,
    pub attack_cooldown: f32,
    pub hurt_flash: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct SurvivalStats {
    pub health: f32,
    pub hunger: f32,
    pub energy: f32,
    pub happiness: f32,
    pub warmth: f32,
}

impl Default for SurvivalStats {
    fn default() -> Self {
        Self {
            health: 100.0,
            hunger: 96.0,
            energy: 98.0,
            happiness: 85.0,
            warmth: 78.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum QueuedAction {
    Move { tx: i32, ty: i32 },
    Mine { tx: i32, ty: i32 },
    Place { tx: i32, ty: i32, item: ItemId },
    UseStation { tx: i32, ty: i32, station: StationKind },
    Attack { creature_id: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundCue {
    Step,
    MineWood,
    MineStone,
    Break,
    Place,
    Craft,
    Eat,
    Sleep,
    HitMob,
    Hurt,
}

#[derive(Debug, Clone, Copy)]
pub struct Particle {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub life: f32,
    pub max_life: f32,
    pub color: [f32; 4],
    pub size: f32,
}
