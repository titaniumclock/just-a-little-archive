use crate::atlas::{AtlasCell, PixelCanvas, fbm_2d, mix_rgb};

pub fn paint_sprite_cells(pixels: &mut [u8]) {
    paint_row9_vehicles_and_blockhead(pixels);
    paint_row10_overlays_and_tools(pixels);
    paint_row11_weapons_creatures_celestials(pixels);
    paint_row12_clouds_cracks_markers_particles(pixels);
}

fn paint_row9_vehicles_and_blockhead(pixels: &mut [u8]) {
    // 144: VehicleWoodenBoat
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::VehicleWoodenBoat);
        for y in 16..29_i32 {
            let inset = ((y - 16) * 6 / 13).max(0);
            let x0 = 2 + inset;
            let x1 = 30 - inset;
            let col = if y == 16 || y == 17 {
                [198, 148, 92, 255]
            } else if y % 4 == 0 {
                [108, 68, 36, 255]
            } else {
                [152, 102, 54, 255]
            };
            c.fill_rect(x0, y, x1 - x0, 1, col);
        }
        c.fill_rect(12, 15, 8, 2, [176, 126, 72, 255]);
        c.outline([42, 28, 18, 220]);
    }

    // 145: VehicleHandcar
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::VehicleHandcar);
        c.fill_rect(3, 19, 26, 4, [158, 108, 58, 255]);
        c.fill_rect(3, 22, 26, 2, [96, 64, 34, 255]);
        c.fill_rect(14, 11, 4, 8, [96, 104, 116, 255]);
        c.draw_line(8, 12, 24, 9, 2.6, [188, 196, 208, 255]);
        c.fill_circle(9.0, 26.5, 4.2, [74, 80, 90, 255]);
        c.fill_circle(23.0, 26.5, 4.2, [74, 80, 90, 255]);
        c.fill_circle(9.0, 26.5, 1.8, [168, 176, 188, 255]);
        c.fill_circle(23.0, 26.5, 1.8, [168, 176, 188, 255]);
        c.outline([28, 30, 36, 210]);
    }

    // 146: VehicleSteamLocomotive
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::VehicleSteamLocomotive);
        // Cab & boiler
        c.fill_rect(3, 6, 10, 17, [48, 54, 66, 255]);
        c.fill_rect(5, 9, 6, 6, [242, 214, 134, 255]);
        c.fill_rect(2, 5, 12, 2, [196, 56, 48, 255]);
        c.fill_rect(13, 11, 15, 12, [42, 46, 56, 255]);
        c.fill_rect(16, 11, 2, 12, [224, 182, 62, 255]);
        c.fill_rect(22, 11, 2, 12, [224, 182, 62, 255]);
        // Flared smokestack & cowcatcher
        c.fill_rect(22, 4, 4, 7, [58, 64, 76, 255]);
        c.fill_rect(21, 3, 6, 2, [224, 182, 62, 255]);
        c.draw_line(27, 22, 31, 27, 2.4, [156, 164, 176, 255]);
        // Red flanged drive wheels
        for &(wx, r) in &[(8.0, 4.4), (17.5, 4.0), (25.0, 3.6)] {
            c.fill_circle(wx, 26.0, r, [198, 52, 48, 255]);
            c.fill_circle(wx, 26.0, 1.6, [238, 206, 84, 255]);
        }
        c.outline([20, 22, 28, 210]);
    }

    // 147: VehiclePassengerCar
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::VehiclePassengerCar);
        c.fill_rect(2, 7, 28, 3, [238, 228, 198, 255]);
        c.fill_rect(2, 10, 28, 13, [176, 48, 52, 255]);
        c.fill_rect(2, 19, 28, 2, [234, 196, 78, 255]);
        for &wx in &[5, 13, 21] {
            c.fill_rect(wx, 12, 6, 5, [252, 232, 148, 255]);
        }
        c.fill_circle(8.5, 26.5, 3.8, [68, 74, 84, 255]);
        c.fill_circle(23.5, 26.5, 3.8, [68, 74, 84, 255]);
        c.outline([24, 24, 30, 210]);
    }

    // 148: VehicleFreightCar
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::VehicleFreightCar);
        c.fill_rect(3, 10, 26, 13, [126, 86, 48, 255]);
        c.fill_rect(3, 10, 26, 2, [74, 80, 92, 255]);
        c.fill_rect(3, 21, 26, 2, [74, 80, 92, 255]);
        c.draw_line(5, 12, 15, 21, 2.0, [86, 94, 106, 255]);
        c.draw_line(17, 12, 27, 21, 2.0, [86, 94, 106, 255]);
        c.fill_circle(8.5, 26.5, 3.8, [68, 74, 84, 255]);
        c.fill_circle(23.5, 26.5, 3.8, [68, 74, 84, 255]);
        c.outline([24, 24, 30, 210]);
    }

    // 149: JetpackWings
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::JetpackWings);
        // Swept carbon-fiber wings
        c.draw_line(12, 12, 2, 18, 4.5, [48, 54, 64, 255]);
        c.draw_line(20, 12, 30, 18, 4.5, [48, 54, 64, 255]);
        c.draw_line(12, 11, 3, 16, 1.5, [132, 146, 164, 255]);
        c.draw_line(20, 11, 29, 16, 1.5, [132, 146, 164, 255]);
        // Twin titanium thruster canisters
        c.fill_rect(9, 7, 6, 17, [196, 212, 228, 255]);
        c.fill_rect(17, 7, 6, 17, [196, 212, 228, 255]);
        c.fill_rect(11, 24, 3, 4, [82, 90, 102, 255]);
        c.fill_rect(18, 24, 3, 4, [82, 90, 102, 255]);
        c.fill_rect(15, 11, 2, 10, [224, 146, 56, 255]);
        c.outline([24, 28, 36, 210]);
    }

    // 150: JetpackFlame
    PixelCanvas::for_cell(pixels, AtlasCell::JetpackFlame).fill(|x, y| {
        let nx = (x as f32 - 15.5) / 8.5;
        let ny = y as f32 / 31.0;
        let width = (1.0 - ny * 0.85).max(0.1);
        let d = (nx / width).abs();
        if d > 1.0 {
            return [0, 0, 0, 0];
        }
        let falloff = ((1.0 - d) * (1.0 - ny * 0.72)).clamp(0.0, 1.0);
        let rgb = if ny < 0.32 && d < 0.55 {
            [184, 242, 255]
        } else if ny < 0.62 {
            mix_rgb([255, 232, 118], [255, 152, 36], ny)
        } else {
            [242, 86, 24]
        };
        [rgb[0], rgb[1], rgb[2], (falloff * 245.0).round() as u8]
    });

    // 151: BhHeadSkin (greyscale tintable rounded head)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::BhHeadSkin);
        c.fill(|x, y| {
            let nx = (x as f32 - 15.5) / 12.5;
            let ny = (y as f32 - 15.5) / 12.5;
            let super_r = (nx.abs().powf(3.2) + ny.abs().powf(3.2)).powf(1.0 / 3.2);
            if super_r > 1.0 {
                return [0, 0, 0, 0];
            }
            let shade = (252.0 - super_r * 34.0 - (ny * 12.0).max(0.0)).clamp(204.0, 255.0) as u8;
            [shade, shade, shade, 255]
        });
        c.outline([48, 42, 38, 190]);
    }

    // 152: BhFaceAwake
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::BhFaceAwake);
        c.fill_circle(12.0, 15.0, 2.3, [34, 34, 42, 255]);
        c.fill_circle(21.0, 15.0, 2.3, [34, 34, 42, 255]);
        c.put(11, 14, [255, 255, 255, 255]);
        c.put(20, 14, [255, 255, 255, 255]);
        c.draw_line(9, 11, 14, 11, 1.3, [64, 52, 46, 220]);
        c.draw_line(19, 11, 24, 11, 1.3, [64, 52, 46, 220]);
        c.draw_line(13, 21, 16, 22, 1.4, [96, 56, 48, 220]);
        c.draw_line(16, 22, 20, 21, 1.4, [96, 56, 48, 220]);
    }

    // 153: BhFaceSleeping
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::BhFaceSleeping);
        c.draw_line(9, 16, 14, 17, 1.6, [44, 44, 52, 255]);
        c.draw_line(19, 17, 24, 16, 1.6, [44, 44, 52, 255]);
        c.draw_line(14, 22, 19, 22, 1.3, [96, 58, 52, 210]);
    }

    // 154: BhFaceDying
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::BhFaceDying);
        c.draw_line(10, 13, 14, 17, 1.5, [48, 34, 38, 255]);
        c.draw_line(14, 13, 10, 17, 1.5, [48, 34, 38, 255]);
        c.draw_line(19, 13, 23, 17, 1.5, [48, 34, 38, 255]);
        c.draw_line(23, 13, 19, 17, 1.5, [48, 34, 38, 255]);
        c.fill_circle(16.5, 22.0, 2.0, [96, 44, 48, 230]);
    }

    // 155: BhHairCap (tintable greyscale hair)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::BhHairCap);
        c.fill(|x, y| {
            let in_top = (3..=28).contains(&x) && (2..=9).contains(&y);
            let fringe = (5..=26).contains(&x) && (2..=9 + ((x * 5) % 3)).contains(&y);
            let side = (3..=20).contains(&y) && ((3..=6).contains(&x) || (25..=28).contains(&x));
            if !in_top && !fringe && !side {
                return [0, 0, 0, 0];
            }
            let n = fbm_2d(x as f32, y as f32, 255);
            let v = (196.0 + n * 58.0).clamp(185.0, 255.0) as u8;
            [v, v, v, 255]
        });
        c.outline([36, 32, 30, 180]);
    }

    // 156: BhTorso (tintable greyscale tunic)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::BhTorso);
        c.fill(|x, y| {
            if !(6..=25).contains(&x) || !(3..=29).contains(&y) {
                return [0, 0, 0, 0];
            }
            let cyl = 1.0 - ((x as f32 - 15.5).abs() / 11.0).powi(2);
            let mut v = (196.0 + cyl * 56.0) as u8;
            if (22..=24).contains(&y) {
                v = 132;
            }
            [v, v, v, 255]
        });
        c.outline([34, 34, 40, 190]);
    }

    // 157: BhArm (tintable greyscale articulated arm)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::BhArm);
        c.fill_ellipse(16.0, 16.0, 5.5, 12.5, [238, 238, 240, 255]);
        c.fill_rect(12, 6, 8, 12, [218, 218, 222, 255]);
        c.outline([34, 34, 40, 190]);
    }

    // 158: BhLeg (tintable greyscale leg + shoe)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::BhLeg);
        c.fill_rect(10, 3, 12, 20, [232, 232, 236, 255]);
        c.fill_rect(9, 23, 14, 7, [176, 176, 182, 255]);
        c.outline([30, 30, 36, 190]);
    }

    // 159: BhSleepBlanket
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::BhSleepBlanket);
        c.fill_ellipse(16.0, 18.0, 13.5, 9.5, [238, 238, 242, 255]);
        c.fill_rect(4, 15, 24, 3, [202, 202, 210, 255]);
        c.outline([34, 34, 42, 190]);
    }
}

