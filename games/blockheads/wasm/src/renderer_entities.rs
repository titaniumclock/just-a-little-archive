use game_blockheads_core::entities::{ActivityState, Blockhead, QueuedAction};
use game_blockheads_core::ids::{CreatureKind, TilePos};
use game_blockheads_core::power::{MAX_JETPACK_FUEL, VehicleKind, VehicleSpec};
use game_blockheads_core::sim::Simulation;

use crate::atlas::{
    AtlasCell, cell_for_creature, cell_for_equipment, cell_for_tool, cell_for_vehicle, uv_for_cell,
};
use crate::renderer::{
    CameraView, DrawBatch, QuadSpec, RenderFrameParams, ScreenRect, VisibleBounds,
};

pub fn push_entities_layer(
    batch: &mut DrawBatch,
    sim: &Simulation,
    cam: &CameraView,
    bounds: VisibleBounds,
    params: &RenderFrameParams,
) {
    push_creatures(batch, sim, cam, bounds, params);
    push_vehicles(batch, sim, cam, bounds, params);
    push_blockheads(batch, sim, cam, bounds, params);
}

pub fn push_overlays_layer(
    batch: &mut DrawBatch,
    sim: &Simulation,
    cam: &CameraView,
    bounds: VisibleBounds,
    params: &RenderFrameParams,
) {
    push_action_queues_and_mining(batch, sim, cam, bounds);
    push_station_progress_bars(batch, sim, cam, bounds);
    push_dropped_loot(batch, sim, cam, bounds, params);
    push_particles(batch, sim, cam, bounds);
}

fn push_creatures(
    batch: &mut DrawBatch,
    sim: &Simulation,
    cam: &CameraView,
    bounds: VisibleBounds,
    params: &RenderFrameParams,
) {
    let world = sim.world();
    let tile_px = cam.tile_px;

    for c in sim.creatures() {
        let rel_x = world.shortest_dx(cam.camera_x, c.x);
        if rel_x.abs() > bounds.half_cols as f32 + 2.0 {
            continue;
        }
        let (cx, fy) = cam.world_to_px(world, c.x, c.y);
        let light = world.light_rgb_at(
            c.x.floor() as i32,
            (c.y - 0.5).floor() as i32,
            params.day_brightness,
        );
        let col = if c.hurt_flash > 0.0 {
            [1.0, 0.42, 0.42, 1.0]
        } else {
            [light[0], light[1], light[2], 1.0]
        };
        let bob = if params.reduced_motion {
            0.0
        } else {
            (params.tick_accum * 4.2 + c.id.0 as f32 * 1.7).sin().abs() * tile_px * 0.05
        };
        let walking = c.vx.abs() > 0.25
            && !params.reduced_motion
            && ((params.tick_accum * 6.0 + c.id.0 as f32).sin() > 0.0);
        let flip = c.facing < 0.0;

        if c.kind == CreatureKind::CaveTroll {
            let w = tile_px * 1.25;
            let half_h = tile_px * 0.94;
            let upper_uv = maybe_flip(uv_for_cell(AtlasCell::CreatureCaveTrollUpper), flip);
            let lower_uv = maybe_flip(uv_for_cell(AtlasCell::CreatureCaveTrollLower), flip);
            batch.push_quad(
                QuadSpec {
                    rect: ScreenRect {
                        x: cx - w * 0.5,
                        y: fy - half_h * 2.0 - bob,
                        w,
                        h: half_h,
                    },
                    uv: upper_uv,
                },
                col,
            );
            batch.push_quad(
                QuadSpec {
                    rect: ScreenRect {
                        x: cx - w * 0.5,
                        y: fy - half_h - bob,
                        w,
                        h: half_h,
                    },
                    uv: lower_uv,
                },
                col,
            );
            if c.hp < c.kind.max_hp() {
                push_mini_bar(
                    batch,
                    cx,
                    fy - half_h * 2.0 - tile_px * 0.22,
                    tile_px * 1.05,
                    (c.hp / c.kind.max_hp()).clamp(0.0, 1.0),
                    [0.92, 0.28, 0.28, 1.0],
                );
            }
            continue;
        }

        let cell = cell_for_creature(c.kind, walking, c.perched);
        let uv = maybe_flip(uv_for_cell(cell), flip);
        let (w, h) = match c.kind {
            CreatureKind::Dodo => (tile_px * 0.94, tile_px * 0.94),
            CreatureKind::Dropbear => (tile_px * 0.96, tile_px * 0.96),
            CreatureKind::Scorpion => (tile_px * 0.98, tile_px * 0.72),
            CreatureKind::Fish => (tile_px * 0.74, tile_px * 0.58),
            CreatureKind::Shark => (tile_px * 1.60, tile_px * 0.88),
            CreatureKind::CaveTroll => (tile_px, tile_px),
        };
        batch.push_quad(
            QuadSpec {
                rect: ScreenRect {
                    x: cx - w * 0.5,
                    y: fy - h - bob,
                    w,
                    h,
                },
                uv,
            },
            col,
        );

        if c.hp < c.kind.max_hp() {
            push_mini_bar(
                batch,
                cx,
                fy - h - tile_px * 0.18,
                tile_px * 0.85,
                (c.hp / c.kind.max_hp()).clamp(0.0, 1.0),
                [0.92, 0.28, 0.28, 1.0],
            );
        }
    }
}

