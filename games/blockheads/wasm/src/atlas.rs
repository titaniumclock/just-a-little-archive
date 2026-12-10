use game_blockheads_core::ids::{BackwallId, CreatureKind, ItemId, TileId};
use game_blockheads_core::power::VehicleKind;

use crate::atlas_sprites::paint_sprite_cells;
use crate::atlas_stations::paint_station_and_backwall_cells;
use crate::atlas_terrain::paint_terrain_cells;

pub const ATLAS_GRID: usize = 16;
pub const CELL_PX: usize = 32;
pub const ATLAS_SIZE: usize = ATLAS_GRID * CELL_PX;
pub const ATLAS_CELLS: usize = ATLAS_GRID * ATLAS_GRID;
pub const ATLAS_BYTE_LEN: usize = ATLAS_SIZE * ATLAS_SIZE * 4;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AtlasCell {
    // Row 0 (0..=15): Utility white, fluids, surface soils
    SolidWhite = 0,
    Water = 1,
    WaterSurface = 2,
    Ice = 3,
    IceTop = 4,
    Magma = 5,
    Dirt = 6,
    GrassFront = 7,
    GrassTop = 8,
    Clay = 9,
    Compost = 10,
    Sand = 11,
    SandTop = 12,
    BlackSand = 13,
    SnowFront = 14,
    SnowTop = 15,

    // Row 1 (16..=31): Rock strata, metal ores, oil, time crystals
    Gravel = 16,
    Limestone = 17,
    Sandstone = 18,
    Stone = 19,
    StoneTop = 20,
    Marble = 21,
    Bedrock = 22,
    CoalOre = 23,
    CopperOre = 24,
    TinOre = 25,
    IronOre = 26,
    GoldOre = 27,
    OilDeposit = 28,
    TitaniumOre = 29,
    PlatinumOre = 30,
    TimeCrystalOre = 31,

    // Row 2 (32..=47): Gem ores, tree trunks, canopies, gem trees
    AmethystOre = 32,
    SapphireOre = 33,
    EmeraldOre = 34,
    RubyOre = 35,
    DiamondOre = 36,
    WoodTrunk = 37,
    PalmTrunk = 38,
    Leaves = 39,
    AppleLeaves = 40,
    PineLeaves = 41,
    PalmLeaves = 42,
    AmethystLeaves = 43,
    SapphireLeaves = 44,
    EmeraldLeaves = 45,
    RubyLeaves = 46,
    DiamondLeaves = 47,

    // Row 3 (48..=63): Flora, crops, saplings, constructed blocks
    Cactus = 48,
    Vine = 49,
    Kelp = 50,
    FlaxCrop = 51,
    CarrotCrop = 52,
    CoffeePlant = 53,
    AppleSapling = 54,
    PineSapling = 55,
    PalmSapling = 56,
    WoodPlank = 57,
    StoneBrick = 58,
    RedBrick = 59,
    MarbleBlock = 60,
    SteelBlock = 61,
    GlassWindow = 62,
    BlackGlass = 63,

    // Row 4 (64..=79): Metal blocks, doors, trapdoors, architecture
    CopperBlock = 64,
    BronzeBlock = 65,
    IronBlock = 66,
    GoldBlock = 67,
    TitaniumBlock = 68,
    PlatinumBlock = 69,
    WoodPlatform = 70,
    WoodDoorClosed = 71,
    WoodDoorOpen = 72,
    IronDoorClosed = 73,
    IronDoorOpen = 74,
    TrapdoorClosed = 75,
    TrapdoorOpen = 76,
    Stairs = 77,
    Column = 78,
    Ladder = 79,

    // Row 5 (80..=95): Lighting, portals, beds, chests, starter stations
    Torch = 80,
    IceTorch = 81,
    Lantern = 82,
    OilLantern = 83,
    Portal = 84,
    TradePortal = 85,
    WoodBed = 86,
    SoftBed = 87,
    GoldenBed = 88,
    WoodChest = 89,
    GoldChest = 90,
    TreasureChest = 91,
    PortalChest = 92,
    Campfire = 93,
    Workbench = 94,
    CraftBench = 95,

    // Row 6 (96..=111): Specialized classic & electric benches
    WoodworkBench = 96,
    Kiln = 97,
    Furnace = 98,
    ToolBench = 99,
    TailorsBench = 100,
    ArmorBench = 101,
    MetalworkBench = 102,
    BuildersBench = 103,
    Press = 104,
    CompostBin = 105,
    OilRefinery = 106,
    TrainYard = 107,
    ElectricMetalworkBench = 108,
    ElectricKiln = 109,
    ElectricFurnace = 110,
    ElectricStove = 111,

    // Row 7 (112..=127): Sluice, generators, wires, rails, elevators
    ElectricSluice = 112,
    SolarPanel = 113,
    SolarPanelActive = 114,
    SteamGenerator = 115,
    SteamGeneratorRunning = 116,
    Flywheel = 117,
    FlywheelCharged = 118,
    CopperWire = 119,
    CopperWirePowered = 120,
    Rail = 121,
    RailRampEast = 122,
    RailRampWest = 123,
    TrainStation = 124,
    ElevatorShaft = 125,
    ElevatorShaftPowered = 126,
    ElevatorMotor = 127,

    // Row 8 (128..=143): Powered motor, all 11 backwalls, status overlays
    ElevatorMotorPowered = 128,
    BwCaveDirt = 129,
    BwCaveStone = 130,
    BwCaveSand = 131,
    BwCaveLimestone = 132,
    BwCaveMarble = 133,
    BwWoodWall = 134,
    BwStoneWall = 135,
    BwBrickWall = 136,
    BwMarbleWall = 137,
    BwGlassWall = 138,
    BwSteelWall = 139,
    ElectricActiveBadge = 140,
    ElectricUnpoweredBadge = 141,
    WaterWaveCrest = 142,
    PortalLevelAura = 143,

    // Row 9 (144..=159): Vehicles, jetpack, articulated Blockhead parts
    VehicleWoodenBoat = 144,
    VehicleHandcar = 145,
    VehicleSteamLocomotive = 146,
    VehiclePassengerCar = 147,
    VehicleFreightCar = 148,
    JetpackWings = 149,
    JetpackFlame = 150,
    BhHeadSkin = 151,
    BhFaceAwake = 152,
    BhFaceSleeping = 153,
    BhFaceDying = 154,
    BhHairCap = 155,
    BhTorso = 156,
    BhArm = 157,
    BhLeg = 158,
    BhSleepBlanket = 159,

    // Row 10 (160..=175): Equipment overlays & held tools
    OverlayCapFur = 160,
    OverlayHelmet = 161,
    OverlayNorthPoleHat = 162,
    OverlaySunriseHat = 163,
    OverlayCoat = 164,
    OverlayChestplate = 165,
    OverlayLeggings = 166,
    OverlaySunsetSkirt = 167,
    OverlayBoots = 168,
    OverlaySouthPoleBoots = 169,
    ToolPickaxe = 170,
    ToolGemPickaxe = 171,
    ToolSpade = 172,
    ToolAxe = 173,
    ToolMachete = 174,
    ToolCrowbar = 175,

    // Row 11 (176..=191): Held weapons, creatures, celestial discs
    ToolSword = 176,
    ToolSpear = 177,
    ToolBow = 178,
    CreatureDodoIdle = 179,
    CreatureDodoWalk = 180,
    CreatureDropbearPerched = 181,
    CreatureDropbearPounce = 182,
    CreatureScorpion = 183,
    CreatureFish = 184,
    CreatureShark = 185,
    CreatureCaveTrollUpper = 186,
    CreatureCaveTrollLower = 187,
    SkyRadialGlow = 188,
    SkySunDisc = 189,
    SkyMoonDisc = 190,
    SkyStarSpark = 191,

    // Row 12 (192..=207): Clouds, mining cracks, queue/UI markers, particles
    SkyCloudPuffA = 192,
    SkyCloudPuffB = 193,
    MiningCrack1 = 194,
    MiningCrack2 = 195,
    MiningCrack3 = 196,
    QueueFrameActive = 197,
    QueueFramePending = 198,
    ParticleChip = 199,
    ParticleSmoke = 200,
    ParticleBubble = 201,
    IconSleepZzz = 202,
    IconMeditationHalo = 203,
    DroppedLootBag = 204,
    IconCoffeeSpark = 205,
    ActiveBhChevron = 206,
    PortalSpawnMarker = 207,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AtlasUv {
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
}

impl AtlasUv {
    pub const fn flipped_x(self) -> Self {
        Self {
            u0: self.u1,
            v0: self.v0,
            u1: self.u0,
            v1: self.v1,
        }
    }

    pub const fn as_array(self) -> [f32; 4] {
        [self.u0, self.v0, self.u1, self.v1]
    }
}

/// Computes exact half-texel-inset UV bounds so oblique 2.5D sampling never bleeds across cells.
pub const fn uv_for_cell(cell: AtlasCell) -> AtlasUv {
    let idx = cell as usize;
    let col = (idx % ATLAS_GRID) as f32;
    let row = (idx / ATLAS_GRID) as f32;
    let size = ATLAS_SIZE as f32;
    let step = CELL_PX as f32;
    AtlasUv {
        u0: (col * step + 0.5) / size,
        v0: (row * step + 0.5) / size,
        u1: ((col + 1.0) * step - 0.5) / size,
        v1: ((row + 1.0) * step - 0.5) / size,
    }
}

pub fn build_procedural_atlas() -> Vec<u8> {
    let mut pixels = vec![0_u8; ATLAS_BYTE_LEN];
    debug_assert_eq!(ATLAS_CELLS, ATLAS_GRID * ATLAS_GRID);
    paint_terrain_cells(&mut pixels);
    paint_station_and_backwall_cells(&mut pixels);
    paint_sprite_cells(&mut pixels);
    pixels
}

pub struct PixelCanvas<'a> {
    pixels: &'a mut [u8],
    ox: usize,
    oy: usize,
}

