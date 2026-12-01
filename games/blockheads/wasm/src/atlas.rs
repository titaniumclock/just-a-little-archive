use game_blockheads_core::types::{BackwallId, TileId};

pub const ATLAS_GRID: usize = 8;
pub const CELL_PX: usize = 16;
pub const ATLAS_SIZE: usize = ATLAS_GRID * CELL_PX; // 128 x 128 crisp pixel-art atlas

/// Generates an RGBA8 128x128 pixel-art atlas (8x8 grid of 16x16 tiles).
/// Cell (0, 0) is solid white for untextured colored quads (sky, particles, UI overlays).
pub fn build_procedural_atlas() -> Vec<u8> {
    let mut pixels = vec![0_u8; ATLAS_SIZE * ATLAS_SIZE * 4];

    // Cell 0: Pure white (for solid-color quads)
    fill_cell(&mut pixels, 0, |_, _| [255, 255, 255, 255]);

    // Cell 1: Dirt (warm rich brown with pebbles)
    fill_cell(&mut pixels, 1, |x, y| {
        let h = px_hash(x, y, 1);
        if h.is_multiple_of(17) {
            [142, 100, 66, 255]
        } else if h.is_multiple_of(11) {
            [92, 62, 38, 255]
        } else {
            [118, 80, 49, 255]
        }
    });

    // Cell 2: Grass front (lush classic Blockheads grass overhang + brown dirt)
    fill_cell(&mut pixels, 2, |x, y| {
        let fringe = 3 + ((x * 5 + 3) % 3);
        let h = px_hash(x, y, 2);
        if y < fringe {
            if h.is_multiple_of(5) {
                [88, 166, 66, 255]
            } else {
                [69, 146, 52, 255]
            }
        } else if y == fringe {
            [52, 108, 39, 255]
        } else if h.is_multiple_of(13) {
            [94, 63, 39, 255]
        } else {
            [118, 80, 49, 255]
        }
    });

    // Cell 3: Grass top face
    fill_cell(&mut pixels, 3, |x, y| {
        let h = px_hash(x, y, 3);
        if h.is_multiple_of(4) {
            [96, 178, 72, 255]
        } else if h.is_multiple_of(7) {
            [62, 136, 47, 255]
        } else {
            [78, 158, 58, 255]
        }
    });

    // Cell 4: Sand (warm desert dunes with fine grain)
    fill_cell(&mut pixels, 4, |x, y| {
        let h = px_hash(x, y, 4);
        if (y % 4 == 0) && (x + y) % 3 == 0 {
            [236, 214, 154, 255]
        } else if h.is_multiple_of(9) {
            [202, 176, 114, 255]
        } else {
            [222, 198, 134, 255]
        }
    });

    // Cell 5: Snow front (bright alpine snow cap over frosty dirt)
    fill_cell(&mut pixels, 5, |x, y| {
        let fringe = 4 + ((x * 3 + 1) % 3);
        let h = px_hash(x, y, 5);
        if y < fringe {
            if h.is_multiple_of(6) { [218, 232, 245, 255] } else { [242, 248, 255, 255] }
        } else if h.is_multiple_of(11) {
            [95, 68, 48, 255]
        } else {
            [122, 88, 60, 255]
        }
    });

    // Cell 6: Snow top
    fill_cell(&mut pixels, 6, |x, y| {
        if px_hash(x, y, 6).is_multiple_of(5) { [224, 238, 250, 255] } else { [246, 251, 255, 255] }
    });

    // Cell 7: Stone (classic layered basalt/granite)
    fill_cell(&mut pixels, 7, |x, y| {
        let h = px_hash(x, y, 7);
        if y == 0 || x == 0 {
            [138, 144, 152, 255]
        } else if y == 15 || x == 15 {
            [92, 98, 106, 255]
        } else if h.is_multiple_of(10) {
            [102, 108, 116, 255]
        } else if h.is_multiple_of(14) {
            [144, 150, 158, 255]
        } else {
            [122, 128, 136, 255]
        }
    });

    // Cell 8: Limestone (pale warm sedimentary stone)
    fill_cell(&mut pixels, 8, |x, y| {
        let h = px_hash(x, y, 8);
        if y % 5 == 0 {
            [168, 162, 146, 255]
        } else if h.is_multiple_of(9) {
            [196, 190, 174, 255]
        } else {
            [184, 177, 160, 255]
        }
    });

    // Cell 9: Bedrock
    fill_cell(&mut pixels, 9, |x, y| {
        let h = px_hash(x, y, 9);
        if h.is_multiple_of(4) { [40, 42, 48, 255] } else if h.is_multiple_of(7) { [72, 74, 82, 255] } else { [54, 56, 64, 255] }
    });

    // Cell 10: Magma
    fill_cell(&mut pixels, 10, |x, y| {
        let h = px_hash(x, y, 10);
        if (x + y) % 5 == 0 || h.is_multiple_of(6) {
            [255, 196, 48, 255]
        } else if h.is_multiple_of(3) {
            [236, 92, 24, 255]
        } else {
            [140, 38, 20, 255]
        }
    });

    // Ores embedded in Stone (Cells 11..16)
    fill_ore_cell(&mut pixels, 11, [34, 36, 40, 255], [62, 64, 70, 255], 11);       // Coal
    fill_ore_cell(&mut pixels, 12, [206, 116, 56, 255], [244, 154, 88, 255], 12);   // Copper
    fill_ore_cell(&mut pixels, 13, [190, 202, 212, 255], [230, 240, 248, 255], 13); // Tin
    fill_ore_cell(&mut pixels, 14, [186, 134, 104, 255], [220, 172, 138, 255], 14); // Iron
    fill_ore_cell(&mut pixels, 15, [238, 192, 42, 255], [255, 232, 108, 255], 15);  // Gold
    fill_ore_cell(&mut pixels, 16, [66, 216, 238, 255], [164, 246, 255, 255], 16);  // Diamond

    // Cell 17: Wood Trunk (vertical warm bark ridges)
    fill_cell(&mut pixels, 17, |x, y| {
        if !(3..=12).contains(&x) {
            return [0, 0, 0, 0];
        }
        let h = px_hash(x, y, 17);
        if x == 3 || x == 12 {
            [74, 47, 25, 255]
        } else if x % 3 == 0 || h.is_multiple_of(9) {
            [98, 64, 35, 255]
        } else {
            [126, 84, 47, 255]
        }
    });

    // Cell 18: Leaves
    fill_cell(&mut pixels, 18, |x, y| {
        let edge = (x == 0 || x == 15 || y == 0 || y == 15) && px_hash(x, y, 18).is_multiple_of(3);
        if edge {
            return [0, 0, 0, 0];
        }
        let h = px_hash(x, y, 18);
        if h.is_multiple_of(5) {
            [78, 154, 58, 255]
        } else if h.is_multiple_of(4) {
            [42, 102, 36, 255]
        } else {
            [56, 128, 44, 255]
        }
    });

    // Cell 19: Apple Leaves (classic red apples tucked inside green canopy!)
    fill_cell(&mut pixels, 19, |x, y| {
        let in_apple_a = (4..=7).contains(&x) && (4..=7).contains(&y);
        let in_apple_b = (10..=13).contains(&x) && (9..=12).contains(&y);
        if in_apple_a || in_apple_b {
            if (x == 5 && y == 5) || (x == 11 && y == 10) {
                [255, 168, 156, 255]
            } else {
                [214, 46, 46, 255]
            }
        } else {
            let h = px_hash(x, y, 19);
            if h.is_multiple_of(5) { [82, 158, 60, 255] } else if h.is_multiple_of(4) { [40, 98, 34, 255] } else { [56, 128, 44, 255] }
        }
    });

    // Cell 20: Pine Leaves (deep evergreen with frost flecks)
    fill_cell(&mut pixels, 20, |x, y| {
        let h = px_hash(x, y, 20);
        if y < 3 && h.is_multiple_of(3) {
            [225, 240, 252, 255]
        } else if h.is_multiple_of(5) {
            [38, 92, 62, 255]
        } else {
            [28, 72, 48, 255]
        }
    });

    // Cell 21: Cactus
    fill_cell(&mut pixels, 21, |x, y| {
        if !(3..=12).contains(&x) {
            return [0, 0, 0, 0];
        }
        if (x == 3 || x == 12) && y % 4 == 1 {
            [230, 238, 200, 255]
        } else if x % 3 == 0 {
            [48, 122, 54, 255]
        } else {
            [68, 152, 72, 255]
        }
    });

    // Cell 22: Wood Planks
    fill_cell(&mut pixels, 22, |x, y| {
        if y % 4 == 0 || (x == 7 && (y / 4) % 2 == 0) || (x == 13 && (y / 4) % 2 == 1) {
            [116, 78, 42, 255]
        } else if y % 4 == 1 {
            [184, 134, 82, 255]
        } else {
            [162, 114, 66, 255]
        }
    });

    // Cell 23: Stone Brick
    fill_cell(&mut pixels, 23, |x, y| {
        let mortar = y % 8 == 0 || (x % 8 == 0 && (y / 8) % 2 == 0) || ((x + 4) % 8 == 0 && (y / 8) % 2 == 1);
        if mortar {
            [88, 92, 98, 255]
        } else if y % 8 == 1 {
            [164, 168, 174, 255]
        } else {
            [138, 142, 148, 255]
        }
    });

    // Cell 24: Ladder
    fill_cell(&mut pixels, 24, |x, y| {
        let rail = x == 3 || x == 4 || x == 11 || x == 12;
        let rung = (y == 3 || y == 4 || y == 9 || y == 10 || y == 14) && (3..=12).contains(&x);
        if rail || rung {
            if x == 3 || x == 11 || y == 3 || y == 9 {
                [188, 138, 82, 255]
            } else {
                [142, 98, 52, 255]
            }
        } else {
            [0, 0, 0, 0]
        }
    });

    // Cell 25: Torch
    fill_cell(&mut pixels, 25, |x, y| {
        if (6..=9).contains(&x) && (2..=6).contains(&y) {
            if (7..=8).contains(&x) && (4..=6).contains(&y) {
                [255, 242, 152, 255]
            } else {
                [255, 148, 36, 255]
            }
        } else if (7..=8).contains(&x) && (7..=15).contains(&y) {
            [132, 86, 44, 255]
        } else {
            [0, 0, 0, 0]
        }
    });

    // Cell 26: Classic Spawn Portal (stone arch + glowing amethyst-cyan crystal center)
    fill_cell(&mut pixels, 26, |x, y| {
        let outer = x <= 2 || x >= 13 || y <= 2 || y == 15;
        if outer {
            if (x + y) % 3 == 0 { [164, 172, 186, 255] } else { [122, 128, 142, 255] }
        } else if x == 3 || x == 12 || y == 3 {
            [236, 198, 82, 255]
        } else {
            let d = ((x as i32 - 8).abs() + (y as i32 - 9).abs()) as usize;
            if d <= 2 {
                [235, 252, 255, 255]
            } else if d <= 4 {
                [112, 212, 255, 255]
            } else {
                [128, 82, 214, 255]
            }
        }
    });

    // Cell 27: Workbench
    fill_cell(&mut pixels, 27, |x, y| {
        if (4..=6).contains(&y) && (1..=14).contains(&x) {
            [188, 134, 78, 255]
        } else if y == 7 && (1..=14).contains(&x) {
            [126, 82, 42, 255]
        } else if y >= 8 && ((2..=4).contains(&x) || (11..=13).contains(&x)) {
            [144, 98, 52, 255]
        } else if (y == 2 || y == 3) && ((4..=6).contains(&x) || (10..=11).contains(&x)) {
            [188, 196, 206, 255]
        } else {
            [0, 0, 0, 0]
        }
    });

    // Cell 28: Campfire
    fill_cell(&mut pixels, 28, |x, y| {
        if y >= 12 && (2..=13).contains(&x) {
            if (x + y) % 3 == 0 { [108, 112, 118, 255] } else { [122, 76, 38, 255] }
        } else if (6..12).contains(&y) && (4..=11).contains(&x) {
            let dx = (x as i32 - 8).abs();
            if dx <= (y as i32 - 5) / 2 + 1 {
                if y >= 9 && dx <= 1 {
                    [255, 244, 152, 255]
                } else {
                    [248, 128, 32, 255]
                }
            } else {
                [0, 0, 0, 0]
            }
        } else {
            [0, 0, 0, 0]
        }
    });

    // Cell 29: Wood Bed (cozy red blanket + white pillow + wooden frame)
    fill_cell(&mut pixels, 29, |x, y| {
        if y >= 12 && (x == 1 || x == 2 || x == 13 || x == 14) {
            [128, 84, 44, 255]
        } else if (10..=12).contains(&y) && (1..=14).contains(&x) {
            [154, 106, 58, 255]
        } else if (y == 7 || y == 8 || y == 9) && (2..=5).contains(&x) {
            [244, 242, 236, 255]
        } else if (y == 7 || y == 8 || y == 9) && (6..=14).contains(&x) {
            [198, 52, 64, 255]
        } else if (5..=11).contains(&y) && x == 1 {
            [128, 84, 44, 255]
        } else {
            [0, 0, 0, 0]
        }
    });

    // Cell 30: Furnace (classic stone kiln with glowing fiery hearth)
    fill_cell(&mut pixels, 30, |x, y| {
        if x == 0 || x == 15 || y <= 1 {
            return [0, 0, 0, 0];
        }
        if (5..=10).contains(&x) && (8..=13).contains(&y) {
            if (6..=9).contains(&x) && (10..=12).contains(&y) {
                [255, 224, 96, 255]
            } else {
                [232, 92, 28, 255]
            }
        } else if y % 4 == 0 || x == 1 || x == 14 {
            [92, 96, 104, 255]
        } else {
            [134, 138, 146, 255]
        }
    });

    // Cell 31: Wood Backwall
    fill_cell(&mut pixels, 31, |x, _y| {
        if x % 4 == 0 { [94, 64, 38, 255] } else { [124, 86, 50, 255] }
    });

    pixels
}

