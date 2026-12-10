use crate::atlas::{
    AtlasCell, FoliageSpec, MetalPalette, OrePalette, PixelCanvas, RockPalette, fbm_2d, mix_rgb,
    paint_foliage_canopy, paint_glass_pane, paint_masonry, paint_metal_block, paint_ore_vein,
    paint_strata_rock, paint_wood_planks, px_hash, shade_rgb, value_noise_2d,
};

pub fn paint_terrain_cells(pixels: &mut [u8]) {
    paint_row0_fluids_and_soils(pixels);
    paint_row1_rocks_and_ores(pixels);
    paint_row2_gems_and_trees(pixels);
    paint_row3_flora_and_blocks(pixels);
    paint_row4_metals_and_arch(pixels);
}

fn paint_row0_fluids_and_soils(pixels: &mut [u8]) {
    // 0: SolidWhite
    PixelCanvas::for_cell(pixels, AtlasCell::SolidWhite).fill(|_, _| [255, 255, 255, 255]);

    // 1: Water (submerged translucent cerulean with caustic ripples)
    PixelCanvas::for_cell(pixels, AtlasCell::Water).fill(|x, y| {
        let wave = ((x as f32 * 0.42 + y as f32 * 0.28).sin() * 0.5 + 0.5)
            * value_noise_2d(x as f32, y as f32, 8, 101);
        let base = mix_rgb([30, 108, 178], [62, 162, 224], wave);
        let rgb = if wave > 0.68 {
            mix_rgb(base, [170, 232, 255], 0.42)
        } else {
            base
        };
        [rgb[0], rgb[1], rgb[2], 182]
    });

    // 2: WaterSurface (turquoise-azure with pale foam meniscus)
    PixelCanvas::for_cell(pixels, AtlasCell::WaterSurface).fill(|x, y| {
        let n = value_noise_2d(x as f32, y as f32, 8, 102);
        let crest = 3 + ((x as f32 * 0.45).sin() * 1.5).round() as i32;
        if (y as i32) < crest {
            let rgb = mix_rgb([188, 240, 255], [242, 252, 255], n);
            [rgb[0], rgb[1], rgb[2], 216]
        } else if (y as i32) == crest {
            [144, 218, 246, 206]
        } else {
            let rgb = mix_rgb([36, 134, 204], [76, 184, 236], n * 0.8);
            [rgb[0], rgb[1], rgb[2], 192]
        }
    });

    // 3: Ice (translucent glacier blue-white with diagonal crystal cracks)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::Ice);
        c.fill(|x, y| {
            let n = fbm_2d(x as f32, y as f32, 103);
            let mut rgb = mix_rgb([142, 206, 244], [218, 244, 255], n);
            if x <= 1 || y <= 1 {
                rgb = [238, 250, 255];
            } else if x >= 30 || y >= 30 {
                rgb = [108, 172, 216];
            }
            [rgb[0], rgb[1], rgb[2], 224]
        });
        c.draw_line(5, 7, 14, 15, 1.1, [242, 252, 255, 220]);
        c.draw_line(14, 15, 24, 11, 1.0, [118, 186, 232, 200]);
        c.draw_line(9, 25, 22, 19, 1.1, [234, 248, 255, 210]);
    }

    // 4: IceTop (sunlit frosted ice top face)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::IceTop);
        c.fill(|x, y| {
            let n = fbm_2d(x as f32, y as f32, 104);
            let streak = ((x as f32 - y as f32 * 0.8).abs() % 12.0) < 2.0;
            let mut rgb = mix_rgb([176, 226, 252], [234, 248, 255], n);
            if streak {
                rgb = mix_rgb(rgb, [255, 255, 255], 0.55);
            }
            [rgb[0], rgb[1], rgb[2], 230]
        });
        c.apply_bevel(12, 14);
    }

    // 5: Magma (dark basalt crust split by incandescent molten fissures)
    PixelCanvas::for_cell(pixels, AtlasCell::Magma).fill(|x, y| {
        let n = fbm_2d(x as f32, y as f32, 105);
        let crack = ((x as f32 * 0.34 + n * 5.2).sin() * (y as f32 * 0.34 - n * 4.4).cos()).abs();
        let rgb = if crack < 0.14 {
            [255, 242, 142]
        } else if crack < 0.28 {
            mix_rgb([255, 144, 24], [255, 206, 62], (0.28 - crack) / 0.14)
        } else if crack < 0.42 {
            [188, 52, 18]
        } else {
            mix_rgb([46, 30, 32], [74, 42, 38], n)
        };
        [rgb[0], rgb[1], rgb[2], 255]
    });

    // 6: Dirt (warm brown loam with clods & tiny pebbles)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::Dirt);
        c.fill(|x, y| {
            let n = fbm_2d(x as f32, y as f32, 106);
            let grain = value_noise_2d(x as f32, y as f32, 16, 206);
            let mut rgb = mix_rgb([96, 64, 38], [142, 98, 62], n);
            if grain < 0.18 {
                rgb = mix_rgb(rgb, [68, 44, 26], 0.65);
            } else if grain > 0.86 {
                rgb = mix_rgb(rgb, [168, 128, 92], 0.55);
            }
            [rgb[0], rgb[1], rgb[2], 255]
        });
        c.apply_bevel(10, 16);
    }

    // 7: GrassFront (multi-blade lush emerald overhang over dirt)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::GrassFront);
        c.fill(|x, y| {
            let blade = (6
                + ((x as f32 * 0.72).sin() * 2.2 + (x as f32 * 1.45).cos() * 1.4).round() as i32)
                .clamp(2, 11) as usize;
            let n = fbm_2d(x as f32, y as f32, 107);
            let g = value_noise_2d(x as f32, y as f32, 16, 207);
            if y < blade {
                let top_hi = (1.0 - y as f32 / blade.max(1) as f32) * 0.45 + g * 0.55;
                let rgb = mix_rgb([54, 128, 42], [116, 198, 76], top_hi);
                [rgb[0], rgb[1], rgb[2], 255]
            } else if y == blade {
                [42, 92, 32, 255]
            } else if y == blade + 1 {
                [74, 48, 28, 255]
            } else {
                let mut rgb = mix_rgb([96, 64, 38], [138, 95, 60], n);
                if g < 0.20 {
                    rgb = mix_rgb(rgb, [68, 44, 26], 0.55);
                }
                [rgb[0], rgb[1], rgb[2], 255]
            }
        });
        c.apply_bevel(10, 14);
    }

    // 8: GrassTop (sunlit dappled meadow turf)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::GrassTop);
        c.fill(|x, y| {
            let n = fbm_2d(x as f32, y as f32, 108);
            let stroke = value_noise_2d(x as f32 * 1.6, y as f32 * 0.7, 16, 208);
            let t = (n * 0.6 + stroke * 0.4).clamp(0.0, 1.0);
            let rgb = mix_rgb([56, 134, 44], [126, 206, 82], t);
            [rgb[0], rgb[1], rgb[2], 255]
        });
        c.apply_bevel(12, 12);
    }

    // 9: Clay (smooth damp terracotta-ochre river clay)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::Clay);
        c.fill(|x, y| {
            let n = fbm_2d(x as f32, y as f32, 109);
            let wave = ((y as f32 * 0.48 + n * 3.0).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
            let rgb = mix_rgb([138, 104, 88], [174, 136, 114], wave * 0.7 + n * 0.3);
            [rgb[0], rgb[1], rgb[2], 255]
        });
        c.apply_bevel(10, 14);
    }

    // 10: Compost (rich espresso soil speckled with golden straw & moss)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::Compost);
        c.fill(|x, y| {
            let n = fbm_2d(x as f32, y as f32, 110);
            let h = px_hash(x as u32, y as u32, 210);
            let rgb = if h.is_multiple_of(23) {
                [188, 164, 92]
            } else if h.is_multiple_of(31) {
                [76, 122, 48]
            } else {
                mix_rgb([54, 36, 24], [84, 56, 36], n)
            };
            [rgb[0], rgb[1], rgb[2], 255]
        });
        c.apply_bevel(8, 14);
    }

    // 11: Sand (fine warm desert sand with wind ripples)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::Sand);
        c.fill(|x, y| {
            let n = fbm_2d(x as f32, y as f32, 111);
            let ripple = ((y as f32 * 0.8 + (x as f32 * 0.25).sin() * 1.4).sin() * 0.5 + 0.5)
                .clamp(0.0, 1.0);
            let fine = value_noise_2d(x as f32, y as f32, 16, 211);
            let rgb = mix_rgb([204, 174, 112], [242, 220, 160], ripple * 0.55 + fine * 0.3 + n * 0.15);
            [rgb[0], rgb[1], rgb[2], 255]
        });
        c.apply_bevel(10, 14);
    }

    // 12: SandTop (bright sunlit dune crest)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::SandTop);
        c.fill(|x, y| {
            let n = fbm_2d(x as f32, y as f32, 112);
            let ripple = ((y as f32 * 0.65 - x as f32 * 0.25).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
            let rgb = mix_rgb([218, 192, 130], [250, 232, 178], ripple * 0.65 + n * 0.35);
            [rgb[0], rgb[1], rgb[2], 255]
        });
        c.apply_bevel(10, 10);
    }

    // 13: BlackSand (charcoal volcanic sand with violet-silver mineral glints)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::BlackSand);
        c.fill(|x, y| {
            let n = fbm_2d(x as f32, y as f32, 113);
            let h = px_hash(x as u32, y as u32, 213);
            let rgb = if h.is_multiple_of(37) {
                [142, 132, 164]
            } else if h.is_multiple_of(29) {
                [104, 108, 122]
            } else {
                mix_rgb([34, 34, 42], [62, 60, 72], n)
            };
            [rgb[0], rgb[1], rgb[2], 255]
        });
        c.apply_bevel(10, 14);
    }

    // 14: SnowFront (thick scalloped alpine snow overhang over frosty soil)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::SnowFront);
        c.fill(|x, y| {
            let lip = (8 + ((x as f32 * 0.58).sin() * 2.4).round() as i32).clamp(4, 12) as usize;
            let n = fbm_2d(x as f32, y as f32, 114);
            if y < lip {
                let rgb = mix_rgb([218, 234, 248], [250, 253, 255], n);
                [rgb[0], rgb[1], rgb[2], 255]
            } else if y == lip {
                [168, 198, 224, 255]
            } else {
                let rgb = mix_rgb([98, 72, 54], [134, 102, 78], n);
                [rgb[0], rgb[1], rgb[2], 255]
            }
        });
        c.apply_bevel(10, 14);
    }

    // 15: SnowTop (crisp sparkling snowdrifts)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::SnowTop);
        c.fill(|x, y| {
            let n = fbm_2d(x as f32, y as f32, 115);
            let h = px_hash(x as u32, y as u32, 215);
            let rgb = if h.is_multiple_of(29) {
                [255, 255, 255]
            } else {
                mix_rgb([214, 232, 248], [248, 252, 255], n)
            };
            [rgb[0], rgb[1], rgb[2], 255]
        });
        c.apply_bevel(8, 10);
    }
}

