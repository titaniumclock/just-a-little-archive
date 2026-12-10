use serde::{Deserialize, Serialize};

use crate::entities::blockhead::{ActivityState, Blockhead};
use crate::entities::pathfind::{
    MoveCapabilities, PathStep, TraversalMode, find_path, fits_body_at, is_standable_for,
    is_tile_passable,
};
use crate::ids::{Biome, CreatureId, CreatureKind, ItemId, TileId, TilePos};
use crate::rules::CustomRules;
use crate::types::{DamageSource, DomainEvent, SoundCue, TileDrop};
use crate::world::{World, splitmix32};

const CAVE_TROLL_AGGRO_RANGE_TILES: f32 = 14.0;
const CAVE_TROLL_LAIR_TETHER_TILES: f32 = 18.0;
const CAVE_TROLL_MELEE_RANGE_TILES: f32 = 1.25;
const STAIR_BASE_SETTLE_MAX_OFFSET: f32 = 0.65;

pub(crate) const FISH_MAX_SPEED_X: f32 = 1.3;
pub(crate) const SHARK_MAX_SPEED_X: f32 = 3.1;
pub(crate) const SHARK_MAX_SPEED_Y: f32 = 2.4;
const AQUATIC_MAX_SUBSTEP_DT: f32 = 0.05;
const AQUATIC_MAX_SUBSTEP_DIST: f32 = 0.4;

#[derive(Debug, Clone, Copy)]
pub struct CreatureAabb {
    pub center_x: f32,
    pub half_w: f32,
    pub min_y: f32,
    pub max_y: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Creature {
    pub id: CreatureId,
    pub kind: CreatureKind,
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub facing: f32,
    pub hp: f32,
    pub wander_timer: f32,
    pub attack_cooldown: f32,
    pub hurt_flash: f32,
    pub provoked_timer: f32,
    pub perched: bool,
    pub home_lair: Option<TilePos>,
    #[serde(skip)]
    pub active_path: Vec<PathStep>,
    #[serde(skip)]
    pub repath_timer: f32,
}

impl Creature {
    pub fn spawn(
        id: CreatureId,
        kind: CreatureKind,
        x: f32,
        y: f32,
        home_lair: Option<TilePos>,
    ) -> Self {
        Self {
            id,
            kind,
            x,
            y,
            vx: 0.0,
            vy: 0.0,
            facing: 1.0,
            hp: kind.max_hp(),
            wander_timer: 1.2,
            attack_cooldown: 0.0,
            hurt_flash: 0.0,
            provoked_timer: 0.0,
            perched: kind == CreatureKind::Dropbear,
            home_lair,
            active_path: Vec::new(),
            repath_timer: 0.0,
        }
    }

    pub fn aabb(&self) -> CreatureAabb {
        let hitbox = self.kind.hitbox_size();
        CreatureAabb {
            center_x: self.x,
            half_w: hitbox.half_w,
            min_y: self.y - hitbox.height,
            max_y: self.y,
        }
    }

    /// Wrap-aware feet-to-head AABB hit test (fixes Cave Troll upper-body tapping).
    pub fn contains_tap(&self, world: &World, tap_x: f32, tap_y: f32, pad: f32) -> bool {
        let box_ = self.aabb();
        let dx = world.shortest_dx(box_.center_x, tap_x).abs();
        dx <= box_.half_w + pad && tap_y >= box_.min_y - pad && tap_y <= box_.max_y + pad
    }

    pub const fn loot_drops(kind: CreatureKind) -> &'static [TileDrop] {
        const DODO: &[TileDrop] = &[
            TileDrop::new(ItemId::RawMeat, 2),
            TileDrop::new(ItemId::Feather, 2),
            TileDrop::new(ItemId::Leather, 1),
        ];
        const DROPBEAR: &[TileDrop] = &[
            TileDrop::new(ItemId::Fur, 2),
            TileDrop::new(ItemId::RawMeat, 1),
            TileDrop::new(ItemId::Leather, 1),
        ];
        const SHARK: &[TileDrop] = &[TileDrop::new(ItemId::RawFish, 3)];
        const FISH: &[TileDrop] = &[TileDrop::new(ItemId::RawFish, 1)];
        const SCORPION: &[TileDrop] = &[TileDrop::new(ItemId::CopperOre, 2)];
        const CAVE_TROLL: &[TileDrop] = &[
            TileDrop::new(ItemId::GoldOre, 2),
            TileDrop::new(ItemId::Diamond, 1),
        ];
        match kind {
            CreatureKind::Dodo => DODO,
            CreatureKind::Dropbear => DROPBEAR,
            CreatureKind::Shark => SHARK,
            CreatureKind::Fish => FISH,
            CreatureKind::Scorpion => SCORPION,
            CreatureKind::CaveTroll => CAVE_TROLL,
        }
    }
}