fn push_vehicles(
    batch: &mut DrawBatch,
    sim: &Simulation,
    cam: &CameraView,
    bounds: VisibleBounds,
    params: &RenderFrameParams,
) {
    let world = sim.world();
    let tile_px = cam.tile_px;

    for v in &sim.transport().vehicles {
        let rel_x = world.shortest_dx(cam.camera_x, v.x);
        if rel_x.abs() > bounds.half_cols as f32 + 12.0 {
            continue;
        }
        let kind = v.kind();
        let flip = v.facing < 0.0;
        let light = world.light_rgb_at(
            v.x.floor() as i32,
            (v.y - 0.5).floor() as i32,
            params.day_brightness,
        );
        let tint = [light[0], light[1], light[2], 1.0];

        if let VehicleSpec::SteamLocomotive {
            passenger_cars,
            freight_cars,
            ..
        } = &v.spec
        {
            let mut car_idx = 1_u8;
            for _ in 0..*passenger_cars {
                push_coupled_car(
                    batch,
                    sim,
                    cam,
                    CoupledCarSpec {
                        wx: v.x - v.facing * (1.28 * car_idx as f32),
                        wy: v.y,
                        cell: AtlasCell::VehiclePassengerCar,
                        flip,
                    },
                    params,
                );
                car_idx += 1;
            }
            for _ in 0..*freight_cars {
                push_coupled_car(
                    batch,
                    sim,
                    cam,
                    CoupledCarSpec {
                        wx: v.x - v.facing * (1.28 * car_idx as f32),
                        wy: v.y,
                        cell: AtlasCell::VehicleFreightCar,
                        flip,
                    },
                    params,
                );
                car_idx += 1;
            }
        }

        let (cx, fy) = cam.world_to_px(world, v.x, v.y);
        let water_bob = if kind == VehicleKind::WoodenBoat && !params.reduced_motion {
            (params.tick_accum * 2.8 + v.id.0 as f32).sin() * tile_px * 0.05
        } else {
            0.0
        };
        let (w, h) = match kind {
            VehicleKind::WoodenBoat => (tile_px * 1.48, tile_px * 0.92),
            VehicleKind::Handcar => (tile_px * 1.18, tile_px * 0.96),
            VehicleKind::SteamLocomotive => (tile_px * 1.44, tile_px * 1.24),
        };
        let uv = maybe_flip(uv_for_cell(cell_for_vehicle(kind)), flip);
        batch.push_quad(
            QuadSpec {
                rect: ScreenRect {
                    x: cx - w * 0.5,
                    y: fy - h + water_bob,
                    w,
                    h,
                },
                uv,
            },
            tint,
        );
    }
}

struct CoupledCarSpec {
    wx: f32,
    wy: f32,
    cell: AtlasCell,
    flip: bool,
}