fn paint_row10_overlays_and_tools(pixels: &mut [u8]) {
    // 160: OverlayCapFur
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::OverlayCapFur);
        c.fill_ellipse(16.0, 11.0, 13.0, 8.5, [238, 238, 242, 255]);
        c.fill_rect(3, 11, 5, 10, [212, 212, 218, 255]);
        c.fill_rect(24, 11, 5, 10, [212, 212, 218, 255]);
        c.outline([32, 32, 38, 190]);
    }

    // 161: OverlayHelmet
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::OverlayHelmet);
        c.fill_ellipse(16.0, 12.0, 13.0, 10.0, [224, 228, 234, 255]);
        c.fill_rect(5, 11, 22, 3, [252, 252, 255, 255]);
        c.fill_rect(7, 16, 18, 3, [64, 68, 78, 220]);
        c.outline([28, 30, 36, 200]);
    }

    // 162: OverlayNorthPoleHat (crimson polar cap + white fur trim + pom-pom)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::OverlayNorthPoleHat);
        c.fill_ellipse(15.0, 11.0, 11.5, 8.5, [208, 38, 46, 255]);
        c.fill_rect(3, 13, 26, 5, [248, 250, 255, 255]);
        c.fill_circle(27.0, 8.0, 3.6, [252, 252, 255, 255]);
        c.outline([42, 22, 24, 200]);
    }

    // 163: OverlaySunriseHat (radiant gold sun-brimmed relic hat)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::OverlaySunriseHat);
        c.fill_ellipse(16.0, 14.0, 15.0, 4.5, [246, 186, 48, 255]);
        c.fill_ellipse(16.0, 10.0, 9.5, 6.5, [255, 222, 92, 255]);
        c.fill_rect(7, 12, 18, 2, [236, 98, 42, 255]);
        c.outline([52, 34, 16, 200]);
    }

    // 164: OverlayCoat
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::OverlayCoat);
        c.fill_rect(5, 3, 22, 26, [236, 236, 240, 255]);
        c.fill_rect(14, 4, 4, 24, [186, 186, 194, 255]);
        c.fill_rect(15, 8, 2, 2, [96, 96, 104, 255]);
        c.fill_rect(15, 16, 2, 2, [96, 96, 104, 255]);
        c.outline([34, 34, 40, 190]);
    }

    // 165: OverlayChestplate
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::OverlayChestplate);
        c.fill_rect(4, 3, 24, 8, [246, 248, 252, 255]);
        c.fill_rect(6, 11, 20, 16, [214, 218, 226, 255]);
        c.fill_rect(14, 5, 4, 20, [252, 254, 255, 255]);
        c.outline([30, 32, 38, 200]);
    }

    // 166: OverlayLeggings
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::OverlayLeggings);
        c.fill_rect(9, 4, 14, 22, [226, 228, 234, 255]);
        c.fill_rect(10, 13, 12, 4, [248, 250, 254, 255]);
        c.outline([30, 32, 38, 190]);
    }

    // 167: OverlaySunsetSkirt (layered coral-gold-magenta sunset skirt)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::OverlaySunsetSkirt);
        c.fill_rect(6, 5, 20, 6, [252, 188, 64, 255]);
        c.fill_rect(4, 11, 24, 7, [244, 108, 72, 255]);
        c.fill_rect(2, 18, 28, 8, [196, 58, 126, 255]);
        c.outline([46, 22, 34, 200]);
    }

    // 168: OverlayBoots
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::OverlayBoots);
        c.fill_rect(8, 14, 16, 15, [222, 224, 232, 255]);
        c.fill_rect(6, 23, 20, 7, [244, 246, 252, 255]);
        c.outline([28, 30, 36, 190]);
    }

    // 169: OverlaySouthPoleBoots (glacier-blue & gold winged speed relic boots)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::OverlaySouthPoleBoots);
        c.fill_rect(8, 12, 16, 16, [84, 188, 246, 255]);
        c.fill_rect(8, 12, 16, 4, [246, 252, 255, 255]);
        c.fill_rect(6, 23, 20, 7, [62, 154, 222, 255]);
        c.draw_line(8, 18, 2, 13, 2.2, [248, 212, 72, 255]);
        c.outline([24, 42, 66, 200]);
    }

    // 170: ToolPickaxe (neutral haft + tintable metallic head)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::ToolPickaxe);
        c.draw_line(6, 27, 23, 10, 2.8, [166, 126, 84, 255]);
        c.draw_line(13, 5, 27, 19, 3.6, [238, 240, 244, 255]);
        c.draw_line(16, 6, 26, 16, 1.5, [255, 255, 255, 255]);
        c.outline([28, 28, 34, 210]);
    }

    // 171: ToolGemPickaxe (faceted crystalline pick head)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::ToolGemPickaxe);
        c.draw_line(6, 27, 22, 11, 2.8, [142, 104, 68, 255]);
        c.draw_line(11, 4, 28, 21, 4.4, [234, 238, 248, 255]);
        c.fill_circle(21.0, 11.0, 3.0, [255, 255, 255, 255]);
        c.outline([32, 32, 42, 210]);
    }

    // 172: ToolSpade
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::ToolSpade);
        c.draw_line(6, 26, 19, 13, 2.6, [166, 126, 84, 255]);
        c.fill_ellipse(23.5, 8.5, 5.2, 5.2, [236, 238, 244, 255]);
        c.put(22, 7, [255, 255, 255, 255]);
        c.outline([28, 28, 34, 210]);
    }

    // 173: ToolAxe
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::ToolAxe);
        c.draw_line(6, 27, 22, 11, 2.8, [166, 126, 84, 255]);
        c.fill_rect(17, 5, 10, 9, [236, 238, 244, 255]);
        c.fill_rect(24, 6, 3, 7, [255, 255, 255, 255]);
        c.outline([28, 28, 34, 210]);
    }

    // 174: ToolMachete
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::ToolMachete);
        c.draw_line(6, 26, 11, 21, 3.0, [132, 86, 46, 255]);
        c.draw_line(11, 20, 26, 5, 4.5, [236, 238, 244, 255]);
        c.draw_line(13, 18, 25, 6, 1.5, [255, 255, 255, 255]);
        c.outline([28, 28, 34, 210]);
    }

    // 175: ToolCrowbar
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::ToolCrowbar);
        c.draw_line(7, 25, 23, 9, 3.4, [208, 48, 46, 255]);
        c.draw_line(23, 9, 27, 13, 2.6, [202, 212, 224, 255]);
        c.draw_line(7, 25, 5, 21, 2.6, [202, 212, 224, 255]);
        c.outline([28, 24, 28, 210]);
    }
}

