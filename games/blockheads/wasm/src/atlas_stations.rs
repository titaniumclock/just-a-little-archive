use crate::atlas::{
    AtlasCell, PixelCanvas, RockPalette, fbm_2d, mix_rgb, paint_bench_base, paint_glass_pane,
    paint_masonry, paint_strata_rock, paint_wood_planks, value_noise_2d,
};

pub fn paint_station_and_backwall_cells(pixels: &mut [u8]) {
    paint_row5_lights_portals_beds_chests(pixels);
    paint_row6_specialized_benches(pixels);
    paint_row7_power_rails_elevators(pixels);
    paint_row8_backwalls_and_overlays(pixels);
}

fn paint_row5_lights_portals_beds_chests(pixels: &mut [u8]) {
    // 80: Torch
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::Torch);
        c.fill_rect(14, 13, 4, 19, [132, 86, 44, 255]);
        c.fill_rect(14, 13, 1, 19, [172, 122, 68, 255]);
        c.fill_rect(13, 12, 6, 3, [68, 72, 82, 255]);
        c.fill_ellipse(16.0, 8.5, 4.5, 5.5, [252, 132, 28, 255]);
        c.fill_ellipse(16.0, 9.5, 2.8, 3.6, [255, 224, 96, 255]);
        c.fill_circle(16.0, 10.5, 1.5, [255, 252, 224, 255]);
    }

    // 81: IceTorch
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::IceTorch);
        c.fill_rect(14, 13, 4, 19, [132, 196, 232, 240]);
        c.fill_rect(13, 12, 6, 3, [192, 232, 252, 255]);
        c.fill_ellipse(16.0, 8.5, 4.5, 5.5, [68, 184, 252, 255]);
        c.fill_ellipse(16.0, 9.5, 2.8, 3.6, [176, 238, 255, 255]);
        c.fill_circle(16.0, 10.5, 1.5, [248, 254, 255, 255]);
    }

    // 82: Lantern
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::Lantern);
        c.draw_line(16, 2, 16, 7, 2.0, [68, 72, 82, 255]);
        c.fill_rect(10, 7, 12, 3, [58, 64, 74, 255]);
        c.fill_rect(8, 10, 16, 16, [252, 212, 114, 236]);
        c.fill_circle(16.0, 18.0, 4.8, [255, 248, 198, 255]);
        c.fill_rect(8, 10, 2, 16, [58, 64, 74, 255]);
        c.fill_rect(22, 10, 2, 16, [58, 64, 74, 255]);
        c.fill_rect(15, 10, 2, 16, [76, 82, 92, 220]);
        c.fill_rect(9, 26, 14, 4, [58, 64, 74, 255]);
    }

    // 83: OilLantern
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::OilLantern);
        c.fill_rect(11, 4, 10, 3, [188, 144, 52, 255]);
        c.fill_ellipse(16.0, 14.5, 6.2, 7.2, [255, 228, 134, 242]);
        c.fill_circle(16.0, 15.0, 3.8, [255, 254, 232, 255]);
        c.draw_line(9, 10, 9, 24, 1.6, [188, 144, 52, 255]);
        c.draw_line(23, 10, 23, 24, 1.6, [188, 144, 52, 255]);
        c.fill_ellipse(16.0, 25.0, 8.2, 4.2, [212, 164, 62, 255]);
        c.fill_rect(8, 27, 16, 4, [152, 112, 38, 255]);
    }

    // 84: Portal
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::Portal);
        c.fill(|x, y| {
            let dx = x as f32 - 15.5;
            let dy = y as f32 - 17.5;
            let in_arch = y >= 14 || (dx * dx + (y as f32 - 14.0).powi(2)) <= 14.5 * 14.5;
            if !in_arch {
                return [0, 0, 0, 0];
            }
            let outer = x <= 4 || x >= 27 || y >= 29 || (y < 14 && (dx * dx + (y as f32 - 14.0).powi(2)) >= 10.5 * 10.5);
            let trim = !outer && (x == 5 || x == 26 || y == 28 || (y < 14 && (dx * dx + (y as f32 - 14.0).powi(2)) >= 9.2 * 9.2));
            if outer {
                let n = fbm_2d(x as f32, y as f32, 184);
                let rgb = mix_rgb([102, 110, 126], [158, 168, 186], n);
                [rgb[0], rgb[1], rgb[2], 255]
            } else if trim {
                [234, 194, 78, 255]
            } else {
                let r = (dx * dx + dy * dy).sqrt();
                let swirl = ((r * 0.65 - dy.atan2(dx) * 2.0).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
                let rgb = if r < 4.5 {
                    mix_rgb([192, 246, 255], [250, 254, 255], 1.0 - r / 4.5)
                } else {
                    mix_rgb([116, 68, 214], [78, 206, 252], swirl)
                };
                [rgb[0], rgb[1], rgb[2], 255]
            }
        });
    }

    // 85: TradePortal
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::TradePortal);
        c.fill(|x, y| {
            let dx = x as f32 - 15.5;
            let dy = y as f32 - 17.5;
            let in_arch = y >= 14 || (dx * dx + (y as f32 - 14.0).powi(2)) <= 14.5 * 14.5;
            if !in_arch {
                return [0, 0, 0, 0];
            }
            let outer = x <= 4 || x >= 27 || y >= 29 || (y < 14 && (dx * dx + (y as f32 - 14.0).powi(2)) >= 10.5 * 10.5);
            if outer {
                let n = fbm_2d(x as f32, y as f32, 185);
                let rgb = mix_rgb([162, 114, 34], [242, 198, 72], n);
                [rgb[0], rgb[1], rgb[2], 255]
            } else {
                let r = (dx * dx + dy * dy).sqrt();
                let swirl = ((r * 0.7 + dy.atan2(dx) * 2.0).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
                let rgb = if r < 4.2 {
                    [255, 246, 178]
                } else {
                    mix_rgb([24, 148, 102], [234, 186, 64], swirl)
                };
                [rgb[0], rgb[1], rgb[2], 255]
            }
        });
        c.fill_circle(16.0, 4.0, 3.0, [252, 218, 78, 255]);
    }

    // 86: WoodBed
    paint_bed_cell(pixels, AtlasCell::WoodBed, [142, 94, 48], [202, 56, 66], [244, 240, 232]);
    // 87: SoftBed
    paint_bed_cell(pixels, AtlasCell::SoftBed, [122, 78, 42], [68, 144, 212], [250, 250, 252]);
    // 88: GoldenBed
    paint_bed_cell(pixels, AtlasCell::GoldenBed, [226, 178, 42], [134, 52, 168], [255, 244, 198]);

    // 89: WoodChest
    paint_chest_cell(pixels, AtlasCell::WoodChest, [146, 98, 52], [64, 68, 76], [234, 194, 68]);
    // 90: GoldChest
    paint_chest_cell(pixels, AtlasCell::GoldChest, [228, 182, 46], [166, 116, 22], [234, 44, 66]);
    // 91: TreasureChest
    {
        paint_chest_cell(pixels, AtlasCell::TreasureChest, [122, 82, 44], [84, 88, 96], [255, 224, 72]);
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::TreasureChest);
        c.fill_rect(7, 15, 18, 3, [255, 214, 62, 255]);
    }
    // 92: PortalChest
    {
        paint_chest_cell(pixels, AtlasCell::PortalChest, [48, 42, 74], [218, 178, 62], [92, 236, 255]);
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::PortalChest);
        c.fill_circle(16.0, 18.0, 3.5, [118, 242, 255, 255]);
        c.put(15, 17, [255, 255, 255, 255]);
    }

    // 93: Campfire
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::Campfire);
        c.draw_line(5, 28, 26, 22, 3.6, [118, 72, 36, 255]);
        c.draw_line(6, 22, 27, 28, 3.6, [96, 58, 28, 255]);
        for &sx in &[5, 11, 17, 23, 27] {
            c.fill_circle(sx as f32, 29.0, 2.8, [126, 130, 138, 255]);
        }
        c.fill_ellipse(16.0, 17.5, 7.5, 8.5, [242, 102, 24, 255]);
        c.fill_ellipse(16.0, 19.0, 4.8, 6.2, [255, 186, 48, 255]);
        c.fill_ellipse(16.0, 21.0, 2.6, 3.6, [255, 248, 184, 255]);
    }

    // 94: Workbench
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::Workbench);
        paint_bench_base(&mut c, [178, 126, 72], [134, 88, 46], [96, 102, 112]);
        // Vise, mallet & saw
        c.fill_rect(2, 18, 4, 5, [92, 98, 108, 255]);
        c.fill_rect(6, 10, 7, 5, [156, 106, 56, 255]);
        c.draw_line(10, 15, 15, 11, 2.0, [116, 78, 42, 255]);
        c.draw_line(19, 14, 27, 8, 2.6, [196, 204, 214, 255]);
        c.fill_rect(25, 7, 4, 4, [154, 96, 46, 255]);
    }

    // 95: CraftBench
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::CraftBench);
        paint_bench_base(&mut c, [164, 118, 74], [122, 82, 46], [108, 76, 44]);
        // Unrolled parchment & clay vessel
        c.fill_rect(6, 10, 12, 5, [242, 232, 198, 255]);
        c.fill_rect(8, 11, 8, 1, [142, 124, 94, 255]);
        c.fill_ellipse(23.0, 12.0, 3.5, 4.0, [178, 108, 74, 255]);
        c.fill_rect(21, 7, 4, 2, [198, 128, 92, 255]);
    }
}