fn paint_row1_rocks_and_ores(pixels: &mut [u8]) {
    // 16: Gravel (packed rounded pebbles)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::Gravel);
        c.fill(|_, _| [64, 64, 68, 255]);
        let pebbles = [
            [144, 140, 134],
            [116, 118, 124],
            [158, 144, 126],
            [102, 104, 112],
        ];
        for row in 0..5 {
            for col in 0..5 {
                let h = px_hash(col, row, 116);
                let cx = col as f32 * 6.4 + 2.5 + ((h & 3) as f32 - 1.5) * 0.8;
                let cy = row as f32 * 6.4 + 2.5 + (((h >> 2) & 3) as f32 - 1.5) * 0.8;
                let base = pebbles[((h >> 4) as usize) % pebbles.len()];
                c.fill_ellipse(cx, cy, 3.2, 2.7, [base[0], base[1], base[2], 255]);
                c.put(cx as i32 - 1, cy as i32 - 1, shade_rgb(base, 26));
            }
        }
        c.apply_bevel(10, 18);
    }

    // 17: Limestone
    paint_strata_rock(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::Limestone),
        RockPalette {
            base: [192, 184, 162],
            band: [172, 164, 142],
            dark: [134, 126, 108],
            hi: [218, 212, 192],
        },
        117,
    );

    // 18: Sandstone
    paint_strata_rock(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::Sandstone),
        RockPalette {
            base: [204, 162, 104],
            band: [182, 132, 78],
            dark: [142, 98, 56],
            hi: [232, 196, 138],
        },
        118,
    );

    // 19: Stone
    paint_strata_rock(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::Stone),
        RockPalette {
            base: [122, 128, 138],
            band: [106, 112, 122],
            dark: [76, 82, 92],
            hi: [152, 158, 168],
        },
        119,
    );

    // 20: StoneTop
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::StoneTop);
        c.fill(|x, y| {
            let n = fbm_2d(x as f32, y as f32, 120);
            let fine = value_noise_2d(x as f32, y as f32, 16, 220);
            let mut rgb = mix_rgb([128, 134, 142], [164, 170, 178], n);
            if fine > 0.78 {
                rgb = mix_rgb(rgb, [142, 152, 134], 0.35);
            }
            [rgb[0], rgb[1], rgb[2], 255]
        });
        c.apply_bevel(14, 14);
    }

    // 21: Marble (creamy ivory with sinusoidal veins)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::Marble);
        c.fill(|x, y| {
            let n = fbm_2d(x as f32, y as f32, 121);
            let vein = ((x as f32 * 0.22 + y as f32 * 0.34 + n * 4.8).sin()).abs();
            let mut rgb = mix_rgb([230, 228, 224], [248, 247, 244], n);
            if vein < 0.14 {
                rgb = mix_rgb(rgb, [152, 156, 166], 0.72);
            } else if vein < 0.24 {
                rgb = mix_rgb(rgb, [202, 194, 176], 0.45);
            }
            [rgb[0], rgb[1], rgb[2], 255]
        });
        c.apply_bevel(12, 16);
    }

    // 22: Bedrock
    paint_strata_rock(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::Bedrock),
        RockPalette {
            base: [46, 48, 56],
            band: [32, 34, 42],
            dark: [18, 20, 26],
            hi: [78, 82, 94],
        },
        122,
    );

    // 23..=30: Metal ores & Oil
    paint_ore_vein(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::CoalOre),
        OrePalette { dark: [18, 20, 24], main: [36, 38, 44], hi: [72, 76, 86], crystal: false },
        123,
    );
    paint_ore_vein(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::CopperOre),
        OrePalette { dark: [148, 72, 34], main: [214, 118, 56], hi: [250, 172, 108], crystal: false },
        124,
    );
    // Add subtle verdigris flecks on CopperOre
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::CopperOre);
        c.put(10, 11, [104, 186, 156, 255]);
        c.put(22, 23, [104, 186, 156, 255]);
    }
    paint_ore_vein(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::TinOre),
        OrePalette { dark: [134, 146, 158], main: [192, 204, 216], hi: [238, 246, 252], crystal: false },
        125,
    );
    paint_ore_vein(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::IronOre),
        OrePalette { dark: [124, 62, 44], main: [182, 104, 74], hi: [222, 168, 134], crystal: false },
        126,
    );
    paint_ore_vein(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::GoldOre),
        OrePalette { dark: [176, 126, 22], main: [242, 196, 44], hi: [255, 242, 148], crystal: false },
        127,
    );
    paint_ore_vein(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::OilDeposit),
        OrePalette { dark: [14, 14, 22], main: [28, 26, 38], hi: [88, 74, 122], crystal: false },
        128,
    );
    paint_ore_vein(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::TitaniumOre),
        OrePalette { dark: [118, 136, 158], main: [188, 208, 228], hi: [242, 250, 255], crystal: false },
        129,
    );
    paint_ore_vein(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::PlatinumOre),
        OrePalette { dark: [164, 174, 188], main: [224, 234, 246], hi: [255, 255, 255], crystal: false },
        130,
    );

    // 31: TimeCrystalOre (radiant hexagonal sky-cyan & lavender crystal spires)
    paint_ore_vein(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::TimeCrystalOre),
        OrePalette { dark: [92, 118, 212], main: [86, 226, 248], hi: [228, 252, 255], crystal: true },
        131,
    );
}