impl<'a> PixelCanvas<'a> {
    pub fn for_cell(pixels: &'a mut [u8], cell: AtlasCell) -> Self {
        let idx = cell as usize;
        let ox = (idx % ATLAS_GRID) * CELL_PX;
        let oy = (idx / ATLAS_GRID) * CELL_PX;
        Self { pixels, ox, oy }
    }

    pub fn put(&mut self, x: i32, y: i32, rgba: [u8; 4]) {
        if !(0..CELL_PX as i32).contains(&x) || !(0..CELL_PX as i32).contains(&y) {
            return;
        }
        let idx = ((self.oy + y as usize) * ATLAS_SIZE + (self.ox + x as usize)) * 4;
        self.pixels[idx..idx + 4].copy_from_slice(&rgba);
    }

    pub fn get(&self, x: i32, y: i32) -> [u8; 4] {
        if !(0..CELL_PX as i32).contains(&x) || !(0..CELL_PX as i32).contains(&y) {
            return [0, 0, 0, 0];
        }
        let idx = ((self.oy + y as usize) * ATLAS_SIZE + (self.ox + x as usize)) * 4;
        [
            self.pixels[idx],
            self.pixels[idx + 1],
            self.pixels[idx + 2],
            self.pixels[idx + 3],
        ]
    }

    pub fn blend(&mut self, x: i32, y: i32, src: [u8; 4]) {
        if src[3] == 0 {
            return;
        }
        if src[3] == 255 {
            self.put(x, y, src);
            return;
        }
        if !(0..CELL_PX as i32).contains(&x) || !(0..CELL_PX as i32).contains(&y) {
            return;
        }
        let dst = self.get(x, y);
        let sa = src[3] as u32;
        let inv = 255 - sa;
        let out_a = sa + ((dst[3] as u32 * inv + 127) / 255);
        if out_a == 0 {
            return;
        }
        let blend_ch = |sc: u8, dc: u8| -> u8 {
            let num = sc as u32 * sa + ((dc as u32 * dst[3] as u32 * inv + 127) / 255);
            ((num + out_a / 2) / out_a).min(255) as u8
        };
        self.put(
            x,
            y,
            [
                blend_ch(src[0], dst[0]),
                blend_ch(src[1], dst[1]),
                blend_ch(src[2], dst[2]),
                out_a.min(255) as u8,
            ],
        );
    }

    pub fn fill<F>(&mut self, mut f: F)
    where
        F: FnMut(usize, usize) -> [u8; 4],
    {
        for y in 0..CELL_PX {
            for x in 0..CELL_PX {
                let rgba = f(x, y);
                let idx = ((self.oy + y) * ATLAS_SIZE + (self.ox + x)) * 4;
                self.pixels[idx..idx + 4].copy_from_slice(&rgba);
            }
        }
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, rgba: [u8; 4]) {
        for py in y..(y + h) {
            for px in x..(x + w) {
                self.blend(px, py, rgba);
            }
        }
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, rgba: [u8; 4]) {
        self.fill_ellipse(cx, cy, r, r, rgba);
    }

    pub fn fill_ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, rgba: [u8; 4]) {
        if rx <= 0.0 || ry <= 0.0 {
            return;
        }
        let min_x = (cx - rx - 1.0).floor() as i32;
        let max_x = (cx + rx + 1.0).ceil() as i32;
        let min_y = (cy - ry - 1.0).floor() as i32;
        let max_y = (cy + ry + 1.0).ceil() as i32;
        let inv_r = 1.0 / rx.min(ry).max(1.0);
        for py in min_y..=max_y {
            for px in min_x..=max_x {
                let dx = (px as f32 + 0.5 - cx) / rx;
                let dy = (py as f32 + 0.5 - cy) / ry;
                let dist = (dx * dx + dy * dy).sqrt();
                if dist <= 1.0 + inv_r {
                    let cov = ((1.0 + inv_r * 0.5 - dist) / inv_r).clamp(0.0, 1.0);
                    let a = ((rgba[3] as f32) * cov).round() as u8;
                    if a > 0 {
                        self.blend(px, py, [rgba[0], rgba[1], rgba[2], a]);
                    }
                }
            }
        }
    }

    pub fn clear_ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32) {
        if rx <= 0.0 || ry <= 0.0 {
            return;
        }
        let min_x = (cx - rx).floor() as i32;
        let max_x = (cx + rx).ceil() as i32;
        let min_y = (cy - ry).floor() as i32;
        let max_y = (cy + ry).ceil() as i32;
        for py in min_y..=max_y {
            for px in min_x..=max_x {
                let dx = (px as f32 + 0.5 - cx) / rx;
                let dy = (py as f32 + 0.5 - cy) / ry;
                if dx * dx + dy * dy <= 1.0 {
                    self.put(px, py, [0, 0, 0, 0]);
                }
            }
        }
    }

    pub fn draw_line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, thickness: f32, rgba: [u8; 4]) {
        let ax = x0 as f32 + 0.5;
        let ay = y0 as f32 + 0.5;
        let bx = x1 as f32 + 0.5;
        let by = y1 as f32 + 0.5;
        let vx = bx - ax;
        let vy = by - ay;
        let len_sq = vx * vx + vy * vy;
        let half = (thickness * 0.5).max(0.5);
        let pad = half.ceil() as i32 + 1;
        let min_x = x0.min(x1) - pad;
        let max_x = x0.max(x1) + pad;
        let min_y = y0.min(y1) - pad;
        let max_y = y0.max(y1) + pad;
        for py in min_y..=max_y {
            for px in min_x..=max_x {
                let fx = px as f32 + 0.5;
                let fy = py as f32 + 0.5;
                let t = if len_sq > 1e-4 {
                    (((fx - ax) * vx + (fy - ay) * vy) / len_sq).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let dx = fx - (ax + vx * t);
                let dy = fy - (ay + vy * t);
                let d = (dx * dx + dy * dy).sqrt();
                if d <= half + 0.5 {
                    let cov = (half + 0.5 - d).clamp(0.0, 1.0);
                    let a = ((rgba[3] as f32) * cov).round() as u8;
                    if a > 0 {
                        self.blend(px, py, [rgba[0], rgba[1], rgba[2], a]);
                    }
                }
            }
        }
    }

    pub fn outline(&mut self, rgba: [u8; 4]) {
        let mut mask = [false; CELL_PX * CELL_PX];
        for y in 0..CELL_PX {
            for x in 0..CELL_PX {
                mask[y * CELL_PX + x] = self.get(x as i32, y as i32)[3] > 64;
            }
        }
        for y in 0..CELL_PX {
            for x in 0..CELL_PX {
                if mask[y * CELL_PX + x] {
                    continue;
                }
                let has_neighbor = [(-1_i32, 0_i32), (1, 0), (0, -1), (0, 1)]
                    .into_iter()
                    .any(|(dx, dy)| {
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        (0..CELL_PX as i32).contains(&nx)
                            && (0..CELL_PX as i32).contains(&ny)
                            && mask[ny as usize * CELL_PX + nx as usize]
                    });
                if has_neighbor {
                    self.blend(x as i32, y as i32, rgba);
                }
            }
        }
    }

    pub fn apply_bevel(&mut self, light_boost: i16, shadow_drop: i16) {
        for y in 0..CELL_PX as i32 {
            for x in 0..CELL_PX as i32 {
                let px = self.get(x, y);
                if px[3] < 200 {
                    continue;
                }
                let delta = if y == 0 || x == 0 {
                    light_boost
                } else if y == CELL_PX as i32 - 1 || x == CELL_PX as i32 - 1 {
                    -shadow_drop
                } else {
                    continue;
                };
                let [r, g, b, _] = shade_rgb([px[0], px[1], px[2]], delta);
                self.put(x, y, [r, g, b, px[3]]);
            }
        }
    }
}