fn paint_row6_specialized_benches(pixels: &mut [u8]) {
    // 96: WoodworkBench
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::WoodworkBench);
        paint_bench_base(&mut c, [186, 134, 76], [138, 92, 48], [116, 78, 42]);
        c.fill_rect(5, 10, 11, 3, [206, 156, 94, 255]);
        c.fill_rect(6, 13, 11, 2, [154, 106, 56, 255]);
        c.fill_rect(20, 10, 7, 5, [196, 204, 214, 255]);
        c.fill_rect(22, 8, 3, 2, [148, 86, 44, 255]);
    }

    // 97: Kiln (domed terracotta beehive oven)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::Kiln);
        c.fill_ellipse(16.0, 21.0, 13.0, 12.0, [176, 94, 62, 255]);
        c.fill_rect(3, 22, 26, 10, [158, 80, 52, 255]);
        c.fill_rect(13, 5, 6, 6, [144, 72, 46, 255]);
        c.fill_ellipse(16.0, 25.0, 5.5, 6.0, [248, 118, 28, 255]);
        c.fill_ellipse(16.0, 26.5, 3.2, 3.8, [255, 226, 96, 255]);
    }

    // 98: Furnace (mortared stone smelter)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::Furnace);
        c.fill_rect(3, 6, 26, 26, [124, 130, 140, 255]);
        c.fill_rect(10, 2, 12, 6, [104, 110, 120, 255]);
        for y in (10..30).step_by(6) {
            c.fill_rect(3, y, 26, 1, [76, 82, 90, 255]);
        }
        c.fill_rect(9, 17, 14, 11, [54, 56, 62, 255]);
        c.fill_rect(11, 19, 10, 8, [246, 116, 28, 255]);
        c.fill_rect(13, 21, 6, 5, [255, 232, 104, 255]);
    }

    // 99: ToolBench
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::ToolBench);
        paint_bench_base(&mut c, [156, 110, 62], [116, 78, 42], [92, 98, 108]);
        c.fill_circle(9.0, 11.0, 4.2, [158, 164, 174, 255]);
        c.fill_circle(9.0, 11.0, 1.5, [76, 80, 88, 255]);
        c.draw_line(18, 14, 26, 6, 2.2, [132, 88, 46, 255]);
        c.draw_line(22, 5, 28, 11, 2.6, [196, 206, 218, 255]);
    }

    // 100: TailorsBench
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::TailorsBench);
        paint_bench_base(&mut c, [172, 124, 76], [128, 86, 48], [164, 118, 72]);
        // Draped cloth bolts & spools
        c.fill_rect(5, 9, 8, 9, [66, 128, 202, 255]);
        c.fill_rect(13, 10, 7, 7, [208, 72, 78, 255]);
        c.fill_rect(22, 9, 4, 6, [242, 224, 148, 255]);
        c.fill_rect(22, 11, 4, 2, [212, 178, 72, 255]);
    }

    // 101: ArmorBench
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::ArmorBench);
        paint_bench_base(&mut c, [142, 102, 66], [96, 68, 42], [86, 92, 104]);
        // Miniature steel helm & cuirass display
        c.fill_ellipse(16.0, 7.5, 4.0, 4.0, [168, 176, 190, 255]);
        c.fill_rect(13, 7, 6, 2, [58, 64, 74, 255]);
        c.fill_rect(11, 11, 10, 5, [144, 152, 168, 255]);
        c.fill_rect(23, 11, 5, 4, [118, 126, 138, 255]);
    }

    // 102: MetalworkBench
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::MetalworkBench);
        paint_bench_base(&mut c, [98, 106, 118], [68, 74, 86], [56, 62, 72]);
        // Heavy anvil + hot orange ingot
        c.fill_rect(6, 9, 14, 4, [82, 88, 98, 255]);
        c.fill_rect(9, 13, 8, 3, [64, 68, 76, 255]);
        c.fill_rect(21, 11, 7, 4, [252, 128, 32, 255]);
        c.fill_rect(22, 12, 5, 2, [255, 224, 108, 255]);
    }

    // 103: BuildersBench
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::BuildersBench);
        paint_bench_base(&mut c, [166, 122, 74], [122, 84, 46], [98, 104, 112]);
        // Brick stack & blueprint
        c.fill_rect(5, 11, 8, 4, [178, 76, 56, 255]);
        c.fill_rect(6, 8, 7, 3, [156, 64, 46, 255]);
        c.fill_rect(16, 10, 11, 5, [54, 118, 198, 255]);
        c.fill_rect(18, 12, 7, 1, [224, 240, 255, 255]);
    }

    // 104: Press
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::Press);
        c.fill_rect(5, 24, 22, 8, [126, 86, 48, 255]);
        c.fill_rect(6, 8, 4, 18, [88, 94, 106, 255]);
        c.fill_rect(22, 8, 4, 18, [88, 94, 106, 255]);
        c.fill_rect(5, 7, 22, 4, [112, 118, 132, 255]);
        c.fill_rect(14, 3, 4, 16, [164, 172, 184, 255]);
        c.fill_rect(8, 3, 16, 2, [196, 204, 216, 255]);
        c.fill_rect(10, 17, 12, 4, [72, 76, 86, 255]);
    }

    // 105: CompostBin
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::CompostBin);
        c.fill_rect(4, 11, 24, 21, [128, 86, 46, 255]);
        for y in (14..31).step_by(5) {
            c.fill_rect(4, y, 24, 1, [82, 54, 28, 255]);
        }
        c.fill_ellipse(16.0, 11.0, 11.0, 4.0, [68, 46, 28, 255]);
        c.fill_circle(12.0, 9.0, 2.2, [74, 158, 52, 255]);
        c.fill_circle(19.0, 9.5, 2.0, [212, 54, 52, 255]);
    }

    // 106: OilRefinery
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::OilRefinery);
        c.fill_rect(4, 22, 24, 10, [74, 82, 94, 255]);
        c.fill_rect(6, 6, 8, 18, [106, 116, 130, 255]);
        c.fill_rect(18, 10, 8, 14, [42, 44, 54, 255]);
        for y in (9..21).step_by(4) {
            c.fill_rect(14, y, 4, 2, [216, 126, 64, 255]);
        }
        c.fill_circle(22.0, 15.0, 2.5, [238, 244, 248, 255]);
    }

    // 107: TrainYard
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::TrainYard);
        paint_bench_base(&mut c, [126, 116, 104], [84, 78, 72], [68, 74, 86]);
        c.fill_circle(11.0, 10.0, 5.2, [76, 82, 92, 255]);
        c.fill_circle(11.0, 10.0, 3.0, [164, 172, 184, 255]);
        c.fill_circle(11.0, 10.0, 1.4, [62, 66, 74, 255]);
        c.fill_rect(18, 11, 10, 4, [152, 162, 176, 255]);
    }

    // 108: ElectricMetalworkBench
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::ElectricMetalworkBench);
        paint_bench_base(&mut c, [132, 146, 162], [78, 88, 102], [214, 126, 62]);
        c.fill_rect(6, 8, 5, 7, [218, 124, 58, 255]);
        c.fill_rect(13, 8, 5, 7, [218, 124, 58, 255]);
        c.fill_rect(21, 9, 6, 6, [44, 54, 68, 255]);
        c.fill_rect(23, 11, 2, 2, [72, 232, 255, 255]);
    }

    // 109: ElectricKiln
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::ElectricKiln);
        c.fill_rect(4, 6, 24, 26, [138, 146, 158, 255]);
        c.fill_rect(7, 10, 18, 14, [52, 56, 64, 255]);
        for y in (12..23).step_by(4) {
            c.fill_rect(9, y, 14, 2, [252, 116, 44, 255]);
        }
        c.fill_circle(24.0, 8.0, 1.8, [72, 232, 255, 255]);
    }

    // 110: ElectricFurnace
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::ElectricFurnace);
        c.fill_rect(3, 5, 26, 27, [84, 94, 108, 255]);
        c.fill_rect(7, 10, 18, 12, [42, 48, 58, 255]);
        c.fill_rect(9, 12, 14, 8, [255, 168, 52, 255]);
        c.fill_rect(12, 14, 8, 4, [255, 244, 176, 255]);
        c.fill_rect(5, 25, 22, 3, [218, 124, 58, 255]);
    }

    // 111: ElectricStove
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::ElectricStove);
        c.fill_rect(4, 10, 24, 22, [232, 236, 242, 255]);
        c.fill_rect(4, 10, 24, 4, [174, 184, 196, 255]);
        c.fill_circle(11.0, 10.0, 3.2, [242, 74, 54, 255]);
        c.fill_circle(21.0, 10.0, 3.2, [242, 74, 54, 255]);
        c.fill_rect(7, 17, 18, 11, [48, 54, 64, 255]);
        c.fill_rect(9, 19, 14, 7, [88, 102, 118, 255]);
    }
}

