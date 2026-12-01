use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use crate::types::{WORLD_H, WORLD_W};
use crate::world::{World, shortest_dx, wrap_x};

const MAX_EXPANDED: usize = 900;

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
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
    }
}

impl PartialOrd for Node {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Finds a standable path from `(start_x, start_y)` to any tile within `reach`
/// Chebyshev distance of `(goal_x, goal_y)` on the spherical wrapped world.
pub fn find_path(
    world: &World,
    start_x: i32,
    start_y: i32,
    goal_x: i32,
    goal_y: i32,
    reach: i32,
) -> Option<Vec<(i32, i32)>> {
    let sx = wrap_x(start_x) as i32;
    let sy = start_y.clamp(1, WORLD_H as i32 - 2);
    let gx = wrap_x(goal_x) as i32;
    let gy = goal_y.clamp(1, WORLD_H as i32 - 2);

    if within_reach(sx, sy, gx, gy, reach) {
        return Some(Vec::new());
    }

    let mut open = BinaryHeap::new();
    let mut came_from: HashMap<(i32, i32), (i32, i32)> = HashMap::new();
    let mut best_g: HashMap<(i32, i32), i32> = HashMap::new();

    let h0 = heuristic(sx, sy, gx, gy);
    best_g.insert((sx, sy), 0);
    open.push(Node {
        f_score: h0,
        g_score: 0,
        x: sx,
        y: sy,
    });

    let mut expanded = 0;
    let mut best_fallback: Option<((i32, i32), i32)> = None;

    while let Some(cur) = open.pop() {
        if within_reach(cur.x, cur.y, gx, gy, reach) {
            return Some(reconstruct_path(&came_from, (sx, sy), (cur.x, cur.y)));
        }

        if let Some(&recorded) = best_g.get(&(cur.x, cur.y))
            && cur.g_score > recorded
        {
            continue;
        }

        expanded += 1;
        if expanded > MAX_EXPANDED {
            break;
        }

        let d = heuristic(cur.x, cur.y, gx, gy);
        if best_fallback.is_none_or(|(_, best_d)| d < best_d) {
            best_fallback = Some(((cur.x, cur.y), d));
        }

        for (nx, ny, step_cost) in neighbors(world, cur.x, cur.y) {
            let tentative_g = cur.g_score + step_cost;
            if best_g.get(&(nx, ny)).is_some_and(|&prev| prev <= tentative_g) {
                continue;
            }
            best_g.insert((nx, ny), tentative_g);
            came_from.insert((nx, ny), (cur.x, cur.y));
            open.push(Node {
                f_score: tentative_g + heuristic(nx, ny, gx, gy),
                g_score: tentative_g,
                x: nx,
                y: ny,
            });
        }
    }

    // If unreachable within budget, still walk as close as possible so the Blockhead approaches.
    if let Some((closest, best_d)) = best_fallback
        && best_d < h0
    {
        return Some(reconstruct_path(&came_from, (sx, sy), closest));
    }

    None
}

pub fn within_reach(px: i32, py: i32, tx: i32, ty: i32, reach: i32) -> bool {
    let dx = shortest_dx(px as f32, tx as f32).abs().round() as i32;
    let dy = (ty - py).abs();
    dx <= reach && dy <= reach + 1
}

fn heuristic(x: i32, y: i32, gx: i32, gy: i32) -> i32 {
    let dx = shortest_dx(x as f32, gx as f32).abs().round() as i32;
    let dy = (gy - y).abs();
    (dx + dy) * 10
}

fn neighbors(world: &World, x: i32, y: i32) -> Vec<(i32, i32, i32)> {
    let mut out = Vec::with_capacity(8);

    // Climb up/down ladders
    if (world.tile_at(x, y).is_climbable() || world.tile_at(x, y - 1).is_climbable())
        && y > 2
        && !world.tile_at(x, y - 2).is_solid()
        && !world.tile_at(x, y - 1).is_solid()
    {
        out.push((x, y - 1, 12));
    }
    if y + 1 < WORLD_H as i32 - 1
        && (world.tile_at(x, y).is_climbable() || world.tile_at(x, y + 1).is_climbable())
        && !world.tile_at(x, y + 1).is_solid()
    {
        out.push((x, y + 1, 12));
    }

    for dx in [-1_i32, 1] {
        let nx = wrap_x(x + dx) as i32;

        // 1. Flat step
        if world.is_standable(nx, y) {
            out.push((nx, y, 10));
            continue;
        }

        // 2. Step up 1-block ledge (requires headroom above current position)
        if y > 2
            && !world.tile_at(x, y - 2).is_solid()
            && world.is_standable(nx, y - 1)
        {
            out.push((nx, y - 1, 15));
            continue;
        }

        // 3. Step down up to 3 blocks safely
        if !world.tile_at(nx, y).is_solid() && !world.tile_at(nx, y - 1).is_solid() {
            for drop in 1..=3 {
                let ny = y + drop;
                if ny >= WORLD_H as i32 - 1 {
                    break;
                }
                if world.tile_at(nx, ny).is_solid() {
                    break;
                }
                if world.is_standable(nx, ny) {
                    out.push((nx, ny, 10 + drop * 3));
                    break;
                }
            }
        }
    }

    out
}

fn reconstruct_path(
    came_from: &HashMap<(i32, i32), (i32, i32)>,
    start: (i32, i32),
    mut cur: (i32, i32),
) -> Vec<(i32, i32)> {
    let mut path = Vec::new();
    while cur != start {
        path.push(cur);
        let Some(&prev) = came_from.get(&cur) else {
            break;
        };
        cur = prev;
        if path.len() > WORLD_W {
            break;
        }
    }
    path.reverse();
    path
}