pub fn px_hash(x: u32, y: u32, seed: u32) -> u32 {
    let mut v = x
        .wrapping_mul(0x9E37_79B1)
        .wrapping_add(y.wrapping_mul(0x85EB_CA77))
        .wrapping_add(seed.wrapping_mul(0xC2B2_AE3D));
    v ^= v >> 15;
    v = v.wrapping_mul(0x2C1B_3C6D);
    v ^= v >> 12;
    v = v.wrapping_mul(0x297A_2D39);
    v ^ (v >> 15)
}

pub fn hash_f32(x: u32, y: u32, seed: u32) -> f32 {
    (px_hash(x, y, seed) & 0x00FF_FFFF) as f32 / 16_777_215.0
}

pub fn value_noise_2d(x: f32, y: f32, freq: u32, seed: u32) -> f32 {
    let f = freq.max(1);
    let gx = x * f as f32 / CELL_PX as f32;
    let gy = y * f as f32 / CELL_PX as f32;
    let x0 = gx.floor() as i32;
    let y0 = gy.floor() as i32;
    let tx = smoothstep_unit(gx - x0 as f32);
    let ty = smoothstep_unit(gy - y0 as f32);
    let ix0 = x0.rem_euclid(f as i32) as u32;
    let iy0 = y0.rem_euclid(f as i32) as u32;
    let ix1 = (ix0 + 1) % f;
    let iy1 = (iy0 + 1) % f;

    let c00 = hash_f32(ix0, iy0, seed);
    let c10 = hash_f32(ix1, iy0, seed);
    let c01 = hash_f32(ix0, iy1, seed);
    let c11 = hash_f32(ix1, iy1, seed);
    let top = c00 + (c10 - c00) * tx;
    let bot = c01 + (c11 - c01) * tx;
    top + (bot - top) * ty
}

pub fn fbm_2d(x: f32, y: f32, seed: u32) -> f32 {
    0.66 * value_noise_2d(x, y, 4, seed) + 0.34 * value_noise_2d(x, y, 8, seed.wrapping_add(97))
}

fn smoothstep_unit(t: f32) -> f32 {
    let c = t.clamp(0.0, 1.0);
    c * c * (3.0 - 2.0 * c)
}

pub const fn shade_rgb(base: [u8; 3], delta: i16) -> [u8; 4] {
    const fn adjust(c: u8, delta: i16) -> u8 {
        let v = c as i16 + delta;
        if v < 0 {
            0
        } else if v > 255 {
            255
        } else {
            v as u8
        }
    }
    [
        adjust(base[0], delta),
        adjust(base[1], delta),
        adjust(base[2], delta),
        255,
    ]
}

pub fn mix_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let k = t.clamp(0.0, 1.0);
    [
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * k).round() as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * k).round() as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * k).round() as u8,
    ]
}

pub struct RockPalette {
    pub base: [u8; 3],
    pub band: [u8; 3],
    pub dark: [u8; 3],
    pub hi: [u8; 3],
}