fn paint_row7_power_rails_elevators(pixels: &mut [u8]) {
    // 112: ElectricSluice
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::ElectricSluice);
        c.fill_rect(3, 8, 8, 10, [132, 142, 156, 255]);
        c.draw_line(7, 17, 28, 26, 5.5, [118, 128, 142, 255]);
        c.draw_line(9, 16, 27, 24, 2.6, [84, 196, 246, 255]);
        c.fill_rect(6, 22, 4, 10, [74, 82, 94, 255]);
        c.fill_rect(22, 25, 4, 7, [74, 82, 94, 255]);
    }

    // 113: SolarPanel (idle) & 114: SolarPanelActive
    paint_solar_panel(pixels, AtlasCell::SolarPanel, false);
    paint_solar_panel(pixels, AtlasCell::SolarPanelActive, true);

    // 115: SteamGenerator (idle) & 116: SteamGeneratorRunning
    paint_steam_generator(pixels, AtlasCell::SteamGenerator, false);
    paint_steam_generator(pixels, AtlasCell::SteamGeneratorRunning, true);

    // 117: Flywheel (idle) & 118: FlywheelCharged
    paint_flywheel(pixels, AtlasCell::Flywheel, false);
    paint_flywheel(pixels, AtlasCell::FlywheelCharged, true);

    // 119: CopperWire & 120: CopperWirePowered
    paint_copper_wire(pixels, AtlasCell::CopperWire, false);
    paint_copper_wire(pixels, AtlasCell::CopperWirePowered, true);

    // 121: Rail (flat)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::Rail);
        for &tx in &[3, 11, 19, 27] {
            c.fill_rect(tx, 26, 4, 6, [118, 78, 42, 255]);
        }
        c.fill_rect(0, 24, 32, 2, [202, 212, 224, 255]);
        c.fill_rect(0, 26, 32, 2, [116, 124, 136, 255]);
    }

    // 122: RailRampEast (ascending bottom-left -> top-right)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::RailRampEast);
        for i in 0..4_i32 {
            let x = 4 + i * 7;
            let y = 27 - i * 7;
            c.fill_rect(x, y, 4, 4, [118, 78, 42, 255]);
        }
        c.draw_line(0, 29, 31, 0, 2.8, [126, 134, 146, 255]);
        c.draw_line(0, 27, 30, 0, 1.5, [212, 222, 234, 255]);
    }

    // 123: RailRampWest (ascending bottom-right -> top-left)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::RailRampWest);
        for i in 0..4_i32 {
            let x = 24 - i * 7;
            let y = 27 - i * 7;
            c.fill_rect(x, y, 4, 4, [118, 78, 42, 255]);
        }
        c.draw_line(31, 29, 0, 0, 2.8, [126, 134, 146, 255]);
        c.draw_line(31, 27, 1, 0, 1.5, [212, 222, 234, 255]);
    }

    // 124: TrainStation
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::TrainStation);
        c.fill_rect(2, 4, 28, 5, [158, 58, 52, 255]);
        c.fill_rect(5, 9, 3, 17, [118, 82, 48, 255]);
        c.fill_rect(24, 9, 3, 17, [118, 82, 48, 255]);
        c.fill_circle(16.0, 12.0, 4.2, [246, 242, 228, 255]);
        c.draw_line(16, 12, 16, 9, 1.2, [42, 46, 54, 255]);
        c.draw_line(16, 12, 18, 12, 1.2, [42, 46, 54, 255]);
        c.fill_rect(0, 25, 32, 3, [238, 198, 54, 255]);
        c.fill_rect(0, 28, 32, 4, [126, 132, 142, 255]);
    }

    // 125: ElevatorShaft & 126: ElevatorShaftPowered
    paint_elevator_shaft(pixels, AtlasCell::ElevatorShaft, false);
    paint_elevator_shaft(pixels, AtlasCell::ElevatorShaftPowered, true);

    // 127: ElevatorMotor (unpowered)
    paint_elevator_motor(pixels, AtlasCell::ElevatorMotor, false);
}