pub fn uv_for_cell(cell: usize) -> [f32; 4] {
    let cx = cell % ATLAS_GRID;
    let cy = cell / ATLAS_GRID;
    let inv = 1.0 / ATLAS_GRID as f32;
    let eps = 0.0012;
    [
        cx as f32 * inv + eps,
        cy as f32 * inv + eps,
        (cx + 1) as f32 * inv - eps,
        (cy + 1) as f32 * inv - eps,
    ]
}

pub fn cell_for_tile_front(tile: TileId) -> usize {
    match tile {
        TileId::Air => 0,
        TileId::Dirt => 1,
        TileId::Grass => 2,
        TileId::Sand => 4,
        TileId::Snow => 5,
        TileId::Stone => 7,
        TileId::Limestone => 8,
        TileId::Bedrock => 9,
        TileId::Magma => 10,
        TileId::CoalOre => 11,
        TileId::CopperOre => 12,
        TileId::TinOre => 13,
        TileId::IronOre => 14,
        TileId::GoldOre => 15,
        TileId::DiamondOre => 16,
        TileId::WoodTrunk => 17,
        TileId::Leaves => 18,
        TileId::AppleLeaves => 19,
        TileId::PineLeaves => 20,
        TileId::Cactus => 21,
        TileId::WoodPlank => 22,
        TileId::StoneBrick => 23,
        TileId::Ladder => 24,
        TileId::Torch => 25,
        TileId::Portal => 26,
        TileId::Workbench => 27,
        TileId::Campfire => 28,
        TileId::WoodBed => 29,
        TileId::Furnace => 30,
    }
}