fn push_coupled_car(
    batch: &mut DrawBatch,
    sim: &Simulation,
    cam: &CameraView,
    car: CoupledCarSpec,
    params: &RenderFrameParams,
) {
    let world = sim.world();
    let tile_px = cam.tile_px;
    let wrapped_x = world.wrap_x_f32(car.wx);
    let (cx, fy) = cam.world_to_px(world, wrapped_x, car.wy);
    let light = world.light_rgb_at(
        wrapped_x.floor() as i32,
        (car.wy - 0.5).floor() as i32,
        params.day_brightness,
    );
    let w = tile_px * 1.24;
    let h = tile_px * 1.06;
    batch.push_quad(
        QuadSpec {
            rect: ScreenRect {
                x: cx - w * 0.5,
                y: fy - h,
                w,
                h,
            },
            uv: maybe_flip(uv_for_cell(car.cell), car.flip),
        },
        [light[0], light[1], light[2], 1.0],
    );
}

fn push_blockheads(
    batch: &mut DrawBatch,
    sim: &Simulation,
    cam: &CameraView,
    bounds: VisibleBounds,
    params: &RenderFrameParams,
) {
    let active_idx = sim.active_blockhead_index();
    let bhs = sim.blockheads();

    for (idx, bh) in bhs.iter().enumerate() {
        if idx != active_idx {
            push_single_blockhead(batch, sim, bh, false, cam, bounds, params);
        }
    }
    if let Some(active) = bhs.get(active_idx) {
        push_single_blockhead(batch, sim, active, true, cam, bounds, params);
    }
}