pub struct CreatureStepContext<'a> {
    pub world: &'a World,
    pub rules: &'a CustomRules,
    pub day_brightness: f32,
    pub dt: f32,
}

pub fn spawn_initial_creatures(
    world: &World,
    rules: &CustomRules,
    next_id: &mut u32,
) -> Vec<Creature> {
    let mut out = Vec::new();
    let w = world.width() as i32;

    // Dodos in Temperate meadows
    let dodo_cap = species_cap(world, CreatureKind::Dodo);
    let mut dodos = 0_usize;
    for x in (0..w).step_by(19) {
        if dodos >= dodo_cap {
            break;
        }
        if world.biome_at(x) == Biome::Temperate && world.angular_dist(x, world.spawn_x) > 8 {
            let sy = world.origin_surface_y_at(x);
            if !world.tile_at(x, sy - 1).is_solid() {
                out.push(Creature::spawn(
                    CreatureId(alloc_id(next_id)),
                    CreatureKind::Dodo,
                    x as f32 + 0.5,
                    sy as f32,
                    None,
                ));
                dodos += 1;
            }
        }
    }

    // Fish in Oceans
    let fish_cap = species_cap(world, CreatureKind::Fish);
    let mut fish = 0_usize;
    for x in (0..w).step_by(11) {
        if fish >= fish_cap {
            break;
        }
        if world.biome_at(x) == Biome::Ocean {
            let wy = world.sea_level_y + 2;
            if world.is_water_at(x, wy) {
                out.push(Creature::spawn(
                    CreatureId(alloc_id(next_id)),
                    CreatureKind::Fish,
                    x as f32 + 0.5,
                    wy as f32 + 0.5,
                    None,
                ));
                fish += 1;
            }
        }
    }

    if rules.peaceful_creatures {
        return out;
    }

    // Sharks in deep Oceans
    let shark_cap = species_cap(world, CreatureKind::Shark);
    let mut sharks = 0_usize;
    for x in (5..w).step_by(23) {
        if sharks >= shark_cap {
            break;
        }
        if world.biome_at(x) == Biome::Ocean {
            let wy = world.sea_level_y + 4;
            if world.is_water_at(x, wy) {
                out.push(Creature::spawn(
                    CreatureId(alloc_id(next_id)),
                    CreatureKind::Shark,
                    x as f32 + 0.5,
                    wy as f32 + 0.5,
                    None,
                ));
                sharks += 1;
            }
        }
    }

    // Scorpions in Desert
    let scorp_cap = species_cap(world, CreatureKind::Scorpion);
    let mut scorps = 0_usize;
    for x in (3..w).step_by(13) {
        if scorps >= scorp_cap {
            break;
        }
        if world.biome_at(x) == Biome::Desert {
            let sy = world.origin_surface_y_at(x);
            if !world.tile_at(x, sy - 1).is_solid() {
                out.push(Creature::spawn(
                    CreatureId(alloc_id(next_id)),
                    CreatureKind::Scorpion,
                    x as f32 + 0.5,
                    sy as f32,
                    None,
                ));
                scorps += 1;
            }
        }
    }

    // Dropbears perched in Temperate/Alpine tree canopies
    let dropbear_cap = species_cap(world, CreatureKind::Dropbear);
    let mut dropbears = 0_usize;
    for x in (0..w).step_by(17) {
        if dropbears >= dropbear_cap {
            break;
        }
        if world.angular_dist(x, world.spawn_x) < 16 {
            continue;
        }
        let sy = world.origin_surface_y_at(x);
        for dy in 3..=7 {
            let ty = sy - dy;
            if matches!(
                world.tile_at(x, ty),
                TileId::Leaves | TileId::AppleLeaves | TileId::PineLeaves
            ) {
                out.push(Creature::spawn(
                    CreatureId(alloc_id(next_id)),
                    CreatureKind::Dropbear,
                    x as f32 + 0.5,
                    ty as f32 + 0.9,
                    None,
                ));
                dropbears += 1;
                break;
            }
        }
    }

    // Cave Trolls anchored to generated Troll Lairs
    for &lair in &world.troll_lairs {
        out.push(Creature::spawn(
            CreatureId(alloc_id(next_id)),
            CreatureKind::CaveTroll,
            lair.x as f32 + 0.5,
            (lair.y + 1) as f32,
            Some(lair),
        ));
    }

    out
}