fn paint_row2_gems_and_trees(pixels: &mut [u8]) {
    // 32..=36: Five Gem Ores
    paint_ore_vein(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::AmethystOre),
        OrePalette { dark: [116, 46, 178], main: [184, 88, 242], hi: [240, 194, 255], crystal: true },
        132,
    );
    paint_ore_vein(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::SapphireOre),
        OrePalette { dark: [28, 62, 168], main: [56, 122, 242], hi: [176, 220, 255], crystal: true },
        133,
    );
    paint_ore_vein(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::EmeraldOre),
        OrePalette { dark: [22, 118, 56], main: [46, 206, 98], hi: [178, 252, 198], crystal: true },
        134,
    );
    paint_ore_vein(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::RubyOre),
        OrePalette { dark: [148, 22, 42], main: [236, 48, 76], hi: [255, 184, 196], crystal: true },
        135,
    );
    paint_ore_vein(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::DiamondOre),
        OrePalette { dark: [82, 184, 216], main: [168, 242, 255], hi: [255, 255, 255], crystal: true },
        136,
    );

    // 37: WoodTrunk (vertical grooved oak bark)
    PixelCanvas::for_cell(pixels, AtlasCell::WoodTrunk).fill(|x, y| {
        if !(6..=25).contains(&x) {
            return [0, 0, 0, 0];
        }
        let n = value_noise_2d(x as f32 * 2.0, y as f32 * 0.4, 8, 137);
        let cyl = 1.0 - ((x as f32 - 15.5).abs() / 10.0).powf(1.6);
        let groove = (x % 4 == 0) || n < 0.25;
        let mut rgb = mix_rgb([74, 46, 24], [142, 96, 54], cyl * 0.72 + n * 0.28);
        if groove {
            rgb = mix_rgb(rgb, [56, 34, 18], 0.55);
        }
        if x == 6 || x == 25 {
            rgb = [54, 34, 18];
        }
        [rgb[0], rgb[1], rgb[2], 255]
    });

    // 38: PalmTrunk (ringed tan tropical trunk)
    PixelCanvas::for_cell(pixels, AtlasCell::PalmTrunk).fill(|x, y| {
        let sway = ((y as f32 * 0.16).sin() * 1.4).round() as i32;
        let cx = 15 + sway;
        if (x as i32 - cx).abs() > 7 {
            return [0, 0, 0, 0];
        }
        let ring = y % 6 == 0;
        let cyl = 1.0 - ((x as i32 - cx).abs() as f32 / 8.0);
        let mut rgb = mix_rgb([126, 94, 58], [186, 148, 98], cyl);
        if ring {
            rgb = mix_rgb(rgb, [94, 68, 40], 0.65);
        }
        [rgb[0], rgb[1], rgb[2], 255]
    });

    // 39: Leaves
    paint_foliage_canopy(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::Leaves),
        FoliageSpec {
            dark: [36, 94, 32],
            mid: [62, 142, 48],
            hi: [108, 188, 72],
            accent: None,
            crystal: false,
        },
        139,
    );

    // 40: AppleLeaves
    paint_foliage_canopy(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::AppleLeaves),
        FoliageSpec {
            dark: [36, 94, 32],
            mid: [62, 142, 48],
            hi: [108, 188, 72],
            accent: Some(([218, 44, 48], [255, 168, 158])),
            crystal: false,
        },
        140,
    );

    // 41: PineLeaves (tiered conifer needles with alpine frost)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::PineLeaves);
        c.fill(|x, y| {
            let tier = y % 11;
            let half_w = 5 + tier;
            let dx = (x as i32 - 15).abs();
            if dx > half_w as i32 {
                return [0, 0, 0, 0];
            }
            let n = fbm_2d(x as f32, y as f32, 141);
            let mut rgb = mix_rgb([22, 62, 42], [46, 108, 68], n);
            if tier <= 2 && n > 0.42 {
                rgb = mix_rgb(rgb, [224, 240, 252], 0.65);
            }
            [rgb[0], rgb[1], rgb[2], 255]
        });
    }

    // 42: PalmLeaves (splayed palm fronds + coconuts)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::PalmLeaves);
        for &(tx, ty) in &[(2, 8), (6, 3), (26, 3), (30, 8), (3, 21), (29, 21)] {
            c.draw_line(16, 14, tx, ty, 3.8, [74, 156, 52, 255]);
            c.draw_line(16, 13, tx, ty - 1, 1.6, [126, 202, 76, 255]);
        }
        c.fill_circle(13.0, 19.0, 3.2, [118, 76, 42, 255]);
        c.fill_circle(18.5, 19.5, 3.2, [104, 66, 36, 255]);
        c.put(12, 18, [168, 122, 78, 255]);
        c.put(18, 18, [156, 112, 70, 255]);
    }

    // 43..=47: Five Gem-Tree Canopies
    paint_foliage_canopy(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::AmethystLeaves),
        FoliageSpec {
            dark: [86, 40, 148],
            mid: [148, 76, 216],
            hi: [214, 152, 252],
            accent: Some(([204, 104, 255], [248, 224, 255])),
            crystal: true,
        },
        143,
    );
    paint_foliage_canopy(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::SapphireLeaves),
        FoliageSpec {
            dark: [26, 58, 156],
            mid: [54, 114, 224],
            hi: [134, 194, 255],
            accent: Some(([86, 162, 255], [220, 242, 255])),
            crystal: true,
        },
        144,
    );
    paint_foliage_canopy(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::EmeraldLeaves),
        FoliageSpec {
            dark: [22, 108, 56],
            mid: [48, 184, 96],
            hi: [128, 242, 162],
            accent: Some(([72, 232, 128], [218, 255, 228])),
            crystal: true,
        },
        145,
    );
    paint_foliage_canopy(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::RubyLeaves),
        FoliageSpec {
            dark: [134, 24, 48],
            mid: [212, 54, 84],
            hi: [252, 134, 158],
            accent: Some(([248, 66, 98], [255, 218, 226])),
            crystal: true,
        },
        146,
    );
    paint_foliage_canopy(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::DiamondLeaves),
        FoliageSpec {
            dark: [96, 178, 208],
            mid: [176, 234, 250],
            hi: [238, 252, 255],
            accent: Some(([196, 246, 255], [255, 255, 255])),
            crystal: true,
        },
        147,
    );
}