fn push_single_blockhead(
    batch: &mut DrawBatch,
    sim: &Simulation,
    bh: &Blockhead,
    is_active: bool,
    cam: &CameraView,
    bounds: VisibleBounds,
    params: &RenderFrameParams,
) {
    let world = sim.world();
    let tile_px = cam.tile_px;

    if bh.activity == ActivityState::Regenerating {
        let sp = world.spawn_portal_pos();
        let rel_x = world.shortest_dx(cam.camera_x, sp.x as f32 + 0.5);
        if rel_x.abs() <= bounds.half_cols as f32 + 2.0 {
            let (px, py) = cam.world_to_px(world, sp.x as f32 + 0.5, sp.y as f32 + 0.5);
            let pulse = if params.reduced_motion {
                0.85
            } else {
                0.65 + 0.35 * (params.tick_accum * 4.5).sin()
            };
            let sz = tile_px * 0.72;
            batch.push_quad(
                QuadSpec {
                    rect: ScreenRect {
                        x: px - sz * 0.5,
                        y: py - sz * 0.5,
                        w: sz,
                        h: sz,
                    },
                    uv: uv_for_cell(AtlasCell::PortalSpawnMarker).as_array(),
                },
                [0.64, 0.92, 1.0, pulse],
            );
        }
        return;
    }

    let rel_x = world.shortest_dx(cam.camera_x, bh.x);
    if rel_x.abs() > bounds.half_cols as f32 + 2.5 {
        return;
    }
    let (cx, fy) = cam.world_to_px(world, bh.x, bh.y);
    let light = world.light_rgb_at(
        bh.x.floor() as i32,
        (bh.y - 0.8).floor() as i32,
        params.day_brightness,
    );
    let app = bh.appearance();
    let lit = |rgb: [u8; 3]| -> [f32; 4] {
        [
            (rgb[0] as f32 / 255.0) * light[0],
            (rgb[1] as f32 / 255.0) * light[1],
            (rgb[2] as f32 / 255.0) * light[2],
            1.0,
        ]
    };
    let lit_f = |rgb: [f32; 3]| -> [f32; 4] {
        [rgb[0] * light[0], rgb[1] * light[1], rgb[2] * light[2], 1.0]
    };
    let flip = bh.facing < 0.0;

    if bh.activity.is_sleeping() || bh.activity == ActivityState::Dying {
        let blanket_col = if bh.activity == ActivityState::Dying {
            lit_f([0.74, 0.24, 0.26])
        } else {
            lit(app.tunic_rgb)
        };
        batch.push_quad(
            QuadSpec {
                rect: ScreenRect {
                    x: cx - tile_px * 0.58,
                    y: fy - tile_px * 0.48,
                    w: tile_px * 1.16,
                    h: tile_px * 0.46,
                },
                uv: uv_for_cell(AtlasCell::BhSleepBlanket).as_array(),
            },
            blanket_col,
        );
        let head_sz = tile_px * 0.48;
        let head_rect = ScreenRect {
            x: cx - tile_px * 0.62,
            y: fy - tile_px * 0.58,
            w: head_sz,
            h: head_sz,
        };
        batch.push_quad(
            QuadSpec {
                rect: head_rect,
                uv: uv_for_cell(AtlasCell::BhHeadSkin).as_array(),
            },
            lit(app.skin_rgb),
        );
        let face_cell = if bh.activity == ActivityState::Dying {
            AtlasCell::BhFaceDying
        } else {
            AtlasCell::BhFaceSleeping
        };
        batch.push_quad(
            QuadSpec {
                rect: head_rect,
                uv: uv_for_cell(face_cell).as_array(),
            },
            [light[0], light[1], light[2], 1.0],
        );

        if bh.activity.is_sleeping() {
            let z_bob = if params.reduced_motion {
                0.0
            } else {
                (params.tick_accum * 2.6).sin() * tile_px * 0.12
            };
            let z_sz = tile_px * 0.34;
            batch.push_quad(
                QuadSpec {
                    rect: ScreenRect {
                        x: cx + tile_px * 0.16,
                        y: fy - tile_px * 1.04 + z_bob,
                        w: z_sz,
                        h: z_sz,
                    },
                    uv: uv_for_cell(AtlasCell::IconSleepZzz).as_array(),
                },
                [0.95, 0.98, 1.0, 0.92],
            );
        } else {
            push_mini_bar(
                batch,
                cx,
                fy - tile_px * 0.92,
                tile_px * 1.0,
                (bh.stats.death_bar / 100.0).clamp(0.0, 1.0),
                [0.96, 0.24, 0.28, 1.0],
            );
        }
        if is_active {
            push_active_chevron(batch, cx, fy - tile_px * 1.28, tile_px);
        }
        return;
    }

    let stride = if bh.vx.abs() > 0.2 && !params.reduced_motion {
        bh.anim_phase.sin() * tile_px * 0.16
    } else {
        0.0
    };
    let sit_drop = match bh.activity {
        ActivityState::Meditating | ActivityState::Boating | ActivityState::RidingTrain => {
            tile_px * 0.16
        }
        ActivityState::Swimming => tile_px * 0.10,
        _ => 0.0,
    };

    // Elevator floor pad when riding elevator (visible even through concealed solid shafts).
    if bh.activity == ActivityState::RidingElevator {
        batch.push_colored_quad(
            ScreenRect {
                x: cx - tile_px * 0.44,
                y: fy - tile_px * 0.08,
                w: tile_px * 0.88,
                h: tile_px * 0.12,
            },
            [0.34, 0.90, 0.84, 0.92],
        );
    }

    // Jetpack wings & exhaust flame (behind torso).
    if bh.equipment.has_jetpack() {
        let jw = tile_px * 0.92;
        let jh = tile_px * 0.82;
        let jy = fy - tile_px * 1.24 + sit_drop;
        batch.push_quad(
            QuadSpec {
                rect: ScreenRect {
                    x: cx - jw * 0.5 - bh.facing * tile_px * 0.08,
                    y: jy,
                    w: jw,
                    h: jh,
                },
                uv: maybe_flip(uv_for_cell(AtlasCell::JetpackWings), flip),
            },
            [light[0], light[1], light[2], 1.0],
        );
        if bh.activity == ActivityState::Flying && bh.jetpack_fuel > 0.0 {
            let flicker = if params.reduced_motion {
                1.0
            } else {
                0.85 + 0.15 * (params.tick_accum * 22.0).sin()
            };
            let fw = tile_px * 0.42;
            let fh = tile_px * 0.68 * flicker;
            batch.push_quad(
                QuadSpec {
                    rect: ScreenRect {
                        x: cx - fw * 0.5 - bh.facing * tile_px * 0.10,
                        y: jy + jh * 0.72,
                        w: fw,
                        h: fh,
                    },
                    uv: uv_for_cell(AtlasCell::JetpackFlame).as_array(),
                },
                [1.0, 1.0, 1.0, 0.96],
            );
        }
    }

    let leg_w = tile_px * 0.34;
    let leg_h = tile_px * 0.52;
    let leg_y = fy - leg_h + sit_drop * 0.5;
    let leg_uv = uv_for_cell(AtlasCell::BhLeg).as_array();
    batch.push_quad(
        QuadSpec {
            rect: ScreenRect {
                x: cx - leg_w * 0.85 + stride * 0.6,
                y: leg_y,
                w: leg_w,
                h: leg_h,
            },
            uv: leg_uv,
        },
        lit(app.pants_rgb),
    );
    batch.push_quad(
        QuadSpec {
            rect: ScreenRect {
                x: cx - leg_w * 0.15 - stride * 0.6,
                y: leg_y,
                w: leg_w,
                h: leg_h,
            },
            uv: leg_uv,
        },
        lit(app.pants_rgb),
    );

    if let Some(legs_stack) = bh.equipment.legs
        && let Some((cell, tint)) = cell_for_equipment(legs_stack.item)
    {
        batch.push_quad(
            QuadSpec {
                rect: ScreenRect {
                    x: cx - tile_px * 0.32,
                    y: leg_y - tile_px * 0.04,
                    w: tile_px * 0.64,
                    h: leg_h * 0.85,
                },
                uv: uv_for_cell(cell).as_array(),
            },
            lit_f(tint),
        );
    }
    if let Some(feet_stack) = bh.equipment.feet
        && let Some((cell, tint)) = cell_for_equipment(feet_stack.item)
    {
        batch.push_quad(
            QuadSpec {
                rect: ScreenRect {
                    x: cx - tile_px * 0.34,
                    y: fy - tile_px * 0.30,
                    w: tile_px * 0.68,
                    h: tile_px * 0.32,
                },
                uv: maybe_flip(uv_for_cell(cell), flip),
            },
            lit_f(tint),
        );
    }

    let torso_w = tile_px * 0.64;
    let torso_h = tile_px * 0.62;
    let torso_y = leg_y - torso_h + tile_px * 0.08;
    let torso_rect = ScreenRect {
        x: cx - torso_w * 0.5,
        y: torso_y,
        w: torso_w,
        h: torso_h,
    };
    batch.push_quad(
        QuadSpec {
            rect: torso_rect,
            uv: uv_for_cell(AtlasCell::BhTorso).as_array(),
        },
        lit(app.tunic_rgb),
    );
    if let Some(torso_stack) = bh.equipment.torso
        && let Some((cell, tint)) = cell_for_equipment(torso_stack.item)
        && cell != AtlasCell::JetpackWings
    {
        batch.push_quad(
            QuadSpec {
                rect: torso_rect,
                uv: uv_for_cell(cell).as_array(),
            },
            lit_f(tint),
        );
    }

    let head_sz = tile_px * 0.64;
    let head_y = torso_y - head_sz + tile_px * 0.10;
    let head_rect = ScreenRect {
        x: cx - head_sz * 0.5,
        y: head_y,
        w: head_sz,
        h: head_sz,
    };
    batch.push_quad(
        QuadSpec {
            rect: head_rect,
            uv: uv_for_cell(AtlasCell::BhHeadSkin).as_array(),
        },
        lit(app.skin_rgb),
    );
    batch.push_quad(
        QuadSpec {
            rect: head_rect,
            uv: maybe_flip(uv_for_cell(AtlasCell::BhFaceAwake), flip),
        },
        [light[0], light[1], light[2], 1.0],
    );
    batch.push_quad(
        QuadSpec {
            rect: head_rect,
            uv: maybe_flip(uv_for_cell(AtlasCell::BhHairCap), flip),
        },
        lit(app.hair_rgb),
    );
    if let Some(head_stack) = bh.equipment.head
        && let Some((cell, tint)) = cell_for_equipment(head_stack.item)
    {
        batch.push_quad(
            QuadSpec {
                rect: ScreenRect {
                    x: head_rect.x - tile_px * 0.05,
                    y: head_rect.y - tile_px * 0.12,
                    w: head_rect.w + tile_px * 0.10,
                    h: head_rect.h + tile_px * 0.08,
                },
                uv: maybe_flip(uv_for_cell(cell), flip),
            },
            lit_f(tint),
        );
    }

    // Articulated front arm + held tool/weapon.
    let swing = if params.reduced_motion {
        0.0
    } else {
        bh.swing_phase.sin() * tile_px * 0.24
    };
    let arm_w = tile_px * 0.28;
    let arm_h = tile_px * 0.48;
    let arm_x = cx + bh.facing * torso_w * 0.34 - arm_w * 0.5;
    let arm_y = torso_y + torso_h * 0.12 - swing.abs() * 0.35;
    batch.push_quad(
        QuadSpec {
            rect: ScreenRect {
                x: arm_x,
                y: arm_y,
                w: arm_w,
                h: arm_h,
            },
            uv: uv_for_cell(AtlasCell::BhArm).as_array(),
        },
        lit(app.skin_rgb),
    );
    if let Some(item) = bh.selected_item()
        && let Some((tool_cell, tool_tint)) = cell_for_tool(item)
    {
        let tool_sz = tile_px * 0.56;
        let tx = arm_x + arm_w * 0.5 - tool_sz * 0.5 + bh.facing * (tile_px * 0.22 + swing * 0.35);
        let ty = arm_y - tile_px * 0.14 + swing * 0.3;
        batch.push_quad(
            QuadSpec {
                rect: ScreenRect {
                    x: tx,
                    y: ty,
                    w: tool_sz,
                    h: tool_sz,
                },
                uv: maybe_flip(uv_for_cell(tool_cell), flip),
            },
            lit_f(tool_tint),
        );
    }

    // Overhead status bars and activity badges.
    let mut overhead_y = head_y - tile_px * 0.24;
    if bh.activity == ActivityState::Meditating {
        let halo_w = tile_px * 0.62;
        let halo_h = tile_px * 0.34;
        let bob = if params.reduced_motion {
            0.0
        } else {
            (params.tick_accum * 2.2).sin() * tile_px * 0.06
        };
        batch.push_quad(
            QuadSpec {
                rect: ScreenRect {
                    x: cx - halo_w * 0.5,
                    y: overhead_y - halo_h + bob,
                    w: halo_w,
                    h: halo_h,
                },
                uv: uv_for_cell(AtlasCell::IconMeditationHalo).as_array(),
            },
            [1.0, 1.0, 1.0, 0.94],
        );
        overhead_y -= tile_px * 0.34;
    }
    if bh.coffee_buff_timer > 0.0 {
        let sz = tile_px * 0.28;
        batch.push_quad(
            QuadSpec {
                rect: ScreenRect {
                    x: cx + head_sz * 0.42,
                    y: head_y,
                    w: sz,
                    h: sz,
                },
                uv: uv_for_cell(AtlasCell::IconCoffeeSpark).as_array(),
            },
            [1.0, 1.0, 1.0, 0.95],
        );
    }
    if bh.stats.oxygen < 99.5 {
        push_mini_bar(
            batch,
            cx,
            overhead_y,
            tile_px * 0.92,
            (bh.stats.oxygen / 100.0).clamp(0.0, 1.0),
            [0.36, 0.84, 1.0, 1.0],
        );
        overhead_y -= tile_px * 0.18;
    }
    if bh.activity == ActivityState::Flying {
        push_mini_bar(
            batch,
            cx,
            overhead_y,
            tile_px * 0.92,
            (bh.jetpack_fuel / MAX_JETPACK_FUEL).clamp(0.0, 1.0),
            [0.98, 0.66, 0.22, 1.0],
        );
        overhead_y -= tile_px * 0.18;
    }
    if is_active {
        push_active_chevron(batch, cx, overhead_y - tile_px * 0.22, tile_px);
    }
}