pub fn step_creatures(
    ctx: &CreatureStepContext<'_>,
    creatures: &mut [Creature],
    blockheads: &mut [Blockhead],
    events: &mut Vec<DomainEvent>,
    sounds: &mut Vec<SoundCue>,
) {
    let dt = ctx.dt;
    let world = ctx.world;

    for c in creatures.iter_mut() {
        c.hurt_flash = (c.hurt_flash - dt).max(0.0);
        c.attack_cooldown = (c.attack_cooldown - dt).max(0.0);
        c.provoked_timer = (c.provoked_timer - dt).max(0.0);
        c.repath_timer = (c.repath_timer - dt).max(0.0);
        c.wander_timer -= dt;

        match c.kind {
            CreatureKind::Dodo => step_dodo(world, c, dt),
            CreatureKind::Fish => step_fish(world, c, dt),
            CreatureKind::Shark => step_shark(ctx, c, blockheads, events, sounds),
            CreatureKind::Dropbear => step_dropbear(ctx, c, blockheads, events, sounds),
            CreatureKind::Scorpion => step_scorpion(ctx, c, blockheads, events, sounds),
            CreatureKind::CaveTroll => step_cave_troll(ctx, c, blockheads, events, sounds),
        }
    }
}

fn step_dodo(world: &World, c: &mut Creature, dt: f32) {
    if c.wander_timer <= 0.0 {
        c.wander_timer = 1.8 + (splitmix32(c.id.0 ^ (c.x as u32)) % 20) as f32 * 0.1;
        let dir = if (splitmix32(c.id.0 ^ (c.wander_timer.to_bits())) & 1) == 0 {
            1.0
        } else {
            -1.0
        };
        c.vx = dir * if c.provoked_timer > 0.0 { 2.8 } else { 1.1 };
        c.facing = dir;
    }
    move_land_creature(world, c, dt, MoveCapabilities::cave_troll());
}

fn step_fish(world: &World, c: &mut Creature, dt: f32) {
    c.facing = if c.facing < 0.0 { -1.0 } else { 1.0 };
    if c.wander_timer <= 0.0 {
        c.wander_timer = 2.0;
        c.facing = -c.facing;
        c.vx = c.facing * FISH_MAX_SPEED_X;
    }
    c.vx = c.vx.clamp(-FISH_MAX_SPEED_X, FISH_MAX_SPEED_X);
    c.vy = 0.0;
    move_aquatic_creature(world, c, dt, FISH_MAX_SPEED_X, None);
}

fn step_shark(
    ctx: &CreatureStepContext<'_>,
    c: &mut Creature,
    blockheads: &mut [Blockhead],
    events: &mut Vec<DomainEvent>,
    sounds: &mut Vec<SoundCue>,
) {
    let world = ctx.world;
    let dt = ctx.dt;
    c.facing = if c.facing < 0.0 { -1.0 } else { 1.0 };
    let mut target_idx: Option<usize> = None;

    if !ctx.rules.peaceful_creatures {
        let mut best_dist = 12.0_f32;
        for (idx, bh) in blockheads.iter().enumerate() {
            if !bh.activity.is_living() || bh.activity == ActivityState::Boating {
                continue;
            }
            let bh_in_water = bh.activity == ActivityState::Swimming
                || world.is_water_at(bh.x.floor() as i32, (bh.y - 0.5).floor() as i32);
            if !bh_in_water {
                continue;
            }
            let dx = world.shortest_dx(c.x, bh.x);
            let dy = (bh.y - 0.5) - c.y;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist < best_dist {
                best_dist = dist;
                target_idx = Some(idx);
            }
        }
    }

    if let Some(idx) = target_idx {
        let dx = world.shortest_dx(c.x, blockheads[idx].x);
        let dy = (blockheads[idx].y - 0.5) - c.y;
        let dist = (dx * dx + dy * dy).sqrt().max(0.01);
        c.vx = (dx / dist) * 3.1;
        c.vy = (dy / dist) * 2.4;
        c.facing = if dx >= 0.0 { 1.0 } else { -1.0 };

        if dist <= 1.2 && c.attack_cooldown <= 0.0 {
            c.attack_cooldown = 1.4;
            blockheads[idx].apply_damage(
                c.kind.attack_damage(),
                DamageSource::Creature(CreatureKind::Shark),
                ctx.rules,
                events,
                sounds,
            );
        }
    } else if c.wander_timer <= 0.0 {
        c.wander_timer = 2.6;
        c.facing = -c.facing;
        c.vx = c.facing * 1.8;
        c.vy = 0.0;
    }

    c.vx = c.vx.clamp(-SHARK_MAX_SPEED_X, SHARK_MAX_SPEED_X);
    c.vy = c.vy.clamp(-SHARK_MAX_SPEED_Y, SHARK_MAX_SPEED_Y);
    let max_y = (world.height() as f32 - 3.0).max(2.0);
    let min_y = (world.sea_level_y as f32 + 0.5).min(max_y);
    move_aquatic_creature(world, c, dt, 1.6, Some((min_y, max_y)));
}