fn paint_row11_weapons_creatures_celestials(pixels: &mut [u8]) {
    // 176: ToolSword
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::ToolSword);
        c.draw_line(5, 27, 11, 21, 2.8, [132, 86, 46, 255]);
        c.draw_line(8, 18, 14, 24, 2.6, [232, 194, 68, 255]);
        c.draw_line(12, 20, 27, 5, 3.6, [238, 242, 248, 255]);
        c.draw_line(13, 19, 26, 6, 1.3, [255, 255, 255, 255]);
        c.outline([28, 28, 34, 210]);
    }

    // 177: ToolSpear
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::ToolSpear);
        c.draw_line(4, 28, 22, 10, 2.4, [158, 110, 62, 255]);
        c.draw_line(21, 11, 28, 4, 4.2, [236, 238, 244, 255]);
        c.outline([28, 28, 34, 210]);
    }

    // 178: ToolBow
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::ToolBow);
        c.draw_line(9, 5, 22, 16, 2.8, [232, 232, 236, 255]);
        c.draw_line(22, 16, 9, 27, 2.8, [232, 232, 236, 255]);
        c.draw_line(9, 5, 9, 27, 1.2, [246, 248, 252, 240]);
        c.outline([34, 30, 28, 200]);
    }

    // 179: CreatureDodoIdle & 180: CreatureDodoWalk
    paint_dodo(pixels, AtlasCell::CreatureDodoIdle, false);
    paint_dodo(pixels, AtlasCell::CreatureDodoWalk, true);

    // 181: CreatureDropbearPerched & 182: CreatureDropbearPounce
    paint_dropbear(pixels, AtlasCell::CreatureDropbearPerched, true);
    paint_dropbear(pixels, AtlasCell::CreatureDropbearPounce, false);

    // 183: CreatureScorpion
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::CreatureScorpion);
        c.fill_ellipse(16.0, 22.0, 9.0, 4.5, [186, 114, 44, 255]);
        c.fill_ellipse(24.0, 20.0, 3.8, 3.0, [212, 138, 56, 255]);
        // Curved stinger tail
        c.draw_line(8, 21, 5, 13, 3.2, [152, 86, 34, 255]);
        c.draw_line(5, 13, 12, 9, 2.8, [152, 86, 34, 255]);
        c.fill_circle(13.5, 9.5, 2.3, [224, 44, 44, 255]);
        // Legs & pincers
        for &lx in &[11, 15, 19, 22] {
            c.draw_line(lx, 25, lx - 2, 30, 1.6, [132, 74, 28, 255]);
        }
        c.draw_line(25, 19, 29, 15, 2.2, [212, 138, 56, 255]);
        c.outline([36, 22, 12, 210]);
    }

    // 184: CreatureFish
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::CreatureFish);
        c.fill_ellipse(17.0, 16.0, 9.5, 5.8, [242, 128, 48, 255]);
        c.fill_rect(14, 11, 3, 10, [248, 246, 242, 255]);
        c.fill_rect(20, 12, 2, 8, [248, 246, 242, 255]);
        // Forked tail & eye
        c.draw_line(8, 16, 3, 11, 2.8, [232, 108, 42, 255]);
        c.draw_line(8, 16, 3, 21, 2.8, [232, 108, 42, 255]);
        c.fill_circle(23.0, 14.5, 1.6, [24, 26, 34, 255]);
        c.put(23, 14, [255, 255, 255, 255]);
        c.outline([34, 26, 22, 200]);
    }

    // 185: CreatureShark
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::CreatureShark);
        c.fill_ellipse(16.5, 17.5, 12.5, 5.5, [104, 122, 138, 255]);
        c.fill_ellipse(17.5, 20.5, 9.5, 2.6, [232, 238, 244, 255]);
        // Tall dorsal fin & tail
        c.draw_line(15, 13, 12, 5, 3.8, [94, 112, 128, 255]);
        c.draw_line(5, 17, 1, 10, 3.0, [94, 112, 128, 255]);
        c.draw_line(5, 18, 2, 24, 2.4, [94, 112, 128, 255]);
        c.fill_circle(25.0, 15.5, 1.5, [22, 26, 32, 255]);
        for &gx in &[19, 21] {
            c.draw_line(gx, 16, gx, 19, 1.0, [58, 72, 86, 255]);
        }
        c.outline([22, 30, 40, 210]);
    }

    // 186: CreatureCaveTrollUpper (upper half of 2-cell-tall boss)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::CreatureCaveTrollUpper);
        // Broad mossy boulder shoulders & horned head
        c.fill_ellipse(16.0, 26.0, 13.5, 9.0, [74, 104, 88, 255]);
        c.fill_ellipse(16.0, 13.5, 9.5, 8.5, [86, 118, 98, 255]);
        // Curved horns
        c.draw_line(8, 9, 4, 3, 2.8, [202, 194, 166, 255]);
        c.draw_line(24, 9, 28, 3, 2.8, [202, 194, 166, 255]);
        // Glowing amber eyes & heavy brow
        c.fill_rect(8, 10, 16, 3, [54, 78, 66, 255]);
        c.fill_rect(10, 13, 4, 3, [255, 196, 44, 255]);
        c.fill_rect(18, 13, 4, 3, [255, 196, 44, 255]);
        c.fill_rect(12, 18, 8, 2, [226, 222, 204, 255]);
        c.outline([22, 32, 28, 210]);
    }

    // 187: CreatureCaveTrollLower (lower half of 2-cell-tall boss)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::CreatureCaveTrollLower);
        c.fill_rect(5, 0, 22, 17, [68, 96, 82, 255]);
        c.fill_rect(5, 11, 22, 4, [104, 72, 44, 255]);
        c.fill_rect(13, 11, 6, 4, [196, 164, 68, 255]);
        // Heavy club forearms & stomping legs
        c.fill_rect(1, 2, 5, 16, [84, 114, 96, 255]);
        c.fill_rect(26, 2, 5, 16, [84, 114, 96, 255]);
        c.fill_rect(6, 16, 8, 15, [62, 88, 76, 255]);
        c.fill_rect(18, 16, 8, 15, [62, 88, 76, 255]);
        c.outline([22, 32, 28, 210]);
    }

    // 188: SkyRadialGlow (smooth Gaussian alpha halo)
    PixelCanvas::for_cell(pixels, AtlasCell::SkyRadialGlow).fill(|x, y| {
        let dx = (x as f32 - 15.5) / 15.5;
        let dy = (y as f32 - 15.5) / 15.5;
        let r2 = dx * dx + dy * dy;
        let g = (-4.5 * r2).exp();
        let a = if r2 >= 1.0 { 0 } else { (g * 255.0).round() as u8 };
        [255, 255, 255, a]
    });

    // 189: SkySunDisc
    PixelCanvas::for_cell(pixels, AtlasCell::SkySunDisc).fill(|x, y| {
        let dx = x as f32 - 15.5;
        let dy = y as f32 - 15.5;
        let r = (dx * dx + dy * dy).sqrt();
        if r > 14.2 {
            return [0, 0, 0, 0];
        }
        let cov = ((14.2 - r) / 2.0).clamp(0.0, 1.0);
        let core = (1.0 - (r / 13.0).clamp(0.0, 1.0)).powf(0.65);
        let rgb = mix_rgb([255, 214, 108], [255, 252, 232], core);
        [rgb[0], rgb[1], rgb[2], (cov * 255.0).round() as u8]
    });

    // 190: SkyMoonDisc (silver-ivory lunar disc with shaded maria)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::SkyMoonDisc);
        c.fill(|x, y| {
            let dx = x as f32 - 15.5;
            let dy = y as f32 - 15.5;
            let r = (dx * dx + dy * dy).sqrt();
            if r > 13.2 {
                return [0, 0, 0, 0];
            }
            let cov = ((13.2 - r) / 1.8).clamp(0.0, 1.0);
            let limb = (1.0 - (r / 13.0).powi(2) * 0.25).clamp(0.7, 1.0);
            let v = (242.0 * limb) as u8;
            [v, v.saturating_add(4), 255, (cov * 255.0).round() as u8]
        });
        for &(cx, cy, r) in &[(11.5, 11.5, 3.0), (19.5, 13.5, 2.5), (14.5, 20.5, 2.8), (21.0, 20.0, 1.8)] {
            c.fill_circle(cx, cy, r, [192, 202, 218, 128]);
        }
    }

    // 191: SkyStarSpark (crisp 4-point diamond glint)
    PixelCanvas::for_cell(pixels, AtlasCell::SkyStarSpark).fill(|x, y| {
        let dx = (x as f32 - 15.5).abs();
        let dy = (y as f32 - 15.5).abs();
        let cross = ((1.0 - dx / 13.5).max(0.0) * (1.0 - dy / 2.6).max(0.0))
            .max((1.0 - dy / 13.5).max(0.0) * (1.0 - dx / 2.6).max(0.0));
        let core = (1.0 - (dx * dx + dy * dy).sqrt() / 5.5).max(0.0);
        let a = (cross.max(core) * 255.0).clamp(0.0, 255.0).round() as u8;
        [255, 255, 255, a]
    });
}