fn paint_row8_backwalls_and_overlays(pixels: &mut [u8]) {
    // 128: ElevatorMotorPowered
    paint_elevator_motor(pixels, AtlasCell::ElevatorMotorPowered, true);

    // 129..=133: Cave Backwalls (recessed pre-darkened natural strata)
    paint_strata_rock(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::BwCaveDirt),
        RockPalette {
            base: [86, 58, 36],
            band: [72, 48, 30],
            dark: [50, 34, 20],
            hi: [108, 74, 48],
        },
        229,
    );
    paint_strata_rock(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::BwCaveStone),
        RockPalette {
            base: [88, 94, 104],
            band: [74, 80, 90],
            dark: [52, 56, 66],
            hi: [112, 118, 128],
        },
        230,
    );
    paint_strata_rock(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::BwCaveSand),
        RockPalette {
            base: [164, 138, 92],
            band: [144, 118, 76],
            dark: [112, 90, 56],
            hi: [188, 162, 112],
        },
        231,
    );
    paint_strata_rock(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::BwCaveLimestone),
        RockPalette {
            base: [148, 142, 126],
            band: [130, 124, 108],
            dark: [98, 94, 82],
            hi: [172, 166, 150],
        },
        232,
    );
    paint_strata_rock(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::BwCaveMarble),
        RockPalette {
            base: [188, 188, 192],
            band: [168, 170, 178],
            dark: [134, 138, 148],
            hi: [216, 216, 220],
        },
        233,
    );

    // 134..=139: Constructed Backwalls
    paint_wood_planks(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::BwWoodWall),
        [78, 52, 28],
        [124, 86, 48],
        [152, 110, 64],
        true,
        234,
    );
    paint_masonry(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::BwStoneWall),
        [108, 114, 124],
        [124, 130, 140],
        [64, 68, 76],
        4,
        235,
    );
    paint_masonry(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::BwBrickWall),
        [142, 62, 48],
        [122, 52, 40],
        [168, 162, 150],
        4,
        236,
    );
    paint_masonry(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::BwMarbleWall),
        [206, 206, 210],
        [220, 220, 224],
        [154, 156, 164],
        2,
        237,
    );
    paint_glass_pane(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::BwGlassWall),
        [124, 148, 170],
        [182, 212, 236],
        [152, 212, 246, 108],
        false,
    );
    paint_masonry(
        &mut PixelCanvas::for_cell(pixels, AtlasCell::BwSteelWall),
        [82, 92, 106],
        [96, 106, 122],
        [48, 54, 64],
        2,
        239,
    );

    // 140: ElectricActiveBadge (top-right cyan-gold lightning pip)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::ElectricActiveBadge);
        c.fill_circle(25.0, 7.0, 5.5, [28, 56, 86, 220]);
        c.draw_line(26, 3, 23, 7, 1.8, [96, 242, 255, 255]);
        c.draw_line(23, 7, 27, 7, 1.8, [255, 234, 96, 255]);
        c.draw_line(27, 7, 24, 11, 1.8, [96, 242, 255, 255]);
    }

    // 141: ElectricUnpoweredBadge (top-right amber-coral unpowered pip)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::ElectricUnpoweredBadge);
        c.fill_circle(25.0, 7.0, 5.5, [76, 32, 32, 216]);
        c.draw_line(22, 4, 28, 10, 1.8, [246, 134, 92, 255]);
        c.draw_line(28, 4, 22, 10, 1.8, [246, 134, 92, 255]);
    }

    // 142: WaterWaveCrest
    PixelCanvas::for_cell(pixels, AtlasCell::WaterWaveCrest).fill(|x, y| {
        let wave_y = 4.0 + (x as f32 * 0.42).sin() * 2.2;
        let dist = (y as f32 - wave_y).abs();
        if dist < 2.2 {
            let a = ((1.0 - dist / 2.2) * 215.0).round() as u8;
            [232, 250, 255, a]
        } else {
            [0, 0, 0, 0]
        }
    });

    // 143: PortalLevelAura (faceted crystalline crown sigil)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::PortalLevelAura);
        c.fill(|x, y| {
            let dx = (x as f32 - 15.5).abs();
            let dy = (y as f32 - 7.5).abs();
            let d = dx * 0.9 + dy * 1.4;
            if d < 5.5 {
                let core = (1.0 - d / 5.5).clamp(0.0, 1.0);
                let v = (180.0 + core * 75.0) as u8;
                [v, v, 255, (core * 255.0).round() as u8]
            } else {
                [0, 0, 0, 0]
            }
        });
    }
}