fn move_aquatic_creature(
    world: &World,
    c: &mut Creature,
    dt: f32,
    bounce_speed_x: f32,
    y_bounds: Option<(f32, f32)>,
) {
    if !dt.is_finite() || dt <= 0.0 {
        return;
    }
    let dt_steps = if dt <= AQUATIC_MAX_SUBSTEP_DT + 1e-5 {
        1
    } else {
        (dt / AQUATIC_MAX_SUBSTEP_DT).ceil() as usize
    };
    let max_disp = (c.vx.abs() * dt).max(c.vy.abs() * dt);
    let dist_steps = if max_disp <= AQUATIC_MAX_SUBSTEP_DIST {
        1
    } else {
        (max_disp / AQUATIC_MAX_SUBSTEP_DIST).ceil() as usize
    };
    let steps = dt_steps.max(dist_steps);
    let sub_dt = dt / steps as f32;

    for _ in 0..steps {
        let cur_tx = world.wrap_x(c.x.floor() as i32) as i32;
        let cur_ty = c.y.floor() as i32;

        if c.vx != 0.0 {
            let next_x = world.wrap_x_f32(c.x + c.vx * sub_dt);
            let next_tx = world.wrap_x(next_x.floor() as i32) as i32;
            let step_dx = world.shortest_dx_i32(cur_tx, next_tx);
            let horiz_clear = if step_dx == 0 {
                world.is_water_at(next_tx, cur_ty)
            } else {
                let dir = step_dx.signum();
                (1..=step_dx.abs()).all(|s| {
                    let tx = world.wrap_x(cur_tx + dir * s) as i32;
                    world.is_water_at(tx, cur_ty)
                })
            };
            if horiz_clear {
                c.x = next_x;
            } else {
                c.facing = -c.facing;
                c.vx = c.facing * bounce_speed_x;
                if y_bounds.is_none() {
                    break;
                }
            }
        }

        if let Some((min_y, max_y)) = y_bounds
            && c.vy != 0.0
        {
            let tx = world.wrap_x(c.x.floor() as i32) as i32;
            let next_y = (c.y + c.vy * sub_dt).clamp(min_y, max_y);
            let next_ty = next_y.floor() as i32;
            let step_dy = next_ty - cur_ty;
            let vert_clear = if step_dy == 0 {
                world.is_water_at(tx, next_ty)
            } else {
                let dir = step_dy.signum();
                (1..=step_dy.abs()).all(|s| world.is_water_at(tx, cur_ty + dir * s))
            };
            if vert_clear {
                c.y = next_y;
            } else {
                c.vy = 0.0;
            }
        }
    }
}

fn step_dropbear(
    ctx: &CreatureStepContext<'_>,
    c: &mut Creature,
    blockheads: &mut [Blockhead],
    events: &mut Vec<DomainEvent>,
    sounds: &mut Vec<SoundCue>,
) {
    let world = ctx.world;
    let dt = ctx.dt;

    if c.perched {
        c.vx = 0.0;
        c.vy = 0.0;
        if !ctx.rules.peaceful_creatures {
            for bh in blockheads.iter() {
                if !bh.activity.is_living() {
                    continue;
                }
                let dx = world.shortest_dx(c.x, bh.x).abs();
                let dy = bh.y - c.y;
                if dx <= 2.5 && dy > 0.0 && dy <= 6.5 {
                    c.perched = false;
                    c.provoked_timer = 10.0;
                    break;
                }
            }
        }
        return;
    }

    if let Some((idx, dx, dist)) = nearest_living_bh(world, c, blockheads, 9.0)
        && !ctx.rules.peaceful_creatures
    {
        c.facing = if dx >= 0.0 { 1.0 } else { -1.0 };
        c.vx = c.facing * 2.8;
        if dist <= 1.1 && c.attack_cooldown <= 0.0 {
            c.attack_cooldown = 1.3;
            blockheads[idx].apply_damage(
                c.kind.attack_damage(),
                DamageSource::Creature(CreatureKind::Dropbear),
                ctx.rules,
                events,
                sounds,
            );
        }
    } else if c.wander_timer <= 0.0 {
        c.wander_timer = 2.0;
        c.facing = -c.facing;
        c.vx = c.facing * 1.2;
    }

    move_land_creature(world, c, dt, MoveCapabilities::cave_troll());
}

fn step_scorpion(
    ctx: &CreatureStepContext<'_>,
    c: &mut Creature,
    blockheads: &mut [Blockhead],
    events: &mut Vec<DomainEvent>,
    sounds: &mut Vec<SoundCue>,
) {
    let world = ctx.world;
    let dt = ctx.dt;
    let aggressive = !ctx.rules.peaceful_creatures
        && (ctx.day_brightness < 0.45 || c.provoked_timer > 0.0);

    if aggressive && let Some((idx, dx, dist)) = nearest_living_bh(world, c, blockheads, 10.0) {
        c.facing = if dx >= 0.0 { 1.0 } else { -1.0 };
        c.vx = c.facing * 2.5;
        if dist <= 1.1 && c.attack_cooldown <= 0.0 {
            c.attack_cooldown = 1.4;
            blockheads[idx].apply_damage(
                c.kind.attack_damage(),
                DamageSource::Creature(CreatureKind::Scorpion),
                ctx.rules,
                events,
                sounds,
            );
        }
    } else if c.wander_timer <= 0.0 {
        c.wander_timer = 2.4;
        c.facing = -c.facing;
        c.vx = c.facing * 1.0;
    }

    let caps = MoveCapabilities {
        body_height: 1,
        ..MoveCapabilities::cave_troll()
    };
    move_land_creature(world, c, dt, caps);
}