fn paint_row3_flora_and_blocks(pixels: &mut [u8]) {
    // 48: Cactus
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::Cactus);
        c.fill(|x, y| {
            let main_col = (8..=23).contains(&x);
            let arm = (2..=8).contains(&x) && (10..=18).contains(&y);
            if !main_col && !arm {
                return [0, 0, 0, 0];
            }
            let rib = x % 4 == 0;
            let rgb = if rib { [44, 114, 52] } else { [74, 158, 76] };
            [rgb[0], rgb[1], rgb[2], 255]
        });
        for y in (3..30).step_by(5) {
            c.put(7, y, [236, 240, 204, 255]);
            c.put(24, y, [236, 240, 204, 255]);
        }
    }

    // 49: Vine
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::Vine);
        for y in 0..32_i32 {
            let x1 = 10 + ((y as f32 * 0.25).sin() * 2.5).round() as i32;
            let x2 = 22 + ((y as f32 * 0.28 + 1.5).sin() * 2.5).round() as i32;
            c.fill_rect(x1, y, 2, 1, [48, 128, 46, 255]);
            c.fill_rect(x2, y, 2, 1, [58, 146, 52, 255]);
            if y % 6 == 2 {
                c.fill_ellipse((x1 - 3) as f32, y as f32, 2.5, 1.8, [78, 174, 66, 255]);
                c.fill_ellipse((x2 + 3) as f32, y as f32, 2.5, 1.8, [68, 160, 58, 255]);
            }
        }
    }

    // 50: Kelp (swaying underwater blades + rising oxygen bubbles)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::Kelp);
        for y in 2..32_i32 {
            let x1 = 11 + ((y as f32 * 0.30).sin() * 3.0).round() as i32;
            let x2 = 20 + ((y as f32 * 0.30 + 2.0).sin() * 3.0).round() as i32;
            c.fill_rect(x1, y, 3, 1, [42, 124, 92, 255]);
            c.fill_rect(x2, y, 3, 1, [54, 148, 106, 255]);
        }
        for &(bx, by) in &[(7.0, 9.0), (24.0, 15.0), (15.0, 5.0)] {
            c.fill_circle(bx, by, 2.2, [156, 236, 255, 196]);
            c.put(bx as i32 - 1, by as i32 - 1, [255, 255, 255, 240]);
        }
    }

    // 51: FlaxCrop (green stalks + sky-blue blossoms)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::FlaxCrop);
        for &(sx, h) in &[(7, 10), (13, 6), (19, 8), (25, 11)] {
            c.draw_line(sx, 31, sx, h, 1.6, [62, 144, 52, 255]);
            c.fill_circle(sx as f32, h as f32, 2.6, [98, 168, 244, 255]);
            c.put(sx, h, [242, 238, 164, 255]);
        }
    }

    // 52: CarrotCrop (feathery green tops + orange carrot crowns at bottom)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::CarrotCrop);
        for &cx in &[8, 16, 24] {
            c.fill_ellipse(cx as f32, 28.0, 3.2, 4.0, [236, 118, 28, 255]);
            c.put(cx - 1, 27, [252, 168, 76, 255]);
            c.draw_line(cx, 25, cx - 4, 12, 1.6, [58, 148, 48, 255]);
            c.draw_line(cx, 25, cx, 9, 1.6, [76, 172, 58, 255]);
            c.draw_line(cx, 25, cx + 4, 13, 1.6, [52, 134, 44, 255]);
        }
    }

    // 53: CoffeePlant (glossy dark shrub + scarlet coffee cherries)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::CoffeePlant);
        c.fill_rect(15, 22, 3, 10, [94, 62, 34, 255]);
        c.fill_ellipse(16.0, 17.0, 11.5, 9.5, [34, 102, 42, 255]);
        c.fill_ellipse(15.0, 14.0, 8.5, 6.5, [52, 134, 56, 255]);
        for &(bx, by) in &[(10, 15), (15, 11), (21, 14), (13, 20), (20, 20)] {
            c.fill_circle(bx as f32, by as f32, 2.0, [216, 36, 46, 255]);
            c.put(bx - 1, by - 1, [255, 152, 148, 255]);
        }
    }

    // 54: AppleSapling
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::AppleSapling);
        c.draw_line(16, 31, 16, 18, 2.2, [118, 78, 42, 255]);
        c.draw_line(16, 23, 12, 18, 1.5, [118, 78, 42, 255]);
        c.fill_circle(16.0, 14.5, 6.5, [66, 154, 52, 255]);
        c.fill_circle(14.5, 12.5, 3.8, [108, 192, 74, 255]);
    }

    // 55: PineSapling
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::PineSapling);
        c.fill_rect(15, 25, 3, 7, [98, 66, 38, 255]);
        for y in 11..26_i32 {
            let hw = (y - 10) * 7 / 15 + 1;
            c.fill_rect(16 - hw, y, hw * 2 + 1, 1, [34, 96, 58, 255]);
            if y < 16 {
                c.put(16 - hw + 1, y, [186, 218, 238, 255]);
            }
        }
    }

    // 56: PalmSapling
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::PalmSapling);
        c.fill_ellipse(16.0, 28.0, 4.2, 3.4, [118, 78, 44, 255]);
        for &(tx, ty) in &[(6, 16), (11, 11), (21, 11), (26, 16)] {
            c.draw_line(16, 25, tx, ty, 2.4, [82, 168, 56, 255]);
        }
    }

    // 57: WoodPlank
    paint_wood_planks(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::WoodPlank),
        [102, 68, 36],
        [164, 114, 64],
        [196, 144, 88],
        false,
        157,
    );

    // 58: StoneBrick
    paint_masonry(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::StoneBrick),
        [136, 142, 150],
        [154, 160, 168],
        [82, 86, 94],
        4,
        158,
    );

    // 59: RedBrick
    paint_masonry(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::RedBrick),
        [176, 74, 54],
        [152, 60, 44],
        [204, 196, 182],
        4,
        159,
    );

    // 60: MarbleBlock
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::MarbleBlock);
        c.fill(|x, y| {
            let n = fbm_2d(x as f32, y as f32, 160);
            let vein = ((x as f32 * 0.25 + y as f32 * 0.25 + n * 3.5).sin()).abs();
            let mut rgb = mix_rgb([234, 232, 228], [250, 250, 248], n);
            if vein < 0.10 {
                rgb = mix_rgb(rgb, [172, 176, 184], 0.55);
            }
            if x == 3 || x == 28 || y == 3 || y == 28 {
                rgb = [196, 194, 188];
            }
            [rgb[0], rgb[1], rgb[2], 255]
        });
        c.apply_bevel(12, 22);
    }

    // 61: SteelBlock
    paint_metal_block(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::SteelBlock),
        MetalPalette {
            dark: [64, 72, 84],
            mid: [96, 108, 122],
            hi: [134, 148, 164],
            spec: [194, 208, 222],
            rivets: true,
        },
    );

    // 62: GlassWindow
    paint_glass_pane(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::GlassWindow),
        [114, 82, 48],
        [168, 126, 78],
        [164, 218, 246, 98],
        true,
    );

    // 63: BlackGlass
    paint_glass_pane(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::BlackGlass),
        [28, 30, 38],
        [68, 74, 88],
        [34, 38, 48, 156],
        false,
    );
}