fn paint_bed_cell(
    pixels: &mut [u8],
    cell: AtlasCell,
    frame: [u8; 3],
    blanket: [u8; 3],
    pillow: [u8; 3],
) {
    let mut c = PixelCanvas::for_cell(pixels, cell);
    let dark_frame = [frame[0].saturating_sub(38), frame[1].saturating_sub(30), frame[2].saturating_sub(24), 255];
    let quilt_hi = [blanket[0].saturating_add(34), blanket[1].saturating_add(34), blanket[2].saturating_add(34), 255];
    // Headboard & footboard
    c.fill_rect(2, 10, 3, 22, [frame[0], frame[1], frame[2], 255]);
    c.fill_rect(27, 16, 3, 16, [frame[0], frame[1], frame[2], 255]);
    c.fill_rect(2, 23, 28, 4, dark_frame);
    // Pillow & blanket
    c.fill_rect(5, 16, 7, 7, [pillow[0], pillow[1], pillow[2], 255]);
    c.fill_rect(12, 16, 15, 7, [blanket[0], blanket[1], blanket[2], 255]);
    c.fill_rect(12, 16, 15, 2, quilt_hi);
}

fn paint_chest_cell(
    pixels: &mut [u8],
    cell: AtlasCell,
    body: [u8; 3],
    strap: [u8; 3],
    clasp: [u8; 3],
) {
    let mut c = PixelCanvas::for_cell(pixels, cell);
    c.fill_rect(4, 10, 24, 20, [body[0], body[1], body[2], 255]);
    c.fill_rect(5, 8, 22, 4, [body[0].saturating_add(24), body[1].saturating_add(20), body[2].saturating_add(16), 255]);
    c.fill_rect(4, 16, 24, 2, [strap[0], strap[1], strap[2], 255]);
    c.fill_rect(7, 8, 3, 22, [strap[0], strap[1], strap[2], 255]);
    c.fill_rect(22, 8, 3, 22, [strap[0], strap[1], strap[2], 255]);
    c.fill_rect(14, 15, 4, 5, [clasp[0], clasp[1], clasp[2], 255]);
}