fn push_active_chevron(batch: &mut DrawBatch, cx: f32, y: f32, tile_px: f32) {
    let sz = (tile_px * 0.34).max(10.0);
    batch.push_quad(
        QuadSpec {
            rect: ScreenRect {
                x: cx - sz * 0.5,
                y,
                w: sz,
                h: sz,
            },
            uv: uv_for_cell(AtlasCell::ActiveBhChevron).as_array(),
        },
        [1.0, 1.0, 1.0, 0.96],
    );
}

fn push_mini_bar(
    batch: &mut DrawBatch,
    cx: f32,
    y: f32,
    width: f32,
    ratio: f32,
    fill_color: [f32; 4],
) {
    let h = 5.0_f32;
    let x = cx - width * 0.5;
    batch.push_colored_quad(
        ScreenRect { x, y, w: width, h },
        [0.08, 0.10, 0.14, 0.86],
    );
    let inner = ((width - 2.0) * ratio.clamp(0.0, 1.0)).max(0.0);
    if inner > 0.5 {
        batch.push_colored_quad(
            ScreenRect {
                x: x + 1.0,
                y: y + 1.0,
                w: inner,
                h: h - 2.0,
            },
            fill_color,
        );
    }
}

fn push_action_queues_and_mining(
    batch: &mut DrawBatch,
    sim: &Simulation,
    cam: &CameraView,
    bounds: VisibleBounds,
) {
    let world = sim.world();
    let tile_px = cam.tile_px;
    let active_idx = sim.active_blockhead_index();
    let active_uv = uv_for_cell(AtlasCell::QueueFrameActive).as_array();
    let pending_uv = uv_for_cell(AtlasCell::QueueFramePending).as_array();

    for (bh_idx, bh) in sim.blockheads().iter().enumerate() {
        let is_active = bh_idx == active_idx;
        for (q_idx, action) in bh.action_queue.iter().enumerate() {
            let (tx, ty) = match *action {
                QueuedAction::Move { pos }
                | QueuedAction::Mine { pos }
                | QueuedAction::Place { pos, .. }
                | QueuedAction::UseStation { pos, .. } => (pos.x, pos.y),
                QueuedAction::Sleep { bed_pos: Some(pos) } => (pos.x, pos.y),
                QueuedAction::Sleep { bed_pos: None } | QueuedAction::Meditate => continue,
                QueuedAction::Attack { creature_id } => {
                    let Some(c) = sim.creatures().iter().find(|c| c.id == creature_id) else {
                        continue;
                    };
                    (c.x.floor() as i32, (c.y - 0.5).floor() as i32)
                }
            };
            let rel_x = world.shortest_dx(cam.camera_x, tx as f32);
            if rel_x.abs() > bounds.half_cols as f32 + 2.0 {
                continue;
            }
            let (sx, sy) = cam.world_to_px(world, tx as f32, ty as f32);
            let (uv, tint) = if is_active && q_idx == 0 {
                (active_uv, [1.0, 1.0, 1.0, 0.96])
            } else if is_active {
                (pending_uv, [1.0, 0.96, 0.80, 0.72])
            } else {
                (pending_uv, [0.58, 0.84, 0.96, 0.44])
            };
            batch.push_quad(
                QuadSpec {
                    rect: ScreenRect {
                        x: sx,
                        y: sy,
                        w: tile_px,
                        h: tile_px,
                    },
                    uv,
                },
                tint,
            );

            if q_idx == 0 && bh.work_progress > 0.01 {
                let prog = bh.work_progress.clamp(0.0, 1.0);
                if matches!(action, QueuedAction::Mine { .. }) {
                    let crack_cell = if prog >= 0.75 {
                        AtlasCell::MiningCrack3
                    } else if prog >= 0.50 {
                        AtlasCell::MiningCrack2
                    } else {
                        AtlasCell::MiningCrack1
                    };
                    let crack_alpha = if prog < 0.25 { prog * 3.0 } else { 0.92 };
                    batch.push_quad(
                        QuadSpec {
                            rect: ScreenRect {
                                x: sx,
                                y: sy,
                                w: tile_px,
                                h: tile_px,
                            },
                            uv: uv_for_cell(crack_cell).as_array(),
                        },
                        [1.0, 1.0, 1.0, crack_alpha],
                    );
                }
                push_mini_bar(
                    batch,
                    sx + tile_px * 0.5,
                    sy + tile_px - 6.0,
                    tile_px - 4.0,
                    prog,
                    [0.98, 0.78, 0.22, 1.0],
                );
            }
        }
    }
}

