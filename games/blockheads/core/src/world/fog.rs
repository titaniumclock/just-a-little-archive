use crate::entities::{ActivityState, Blockhead};
use crate::ids::{Biome, TileId, TilePos};
use crate::world::World;

pub const MINIMAP_MAGIC: &[u8; 4] = b"BHMM";
pub const MINIMAP_VERSION: u8 = 1;
pub const MINIMAP_HEADER_BYTES: usize = 24;

impl World {
    pub fn is_explored(&self, x: i32, y: i32) -> bool {
        let Some(idx) = self.tile_index(x, y) else {
            return false;
        };
        (self.explored[idx / 8] & (1_u8 << (idx % 8))) != 0
    }

    pub fn set_explored(&mut self, x: i32, y: i32) {
        let Some(idx) = self.tile_index(x, y) else {
            return;
        };
        self.explored[idx / 8] |= 1_u8 << (idx % 8);
    }

    pub fn reveal_circle(&mut self, cx: i32, cy: i32, radius: i32) {
        let r = radius.clamp(0, self.width.max(self.height) as i32);
        let wx_center = self.wrap_x(cx) as i32;
        let r2 = r * r;
        for dy in -r..=r {
            let Some(ty) = cy.checked_add(dy) else {
                continue;
            };
            if ty < 0 || ty >= self.height as i32 {
                continue;
            }
            let max_dx = ((r2 - dy * dy) as f32).sqrt().floor() as i32;
            for dx in -max_dx..=max_dx {
                let nx = self.wrap_x(wx_center + dx) as i32;
                self.set_explored(nx, ty);
            }
        }
    }

    pub fn explored_ratio(&self) -> f32 {
        let total = (self.width * self.height).max(1);
        let count: u32 = self.explored.iter().map(|b| b.count_ones()).sum();
        count as f32 / total as f32
    }

    /// Compact binary minimap projection (`b"BHMM"`, v1) for circular equatorial globe rendering.
    /// Guarantees zero fog-of-war spoilers: unexplored sample cells always emit `0x00`.
    pub fn minimap_bytes(
        &self,
        blockheads: &[Blockhead],
        active_index: usize,
        portals: &[TilePos],
    ) -> Vec<u8> {
        let stride_x = if self.width > 256 { 2 } else { 1 };
        let stride_y = 2;
        let sample_w = self.width / stride_x;
        let sample_h = self.height / stride_y;

        let bh_count = blockheads.len().min(5);
        let portal_count = portals.len().min(32);

        let total_len =
            MINIMAP_HEADER_BYTES + sample_w * sample_h + bh_count * 6 + portal_count * 5;
        let mut out = Vec::with_capacity(total_len);

        let sky_floor = self.sky_island_floor_y.clamp(0, self.height as i32);
        let has_sky_islands = (0..sky_floor).any(|y| {
            (0..self.width as i32).any(|x| self.tile_at(x, y).is_solid())
        });

        out.extend_from_slice(MINIMAP_MAGIC);
        out.push(MINIMAP_VERSION);
        out.push(u8::from(has_sky_islands));
        out.extend_from_slice(&(self.width as u16).to_le_bytes());
        out.extend_from_slice(&(self.height as u16).to_le_bytes());
        out.extend_from_slice(&(sample_w as u16).to_le_bytes());
        out.extend_from_slice(&(sample_h as u16).to_le_bytes());
        out.extend_from_slice(&(self.sea_level_y.clamp(0, self.height as i32) as u16).to_le_bytes());
        out.extend_from_slice(
            &(self.space_altitude_y.clamp(0, self.height as i32) as u16).to_le_bytes(),
        );
        out.extend_from_slice(&(self.wrap_x(self.spawn_x) as u16).to_le_bytes());
        out.push(bh_count as u8);
        out.push(portal_count as u8);
        out.extend_from_slice(&0_u16.to_le_bytes());

        for sy in 0..sample_h {
            for sx in 0..sample_w {
                let mut any_explored = false;
                let mut any_lit = false;
                let mut best_class = 0_u8;
                let base_x = (sx * stride_x) as i32;
                let base_y = (sy * stride_y) as i32;

                for oy in 0..stride_y as i32 {
                    for ox in 0..stride_x as i32 {
                        let tx = base_x + ox;
                        let ty = base_y + oy;
                        if !self.is_explored(tx, ty) {
                            continue;
                        }
                        any_explored = true;
                        if self.sky_light_at(tx, ty) >= 10 || self.block_light_at(tx, ty) >= 10 {
                            any_lit = true;
                        }
                        let cls = classify_minimap_tile(self, tx, ty);
                        if cls > best_class {
                            best_class = cls;
                        }
                    }
                }

                if !any_explored {
                    out.push(0x00);
                } else {
                    let biome_bits = match self.biome_at(base_x) {
                        Biome::Desert => 1_u8,
                        Biome::Tropical => 2_u8,
                        Biome::Polar => 3_u8,
                        _ => 0_u8,
                    };
                    let byte = 0x40
                        | if any_lit { 0x80 } else { 0x00 }
                        | ((biome_bits & 0x03) << 4)
                        | (best_class & 0x0F);
                    out.push(byte);
                }
            }
        }

        for (idx, bh) in blockheads.iter().take(bh_count).enumerate() {
            let tx = self.wrap_x(bh.x.floor() as i32) as u16;
            let ty = bh.y.floor().clamp(0.0, (self.height - 1) as f32) as u16;
            let mut flags = (idx as u8) & 0x07;
            if idx == active_index {
                flags |= 1 << 3;
            }
            if bh.activity.is_sleeping() {
                flags |= 1 << 4;
            }
            if matches!(
                bh.activity,
                ActivityState::Dying | ActivityState::Regenerating
            ) {
                flags |= 1 << 5;
            }
            if matches!(bh.activity, ActivityState::Flying) {
                flags |= 1 << 6;
            }
            let health_pct = bh.stats.health.round().clamp(0.0, 100.0) as u8;
            out.extend_from_slice(&tx.to_le_bytes());
            out.extend_from_slice(&ty.to_le_bytes());
            out.push(flags);
            out.push(health_pct);
        }

        for &pos in portals.iter().take(portal_count) {
            let tx = self.wrap_x(pos.x) as u16;
            let ty = pos.y.clamp(0, self.height as i32 - 1) as u16;
            let level = self.station_level_at(pos).clamp(1, 6);
            let mut level_flags = level & 0x0F;
            if self.is_spawn_portal_pos(pos) {
                level_flags |= 0x80;
            }
            out.extend_from_slice(&tx.to_le_bytes());
            out.extend_from_slice(&ty.to_le_bytes());
            out.push(level_flags);
        }

        out
    }
}