fn paint_solar_panel(pixels: &mut [u8], cell: AtlasCell, active: bool) {
    let mut c = PixelCanvas::for_cell(pixels, cell);
    c.fill_rect(14, 20, 4, 12, [96, 104, 116, 255]);
    c.fill_rect(8, 29, 16, 3, [76, 82, 92, 255]);
    let panel_base = if active { [38, 92, 198] } else { [28, 44, 86] };
    let grid_col = if active { [172, 226, 255, 255] } else { [108, 126, 156, 255] };
    for y in 6..21_i32 {
        let shift = (20 - y) / 3;
        let x0 = 3 + shift;
        let x1 = 25 + shift;
        for x in x0..x1 {
            let n = value_noise_2d(x as f32, y as f32, 8, 213);
            let rgb = mix_rgb(panel_base, [92, 156, 246], if active { n * 0.55 } else { n * 0.15 });
            c.put(x, y, [rgb[0], rgb[1], rgb[2], 255]);
        }
        if y % 4 == 0 {
            c.fill_rect(x0, y, x1 - x0, 1, grid_col);
        }
    }
    if active {
        c.fill_circle(25.0, 9.0, 2.2, [104, 248, 255, 255]);
    }
}

fn paint_steam_generator(pixels: &mut [u8], cell: AtlasCell, running: bool) {
    let mut c = PixelCanvas::for_cell(pixels, cell);
    // Boiler drum + smokestack
    c.fill_rect(20, 3, 5, 12, [164, 134, 64, 255]);
    c.fill_ellipse(15.0, 18.0, 11.5, 8.0, [86, 94, 106, 255]);
    c.fill_rect(5, 24, 22, 8, [64, 70, 80, 255]);
    c.fill_circle(9.0, 18.0, 4.2, [196, 156, 68, 255]);
    c.fill_circle(9.0, 18.0, 2.2, [64, 70, 80, 255]);
    let fire = if running { [255, 148, 36, 255] } else { [36, 38, 44, 255] };
    c.fill_rect(14, 24, 8, 6, fire);
    if running {
        c.fill_rect(16, 26, 4, 3, [255, 242, 142, 255]);
        c.fill_circle(22.5, 3.0, 3.0, [240, 246, 252, 210]);
    }
}