fn step_cave_troll(
    ctx: &CreatureStepContext<'_>,
    c: &mut Creature,
    blockheads: &mut [Blockhead],
    events: &mut Vec<DomainEvent>,
    sounds: &mut Vec<SoundCue>,
) {
    let world = ctx.world;
    let dt = ctx.dt;
    let caps = MoveCapabilities::cave_troll();
    let cx = c.x.floor() as i32;
    let cy = (c.y - 0.1).floor() as i32;

    // 1. Bright block light flee (block_light >= 11)
    let cur_light = world.block_light_at(cx, cy);
    if cur_light >= 11 {
        let left_light = world.block_light_at(cx - 1, cy);
        let right_light = world.block_light_at(cx + 1, cy);
        let flee_dir = if left_light < right_light {
            -1.0
        } else if right_light < left_light {
            1.0
        } else if let Some(lair) = c.home_lair {
            if world.shortest_dx(c.x, lair.x as f32 + 0.5) >= 0.0 {
                1.0
            } else {
                -1.0
            }
        } else {
            -c.facing
        };
        c.facing = flee_dir;
        c.vx = flee_dir * 2.6;
        settle_creature_on_stairs(world, c, caps);
        c.active_path.clear();
        move_land_creature(world, c, dt, caps);
        return;
    }

    // 2. Acquire nearest living Blockhead within 14 tiles (respecting lair tether <= 18 tiles)
    let troll_within_tether = c
        .home_lair
        .is_none_or(|lair| lair_distance(world, c.x, c.y, lair) <= CAVE_TROLL_LAIR_TETHER_TILES);

    let mut target: Option<(usize, f32)> = None;
    if !ctx.rules.peaceful_creatures && troll_within_tether {
        for (idx, bh) in blockheads.iter().enumerate() {
            if !bh.activity.is_living() {
                continue;
            }
            let btx = bh.x.floor() as i32;
            let bty = (bh.y - 0.1).floor() as i32;
            if world.block_light_at(btx, bty) >= 11 {
                continue;
            }
            if let Some(lair) = c.home_lair
                && lair_distance(world, bh.x, bh.y, lair) > CAVE_TROLL_LAIR_TETHER_TILES
            {
                continue;
            }
            let dx = world.shortest_dx(c.x, bh.x);
            let dy = bh.y - c.y;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist <= CAVE_TROLL_AGGRO_RANGE_TILES
                && target.is_none_or(|(_, best_dist)| dist < best_dist)
            {
                target = Some((idx, dist));
            }
        }
    }

    let repath_y = if !is_standable_for(world, cx, cy, caps)
        && cy > 0
        && world.tile_at(cx, cy - 1).is_stairs()
        && c.y - cy as f32 <= STAIR_BASE_SETTLE_MAX_OFFSET
    {
        cy - 1
    } else {
        cy
    };

    if let Some((idx, dist)) = target {
        if dist <= CAVE_TROLL_MELEE_RANGE_TILES
            && c.attack_cooldown <= 0.0
            && melee_span_clear(world, c, &blockheads[idx], caps)
        {
            c.attack_cooldown = 1.6;
            blockheads[idx].apply_damage(
                c.kind.attack_damage(),
                DamageSource::Creature(CreatureKind::CaveTroll),
                ctx.rules,
                events,
                sounds,
            );
        }

        if c.repath_timer <= 0.0 {
            c.repath_timer = 0.6;
            let bh = &blockheads[idx];
            let gx = bh.x.floor() as i32;
            let gy = (bh.y - 0.1).floor() as i32;
            let new_path = find_path(world, cx, repath_y, gx, gy, 1, caps).unwrap_or_default();
            if new_path.is_empty() {
                settle_creature_on_stairs(world, c, caps);
            }
            c.active_path = new_path;
        }
    } else if let Some(lair) = c.home_lair {
        let dist_lair = lair_distance(world, c.x, c.y, lair);
        let heading_home = c.active_path.last().is_some_and(|step| {
            world.angular_dist(step.x, lair.x) <= 2 && (step.y - lair.y).abs() <= 2
        });
        if dist_lair > 4.0
            && (c.repath_timer <= 0.0
                || (dist_lair > CAVE_TROLL_LAIR_TETHER_TILES && !heading_home))
        {
            c.repath_timer = 1.0;
            let new_path =
                find_path(world, cx, repath_y, lair.x, lair.y, 1, caps).unwrap_or_default();
            if new_path.is_empty() {
                settle_creature_on_stairs(world, c, caps);
            }
            c.active_path = new_path;
        }
    }

    // 3. Follow active path (supports ladders, stairs, and swimming!) or idle patrol
    if let Some(&step) = c.active_path.first() {
        let target_x = step.x as f32 + 0.5;
        let target_y = step.y as f32 + 1.0;
        let dx = world.shortest_dx(c.x, target_x);
        let dy = target_y - c.y;
        let climbing = world.tile_at(cx, cy).is_ladder_or_vine() || world.is_water_at(cx, cy);

        if dx.abs() < 0.25 && dy.abs() < 0.35 {
            c.active_path.remove(0);
            let next_is_stairs = c
                .active_path
                .first()
                .is_some_and(|s| s.mode == TraversalMode::Stairs);
            if step.mode == TraversalMode::Stairs && !next_is_stairs {
                if fits_body_at(
                    world,
                    c.x.floor() as i32,
                    (target_y - 0.1).floor() as i32,
                    caps,
                ) {
                    c.y = target_y;
                }
                c.vy = 0.0;
            }
        } else if step.mode == TraversalMode::Stairs {
            if dx.abs() > 0.05 {
                c.facing = if dx >= 0.0 { 1.0 } else { -1.0 };
            }
            let dist = (dx * dx + dy * dy).sqrt().max(0.001);
            c.vx = (dx / dist) * 2.2;
            c.vy = (dy / dist) * 2.2;
        } else {
            if dx.abs() > 0.05 {
                c.facing = if dx >= 0.0 { 1.0 } else { -1.0 };
                c.vx = c.facing * 2.2;
            } else {
                c.vx = 0.0;
            }
            if climbing {
                c.vy = dy.clamp(-1.0, 1.0) * 2.0;
            }
        }
    } else if c.wander_timer <= 0.0 {
        c.wander_timer = 2.5;
        c.facing = -c.facing;
        c.vx = c.facing * 0.9;
    }

    move_land_creature(world, c, dt, caps);
}