fn classify_minimap_tile(world: &World, tx: i32, ty: i32) -> u8 {
    let tile = world.tile_at(tx, ty);
    if matches!(
        tile,
        TileId::Portal
            | TileId::TradePortal
            | TileId::WoodChest
            | TileId::GoldChest
            | TileId::PortalChest
            | TileId::TreasureChest
    ) {
        return 13;
    }
    if ty < world.sky_island_floor_y && (tile.is_solid() || tile.is_foliage()) {
        return 12;
    }
    if tile.station_kind().is_some()
        || tile.is_rail()
        || matches!(
            tile,
            TileId::WoodPlank
                | TileId::StoneBrick
                | TileId::RedBrick
                | TileId::MarbleBlock
                | TileId::SteelBlock
                | TileId::GlassWindow
                | TileId::WoodDoor
                | TileId::Trapdoor
                | TileId::Stairs
                | TileId::Column
        )
    {
        return 11;
    }
    if matches!(tile, TileId::Magma | TileId::Bedrock) {
        return 10;
    }
    if tile.is_ore() {
        return 9;
    }
    if tile == TileId::Air {
        return if ty >= world.origin_surface_y_at(tx) {
            8
        } else {
            1
        };
    }
    if matches!(
        tile,
        TileId::Stone | TileId::Limestone | TileId::Marble | TileId::Gravel
    ) {
        return 7;
    }
    if matches!(tile, TileId::Sand | TileId::BlackSand | TileId::Sandstone) {
        return 6;
    }
    if matches!(tile, TileId::Dirt | TileId::Clay | TileId::Compost) {
        return 5;
    }
    if tile == TileId::Grass
        || tile.is_foliage()
        || matches!(tile, TileId::WoodTrunk | TileId::PalmTrunk | TileId::Cactus)
    {
        return 4;
    }
    if matches!(tile, TileId::Ice | TileId::Snow) {
        return 3;
    }
    if world.fluid_level_at(tx, ty) > 0 || tile == TileId::Water {
        return 2;
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::BlockheadId;
    use crate::rules::{CustomRules, WorldSize};

    #[test]
    fn fog_wraps_across_seam_and_minimap_bytes_match_binary_layout() {
        let mut rules = CustomRules::standard();
        rules.world_size = WorldSize::Quarter;
        let mut world = World::generate(314, &rules);
        let sy = world.origin_surface_y_at(0);

        world.reveal_circle(0, sy, 8);
        assert!(world.is_explored(world.width() as i32 - 2, sy));
        assert!(world.is_explored(2, sy));

        let portal = world.spawn_portal_pos();
        let bh = Blockhead::spawn_starter(
            BlockheadId(0),
            "Explorer".to_owned(),
            1,
            portal.x as f32 + 0.5,
            portal.y as f32 + 1.0,
        );
        let bytes = world.minimap_bytes(&[bh], 0, &[portal]);

        assert_eq!(&bytes[0..4], b"BHMM");
        assert_eq!(bytes[4], 1);
        let sample_w = u16::from_le_bytes([bytes[10], bytes[11]]) as usize;
        let sample_h = u16::from_le_bytes([bytes[12], bytes[13]]) as usize;
        let expected_len = 24 + sample_w * sample_h + 6 + 5;
        assert_eq!(bytes.len(), expected_len);

        // Far unexplored region at South Pole deep underground must emit 0x00.
        let far_sx = sample_w / 2;
        let far_sy = sample_h - 3;
        assert_eq!(bytes[24 + far_sy * sample_w + far_sx], 0x00);

        // Blockhead pin round-trips exact coordinates.
        let pin_off = 24 + sample_w * sample_h;
        let bh_x = u16::from_le_bytes([bytes[pin_off], bytes[pin_off + 1]]);
        let bh_y = u16::from_le_bytes([bytes[pin_off + 2], bytes[pin_off + 3]]);
        assert_eq!(bh_x as i32, portal.x);
        assert_eq!(bh_y as i32, portal.y + 1);
    }

    #[test]
    fn d16_minimap_spawn_portal_flag_exact_pos_and_portal_chest_class_13() {
        let mut rules = CustomRules::standard();
        rules.world_size = WorldSize::Quarter;
        let mut world = World::generate(315, &rules);
        let starter = world.spawn_portal_pos();

        // Secondary portal placed directly above starter portal on the SAME x == spawn_x column!
        let secondary = TilePos::new(starter.x, starter.y - 4);
        world.edit_tile(secondary.x, secondary.y, TileId::Portal);

        // PortalChest explored on surface must classify as minimap class 13!
        let pc_pos = TilePos::new(starter.x + 2, starter.y);
        world.edit_tile(pc_pos.x, pc_pos.y, TileId::PortalChest);
        world.set_explored(pc_pos.x, pc_pos.y);

        let bh = Blockhead::spawn_starter(
            BlockheadId(0),
            "Scout".to_owned(),
            1,
            starter.x as f32 + 0.5,
            (starter.y + 1) as f32,
        );
        let portals = [starter, secondary];
        let bytes = world.minimap_bytes(&[bh], 0, &portals);

        let sample_w = u16::from_le_bytes([bytes[10], bytes[11]]) as usize;
        let sample_h = u16::from_le_bytes([bytes[12], bytes[13]]) as usize;

        // Check PortalChest cell class == 13
        let sx = (world.wrap_x(pc_pos.x)) / (if world.width() > 256 { 2 } else { 1 });
        let sy = (pc_pos.y as usize) / 2;
        let cell_byte = bytes[MINIMAP_HEADER_BYTES + sy * sample_w + sx];
        assert_eq!(cell_byte & 0x0F, 13, "PortalChest must emit minimap class 13");

        // Check portal pin flags: starter has 0x80, secondary at same x does NOT!
        let portal_off = MINIMAP_HEADER_BYTES + sample_w * sample_h + 6;
        let starter_flags = bytes[portal_off + 4];
        let secondary_flags = bytes[portal_off + 5 + 4];
        assert_ne!(starter_flags & 0x80, 0, "starter spawn portal must set 0x80 flag");
        assert_eq!(
            secondary_flags & 0x80,
            0,
            "secondary portal at same x column must NOT set spawn portal 0x80 flag"
        );
    }
}