fn push_station_progress_bars(
    batch: &mut DrawBatch,
    sim: &Simulation,
    cam: &CameraView,
    bounds: VisibleBounds,
) {
    let world = sim.world();
    let tile_px = cam.tile_px;
    for ty in bounds.min_y..=bounds.max_y {
        for rel_x in -bounds.half_cols..=bounds.half_cols {
            let tx = bounds.cam_tx + rel_x;
            let norm = TilePos::new(world.wrap_x(tx) as i32, ty);
            let Some(st) = world.stations.get(&norm) else {
                continue;
            };
            let Some(job) = &st.active_job else {
                continue;
            };
            let (sx, sy) = cam.tile_to_px(rel_x, bounds.cam_tx, ty);
            let ratio = if job.total_secs > 1e-4 {
                (1.0 - job.remaining_secs / job.total_secs).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let col = if job.paused_no_power || job.paused_no_fuel {
                [0.94, 0.42, 0.24, 1.0]
            } else {
                [0.36, 0.88, 0.58, 1.0]
            };
            push_mini_bar(batch, sx + tile_px * 0.5, sy - 6.0, tile_px * 0.90, ratio, col);
        }
    }
}

fn push_dropped_loot(
    batch: &mut DrawBatch,
    sim: &Simulation,
    cam: &CameraView,
    bounds: VisibleBounds,
    params: &RenderFrameParams,
) {
    let world = sim.world();
    let tile_px = cam.tile_px;
    let bag_uv = uv_for_cell(AtlasCell::DroppedLootBag).as_array();

    for (idx, loot) in sim.dropped_loot().iter().enumerate() {
        let rel_x = world.shortest_dx(cam.camera_x, loot.x);
        if rel_x.abs() > bounds.half_cols as f32 + 1.5 {
            continue;
        }
        let (cx, fy) = cam.world_to_px(world, loot.x, loot.y);
        let light = world.light_rgb_at(
            loot.x.floor() as i32,
            (loot.y - 0.3).floor() as i32,
            params.day_brightness,
        );
        let bob = if params.reduced_motion {
            0.0
        } else {
            (params.tick_accum * 3.4 + idx as f32 * 1.1).sin() * tile_px * 0.08
        };
        let sz = tile_px * 0.54;
        batch.push_colored_quad(
            ScreenRect {
                x: cx - sz * 0.38,
                y: fy - 3.0,
                w: sz * 0.76,
                h: 3.0,
            },
            [0.05, 0.06, 0.09, 0.38],
        );
        batch.push_quad(
            QuadSpec {
                rect: ScreenRect {
                    x: cx - sz * 0.5,
                    y: fy - sz - tile_px * 0.06 + bob,
                    w: sz,
                    h: sz,
                },
                uv: bag_uv,
            },
            [light[0], light[1], light[2], 1.0],
        );
    }
}

fn push_particles(
    batch: &mut DrawBatch,
    sim: &Simulation,
    cam: &CameraView,
    bounds: VisibleBounds,
) {
    let world = sim.world();
    let tile_px = cam.tile_px;
    let chip_uv = uv_for_cell(AtlasCell::ParticleChip).as_array();
    let smoke_uv = uv_for_cell(AtlasCell::ParticleSmoke).as_array();
    let bubble_uv = uv_for_cell(AtlasCell::ParticleBubble).as_array();

    for p in sim.particles() {
        let rel_x = world.shortest_dx(cam.camera_x, p.x);
        if rel_x.abs() > bounds.half_cols as f32 + 1.0 {
            continue;
        }
        let (sx, sy) = cam.world_to_px(world, p.x, p.y);
        let sz = (p.size * tile_px).max(3.0);
        let alpha = if p.max_life > 1e-5 {
            (p.life / p.max_life).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let uv = if world.fluid_level_at(p.x.floor() as i32, p.y.floor() as i32) > 0 {
            bubble_uv
        } else if p.vy < -0.6 {
            smoke_uv
        } else {
            chip_uv
        };
        batch.push_quad(
            QuadSpec {
                rect: ScreenRect {
                    x: sx - sz * 0.5,
                    y: sy - sz * 0.5,
                    w: sz,
                    h: sz,
                },
                uv,
            },
            [p.color[0], p.color[1], p.color[2], alpha],
        );
    }
}

const fn maybe_flip(uv: crate::atlas::AtlasUv, flip: bool) -> [f32; 4] {
    if flip {
        uv.flipped_x().as_array()
    } else {
        uv.as_array()
    }
}