fn nearest_living_bh(
    world: &World,
    c: &Creature,
    blockheads: &[Blockhead],
    max_dist: f32,
) -> Option<(usize, f32, f32)> {
    let mut best: Option<(usize, f32, f32)> = None;
    for (idx, bh) in blockheads.iter().enumerate() {
        if !bh.activity.is_living() {
            continue;
        }
        let dx = world.shortest_dx(c.x, bh.x);
        let dy = bh.y - c.y;
        let dist = (dx * dx + dy * dy).sqrt();
        if dist <= max_dist && best.is_none_or(|(_, _, bd)| dist < bd) {
            best = Some((idx, dx, dist));
        }
    }
    best
}

fn lair_distance(world: &World, x: f32, y: f32, lair: TilePos) -> f32 {
    let dx = world.shortest_dx(x, lair.x as f32 + 0.5);
    let dy = y - (lair.y + 1) as f32;
    (dx * dx + dy * dy).sqrt()
}

fn melee_span_clear(
    world: &World,
    c: &Creature,
    bh: &Blockhead,
    caps: MoveCapabilities,
) -> bool {
    let c_tx = world.wrap_x(c.x.floor() as i32) as i32;
    let bh_tx = world.wrap_x(bh.x.floor() as i32) as i32;
    let c_ty = (c.y - 0.1).floor() as i32;
    let bh_ty = (bh.y - 0.1).floor() as i32;

    let step_dx = world.shortest_dx_i32(c_tx, bh_tx);
    let steps_x = step_dx.abs();
    let dir_x = step_dx.signum();

    let head_ext = if caps.body_height >= 2 { 1 } else { 0 };
    let min_y = c_ty.min(bh_ty) - head_ext;
    let max_y = c_ty.max(bh_ty);

    for step in 0..=steps_x {
        let tx = world.wrap_x(c_tx + dir_x * step) as i32;
        for ty in min_y..=max_y {
            if !is_tile_passable(world, tx, ty, caps) {
                return false;
            }
        }
    }
    true
}

pub(crate) fn settle_creature_on_floating_stair_if_unsupported(
    world: &World,
    c: &mut Creature,
    caps: MoveCapabilities,
) -> bool {
    if !caps.can_use_stairs {
        return false;
    }
    let tx = c.x.floor() as i32;
    let foot_row = (c.y - 0.002).floor() as i32;
    let below_tile = world.tile_at(tx, foot_row + 1);
    if foot_row > 0
        && c.y - foot_row as f32 <= STAIR_BASE_SETTLE_MAX_OFFSET
        && is_tile_passable(world, tx, foot_row + 1, caps)
        && !below_tile.is_platform()
        && !below_tile.is_ladder_or_vine()
        && !below_tile.is_stairs()
        && !world.tile_at(tx, foot_row).is_stairs()
        && world.tile_at(tx, foot_row - 1).is_stairs()
        && fits_body_at(world, tx, foot_row - 1, caps)
    {
        c.y = foot_row as f32;
        c.vx = 0.0;
        c.vy = 0.0;
        return true;
    }
    false
}