pub fn paint_strata_rock(c: &mut PixelCanvas<'_>, pal: RockPalette, seed: u32) {
    c.fill(|x, y| {
        let n = fbm_2d(x as f32, y as f32, seed);
        let fine = value_noise_2d(x as f32, y as f32, 16, seed.wrapping_add(31));
        let strata = ((y as f32 * 0.55 + n * 4.2).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
        let mut rgb = mix_rgb(pal.base, pal.band, strata * 0.72);
        if fine < 0.22 {
            rgb = mix_rgb(rgb, pal.dark, 0.55);
        } else if fine > 0.80 {
            rgb = mix_rgb(rgb, pal.hi, 0.45);
        }
        let fissure = ((x as f32 * 0.35 + y as f32 * 0.65 + n * 5.0).sin()).abs();
        if fissure < 0.045 && n > 0.48 {
            rgb = mix_rgb(rgb, pal.dark, 0.65);
        }
        [rgb[0], rgb[1], rgb[2], 255]
    });
    c.apply_bevel(16, 22);
}

pub struct OrePalette {
    pub dark: [u8; 3],
    pub main: [u8; 3],
    pub hi: [u8; 3],
    pub crystal: bool,
}

pub fn paint_ore_vein(c: &mut PixelCanvas<'_>, ore: OrePalette, seed: u32) {
    paint_strata_rock(
        c,
        RockPalette {
            base: [118, 124, 134],
            band: [102, 108, 118],
            dark: [74, 80, 90],
            hi: [148, 154, 164],
        },
        seed.wrapping_add(300),
    );
    let pockets: [(i32, i32, f32); 4] = [
        (8, 8, 4.2),
        (23, 10, 4.6),
        (11, 22, 4.5),
        (24, 24, 3.8),
    ];
    for (i, &(cx, cy, r)) in pockets.iter().enumerate() {
        let ox = cx + (px_hash(i as u32, 1, seed) % 3) as i32 - 1;
        let oy = cy + (px_hash(i as u32, 2, seed) % 3) as i32 - 1;
        if ore.crystal {
            for dy in -5_i32..=5 {
                for dx in -5_i32..=5 {
                    let manhattan = dx.abs() * 2 + dy.abs();
                    if manhattan <= (r * 1.9) as i32 {
                        let col = if dx + dy <= -2 {
                            ore.hi
                        } else if dx + dy >= 2 {
                            ore.dark
                        } else {
                            ore.main
                        };
                        c.put(ox + dx, oy + dy, [col[0], col[1], col[2], 255]);
                    }
                }
            }
            c.put(ox - 1, oy - 2, [255, 255, 255, 255]);
            c.put(ox, oy - 1, [ore.hi[0], ore.hi[1], ore.hi[2], 255]);
        } else {
            for dy in -5..=5 {
                for dx in -5..=5 {
                    let jitter = hash_f32((ox + dx) as u32, (oy + dy) as u32, seed) * 1.6;
                    let dist = ((dx * dx + dy * dy) as f32).sqrt() + jitter;
                    if dist <= r + 0.6 {
                        let col = if dx < 0 && dy < 0 {
                            ore.hi
                        } else if dx > 1 || dy > 1 {
                            ore.dark
                        } else {
                            ore.main
                        };
                        c.put(ox + dx, oy + dy, [col[0], col[1], col[2], 255]);
                    }
                }
            }
            c.put(ox - 1, oy - 1, [ore.hi[0], ore.hi[1], ore.hi[2], 255]);
        }
    }
}

pub struct MetalPalette {
    pub dark: [u8; 3],
    pub mid: [u8; 3],
    pub hi: [u8; 3],
    pub spec: [u8; 3],
    pub rivets: bool,
}

pub fn paint_metal_block(c: &mut PixelCanvas<'_>, pal: MetalPalette) {
    c.fill(|x, y| {
        let diag = ((x as f32 * 0.7 + y as f32 * 0.45) / 32.0).clamp(0.0, 1.0);
        let band = ((x as f32 - y as f32 * 0.65).abs() / 16.0).clamp(0.0, 1.0);
        let mut rgb = mix_rgb(pal.hi, pal.dark, diag * 0.65);
        rgb = mix_rgb(rgb, pal.mid, 0.35);
        if band < 0.20 {
            rgb = mix_rgb(rgb, pal.spec, 0.52);
        }
        let border = x <= 2 || x >= 29 || y <= 2 || y >= 29;
        let inner = x == 4 || x == 27 || y == 4 || y == 27;
        if border {
            rgb = if x <= 2 || y <= 2 {
                mix_rgb(rgb, pal.spec, 0.45)
            } else {
                mix_rgb(rgb, pal.dark, 0.55)
            };
        } else if inner && (4..=27).contains(&x) && (4..=27).contains(&y) {
            rgb = if x == 4 || y == 4 {
                mix_rgb(rgb, pal.dark, 0.45)
            } else {
                mix_rgb(rgb, pal.hi, 0.40)
            };
        }
        [rgb[0], rgb[1], rgb[2], 255]
    });
    if pal.rivets {
        for &(rx, ry) in &[(6, 6), (25, 6), (6, 25), (25, 25)] {
            c.fill_rect(rx, ry, 2, 2, [pal.dark[0], pal.dark[1], pal.dark[2], 255]);
            c.put(rx, ry, [pal.spec[0], pal.spec[1], pal.spec[2], 255]);
        }
    }
}

pub struct FoliageSpec {
    pub dark: [u8; 3],
    pub mid: [u8; 3],
    pub hi: [u8; 3],
    pub accent: Option<([u8; 3], [u8; 3])>,
    pub crystal: bool,
}

pub fn paint_foliage_canopy(c: &mut PixelCanvas<'_>, spec: FoliageSpec, seed: u32) {
    c.fill(|x, y| {
        let nx = (x as f32 - 15.5) / 15.5;
        let ny = (y as f32 - 15.5) / 15.5;
        let edge_n = value_noise_2d(x as f32, y as f32, 8, seed);
        let rad = (nx * nx + ny * ny).sqrt();
        if rad > 1.05 + (edge_n - 0.5) * 0.28 {
            return [0, 0, 0, 0];
        }
        let n = fbm_2d(x as f32, y as f32, seed.wrapping_add(13));
        let top_lit = (1.0 - y as f32 / 31.0) * 0.42 + n * 0.58;
        let rgb = if top_lit > 0.64 {
            mix_rgb(spec.mid, spec.hi, (top_lit - 0.64) / 0.36)
        } else if top_lit < 0.36 {
            mix_rgb(spec.dark, spec.mid, top_lit / 0.36)
        } else {
            spec.mid
        };
        let alpha = if spec.crystal { 232 } else { 255 };
        [rgb[0], rgb[1], rgb[2], alpha]
    });
    if let Some((acc_main, acc_hi)) = spec.accent {
        for &(ax, ay) in &[(9, 9), (22, 13), (12, 22), (21, 23)] {
            if spec.crystal {
                c.fill_rect(ax - 1, ay - 2, 3, 5, [acc_main[0], acc_main[1], acc_main[2], 255]);
                c.fill_rect(ax - 2, ay - 1, 5, 3, [acc_main[0], acc_main[1], acc_main[2], 255]);
                c.put(ax - 1, ay - 1, [acc_hi[0], acc_hi[1], acc_hi[2], 255]);
                c.put(ax, ay - 1, [255, 255, 255, 255]);
            } else {
                c.fill_circle(ax as f32, ay as f32, 3.0, [acc_main[0], acc_main[1], acc_main[2], 255]);
                c.put(ax - 1, ay - 1, [acc_hi[0], acc_hi[1], acc_hi[2], 255]);
                c.put(ax, ay - 3, [94, 62, 34, 255]);
            }
        }
    }
}

pub fn paint_masonry(
    c: &mut PixelCanvas<'_>,
    brick_a: [u8; 3],
    brick_b: [u8; 3],
    mortar: [u8; 3],
    courses: usize,
    seed: u32,
) {
    let ch = (CELL_PX / courses.max(1)).max(4);
    let bw = ch * 2;
    c.fill(|x, y| {
        let row = y / ch;
        let offset = if row % 2 == 1 { bw / 2 } else { 0 };
        let bx = (x + offset) % bw;
        let by = y % ch;
        if by == 0 || bx == 0 {
            return [mortar[0], mortar[1], mortar[2], 255];
        }
        let col_idx = (x + offset) / bw;
        let t = hash_f32(col_idx as u32, row as u32, seed);
        let grain = value_noise_2d(x as f32, y as f32, 16, seed.wrapping_add(19));
        let mut rgb = mix_rgb(brick_a, brick_b, t);
        if by == 1 {
            rgb = mix_rgb(rgb, [255, 255, 255], 0.16);
        } else if by == ch - 1 {
            rgb = mix_rgb(rgb, mortar, 0.25);
        } else if grain < 0.25 {
            rgb = mix_rgb(rgb, mortar, 0.12);
        }
        [rgb[0], rgb[1], rgb[2], 255]
    });
}

pub fn paint_wood_planks(
    c: &mut PixelCanvas<'_>,
    dark: [u8; 3],
    mid: [u8; 3],
    hi: [u8; 3],
    vertical: bool,
    seed: u32,
) {
    c.fill(|x, y| {
        let (along, across) = if vertical { (y, x) } else { (x, y) };
        let board = across / 8;
        let pos = across % 8;
        let joint = (along + board * 11) % 24 == 0;
        if pos == 0 || joint {
            return [dark[0], dark[1], dark[2], 255];
        }
        let grain = value_noise_2d(
            if vertical { x as f32 * 2.0 } else { x as f32 * 0.5 },
            if vertical { y as f32 * 0.5 } else { y as f32 * 2.0 },
            8,
            seed.wrapping_add(board as u32 * 7),
        );
        let mut rgb = mix_rgb(mid, hi, grain * 0.7);
        if pos == 1 {
            rgb = mix_rgb(rgb, hi, 0.45);
        } else if pos == 7 {
            rgb = mix_rgb(rgb, dark, 0.30);
        }
        if (along + board * 11) % 24 == 2 && (pos == 2 || pos == 5) {
            rgb = mix_rgb(dark, [40, 42, 48], 0.5);
        }
        [rgb[0], rgb[1], rgb[2], 255]
    });
}

pub fn paint_glass_pane(
    c: &mut PixelCanvas<'_>,
    frame_dark: [u8; 3],
    frame_hi: [u8; 3],
    glass_rgba: [u8; 4],
    mullions: bool,
) {
    c.fill(|x, y| {
        let outer = x <= 2 || x >= 29 || y <= 2 || y >= 29;
        let mid_bar = mullions && ((15..=16).contains(&x) || (15..=16).contains(&y));
        if outer || mid_bar {
            let col = if x == 0 || y == 0 || x == 15 || y == 15 {
                frame_hi
            } else {
                frame_dark
            };
            return [col[0], col[1], col[2], 255];
        }
        let diag = (x as i32 + y as i32) - 16;
        if (0..=2).contains(&diag) || (14..=15).contains(&diag) {
            return [240, 248, 255, (glass_rgba[3].saturating_add(72)).min(235)];
        }
        glass_rgba
    });
}

pub fn paint_bench_base(c: &mut PixelCanvas<'_>, top_col: [u8; 3], leg_col: [u8; 3], metal_col: [u8; 3]) {
    let top_hi = shade_rgb(top_col, 24);
    let top_dark = shade_rgb(top_col, -28);
    let leg_dark = shade_rgb(leg_col, -24);
    // Tabletop
    c.fill_rect(2, 15, 28, 2, top_hi);
    c.fill_rect(2, 17, 28, 3, [top_col[0], top_col[1], top_col[2], 255]);
    c.fill_rect(2, 20, 28, 2, top_dark);
    // Legs and stretcher bar
    c.fill_rect(4, 22, 4, 10, [leg_col[0], leg_col[1], leg_col[2], 255]);
    c.fill_rect(24, 22, 4, 10, [leg_col[0], leg_col[1], leg_col[2], 255]);
    c.fill_rect(7, 22, 1, 10, leg_dark);
    c.fill_rect(27, 22, 1, 10, leg_dark);
    c.fill_rect(8, 27, 16, 2, [metal_col[0], metal_col[1], metal_col[2], 255]);
}

pub const fn cell_for_tile_front(
    tile: TileId,
    open: bool,
    powered: bool,
    active_gen: bool,
    surface_water: bool,
) -> AtlasCell {
    match tile {
        TileId::Air => AtlasCell::SolidWhite,
        TileId::Water => {
            if surface_water {
                AtlasCell::WaterSurface
            } else {
                AtlasCell::Water
            }
        }
        TileId::Ice => AtlasCell::Ice,
        TileId::Magma => AtlasCell::Magma,
        TileId::Dirt => AtlasCell::Dirt,
        TileId::Grass => AtlasCell::GrassFront,
        TileId::Clay => AtlasCell::Clay,
        TileId::Compost => AtlasCell::Compost,
        TileId::Sand => AtlasCell::Sand,
        TileId::BlackSand => AtlasCell::BlackSand,
        TileId::Snow => AtlasCell::SnowFront,
        TileId::Gravel => AtlasCell::Gravel,
        TileId::Limestone => AtlasCell::Limestone,
        TileId::Sandstone => AtlasCell::Sandstone,
        TileId::Stone => AtlasCell::Stone,
        TileId::Marble => AtlasCell::Marble,
        TileId::Bedrock => AtlasCell::Bedrock,
        TileId::CoalOre => AtlasCell::CoalOre,
        TileId::CopperOre => AtlasCell::CopperOre,
        TileId::TinOre => AtlasCell::TinOre,
        TileId::IronOre => AtlasCell::IronOre,
        TileId::GoldOre => AtlasCell::GoldOre,
        TileId::OilDeposit => AtlasCell::OilDeposit,
        TileId::TitaniumOre => AtlasCell::TitaniumOre,
        TileId::PlatinumOre => AtlasCell::PlatinumOre,
        TileId::AmethystOre => AtlasCell::AmethystOre,
        TileId::SapphireOre => AtlasCell::SapphireOre,
        TileId::EmeraldOre => AtlasCell::EmeraldOre,
        TileId::RubyOre => AtlasCell::RubyOre,
        TileId::DiamondOre => AtlasCell::DiamondOre,
        TileId::TimeCrystalOre => AtlasCell::TimeCrystalOre,
        TileId::WoodTrunk => AtlasCell::WoodTrunk,
        TileId::PalmTrunk => AtlasCell::PalmTrunk,
        TileId::Leaves => AtlasCell::Leaves,
        TileId::AppleLeaves => AtlasCell::AppleLeaves,
        TileId::PineLeaves => AtlasCell::PineLeaves,
        TileId::PalmLeaves => AtlasCell::PalmLeaves,
        TileId::AmethystLeaves => AtlasCell::AmethystLeaves,
        TileId::SapphireLeaves => AtlasCell::SapphireLeaves,
        TileId::EmeraldLeaves => AtlasCell::EmeraldLeaves,
        TileId::RubyLeaves => AtlasCell::RubyLeaves,
        TileId::DiamondLeaves => AtlasCell::DiamondLeaves,
        TileId::Cactus => AtlasCell::Cactus,
        TileId::Vine => AtlasCell::Vine,
        TileId::Kelp => AtlasCell::Kelp,
        TileId::FlaxCrop => AtlasCell::FlaxCrop,
        TileId::CarrotCrop => AtlasCell::CarrotCrop,
        TileId::CoffeePlant => AtlasCell::CoffeePlant,
        TileId::AppleSapling => AtlasCell::AppleSapling,
        TileId::PineSapling => AtlasCell::PineSapling,
        TileId::PalmSapling => AtlasCell::PalmSapling,
        TileId::WoodPlank => AtlasCell::WoodPlank,
        TileId::StoneBrick => AtlasCell::StoneBrick,
        TileId::RedBrick => AtlasCell::RedBrick,
        TileId::MarbleBlock => AtlasCell::MarbleBlock,
        TileId::SteelBlock => AtlasCell::SteelBlock,
        TileId::GlassWindow => AtlasCell::GlassWindow,
        TileId::BlackGlass => AtlasCell::BlackGlass,
        TileId::CopperBlock => AtlasCell::CopperBlock,
        TileId::BronzeBlock => AtlasCell::BronzeBlock,
        TileId::IronBlock => AtlasCell::IronBlock,
        TileId::GoldBlock => AtlasCell::GoldBlock,
        TileId::TitaniumBlock => AtlasCell::TitaniumBlock,
        TileId::PlatinumBlock => AtlasCell::PlatinumBlock,
        TileId::WoodPlatform => AtlasCell::WoodPlatform,
        TileId::WoodDoor => {
            if open {
                AtlasCell::WoodDoorOpen
            } else {
                AtlasCell::WoodDoorClosed
            }
        }
        TileId::IronDoor => {
            if open {
                AtlasCell::IronDoorOpen
            } else {
                AtlasCell::IronDoorClosed
            }
        }
        TileId::Trapdoor => {
            if open {
                AtlasCell::TrapdoorOpen
            } else {
                AtlasCell::TrapdoorClosed
            }
        }
        TileId::Stairs => AtlasCell::Stairs,
        TileId::Column => AtlasCell::Column,
        TileId::Ladder => AtlasCell::Ladder,
        TileId::Torch => AtlasCell::Torch,
        TileId::IceTorch => AtlasCell::IceTorch,
        TileId::Lantern => AtlasCell::Lantern,
        TileId::OilLantern => AtlasCell::OilLantern,
        TileId::Portal => AtlasCell::Portal,
        TileId::TradePortal => AtlasCell::TradePortal,
        TileId::WoodBed => AtlasCell::WoodBed,
        TileId::SoftBed => AtlasCell::SoftBed,
        TileId::GoldenBed => AtlasCell::GoldenBed,
        TileId::WoodChest => AtlasCell::WoodChest,
        TileId::GoldChest => AtlasCell::GoldChest,
        TileId::TreasureChest => AtlasCell::TreasureChest,
        TileId::PortalChest => AtlasCell::PortalChest,
        TileId::Campfire => AtlasCell::Campfire,
        TileId::Workbench => AtlasCell::Workbench,
        TileId::CraftBench => AtlasCell::CraftBench,
        TileId::WoodworkBench => AtlasCell::WoodworkBench,
        TileId::Kiln => AtlasCell::Kiln,
        TileId::Furnace => AtlasCell::Furnace,
        TileId::ToolBench => AtlasCell::ToolBench,
        TileId::TailorsBench => AtlasCell::TailorsBench,
        TileId::ArmorBench => AtlasCell::ArmorBench,
        TileId::MetalworkBench => AtlasCell::MetalworkBench,
        TileId::BuildersBench => AtlasCell::BuildersBench,
        TileId::Press => AtlasCell::Press,
        TileId::CompostBin => AtlasCell::CompostBin,
        TileId::OilRefinery => AtlasCell::OilRefinery,
        TileId::TrainYard => AtlasCell::TrainYard,
        TileId::ElectricMetalworkBench => AtlasCell::ElectricMetalworkBench,
        TileId::ElectricKiln => AtlasCell::ElectricKiln,
        TileId::ElectricFurnace => AtlasCell::ElectricFurnace,
        TileId::ElectricStove => AtlasCell::ElectricStove,
        TileId::ElectricSluice => AtlasCell::ElectricSluice,
        TileId::SolarPanel => {
            if active_gen || powered {
                AtlasCell::SolarPanelActive
            } else {
                AtlasCell::SolarPanel
            }
        }
        TileId::SteamGenerator => {
            if active_gen {
                AtlasCell::SteamGeneratorRunning
            } else {
                AtlasCell::SteamGenerator
            }
        }
        TileId::Flywheel => {
            if active_gen || powered {
                AtlasCell::FlywheelCharged
            } else {
                AtlasCell::Flywheel
            }
        }
        TileId::CopperWire => {
            if powered {
                AtlasCell::CopperWirePowered
            } else {
                AtlasCell::CopperWire
            }
        }
        TileId::Rail => AtlasCell::Rail,
        TileId::RailRampEast => AtlasCell::RailRampEast,
        TileId::RailRampWest => AtlasCell::RailRampWest,
        TileId::TrainStation => AtlasCell::TrainStation,
        TileId::ElevatorShaft => {
            if powered {
                AtlasCell::ElevatorShaftPowered
            } else {
                AtlasCell::ElevatorShaft
            }
        }
        TileId::ElevatorMotor => {
            if powered {
                AtlasCell::ElevatorMotorPowered
            } else {
                AtlasCell::ElevatorMotor
            }
        }
    }
}

pub const fn cell_for_tile_top(tile: TileId) -> AtlasCell {
    match tile {
        TileId::Grass => AtlasCell::GrassTop,
        TileId::Snow => AtlasCell::SnowTop,
        TileId::Sand => AtlasCell::SandTop,
        TileId::Stone => AtlasCell::StoneTop,
        TileId::Ice => AtlasCell::IceTop,
        TileId::Water => AtlasCell::WaterSurface,
        other => cell_for_tile_front(other, false, false, false, false),
    }
}

pub const fn cell_for_backwall(bw: BackwallId) -> Option<AtlasCell> {
    match bw {
        BackwallId::None => None,
        BackwallId::CaveDirt => Some(AtlasCell::BwCaveDirt),
        BackwallId::CaveStone => Some(AtlasCell::BwCaveStone),
        BackwallId::CaveSand => Some(AtlasCell::BwCaveSand),
        BackwallId::CaveLimestone => Some(AtlasCell::BwCaveLimestone),
        BackwallId::CaveMarble => Some(AtlasCell::BwCaveMarble),
        BackwallId::WoodWall => Some(AtlasCell::BwWoodWall),
        BackwallId::StoneWall => Some(AtlasCell::BwStoneWall),
        BackwallId::BrickWall => Some(AtlasCell::BwBrickWall),
        BackwallId::MarbleWall => Some(AtlasCell::BwMarbleWall),
        BackwallId::GlassWall => Some(AtlasCell::BwGlassWall),
        BackwallId::SteelWall => Some(AtlasCell::BwSteelWall),
    }
}

pub const fn cell_for_vehicle(kind: VehicleKind) -> AtlasCell {
    match kind {
        VehicleKind::WoodenBoat => AtlasCell::VehicleWoodenBoat,
        VehicleKind::Handcar => AtlasCell::VehicleHandcar,
        VehicleKind::SteamLocomotive => AtlasCell::VehicleSteamLocomotive,
    }
}

pub const fn cell_for_creature(kind: CreatureKind, walking: bool, perched: bool) -> AtlasCell {
    match kind {
        CreatureKind::Dodo => {
            if walking {
                AtlasCell::CreatureDodoWalk
            } else {
                AtlasCell::CreatureDodoIdle
            }
        }
        CreatureKind::Dropbear => {
            if perched {
                AtlasCell::CreatureDropbearPerched
            } else {
                AtlasCell::CreatureDropbearPounce
            }
        }
        CreatureKind::Scorpion => AtlasCell::CreatureScorpion,
        CreatureKind::Fish => AtlasCell::CreatureFish,
        CreatureKind::Shark => AtlasCell::CreatureShark,
        CreatureKind::CaveTroll => AtlasCell::CreatureCaveTrollUpper,
    }
}

pub const fn cell_for_tool(item: ItemId) -> Option<(AtlasCell, [f32; 3])> {
    match item {
        ItemId::StonePickaxe => Some((AtlasCell::ToolPickaxe, [0.68, 0.70, 0.74])),
        ItemId::CopperPickaxe => Some((AtlasCell::ToolPickaxe, [0.88, 0.54, 0.30])),
        ItemId::BronzePickaxe => Some((AtlasCell::ToolPickaxe, [0.84, 0.66, 0.34])),
        ItemId::IronPickaxe => Some((AtlasCell::ToolPickaxe, [0.78, 0.80, 0.85])),
        ItemId::SteelPickaxe => Some((AtlasCell::ToolPickaxe, [0.64, 0.70, 0.78])),
        ItemId::GoldPickaxe => Some((AtlasCell::ToolPickaxe, [0.98, 0.82, 0.28])),
        ItemId::TitaniumPickaxe => Some((AtlasCell::ToolPickaxe, [0.82, 0.90, 0.96])),
        ItemId::AmethystPickaxe => Some((AtlasCell::ToolGemPickaxe, [0.74, 0.44, 0.96])),
        ItemId::SapphirePickaxe => Some((AtlasCell::ToolGemPickaxe, [0.34, 0.58, 0.98])),
        ItemId::EmeraldPickaxe => Some((AtlasCell::ToolGemPickaxe, [0.30, 0.88, 0.48])),
        ItemId::RubyPickaxe => Some((AtlasCell::ToolGemPickaxe, [0.94, 0.28, 0.38])),
        ItemId::DiamondPickaxe => Some((AtlasCell::ToolGemPickaxe, [0.68, 0.96, 1.00])),
        ItemId::FlintSpade => Some((AtlasCell::ToolSpade, [0.48, 0.48, 0.52])),
        ItemId::StoneSpade => Some((AtlasCell::ToolSpade, [0.68, 0.70, 0.74])),
        ItemId::TinSpade => Some((AtlasCell::ToolSpade, [0.82, 0.86, 0.90])),
        ItemId::CopperSpade => Some((AtlasCell::ToolSpade, [0.88, 0.54, 0.30])),
        ItemId::BronzeSpade => Some((AtlasCell::ToolSpade, [0.84, 0.66, 0.34])),
        ItemId::IronSpade => Some((AtlasCell::ToolSpade, [0.78, 0.80, 0.85])),
        ItemId::SteelSpade => Some((AtlasCell::ToolSpade, [0.64, 0.70, 0.78])),
        ItemId::GoldSpade => Some((AtlasCell::ToolSpade, [0.98, 0.82, 0.28])),
        ItemId::TitaniumSpade => Some((AtlasCell::ToolSpade, [0.82, 0.90, 0.96])),
        ItemId::FlintAxe => Some((AtlasCell::ToolAxe, [0.48, 0.48, 0.52])),
        ItemId::StoneAxe => Some((AtlasCell::ToolAxe, [0.68, 0.70, 0.74])),
        ItemId::CopperAxe => Some((AtlasCell::ToolAxe, [0.88, 0.54, 0.30])),
        ItemId::IronAxe => Some((AtlasCell::ToolAxe, [0.78, 0.80, 0.85])),
        ItemId::SteelAxe => Some((AtlasCell::ToolAxe, [0.64, 0.70, 0.78])),
        ItemId::TitaniumAxe => Some((AtlasCell::ToolAxe, [0.82, 0.90, 0.96])),
        ItemId::FlintMachete => Some((AtlasCell::ToolMachete, [0.54, 0.54, 0.58])),
        ItemId::BronzeMachete => Some((AtlasCell::ToolMachete, [0.84, 0.66, 0.34])),
        ItemId::IronMachete => Some((AtlasCell::ToolMachete, [0.80, 0.82, 0.86])),
        ItemId::SteelMachete => Some((AtlasCell::ToolMachete, [0.66, 0.72, 0.80])),
        ItemId::Crowbar => Some((AtlasCell::ToolCrowbar, [1.0, 1.0, 1.0])),
        ItemId::FlintSpear => Some((AtlasCell::ToolSpear, [0.78, 0.74, 0.68])),
        ItemId::CopperSword => Some((AtlasCell::ToolSword, [0.88, 0.54, 0.30])),
        ItemId::BronzeSword => Some((AtlasCell::ToolSword, [0.84, 0.66, 0.34])),
        ItemId::IronSword => Some((AtlasCell::ToolSword, [0.82, 0.84, 0.88])),
        ItemId::SteelSword => Some((AtlasCell::ToolSword, [0.68, 0.74, 0.82])),
        ItemId::TitaniumSword => Some((AtlasCell::ToolSword, [0.84, 0.92, 0.98])),
        ItemId::WoodBow => Some((AtlasCell::ToolBow, [0.76, 0.54, 0.32])),
        ItemId::CopperBow => Some((AtlasCell::ToolBow, [0.88, 0.54, 0.30])),
        ItemId::GoldBow => Some((AtlasCell::ToolBow, [0.98, 0.84, 0.34])),
        _ => None,
    }
}

pub const fn cell_for_equipment(item: ItemId) -> Option<(AtlasCell, [f32; 3])> {
    match item {
        ItemId::LinenCap => Some((AtlasCell::OverlayCapFur, [0.92, 0.88, 0.76])),
        ItemId::FurHat => Some((AtlasCell::OverlayCapFur, [0.58, 0.42, 0.28])),
        ItemId::NorthPoleHat => Some((AtlasCell::OverlayNorthPoleHat, [1.0, 1.0, 1.0])),
        ItemId::SunriseHat => Some((AtlasCell::OverlaySunriseHat, [1.0, 1.0, 1.0])),
        ItemId::TinHelmet => Some((AtlasCell::OverlayHelmet, [0.82, 0.86, 0.90])),
        ItemId::IronHelmet => Some((AtlasCell::OverlayHelmet, [0.72, 0.74, 0.78])),
        ItemId::IceHelmet => Some((AtlasCell::OverlayHelmet, [0.68, 0.90, 1.00])),
        ItemId::TitaniumHelmet => Some((AtlasCell::OverlayHelmet, [0.86, 0.92, 0.96])),
        ItemId::CarbonFiberHelmet => Some((AtlasCell::OverlayHelmet, [0.34, 0.38, 0.44])),

        ItemId::LinenTunic => Some((AtlasCell::OverlayCoat, [0.92, 0.88, 0.76])),
        ItemId::LeatherJacket => Some((AtlasCell::OverlayCoat, [0.58, 0.38, 0.24])),
        ItemId::FurCoat => Some((AtlasCell::OverlayCoat, [0.50, 0.36, 0.24])),
        ItemId::TinChestplate => Some((AtlasCell::OverlayChestplate, [0.82, 0.86, 0.90])),
        ItemId::IronChestplate => Some((AtlasCell::OverlayChestplate, [0.72, 0.74, 0.78])),
        ItemId::IceChestplate => Some((AtlasCell::OverlayChestplate, [0.68, 0.90, 1.00])),
        ItemId::TitaniumChestplate => Some((AtlasCell::OverlayChestplate, [0.86, 0.92, 0.96])),
        ItemId::CarbonFiberChestplate => Some((AtlasCell::OverlayChestplate, [0.34, 0.38, 0.44])),
        ItemId::Jetpack => Some((AtlasCell::JetpackWings, [1.0, 1.0, 1.0])),

        ItemId::LinenPants => Some((AtlasCell::OverlayLeggings, [0.90, 0.86, 0.74])),
        ItemId::LeatherPants => Some((AtlasCell::OverlayLeggings, [0.54, 0.36, 0.22])),
        ItemId::SunsetSkirt => Some((AtlasCell::OverlaySunsetSkirt, [1.0, 1.0, 1.0])),
        ItemId::TinLeggings => Some((AtlasCell::OverlayLeggings, [0.82, 0.86, 0.90])),
        ItemId::IronLeggings => Some((AtlasCell::OverlayLeggings, [0.72, 0.74, 0.78])),
        ItemId::IceLeggings => Some((AtlasCell::OverlayLeggings, [0.68, 0.90, 1.00])),
        ItemId::TitaniumLeggings => Some((AtlasCell::OverlayLeggings, [0.86, 0.92, 0.96])),
        ItemId::CarbonFiberLeggings => Some((AtlasCell::OverlayLeggings, [0.34, 0.38, 0.44])),

        ItemId::LeatherBoots => Some((AtlasCell::OverlayBoots, [0.54, 0.34, 0.20])),
        ItemId::FurBoots => Some((AtlasCell::OverlayBoots, [0.60, 0.46, 0.32])),
        ItemId::SouthPoleBoots => Some((AtlasCell::OverlaySouthPoleBoots, [1.0, 1.0, 1.0])),
        ItemId::TinBoots => Some((AtlasCell::OverlayBoots, [0.82, 0.86, 0.90])),
        ItemId::IronBoots => Some((AtlasCell::OverlayBoots, [0.72, 0.74, 0.78])),
        ItemId::IceBoots => Some((AtlasCell::OverlayBoots, [0.68, 0.90, 1.00])),
        ItemId::TitaniumBoots => Some((AtlasCell::OverlayBoots, [0.86, 0.92, 0.96])),
        ItemId::CarbonFiberBoots => Some((AtlasCell::OverlayBoots, [0.34, 0.38, 0.44])),
        _ => None,
    }
}

pub const fn portal_level_tint(level: u8) -> [f32; 3] {
    match level {
        0 | 1 => [0.76, 0.56, 0.98],
        2 => [0.42, 0.68, 1.00],
        3 => [0.34, 0.92, 0.56],
        4 => [0.98, 0.34, 0.44],
        5 => [0.62, 0.96, 1.00],
        _ => [1.00, 0.92, 0.58],
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn extract_cell_bytes(atlas: &[u8], cell_idx: usize) -> Vec<u8> {
        let ox = (cell_idx % ATLAS_GRID) * CELL_PX;
        let oy = (cell_idx / ATLAS_GRID) * CELL_PX;
        let mut out = Vec::with_capacity(CELL_PX * CELL_PX * 4);
        for y in 0..CELL_PX {
            let row_start = ((oy + y) * ATLAS_SIZE + ox) * 4;
            out.extend_from_slice(&atlas[row_start..row_start + CELL_PX * 4]);
        }
        out
    }

    #[test]
    fn atlas_size_white_cell_and_no_stubs_or_duplicates() {
        let bytes = build_procedural_atlas();
        assert_eq!(bytes.len(), ATLAS_BYTE_LEN);

        // Cell 0 must be 100% opaque pure white.
        let white = extract_cell_bytes(&bytes, AtlasCell::SolidWhite as usize);
        assert!(white
            .as_chunks::<4>()
            .0
            .iter()
            .all(|&px| px == [255, 255, 255, 255]));

        // Every active cell 1..=207 must have non-zero alpha, >= 2 distinct colors, and unique pixels.
        let mut unique_cells: HashSet<Vec<u8>> = HashSet::new();
        for idx in 1..=207_usize {
            let cell = extract_cell_bytes(&bytes, idx);
            let mut visible = 0_usize;
            let mut colors: HashSet<[u8; 4]> = HashSet::new();
            for &px in cell.as_chunks::<4>().0 {
                if px[3] > 0 {
                    visible += 1;
                    colors.insert(px);
                }
            }
            assert!(visible > 0, "atlas cell {idx} has zero visible pixels");
            assert!(
                colors.len() >= 2,
                "atlas cell {idx} is a flat solid-color stub ({} colors)",
                colors.len()
            );
            assert!(
                unique_cells.insert(cell),
                "atlas cell {idx} duplicates another cell's exact pixel data"
            );
        }
    }

    #[test]
    fn tile_and_backwall_mappings_are_collision_free() {
        let mut tile_cells: HashSet<u8> = HashSet::new();
        for disc in 1..=113_u8 {
            let tile = TileId::from_u8(disc);
            let cell = cell_for_tile_front(tile, false, false, false, false);
            assert!(
                tile_cells.insert(cell as u8),
                "TileId {:?} collided on AtlasCell {:?}",
                tile,
                cell
            );
        }
        assert_eq!(tile_cells.len(), 113);

        let mut bw_cells: HashSet<u8> = HashSet::new();
        for disc in 1..=11_u8 {
            let bw = BackwallId::from_u8(disc);
            let cell = cell_for_backwall(bw).expect("non-None backwall must map to a cell");
            assert!(
                bw_cells.insert(cell as u8),
                "BackwallId {:?} collided on AtlasCell {:?}",
                bw,
                cell
            );
        }
        assert_eq!(bw_cells.len(), 11);
    }

    const ALL_ACTIVE_CELLS: [AtlasCell; 208] = [
        AtlasCell::SolidWhite,
        AtlasCell::Water,
        AtlasCell::WaterSurface,
        AtlasCell::Ice,
        AtlasCell::IceTop,
        AtlasCell::Magma,
        AtlasCell::Dirt,
        AtlasCell::GrassFront,
        AtlasCell::GrassTop,
        AtlasCell::Clay,
        AtlasCell::Compost,
        AtlasCell::Sand,
        AtlasCell::SandTop,
        AtlasCell::BlackSand,
        AtlasCell::SnowFront,
        AtlasCell::SnowTop,
        AtlasCell::Gravel,
        AtlasCell::Limestone,
        AtlasCell::Sandstone,
        AtlasCell::Stone,
        AtlasCell::StoneTop,
        AtlasCell::Marble,
        AtlasCell::Bedrock,
        AtlasCell::CoalOre,
        AtlasCell::CopperOre,
        AtlasCell::TinOre,
        AtlasCell::IronOre,
        AtlasCell::GoldOre,
        AtlasCell::OilDeposit,
        AtlasCell::TitaniumOre,
        AtlasCell::PlatinumOre,
        AtlasCell::TimeCrystalOre,
        AtlasCell::AmethystOre,
        AtlasCell::SapphireOre,
        AtlasCell::EmeraldOre,
        AtlasCell::RubyOre,
        AtlasCell::DiamondOre,
        AtlasCell::WoodTrunk,
        AtlasCell::PalmTrunk,
        AtlasCell::Leaves,
        AtlasCell::AppleLeaves,
        AtlasCell::PineLeaves,
        AtlasCell::PalmLeaves,
        AtlasCell::AmethystLeaves,
        AtlasCell::SapphireLeaves,
        AtlasCell::EmeraldLeaves,
        AtlasCell::RubyLeaves,
        AtlasCell::DiamondLeaves,
        AtlasCell::Cactus,
        AtlasCell::Vine,
        AtlasCell::Kelp,
        AtlasCell::FlaxCrop,
        AtlasCell::CarrotCrop,
        AtlasCell::CoffeePlant,
        AtlasCell::AppleSapling,
        AtlasCell::PineSapling,
        AtlasCell::PalmSapling,
        AtlasCell::WoodPlank,
        AtlasCell::StoneBrick,
        AtlasCell::RedBrick,
        AtlasCell::MarbleBlock,
        AtlasCell::SteelBlock,
        AtlasCell::GlassWindow,
        AtlasCell::BlackGlass,
        AtlasCell::CopperBlock,
        AtlasCell::BronzeBlock,
        AtlasCell::IronBlock,
        AtlasCell::GoldBlock,
        AtlasCell::TitaniumBlock,
        AtlasCell::PlatinumBlock,
        AtlasCell::WoodPlatform,
        AtlasCell::WoodDoorClosed,
        AtlasCell::WoodDoorOpen,
        AtlasCell::IronDoorClosed,
        AtlasCell::IronDoorOpen,
        AtlasCell::TrapdoorClosed,
        AtlasCell::TrapdoorOpen,
        AtlasCell::Stairs,
        AtlasCell::Column,
        AtlasCell::Ladder,
        AtlasCell::Torch,
        AtlasCell::IceTorch,
        AtlasCell::Lantern,
        AtlasCell::OilLantern,
        AtlasCell::Portal,
        AtlasCell::TradePortal,
        AtlasCell::WoodBed,
        AtlasCell::SoftBed,
        AtlasCell::GoldenBed,
        AtlasCell::WoodChest,
        AtlasCell::GoldChest,
        AtlasCell::TreasureChest,
        AtlasCell::PortalChest,
        AtlasCell::Campfire,
        AtlasCell::Workbench,
        AtlasCell::CraftBench,
        AtlasCell::WoodworkBench,
        AtlasCell::Kiln,
        AtlasCell::Furnace,
        AtlasCell::ToolBench,
        AtlasCell::TailorsBench,
        AtlasCell::ArmorBench,
        AtlasCell::MetalworkBench,
        AtlasCell::BuildersBench,
        AtlasCell::Press,
        AtlasCell::CompostBin,
        AtlasCell::OilRefinery,
        AtlasCell::TrainYard,
        AtlasCell::ElectricMetalworkBench,
        AtlasCell::ElectricKiln,
        AtlasCell::ElectricFurnace,
        AtlasCell::ElectricStove,
        AtlasCell::ElectricSluice,
        AtlasCell::SolarPanel,
        AtlasCell::SolarPanelActive,
        AtlasCell::SteamGenerator,
        AtlasCell::SteamGeneratorRunning,
        AtlasCell::Flywheel,
        AtlasCell::FlywheelCharged,
        AtlasCell::CopperWire,
        AtlasCell::CopperWirePowered,
        AtlasCell::Rail,
        AtlasCell::RailRampEast,
        AtlasCell::RailRampWest,
        AtlasCell::TrainStation,
        AtlasCell::ElevatorShaft,
        AtlasCell::ElevatorShaftPowered,
        AtlasCell::ElevatorMotor,
        AtlasCell::ElevatorMotorPowered,
        AtlasCell::BwCaveDirt,
        AtlasCell::BwCaveStone,
        AtlasCell::BwCaveSand,
        AtlasCell::BwCaveLimestone,
        AtlasCell::BwCaveMarble,
        AtlasCell::BwWoodWall,
        AtlasCell::BwStoneWall,
        AtlasCell::BwBrickWall,
        AtlasCell::BwMarbleWall,
        AtlasCell::BwGlassWall,
        AtlasCell::BwSteelWall,
        AtlasCell::ElectricActiveBadge,
        AtlasCell::ElectricUnpoweredBadge,
        AtlasCell::WaterWaveCrest,
        AtlasCell::PortalLevelAura,
        AtlasCell::VehicleWoodenBoat,
        AtlasCell::VehicleHandcar,
        AtlasCell::VehicleSteamLocomotive,
        AtlasCell::VehiclePassengerCar,
        AtlasCell::VehicleFreightCar,
        AtlasCell::JetpackWings,
        AtlasCell::JetpackFlame,
        AtlasCell::BhHeadSkin,
        AtlasCell::BhFaceAwake,
        AtlasCell::BhFaceSleeping,
        AtlasCell::BhFaceDying,
        AtlasCell::BhHairCap,
        AtlasCell::BhTorso,
        AtlasCell::BhArm,
        AtlasCell::BhLeg,
        AtlasCell::BhSleepBlanket,
        AtlasCell::OverlayCapFur,
        AtlasCell::OverlayHelmet,
        AtlasCell::OverlayNorthPoleHat,
        AtlasCell::OverlaySunriseHat,
        AtlasCell::OverlayCoat,
        AtlasCell::OverlayChestplate,
        AtlasCell::OverlayLeggings,
        AtlasCell::OverlaySunsetSkirt,
        AtlasCell::OverlayBoots,
        AtlasCell::OverlaySouthPoleBoots,
        AtlasCell::ToolPickaxe,
        AtlasCell::ToolGemPickaxe,
        AtlasCell::ToolSpade,
        AtlasCell::ToolAxe,
        AtlasCell::ToolMachete,
        AtlasCell::ToolCrowbar,
        AtlasCell::ToolSword,
        AtlasCell::ToolSpear,
        AtlasCell::ToolBow,
        AtlasCell::CreatureDodoIdle,
        AtlasCell::CreatureDodoWalk,
        AtlasCell::CreatureDropbearPerched,
        AtlasCell::CreatureDropbearPounce,
        AtlasCell::CreatureScorpion,
        AtlasCell::CreatureFish,
        AtlasCell::CreatureShark,
        AtlasCell::CreatureCaveTrollUpper,
        AtlasCell::CreatureCaveTrollLower,
        AtlasCell::SkyRadialGlow,
        AtlasCell::SkySunDisc,
        AtlasCell::SkyMoonDisc,
        AtlasCell::SkyStarSpark,
        AtlasCell::SkyCloudPuffA,
        AtlasCell::SkyCloudPuffB,
        AtlasCell::MiningCrack1,
        AtlasCell::MiningCrack2,
        AtlasCell::MiningCrack3,
        AtlasCell::QueueFrameActive,
        AtlasCell::QueueFramePending,
        AtlasCell::ParticleChip,
        AtlasCell::ParticleSmoke,
        AtlasCell::ParticleBubble,
        AtlasCell::IconSleepZzz,
        AtlasCell::IconMeditationHalo,
        AtlasCell::DroppedLootBag,
        AtlasCell::IconCoffeeSpark,
        AtlasCell::ActiveBhChevron,
        AtlasCell::PortalSpawnMarker,
    ];

    #[test]
    fn half_texel_uv_inset_is_exact_and_bleed_free() {
        for (expected_idx, &cell) in ALL_ACTIVE_CELLS.iter().enumerate() {
            assert_eq!(cell as usize, expected_idx);
            let col = expected_idx % ATLAS_GRID;
            let row = expected_idx / ATLAS_GRID;
            let uv = uv_for_cell(cell);
            assert_eq!(uv.u0, (64 * col + 1) as f32 / 1024.0);
            assert_eq!(uv.v0, (64 * row + 1) as f32 / 1024.0);
            assert_eq!(uv.u1, (64 * col + 63) as f32 / 1024.0);
            assert_eq!(uv.v1, (64 * row + 63) as f32 / 1024.0);
            assert!(uv.u0 < uv.u1 && uv.v0 < uv.v1);
            let flipped = uv.flipped_x();
            assert_eq!(flipped.u0, uv.u1);
            assert_eq!(flipped.u1, uv.u0);
            assert_eq!(flipped.v0, uv.v0);
            assert_eq!(flipped.v1, uv.v1);
        }
    }
}