fn paint_row12_clouds_cracks_markers_particles(pixels: &mut [u8]) {
    // 192: SkyCloudPuffA (fluffy cumulus cloud)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::SkyCloudPuffA);
        let lobes = [
            (10.0, 19.0, 7.2, 5.8),
            (16.0, 14.5, 8.8, 7.6),
            (22.5, 19.0, 7.0, 5.6),
            (16.0, 21.5, 12.0, 4.8),
        ];
        for &(cx, cy, rx, ry) in &lobes {
            c.fill_ellipse(cx, cy + 1.5, rx, ry, [202, 212, 228, 210]);
        }
        for &(cx, cy, rx, ry) in &lobes {
            c.fill_ellipse(cx, cy, rx * 0.92, ry * 0.88, [252, 252, 250, 232]);
        }
    }

    // 193: SkyCloudPuffB (wispy stratus strip)
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::SkyCloudPuffB);
        c.fill_ellipse(16.0, 17.5, 14.5, 4.8, [212, 220, 234, 176]);
        c.fill_ellipse(15.0, 15.5, 12.2, 3.6, [252, 253, 255, 216]);
    }

    // 194: MiningCrack1
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::MiningCrack1);
        c.draw_line(14, 11, 18, 17, 1.4, [24, 24, 28, 220]);
        c.draw_line(18, 17, 15, 22, 1.2, [24, 24, 28, 200]);
        c.draw_line(15, 11, 19, 17, 0.9, [240, 240, 240, 96]);
    }

    // 195: MiningCrack2
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::MiningCrack2);
        c.draw_line(7, 8, 16, 16, 1.6, [20, 20, 24, 235]);
        c.draw_line(16, 16, 25, 12, 1.4, [20, 20, 24, 225]);
        c.draw_line(16, 16, 13, 26, 1.5, [20, 20, 24, 225]);
        c.draw_line(16, 16, 22, 24, 1.3, [20, 20, 24, 210]);
    }

    // 196: MiningCrack3
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::MiningCrack3);
        c.draw_line(3, 5, 16, 16, 2.0, [16, 16, 20, 245]);
        c.draw_line(28, 6, 16, 16, 2.0, [16, 16, 20, 245]);
        c.draw_line(16, 16, 4, 27, 2.0, [16, 16, 20, 245]);
        c.draw_line(16, 16, 27, 28, 2.0, [16, 16, 20, 245]);
        c.draw_line(15, 3, 16, 29, 1.6, [16, 16, 20, 235]);
        c.draw_line(4, 16, 28, 17, 1.6, [16, 16, 20, 235]);
    }

    // 197: QueueFrameActive (chamfered gold corner-bracket frame)
    paint_queue_frame(pixels, AtlasCell::QueueFrameActive, [252, 214, 72, 255], [44, 34, 14, 220], 9);
    // 198: QueueFramePending (subtle ivory brackets)
    paint_queue_frame(pixels, AtlasCell::QueueFramePending, [242, 246, 252, 205], [32, 42, 56, 170], 7);

    // 199: ParticleChip
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::ParticleChip);
        c.fill_rect(7, 8, 17, 15, [232, 232, 236, 255]);
        c.fill_rect(9, 6, 12, 4, [252, 252, 255, 255]);
        c.fill_rect(10, 21, 13, 4, [186, 186, 194, 255]);
        c.outline([28, 28, 34, 200]);
    }

    // 200: ParticleSmoke
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::ParticleSmoke);
        c.fill_circle(16.0, 16.0, 12.0, [224, 228, 234, 188]);
        c.fill_circle(13.5, 13.5, 7.5, [250, 252, 255, 218]);
    }

    // 201: ParticleBubble
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::ParticleBubble);
        c.fill_circle(16.0, 16.0, 10.5, [156, 232, 255, 196]);
        c.fill_circle(16.0, 16.0, 7.5, [118, 204, 242, 72]);
        c.fill_circle(12.0, 11.5, 2.6, [255, 255, 255, 245]);
    }

    // 202: IconSleepZzz
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::IconSleepZzz);
        c.draw_line(7, 7, 25, 7, 3.4, [246, 250, 255, 255]);
        c.draw_line(25, 7, 7, 25, 3.4, [246, 250, 255, 255]);
        c.draw_line(7, 25, 25, 25, 3.4, [246, 250, 255, 255]);
        c.outline([28, 36, 56, 235]);
    }

    // 203: IconMeditationHalo
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::IconMeditationHalo);
        c.fill_ellipse(16.0, 16.0, 12.0, 6.0, [108, 238, 255, 235]);
        c.clear_ellipse(16.0, 16.0, 8.2, 3.2);
        c.fill_circle(16.0, 10.0, 2.4, [255, 232, 118, 255]);
    }

    // 204: DroppedLootBag
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::DroppedLootBag);
        c.fill_ellipse(16.0, 21.0, 9.5, 8.5, [186, 134, 78, 255]);
        c.fill_ellipse(16.0, 11.0, 5.2, 3.5, [168, 118, 66, 255]);
        c.fill_rect(10, 12, 12, 3, [242, 198, 68, 255]);
        c.outline([36, 26, 18, 220]);
    }

    // 205: IconCoffeeSpark
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::IconCoffeeSpark);
        c.fill_circle(16.0, 16.0, 9.5, [252, 182, 56, 225]);
        c.draw_line(17, 7, 12, 16, 2.6, [255, 250, 212, 255]);
        c.draw_line(12, 16, 19, 16, 2.6, [255, 250, 212, 255]);
        c.draw_line(19, 16, 14, 25, 2.6, [255, 250, 212, 255]);
        c.outline([64, 38, 14, 220]);
    }

    // 206: ActiveBhChevron
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::ActiveBhChevron);
        for row in 0..12_i32 {
            let hw = 12 - row;
            c.fill_rect(16 - hw, 8 + row, hw * 2, 1, [252, 214, 68, 255]);
        }
        c.outline([42, 32, 14, 235]);
    }

    // 207: PortalSpawnMarker
    {
        let mut c = PixelCanvas::for_cell(pixels, AtlasCell::PortalSpawnMarker);
        for dy in -10..=10_i32 {
            let hw = 10 - dy.abs();
            c.fill_rect(16 - hw, 16 + dy, hw * 2 + 1, 1, [96, 232, 255, 255]);
        }
        c.fill_circle(16.0, 16.0, 3.2, [255, 255, 255, 255]);
        c.outline([24, 46, 68, 230]);
    }
}