fn settle_creature_on_stairs(world: &World, c: &mut Creature, caps: MoveCapabilities) {
    if !caps.can_use_stairs
        || !c
            .active_path
            .first()
            .is_some_and(|step| step.mode == TraversalMode::Stairs)
    {
        return;
    }
    c.vy = 0.0;
    let tx = c.x.floor() as i32;
    let foot_row = (c.y - 0.002).floor() as i32;
    if foot_row > 0
        && c.y - foot_row as f32 <= STAIR_BASE_SETTLE_MAX_OFFSET
        && world.tile_at(tx, foot_row - 1).is_stairs()
        && fits_body_at(world, tx, foot_row - 1, caps)
    {
        c.y = foot_row as f32;
    }
}

fn move_land_creature(world: &World, c: &mut Creature, dt: f32, caps: MoveCapabilities) {
    const MAX_SUBSTEP_DT: f32 = 0.05;
    let steps = if dt <= MAX_SUBSTEP_DT + 1e-5 {
        1
    } else {
        (dt / MAX_SUBSTEP_DT).ceil() as usize
    };
    let sub_dt = dt / steps as f32;
    let max_y = (world.height() as i32 - 2) as f32;
    let half_w = c.kind.hitbox_size().half_w * 0.7;
    let hitbox = c.kind.hitbox_size();

    for _ in 0..steps {
        let cur_x = c.x.floor() as i32;
        let cur_y = (c.y - 0.1).floor() as i32;
        let in_water = world.is_water_at(cur_x, cur_y);
        let on_ladder = world.tile_at(cur_x, cur_y).is_ladder_or_vine();
        let on_stairs_path = caps.can_use_stairs
            && c.active_path
                .first()
                .is_some_and(|step| step.mode == TraversalMode::Stairs);

        let next_x = world.wrap_x_f32(c.x + c.vx * sub_dt);
        let probe_x = if c.vx >= 0.0 {
            world.wrap_x_f32(next_x + half_w).floor() as i32
        } else {
            world.wrap_x_f32(next_x - half_w).floor() as i32
        };

        let fits_horizontal = fits_body_at(world, probe_x, cur_y, caps);

        if fits_horizontal {
            c.x = next_x;
        } else if (!in_water || (c.vy <= 0.0 && !world.is_water_at(probe_x, cur_y - 1)))
            && world.tile_at(probe_x, cur_y).is_solid()
            && fits_body_at(world, probe_x, cur_y - 1, caps)
            && is_tile_passable(world, cur_x, cur_y - caps.body_height.max(1), caps)
        {
            c.x = next_x;
            c.y = cur_y as f32;
            c.vy = 0.0;
        } else {
            c.vx = 0.0;
            settle_creature_on_stairs(world, c, caps);
            c.active_path.clear();
        }

        if in_water || on_ladder {
            let next_y = (c.y + c.vy * sub_dt).clamp(2.0, max_y);
            let check_row = (next_y - 0.1).floor() as i32;
            let tx = c.x.floor() as i32;
            if c.vy < 0.0 {
                let head_tile_y = (next_y - hitbox.height + 0.002).floor() as i32;
                if !is_tile_passable(world, tx, head_tile_y, caps) {
                    c.y = (head_tile_y + 1) as f32 + hitbox.height;
                    c.vy = 0.0;
                    continue;
                }
            }
            if fits_body_at(world, tx, check_row, caps) {
                c.y = next_y;
            } else {
                c.vy = 0.0;
            }
        } else {
            if !on_stairs_path {
                c.vy = (c.vy + 22.0 * sub_dt).clamp(-14.0, 14.0);
            }
            let prev_y = c.y;
            let next_y = (prev_y + c.vy * sub_dt).clamp(2.0, max_y);
            let tx = c.x.floor() as i32;
            if c.vy >= 0.0 {
                let start_row = (prev_y - 0.002).floor() as i32;
                let end_row = next_y.floor() as i32;
                let lo_row = start_row.min(end_row);
                let mut landed = false;
                for row in lo_row..=end_row {
                    let hit_solid = !is_tile_passable(world, tx, row, caps);
                    let stair_floor = caps.can_use_stairs
                        && (world.tile_at(tx, row).is_stairs()
                            || (row > 0 && world.tile_at(tx, row - 1).is_stairs()));
                    let descending_past_row = c.active_path.first().is_some_and(|step| {
                        step.y >= row
                            && match step.mode {
                                TraversalMode::Stairs => true,
                                TraversalMode::Drop
                                | TraversalMode::Ladder
                                | TraversalMode::Swim => {
                                    world.wrap_x(step.x) == world.wrap_x(tx)
                                }
                                _ => false,
                            }
                    });
                    let one_way_floor = world.tile_at(tx, row).is_platform()
                        || world.tile_at(tx, row).is_ladder_or_vine()
                        || stair_floor;
                    let hit_one_way =
                        one_way_floor && !descending_past_row && prev_y <= row as f32 + 0.002;
                    if hit_solid || hit_one_way {
                        c.y = row as f32;
                        c.vy = 0.0;
                        landed = true;
                        break;
                    }
                }
                if !landed {
                    c.y = next_y;
                }
            } else {
                let start_head = (prev_y - hitbox.height + 0.002).floor() as i32;
                let end_head = (next_y - hitbox.height + 0.002).floor() as i32;
                let mut hit_ceiling = false;
                for row in (end_head..=start_head).rev() {
                    if !is_tile_passable(world, tx, row, caps) {
                        c.y = (row + 1) as f32 + hitbox.height;
                        c.vy = 0.0;
                        hit_ceiling = true;
                        break;
                    }
                }
                if !hit_ceiling {
                    c.y = next_y;
                }
            }
        }
    }
}