fn paint_flywheel(pixels: &mut [u8], cell: AtlasCell, charged: bool) {
    let mut c = PixelCanvas::for_cell(pixels, cell);
    c.draw_line(6, 31, 16, 15, 3.0, [86, 94, 108, 255]);
    c.draw_line(26, 31, 16, 15, 3.0, [86, 94, 108, 255]);
    let rim = if charged { [102, 232, 255, 255] } else { [176, 134, 62, 255] };
    c.fill_circle(16.0, 15.0, 10.5, rim);
    c.clear_ellipse(16.0, 15.0, 7.6, 7.6);
    c.draw_line(8, 15, 24, 15, 2.0, [148, 156, 168, 255]);
    c.draw_line(16, 7, 16, 23, 2.0, [148, 156, 168, 255]);
    c.fill_circle(16.0, 15.0, 3.2, if charged { [255, 232, 104, 255] } else { [126, 134, 146, 255] });
}

fn paint_copper_wire(pixels: &mut [u8], cell: AtlasCell, powered: bool) {
    let mut c = PixelCanvas::for_cell(pixels, cell);
    let main = if powered { [248, 166, 74, 255] } else { [178, 98, 52, 255] };
    let hi = if powered { [126, 246, 255, 255] } else { [218, 144, 88, 255] };
    c.fill_rect(0, 14, 32, 4, main);
    c.fill_rect(14, 0, 4, 32, main);
    c.fill_circle(16.0, 16.0, 4.2, hi);
    c.fill_circle(16.0, 16.0, 2.0, main);
}

