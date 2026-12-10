use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use serde::{Deserialize, Serialize};

use crate::ids::TileId;
use crate::world::World;

const MAX_EXPANDED: usize = 1200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TraversalMode {
    Walk,
    StepUp,
    Drop,
    Ladder,
    Stairs,
    Swim,
    Boat,
    Elevator,
    Rail,
    Fly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathStep {
    pub x: i32,
    pub y: i32,
    pub mode: TraversalMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoveCapabilities {
    pub can_open_doors: bool,
    pub can_climb_ladders: bool,
    pub can_swim: bool,
    pub can_use_stairs: bool,
    pub can_drop_tiles: i32,
    pub body_height: i32,
    pub in_boat: bool,
    pub on_rail: bool,
    pub can_use_elevator: bool,
    pub jetpack_flying: bool,
}

impl MoveCapabilities {
    pub const fn blockhead_default() -> Self {
        Self {
            can_open_doors: true,
            can_climb_ladders: true,
            can_swim: true,
            can_use_stairs: true,
            can_drop_tiles: 3,
            body_height: 2,
            in_boat: false,
            on_rail: false,
            can_use_elevator: true,
            jetpack_flying: false,
        }
    }

    pub const fn cave_troll() -> Self {
        Self {
            can_open_doors: false,
            can_climb_ladders: true,
            can_swim: true,
            can_use_stairs: true,
            can_drop_tiles: 3,
            body_height: 2,
            in_boat: false,
            on_rail: false,
            can_use_elevator: false,
            jetpack_flying: false,
        }
    }
}

pub fn is_tile_passable(world: &World, x: i32, y: i32, caps: MoveCapabilities) -> bool {
    if y < 1 || y >= world.height() as i32 - 1 {
        return false;
    }
    let tile = world.tile_at(x, y);
    if tile.is_door_or_trapdoor() {
        return caps.can_open_doors;
    }
    !tile.is_solid()
}

pub fn fits_body_at(world: &World, x: i32, y: i32, caps: MoveCapabilities) -> bool {
    if !is_tile_passable(world, x, y, caps) {
        return false;
    }
    if caps.body_height >= 2 && !is_tile_passable(world, x, y - 1, caps) {
        return false;
    }
    true
}

fn cell_in_solid(world: &World, x: i32, y: i32, caps: MoveCapabilities) -> bool {
    world.tile_at(x, y).is_solid()
        || (caps.body_height >= 2 && world.tile_at(x, y - 1).is_solid())
}

pub(crate) fn fits_elevator_step(world: &World, x: i32, y: i32, caps: MoveCapabilities) -> bool {
    if y < 2 || y >= world.height() as i32 - 1 {
        return false;
    }
    let feet_ok = world.elevator_powered_at(x, y) || is_tile_passable(world, x, y, caps);
    let head_ok = caps.body_height < 2
        || world.elevator_powered_at(x, y - 1)
        || is_tile_passable(world, x, y - 1, caps);
    feet_ok && head_ok
}

const fn is_climbable_for(tile: TileId, caps: MoveCapabilities) -> bool {
    tile.is_ladder_or_vine() || (caps.can_use_elevator && tile.is_elevator_tile())
}

pub fn is_supported_at(world: &World, x: i32, y: i32, caps: MoveCapabilities) -> bool {
    let max_y = (world.height() as i32).saturating_sub(1);
    if y < 0 || y >= max_y {
        return false;
    }
    let below = world.tile_at(x, y + 1);
    if below.is_solid()
        || below.is_stairs()
        || below.is_platform()
        || (caps.can_open_doors && below.is_trapdoor())
    {
        return true;
    }
    if caps.can_climb_ladders
        && (is_climbable_for(world.tile_at(x, y), caps) || is_climbable_for(below, caps))
    {
        return true;
    }
    if caps.can_swim && world.is_water_at(x, y) {
        return true;
    }
    if caps.on_rail && world.rail_at(x, y).is_some() {
        return true;
    }
    if caps.can_use_elevator && world.elevator_powered_at(x, y) {
        return true;
    }
    caps.jetpack_flying
}

pub fn is_standable_for(world: &World, x: i32, y: i32, caps: MoveCapabilities) -> bool {
    fits_body_at(world, x, y, caps) && is_supported_at(world, x, y, caps)
}

pub fn within_reach(world: &World, px: i32, py: i32, tx: i32, ty: i32, reach: i32) -> bool {
    let r = reach.max(0) as u32;
    let max_dy = if r == 0 { 0 } else { r.saturating_add(1) };
    world.shortest_dx_i32(px, tx).unsigned_abs() <= r && ty.abs_diff(py) <= max_dy
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Node {
    f_score: i32,
    g_score: i32,
    x: i32,
    y: i32,
}

impl Ord for Node {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .f_score
            .cmp(&self.f_score)
            .then_with(|| other.g_score.cmp(&self.g_score))
            .then_with(|| other.y.cmp(&self.y))
            .then_with(|| other.x.cmp(&self.x))
    }
}

impl PartialOrd for Node {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub fn find_path(
    world: &World,
    start_x: i32,
    start_y: i32,
    goal_x: i32,
    goal_y: i32,
    reach: i32,
    caps: MoveCapabilities,
) -> Option<Vec<PathStep>> {
    let h = world.height() as i32;
    if h < 4 {
        return None;
    }

    let sx = world.wrap_x(start_x) as i32;
    let gx = world.wrap_x(goal_x) as i32;
    let sy = start_y.clamp(1, h - 2);
    let gy = goal_y.clamp(1, h - 2);

    if !cell_in_solid(world, sx, sy, caps) && within_reach(world, sx, sy, gx, gy, reach) {
        return Some(Vec::new());
    }

    let heuristic = |x: i32, y: i32| -> i32 {
        let dx = world.shortest_dx_i32(x, gx).abs();
        let dy = (gy - y).abs();
        if caps.on_rail {
            dx * 4
        } else {
            dx * 6 + dy * 4
        }
    };

    let mut open = BinaryHeap::new();
    let mut g_scores: HashMap<(i32, i32), i32> = HashMap::new();
    let mut came_from: CameFromMap = HashMap::new();

    let h0 = heuristic(sx, sy);
    g_scores.insert((sx, sy), 0);
    open.push(Node {
        f_score: h0,
        g_score: 0,
        x: sx,
        y: sy,
    });

    let mut expanded = 0_usize;
    let mut best_closest: Option<((i32, i32), i32)> = None;
    let mut nbr_buf = Vec::with_capacity(16);

    while let Some(cur) = open.pop() {
        let key = (cur.x, cur.y);
        if cur.g_score > g_scores.get(&key).copied().unwrap_or(i32::MAX) {
            continue;
        }
        let cur_in_solid = cell_in_solid(world, cur.x, cur.y, caps);
        if !cur_in_solid && within_reach(world, cur.x, cur.y, gx, gy, reach) {
            return Some(reconstruct_path(&came_from, (sx, sy), key));
        }

        expanded += 1;
        if expanded > MAX_EXPANDED {
            break;
        }

        if key != (sx, sy) && !cur_in_solid {
            let d = heuristic(cur.x, cur.y);
            if d < h0 && best_closest.is_none_or(|(_, best_d)| d < best_d) {
                best_closest = Some((key, d));
            }
        }

        nbr_buf.clear();
        expand_neighbors(world, cur.x, cur.y, caps, &mut nbr_buf);

        for &(nx, ny, mode, cost) in &nbr_buf {
            let tentative_g = cur.g_score.saturating_add(cost);
            let nkey = (nx, ny);
            if tentative_g < g_scores.get(&nkey).copied().unwrap_or(i32::MAX) {
                g_scores.insert(nkey, tentative_g);
                came_from.insert(nkey, (key, mode));
                open.push(Node {
                    f_score: tentative_g.saturating_add(heuristic(nx, ny)),
                    g_score: tentative_g,
                    x: nx,
                    y: ny,
                });
            }
        }
    }

    best_closest.map(|(target, _)| reconstruct_path(&came_from, (sx, sy), target))
}

fn expand_neighbors(
    world: &World,
    x: i32,
    y: i32,
    caps: MoveCapabilities,
    out: &mut Vec<(i32, i32, TraversalMode, i32)>,
) {
    let h = world.height() as i32;

    // 1. Jetpack flight
    if caps.jetpack_flying {
        for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let nx = world.wrap_x(x + dx) as i32;
            let ny = y + dy;
            if ny >= 2 && ny < h - 1 && fits_body_at(world, nx, ny, caps) {
                out.push((nx, ny, TraversalMode::Fly, 8));
            }
        }
        return;
    }

    // 2. Boat mode
    if caps.in_boat {
        for dx in [-1_i32, 1_i32] {
            let nx = world.wrap_x(x + dx) as i32;
            if world.is_water_at(nx, y)
                && !world.is_water_at(nx, y - 1)
                && fits_body_at(world, nx, y, caps)
            {
                out.push((nx, y, TraversalMode::Boat, 6));
            }
        }
        return;
    }

    // 3. Rail mode
    if caps.on_rail {
        for dx in [-1_i32, 1_i32] {
            let nx = world.wrap_x(x + dx) as i32;
            for dy in [0, -1, 1] {
                let ny = y + dy;
                if ny >= 2
                    && ny < h - 1
                    && world.rail_at(nx, ny).is_some()
                    && fits_body_at(world, nx, ny, caps)
                {
                    out.push((nx, ny, TraversalMode::Rail, 4));
                }
            }
        }
        return;
    }

    // 4. Electric Elevator (supports concealed shafts behind solid foreground blocks + top/bottom exits)
    if caps.can_use_elevator {
        let cur_elev = world.elevator_powered_at(x, y);
        for dy in [-1_i32, 1_i32] {
            let ny = y + dy;
            if ny < 2 || ny >= h - 1 {
                continue;
            }
            let next_elev = world.elevator_powered_at(x, ny);
            let can_enter = next_elev && fits_elevator_step(world, x, ny, caps);
            let can_exit_top = cur_elev && dy == -1 && fits_body_at(world, x, ny, caps);
            let can_exit_bottom = cur_elev && dy == 1 && is_standable_for(world, x, ny, caps);
            if can_enter || can_exit_top || can_exit_bottom {
                out.push((x, ny, TraversalMode::Elevator, 5));
            }
        }
    }

    // Concealed elevator slabs only permit vertical elevator transit until the body clears solid rock.
    if cell_in_solid(world, x, y, caps) {
        return;
    }

    // 5. Ladders & Vines (plus unpowered elevator shaft fallback ONLY when can_use_elevator)
    if caps.can_climb_ladders {
        let cur_tile = world.tile_at(x, y);
        let up_tile = world.tile_at(x, y - 1);
        let down_tile = world.tile_at(x, y + 1);

        let can_up = is_climbable_for(cur_tile, caps)
            || is_climbable_for(up_tile, caps)
            || (caps.can_open_doors
                && cur_tile.is_trapdoor()
                && is_climbable_for(down_tile, caps));
        if y > 2 && can_up && fits_body_at(world, x, y - 1, caps) {
            out.push((x, y - 1, TraversalMode::Ladder, 12));
        }

        let can_down = is_climbable_for(cur_tile, caps)
            || is_climbable_for(down_tile, caps)
            || (caps.can_open_doors && down_tile.is_trapdoor());
        if y + 1 < h - 1 && can_down && is_standable_for(world, x, y + 1, caps) {
            out.push((x, y + 1, TraversalMode::Ladder, 12));
        }
    }

    // 6. 2D Swimming & shore climb-out
    if caps.can_swim && world.is_water_at(x, y) {
        for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let nx = world.wrap_x(x + dx) as i32;
            let ny = y + dy;
            if ny < 2 || ny >= h - 1 || !fits_body_at(world, nx, ny, caps) {
                continue;
            }
            if world.is_water_at(nx, ny) || (dx == 0 && dy == -1) {
                out.push((nx, ny, TraversalMode::Swim, 16));
            }
        }
        // Shore climb-out
        for dx in [-1_i32, 1_i32] {
            let nx = world.wrap_x(x + dx) as i32;
            let step_ledge_allowed =
                caps.can_open_doors || !world.tile_at(nx, y).is_door_or_trapdoor();
            if y > 2
                && step_ledge_allowed
                && !world.is_water_at(nx, y - 1)
                && is_tile_passable(world, x, y - 1, caps)
                && (caps.body_height < 2 || is_tile_passable(world, x, y - 2, caps))
                && is_standable_for(world, nx, y - 1, caps)
            {
                out.push((nx, y - 1, TraversalMode::StepUp, 18));
            }
        }
    }

    // 7. Horizontal walk, stairs, 1-block step-up, entering water, and controlled drops
    let cur_is_stairs = world.tile_at(x, y).is_stairs();
    for dx in [-1_i32, 1_i32] {
        let nx = world.wrap_x(x + dx) as i32;
        let step_ledge_allowed =
            caps.can_open_doors || !world.tile_at(nx, y).is_door_or_trapdoor();

        // Enter water
        if caps.can_swim && world.is_water_at(nx, y) && fits_body_at(world, nx, y, caps) {
            out.push((nx, y, TraversalMode::Swim, 14));
        }

        // Flat walk
        if is_standable_for(world, nx, y, caps) {
            out.push((nx, y, TraversalMode::Walk, 10));
        }

        // Diagonal stairs up
        let up_is_stairs = world.tile_at(nx, y - 1).is_stairs();
        if caps.can_use_stairs
            && y > 2
            && step_ledge_allowed
            && (cur_is_stairs || up_is_stairs)
            && (caps.body_height < 2 || is_tile_passable(world, x, y - 2, caps))
            && if up_is_stairs {
                fits_body_at(world, nx, y - 1, caps)
            } else {
                is_standable_for(world, nx, y - 1, caps)
            }
        {
            out.push((nx, y - 1, TraversalMode::Stairs, 11));
        }

        // Diagonal stairs down
        let down_is_stairs = world.tile_at(nx, y + 1).is_stairs();
        if caps.can_use_stairs
            && y + 1 < h - 1
            && (cur_is_stairs || down_is_stairs)
            && fits_body_at(world, nx, y, caps)
            && if down_is_stairs {
                fits_body_at(world, nx, y + 1, caps)
            } else {
                is_standable_for(world, nx, y + 1, caps)
            }
        {
            out.push((nx, y + 1, TraversalMode::Stairs, 11));
        }

        // 1-block step-up with headroom and non-door ledge check
        if y > 2
            && step_ledge_allowed
            && (caps.body_height < 2 || is_tile_passable(world, x, y - 2, caps))
            && is_standable_for(world, nx, y - 1, caps)
        {
            out.push((nx, y - 1, TraversalMode::StepUp, 15));
        }

        // Controlled drops (1..=can_drop_tiles)
        if fits_body_at(world, nx, y, caps) {
            for drop in 1..=caps.can_drop_tiles.max(0) {
                let ny = y + drop;
                if ny >= h - 1 {
                    break;
                }
                if !is_tile_passable(world, nx, ny, caps) {
                    break;
                }
                if is_standable_for(world, nx, ny, caps) {
                    let mode = if world.is_water_at(nx, ny) {
                        TraversalMode::Swim
                    } else {
                        TraversalMode::Drop
                    };
                    out.push((nx, ny, mode, 10 + drop * 3));
                    break;
                }
            }
        }
    }
}

type CameFromMap = HashMap<(i32, i32), ((i32, i32), TraversalMode)>;

fn reconstruct_path(
    came_from: &CameFromMap,
    start: (i32, i32),
    mut cur: (i32, i32),
) -> Vec<PathStep> {
    let mut rev = Vec::new();
    while cur != start {
        let Some(&(prev, mode)) = came_from.get(&cur) else {
            break;
        };
        rev.push(PathStep {
            x: cur.0,
            y: cur.1,
            mode,
        });
        cur = prev;
        if rev.len() > MAX_EXPANDED + 1 {
            break;
        }
    }
    rev.reverse();
    rev
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::TileId;
    use crate::rules::{CustomRules, WorldSize};
    use crate::world::fluid::MAX_FLUID;

    #[test]
    fn wrapped_astar_handles_stairs_doors_swim_wrap_fallback_and_oob() {
        let mut rules = CustomRules::standard();
        rules.world_size = WorldSize::Quarter;
        let mut world = World::generate(12, &rules);
        let w = world.width() as i32;
        let sy = world.origin_surface_y_at(0);

        // Flatten a test corridor wrapping across x = w - 1 <-> 0
        for dx in -8..=8 {
            let tx = world.wrap_x(dx) as i32;
            for dy in -6..=0 {
                world.set_tile(tx, sy + dy, TileId::Air);
                if let Some(idx) = world.tile_index(tx, sy + dy) {
                    world.fluid_level[idx] = 0;
                    world.frozen_fluid[idx] = 0;
                }
            }
            world.set_tile(tx, sy + 1, TileId::Stone);
        }

        // Put a closed WoodDoor at x = 0: Blockhead passes, Cave Troll blocked!
        world.set_tile(0, sy, TileId::WoodDoor);
        world.set_tile(0, sy - 1, TileId::WoodDoor);
        world.set_tile(0, sy - 2, TileId::Stone);
        world.set_tile(0, sy - 3, TileId::Stone);
        world.set_tile(0, sy - 4, TileId::Stone);

        let bh_path = find_path(&world, w - 2, sy, 2, sy, 0, MoveCapabilities::blockhead_default());
        assert!(bh_path.is_some());
        let bh_steps = bh_path.expect("bh passes door across wrap seam");
        assert_eq!(bh_steps.last().map(|s| (s.x, s.y)), Some((2, sy)));

        let troll_path = find_path(&world, w - 2, sy, 2, sy, 0, MoveCapabilities::cave_troll());
        if let Some(steps) = troll_path {
            assert!(
                steps.iter().all(|s| s.x != 0),
                "cave troll must not cross closed WoodDoor"
            );
        }

        // Diagonal stairs test
        let sx = 40;
        let s_sy = world.origin_surface_y_at(sx);
        for dx in 0..=6 {
            for dy in -5..=1 {
                world.set_tile(sx + dx, s_sy + dy, TileId::Air);
            }
            world.set_tile(sx + dx, s_sy + 2, TileId::Stone);
        }
        world.set_tile(sx + 2, s_sy + 1, TileId::Stairs);
        world.set_tile(sx + 3, s_sy, TileId::Stairs);
        world.set_tile(sx + 4, s_sy, TileId::Stone);
        let stair_path = find_path(
            &world,
            sx + 1,
            s_sy + 1,
            sx + 4,
            s_sy - 1,
            0,
            MoveCapabilities::blockhead_default(),
        )
        .expect("path up stairs");
        assert!(stair_path.iter().any(|s| s.mode == TraversalMode::Stairs));

        // 2D Water swim + shore climb-out test
        let wx = 60;
        let w_sy = world.origin_surface_y_at(wx);
        for dx in 0..=6 {
            for dy in -2..=3 {
                world.set_tile(wx + dx, w_sy + dy, TileId::Air);
            }
            world.set_tile(wx + dx, w_sy + 4, TileId::Stone);
        }
        world.set_tile(wx, w_sy + 1, TileId::Stone);
        world.set_tile(wx + 6, w_sy + 1, TileId::Stone);
        for dx in 1..=5 {
            for dy in 1..=3 {
                world.set_tile(wx + dx, w_sy + dy, TileId::Water);
                if let Some(idx) = world.tile_index(wx + dx, w_sy + dy) {
                    world.fluid_level[idx] = MAX_FLUID;
                }
            }
        }
        let swim_path = find_path(
            &world,
            wx,
            w_sy,
            wx + 6,
            w_sy,
            0,
            MoveCapabilities::blockhead_default(),
        )
        .expect("swim across basin and climb onto shore");
        assert!(swim_path.iter().any(|s| s.mode == TraversalMode::Swim));
        assert_eq!(swim_path.last().map(|s| (s.x, s.y)), Some((wx + 6, w_sy)));

        // OOB panic-freedom across extreme i32 coordinates
        let _ = find_path(
            &world,
            -99_999,
            i32::MIN,
            99_999,
            i32::MAX,
            0,
            MoveCapabilities::blockhead_default(),
        );
        let _ = find_path(
            &world,
            0,
            -1000,
            0,
            world.height() as i32 + 500,
            0,
            MoveCapabilities::blockhead_default(),
        );
    }

    #[test]
    fn extreme_i32_bounds_and_on_rail_mode_never_panic_or_leak() {
        let mut rules = CustomRules::standard();
        rules.world_size = WorldSize::Quarter;
        let mut world = World::generate(27, &rules);
        let sy = world.origin_surface_y_at(10);
        let open_y0 = world.origin_surface_y_at(0) - 1;
        let bh_caps = MoveCapabilities::blockhead_default();

        assert!(!cell_in_solid(&world, 0, open_y0, bh_caps));
        assert_eq!(find_path(&world, 0, open_y0, 10, sy, i32::MAX, bh_caps), Some(Vec::new()));
        assert!(!within_reach(&world, 0, 50, 0, i32::MIN, 2));
        let _ = within_reach(&world, i32::MIN, 50, i32::MAX, 50, 2);
        assert!(within_reach(&world, 0, 50, 0, 50, i32::MAX));
        assert!(!within_reach(&world, 0, i32::MAX, 0, i32::MIN, i32::MIN));
        let d = world.shortest_dx_i32(i32::MIN, i32::MAX);
        assert!(d.abs() <= (world.width() as i32) / 2);
        assert!(!is_supported_at(&world, 0, i32::MAX, bh_caps));
        assert!(!is_supported_at(&world, 0, i32::MIN, bh_caps));

        // Flat stone corridor with zero rail tiles: on_rail must not leak walking transitions.
        for dx in 0..=8 {
            world.set_tile(10 + dx, sy, TileId::Stone);
            world.set_tile(10 + dx, sy - 1, TileId::Air);
            world.set_tile(10 + dx, sy - 2, TileId::Air);
        }
        let rail_caps = MoveCapabilities {
            on_rail: true,
            ..bh_caps
        };
        assert_eq!(find_path(&world, 10, sy - 1, 14, sy - 1, 0, rail_caps), None);
    }

    #[test]
    fn within_reach_zero_requires_exact_tile_and_ladder_climbs_through_trapdoor_cap() {
        let mut rules = CustomRules::standard();
        rules.world_size = WorldSize::Quarter;
        let mut world = World::generate(29, &rules);
        let sy = 54_i32;
        let shaft_x = 28_i32;

        // reach == 0 requires exact (dx == 0, dy == 0); reach > 0 preserves +1 head reach.
        assert!(within_reach(&world, shaft_x, sy - 1, shaft_x, sy - 1, 0));
        assert!(!within_reach(&world, shaft_x, sy, shaft_x, sy - 1, 0));
        assert!(!within_reach(&world, shaft_x, sy - 2, shaft_x, sy - 1, 0));
        assert!(within_reach(&world, shaft_x, sy + 1, shaft_x, sy - 1, 1));
        assert!(within_reach(&world, shaft_x, sy + 2, shaft_x, sy - 1, 2));

        // 1-wide shaft with Trapdoor cap over Ladder rungs.
        for x in 25..=31 {
            for y in (sy - 4)..=(sy + 4) {
                world.edit_tile(x, y, TileId::Air);
            }
            world.edit_tile(x, sy, TileId::Stone);
            world.edit_tile(x, sy + 3, TileId::Stone);
        }
        for y in (sy + 1)..=(sy + 2) {
            world.edit_tile(shaft_x - 1, y, TileId::Stone);
            world.edit_tile(shaft_x + 3, y, TileId::Stone);
        }
        world.edit_tile(shaft_x, sy, TileId::Trapdoor);
        world.edit_tile(shaft_x, sy + 1, TileId::Ladder);
        world.edit_tile(shaft_x, sy + 2, TileId::Ladder);

        let bh_caps = MoveCapabilities::blockhead_default();
        assert!(is_standable_for(&world, shaft_x, sy - 1, bh_caps));
        let path = find_path(&world, shaft_x + 2, sy + 2, shaft_x, sy - 1, 0, bh_caps)
            .expect("blockhead climbs ladder shaft onto top of Trapdoor");
        assert_eq!(
            path.last().copied(),
            Some(PathStep {
                x: shaft_x,
                y: sy - 1,
                mode: TraversalMode::Ladder,
            })
        );

        let troll_caps = MoveCapabilities::cave_troll();
        if let Some(troll_path) = find_path(&world, shaft_x + 2, sy + 2, shaft_x, sy - 1, 0, troll_caps) {
            assert!(
                troll_path.iter().all(|s| s.y > sy),
                "cave troll must not climb through Trapdoor cap: {troll_path:?}"
            );
        }
    }
}