fn paint_dodo(pixels: &mut [u8], cell: AtlasCell, walking: bool) {
    let mut c = PixelCanvas::for_cell(pixels, cell);
    let leg_shift = if walking { 3 } else { 0 };
    c.draw_line(13 - leg_shift, 23, 12 - leg_shift, 30, 2.0, [224, 152, 44, 255]);
    c.draw_line(19 + leg_shift, 23, 20 + leg_shift, 30, 2.0, [224, 152, 44, 255]);
    c.fill_ellipse(14.0, 19.0, 8.8, 6.2, [108, 126, 148, 255]);
    c.fill_ellipse(7.0, 15.5, 3.6, 3.2, [238, 242, 246, 255]);
    c.fill_circle(21.5, 12.0, 4.4, [126, 146, 168, 255]);
    c.draw_line(25, 12, 29, 14, 3.0, [236, 188, 62, 255]);
    c.fill_circle(22.5, 11.0, 1.2, [22, 24, 30, 255]);
    c.outline([28, 34, 44, 210]);
}

fn paint_dropbear(pixels: &mut [u8], cell: AtlasCell, perched: bool) {
    let mut c = PixelCanvas::for_cell(pixels, cell);
    let body_y = if perched { 16.0 } else { 19.0 };
    c.fill_ellipse(16.0, body_y, 8.8, 7.6, [122, 98, 84, 255]);
    c.fill_circle(9.0, body_y - 7.0, 3.6, [104, 82, 68, 255]);
    c.fill_circle(23.0, body_y - 7.0, 3.6, [104, 82, 68, 255]);
    c.fill_ellipse(16.0, body_y - 1.5, 4.2, 3.4, [82, 66, 56, 255]);
    c.fill_circle(12.5, body_y - 3.5, 1.5, [252, 188, 48, 255]);
    c.fill_circle(19.5, body_y - 3.5, 1.5, [252, 188, 48, 255]);
    if !perched {
        c.draw_line(9, 24, 6, 29, 2.4, [236, 238, 242, 255]);
        c.draw_line(23, 24, 26, 29, 2.4, [236, 238, 242, 255]);
    }
    c.outline([34, 26, 22, 210]);
}

fn paint_queue_frame(
    pixels: &mut [u8],
    cell: AtlasCell,
    main: [u8; 4],
    border: [u8; 4],
    arm: i32,
) {
    let mut c = PixelCanvas::for_cell(pixels, cell);
    // Top-left, top-right, bottom-left, bottom-right L brackets
    c.fill_rect(1, 1, arm, 3, main);
    c.fill_rect(1, 1, 3, arm, main);
    c.fill_rect(31 - arm, 1, arm, 3, main);
    c.fill_rect(28, 1, 3, arm, main);
    c.fill_rect(1, 28, arm, 3, main);
    c.fill_rect(1, 31 - arm, 3, arm, main);
    c.fill_rect(31 - arm, 28, arm, 3, main);
    c.fill_rect(28, 31 - arm, 3, arm, main);
    c.outline(border);
}