pub fn species_cap(world: &World, kind: CreatureKind) -> usize {
    let base = match kind {
        CreatureKind::Dodo => 8,
        CreatureKind::Dropbear => 4,
        CreatureKind::Shark => 4,
        CreatureKind::Fish => 12,
        CreatureKind::Scorpion => 5,
        CreatureKind::CaveTroll => 5,
    };
    ((base * world.width()) / 384).max(2)
}

pub fn step_creature_respawns(
    world: &World,
    rules: &CustomRules,
    blockheads: &[Blockhead],
    creatures: &mut Vec<Creature>,
    next_id: &mut u32,
    epoch: u32,
) {
    let kinds = [
        CreatureKind::Dodo,
        CreatureKind::Fish,
        CreatureKind::Dropbear,
        CreatureKind::Shark,
        CreatureKind::Scorpion,
        CreatureKind::CaveTroll,
    ];
    let w = world.width() as i32;

    for (tag, kind) in kinds.into_iter().enumerate() {
        if rules.peaceful_creatures && kind.is_hostile() {
            continue;
        }
        let current = creatures.iter().filter(|c| c.kind == kind).count();
        if current >= species_cap(world, kind) {
            continue;
        }

        let seed = splitmix32(world.seed ^ epoch.wrapping_mul(0x9E37_79B9) ^ (tag as u32 * 97));
        let start_x = (seed as i32).rem_euclid(w);

        let far_from_all_bhs = |cx: f32| -> bool {
            blockheads.iter().all(|bh| {
                !bh.activity.is_living() || world.shortest_dx(bh.x, cx).abs() >= 18.0
            })
        };

        if kind == CreatureKind::CaveTroll {
            if let Some(&lair) = world.troll_lairs.get((seed as usize) % world.troll_lairs.len().max(1)) {
                let cx = lair.x as f32 + 0.5;
                if far_from_all_bhs(cx) && world.block_light_at(lair.x, lair.y) < 6 {
                    creatures.push(Creature::spawn(
                        CreatureId(alloc_id(next_id)),
                        CreatureKind::CaveTroll,
                        cx,
                        (lair.y + 1) as f32,
                        Some(lair),
                    ));
                }
            }
            continue;
        }

        for step in 0..24 {
            let tx = world.wrap_x(start_x + step * 7) as i32;
            let cx = tx as f32 + 0.5;
            if !far_from_all_bhs(cx) {
                continue;
            }
            let biome = world.biome_at(tx);
            let sy = world.origin_surface_y_at(tx);

            let pos = match kind {
                CreatureKind::Dodo if biome == Biome::Temperate && !world.tile_at(tx, sy - 1).is_solid() => {
                    Some((cx, sy as f32))
                }
                CreatureKind::Scorpion if biome == Biome::Desert && !world.tile_at(tx, sy - 1).is_solid() => {
                    Some((cx, sy as f32))
                }
                CreatureKind::Fish if biome == Biome::Ocean && world.is_water_at(tx, world.sea_level_y + 2) => {
                    Some((cx, world.sea_level_y as f32 + 2.5))
                }
                CreatureKind::Shark if biome == Biome::Ocean && world.is_water_at(tx, world.sea_level_y + 4) => {
                    Some((cx, world.sea_level_y as f32 + 4.5))
                }
                CreatureKind::Dropbear => {
                    (3..=7).find_map(|dy| {
                        let ty = sy - dy;
                        if matches!(
                            world.tile_at(tx, ty),
                            TileId::Leaves | TileId::AppleLeaves | TileId::PineLeaves
                        ) {
                            Some((cx, ty as f32 + 0.9))
                        } else {
                            None
                        }
                    })
                }
                _ => None,
            };

            if let Some((px, py)) = pos {
                creatures.push(Creature::spawn(
                    CreatureId(alloc_id(next_id)),
                    kind,
                    px,
                    py,
                    None,
                ));
                break;
            }
        }
    }
}

fn alloc_id(next_id: &mut u32) -> u32 {
    let id = *next_id;
    *next_id = next_id.wrapping_add(1);
    id
}