fn paint_row4_metals_and_arch(pixels: &mut [u8]) {
    // 64..=69: Metal Blocks
    paint_metal_block(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::CopperBlock),
        MetalPalette {
            dark: [136, 68, 34],
            mid: [196, 108, 56],
            hi: [232, 148, 88],
            spec: [255, 204, 152],
            rivets: false,
        },
    );
    paint_metal_block(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::BronzeBlock),
        MetalPalette {
            dark: [122, 88, 36],
            mid: [182, 138, 64],
            hi: [218, 176, 94],
            spec: [250, 224, 152],
            rivets: false,
        },
    );
    paint_metal_block(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::IronBlock),
        MetalPalette {
            dark: [92, 96, 104],
            mid: [142, 148, 158],
            hi: [184, 190, 200],
            spec: [228, 234, 242],
            rivets: true,
        },
    );
    paint_metal_block(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::GoldBlock),
        MetalPalette {
            dark: [174, 124, 20],
            mid: [234, 186, 44],
            hi: [255, 224, 88],
            spec: [255, 250, 196],
            rivets: false,
        },
    );
    paint_metal_block(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::TitaniumBlock),
        MetalPalette {
            dark: [118, 134, 152],
            mid: [176, 194, 212],
            hi: [214, 228, 242],
            spec: [246, 252, 255],
            rivets: true,
        },
    );
    paint_metal_block(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::PlatinumBlock),
        MetalPalette {
            dark: [162, 170, 184],
            mid: [216, 224, 236],
            hi: [242, 248, 254],
            spec: [255, 255, 255],
            rivets: false,
        },
    );

    // 70: WoodPlatform
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::WoodPlatform);
        c.fill_rect(0, 0, 32, 2, [196, 144, 86, 255]);
        c.fill_rect(0, 2, 32, 4, [158, 108, 60, 255]);
        c.fill_rect(0, 6, 32, 2, [104, 68, 36, 255]);
        c.draw_line(4, 7, 9, 13, 2.2, [122, 82, 44, 255]);
        c.draw_line(27, 7, 22, 13, 2.2, [122, 82, 44, 255]);
    }

    // 71: WoodDoorClosed
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::WoodDoorClosed);
        c.fill_rect(5, 0, 22, 32, [138, 92, 50, 255]);
        c.fill_rect(5, 0, 2, 32, [96, 62, 32, 255]);
        c.fill_rect(25, 0, 2, 32, [96, 62, 32, 255]);
        c.fill_rect(9, 4, 14, 10, [116, 76, 40, 255]);
        c.fill_rect(9, 18, 14, 10, [116, 76, 40, 255]);
        // Wrought-iron hinges & brass knob
        c.fill_rect(5, 6, 6, 2, [58, 62, 70, 255]);
        c.fill_rect(5, 24, 6, 2, [58, 62, 70, 255]);
        c.fill_circle(22.0, 16.0, 2.0, [232, 192, 68, 255]);
    }

    // 72: WoodDoorOpen
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::WoodDoorOpen);
        c.fill_rect(3, 0, 6, 32, [142, 96, 52, 255]);
        c.fill_rect(3, 0, 2, 32, [94, 60, 32, 255]);
        c.fill_rect(8, 0, 1, 32, [186, 134, 80, 255]);
        c.fill_rect(3, 6, 5, 2, [58, 62, 70, 255]);
        c.fill_rect(3, 24, 5, 2, [58, 62, 70, 255]);
    }

    // 73: IronDoorClosed
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::IronDoorClosed);
        c.fill_rect(5, 0, 22, 32, [126, 134, 146, 255]);
        c.fill_rect(5, 0, 2, 32, [78, 84, 94, 255]);
        c.fill_rect(25, 0, 2, 32, [78, 84, 94, 255]);
        // Upper barred grate
        c.fill_rect(9, 4, 14, 9, [48, 52, 60, 220]);
        for bx in (11..23).step_by(3) {
            c.fill_rect(bx, 4, 1, 9, [168, 176, 188, 255]);
        }
        c.fill_rect(9, 17, 14, 11, [104, 112, 124, 255]);
        c.fill_rect(20, 15, 4, 2, [202, 210, 220, 255]);
    }

    // 74: IronDoorOpen
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::IronDoorOpen);
        c.fill_rect(3, 0, 6, 32, [128, 136, 148, 255]);
        c.fill_rect(3, 0, 2, 32, [76, 82, 92, 255]);
        c.fill_rect(8, 0, 1, 32, [184, 192, 204, 255]);
        c.fill_rect(4, 7, 3, 2, [64, 70, 80, 255]);
        c.fill_rect(4, 23, 3, 2, [64, 70, 80, 255]);
    }

    // 75: TrapdoorClosed
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::TrapdoorClosed);
        c.fill_rect(0, 0, 32, 8, [148, 102, 56, 255]);
        c.fill_rect(0, 0, 32, 2, [186, 134, 80, 255]);
        c.fill_rect(0, 6, 32, 2, [96, 62, 34, 255]);
        c.fill_rect(5, 1, 3, 6, [64, 68, 76, 255]);
        c.fill_rect(24, 1, 3, 6, [64, 68, 76, 255]);
        c.fill_circle(16.0, 4.0, 2.0, [218, 184, 68, 255]);
    }

    // 76: TrapdoorOpen
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::TrapdoorOpen);
        c.fill_rect(0, 0, 7, 32, [148, 102, 56, 255]);
        c.fill_rect(0, 0, 2, 32, [96, 62, 34, 255]);
        c.fill_rect(5, 0, 2, 32, [186, 134, 80, 255]);
        c.fill_rect(1, 5, 5, 3, [64, 68, 76, 255]);
        c.fill_rect(1, 24, 5, 3, [64, 68, 76, 255]);
    }

    // 77: Stairs (4-step ascending left -> right)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::Stairs);
        for step in 0..4_i32 {
            let x = step * 8;
            let y = 24 - step * 8;
            let h = 32 - y;
            c.fill_rect(x, y, 8, h, [146, 138, 128, 255]);
            c.fill_rect(x, y, 8, 2, [196, 188, 176, 255]);
            c.fill_rect(x, y + 2, 1, h - 2, [104, 98, 92, 255]);
        }
    }

    // 78: Column (fluted classical pillar)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::Column);
        // Capital & plinth
        c.fill_rect(5, 0, 22, 4, [218, 214, 206, 255]);
        c.fill_rect(7, 4, 18, 2, [182, 178, 170, 255]);
        c.fill_rect(7, 26, 18, 2, [182, 178, 170, 255]);
        c.fill_rect(5, 28, 22, 4, [204, 200, 192, 255]);
        for y in 6..26_i32 {
            for x in 8..24_i32 {
                let flute = (x - 8) % 4 == 0;
                let col = if flute {
                    [164, 162, 158, 255]
                } else if x < 16 {
                    [236, 234, 228, 255]
                } else {
                    [210, 208, 202, 255]
                };
                c.put(x, y, col);
            }
        }
    }

    // 79: Ladder
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::Ladder);
        c.fill_rect(6, 0, 4, 32, [154, 106, 58, 255]);
        c.fill_rect(22, 0, 4, 32, [154, 106, 58, 255]);
        c.fill_rect(6, 0, 1, 32, [196, 146, 90, 255]);
        c.fill_rect(22, 0, 1, 32, [196, 146, 90, 255]);
        c.fill_rect(9, 0, 1, 32, [104, 68, 36, 255]);
        c.fill_rect(25, 0, 1, 32, [104, 68, 36, 255]);
        for &ry in &[3, 11, 19, 27] {
            c.fill_rect(9, ry, 14, 1, [202, 152, 94, 255]);
            c.fill_rect(9, ry + 1, 14, 2, [162, 114, 64, 255]);
            c.fill_rect(9, ry + 3, 14, 1, [98, 64, 34, 255]);
        }
    }
}