pub fn cell_for_tile_top(tile: TileId) -> usize {
    match tile {
        TileId::Grass => 3,
        TileId::Snow => 6,
        other => cell_for_tile_front(other),
    }
}

pub fn cell_for_backwall(bw: BackwallId) -> Option<usize> {
    match bw {
        BackwallId::None => None,
        BackwallId::CaveDirt => Some(1),
        BackwallId::CaveStone => Some(7),
        BackwallId::WoodWall => Some(31),
        BackwallId::StoneWall => Some(23),
    }
}

fn fill_cell<F>(pixels: &mut [u8], cell: usize, mut f: F)
where
    F: FnMut(usize, usize) -> [u8; 4],
{
    let ox = (cell % ATLAS_GRID) * CELL_PX;
    let oy = (cell / ATLAS_GRID) * CELL_PX;
    for y in 0..CELL_PX {
        for x in 0..CELL_PX {
            let rgba = f(x, y);
            let idx = ((oy + y) * ATLAS_SIZE + (ox + x)) * 4;
            pixels[idx..idx + 4].copy_from_slice(&rgba);
        }
    }
}

fn fill_ore_cell(pixels: &mut [u8], cell: usize, ore_main: [u8; 4], ore_hi: [u8; 4], seed: usize) {
    fill_cell(pixels, cell, |x, y| {
        let h = px_hash(x, y, seed);
        let in_vein = ((3..=6).contains(&x) && (3..=6).contains(&y))
            || ((9..=13).contains(&x) && (8..=12).contains(&y))
            || ((4..=6).contains(&x) && (11..=13).contains(&y));
        if in_vein && !h.is_multiple_of(3) {
            if h.is_multiple_of(4) { ore_hi } else { ore_main }
        } else if y == 0 || x == 0 {
            [138, 144, 152, 255]
        } else if y == 15 || x == 15 {
            [92, 98, 106, 255]
        } else if h.is_multiple_of(10) {
            [102, 108, 116, 255]
        } else {
            [122, 128, 136, 255]
        }
    });
}

fn px_hash(x: usize, y: usize, seed: usize) -> usize {
    let mut v = (x.wrapping_mul(374_761)) ^ (y.wrapping_mul(668_265)) ^ (seed.wrapping_mul(91_823));
    v ^= v >> 13;
    v = v.wrapping_mul(1_274_126_177);
    v ^ (v >> 16)
}