fn paint_elevator_shaft(pixels: &mut [u8], cell: AtlasCell, powered: bool) {
    let mut c = PixelCanvas::for_cell(pixels, cell);
    c.fill_rect(5, 0, 4, 32, [96, 104, 116, 255]);
    c.fill_rect(23, 0, 4, 32, [96, 104, 116, 255]);
    c.fill_rect(15, 0, 2, 32, [146, 156, 168, 255]);
    let strip = if powered { [88, 242, 212, 255] } else { [54, 62, 72, 255] };
    c.fill_rect(9, 0, 2, 32, strip);
    c.fill_rect(21, 0, 2, 32, strip);
}

fn paint_elevator_motor(pixels: &mut [u8], cell: AtlasCell, powered: bool) {
    let mut c = PixelCanvas::for_cell(pixels, cell);
    c.fill_rect(4, 5, 24, 22, [92, 102, 116, 255]);
    c.fill_rect(6, 7, 20, 18, [64, 72, 84, 255]);
    c.fill_circle(13.0, 16.0, 5.2, [164, 174, 188, 255]);
    c.fill_circle(13.0, 16.0, 2.2, [48, 54, 64, 255]);
    let coil = if powered { [252, 168, 72, 255] } else { [176, 98, 52, 255] };
    c.fill_rect(20, 10, 4, 12, coil);
    let led = if powered { [84, 248, 198, 255] } else { [112, 56, 52, 255] };
    c.fill_circle(23.0, 8.0, 2.0, led);
}
