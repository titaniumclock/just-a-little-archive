pub mod crafting;
pub mod pathfind;
pub mod sim;
pub mod types;
pub mod world;

use archive_core::{ArcadeError, ArcadeEvaluation};
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockheadsRunInput {
    pub days_survived: u32,
    pub blocks_mined: u32,
    pub ores_smelted: u32,
    pub items_crafted: u32,
    pub deepest_depth: u32,
    pub mobs_defeated: u32,
    pub bench_tier: u32,
}

pub fn evaluate_blockheads_run(run: &BlockheadsRunInput) -> Result<ArcadeEvaluation, ArcadeError> {
    if run.days_survived == 0 || run.days_survived > 9999 {
        return Err(ArcadeError::InvalidRun(
            "daysSurvived must be between 1 and 9999".to_owned(),
        ));
    }
    if run.deepest_depth > 96 {
        return Err(ArcadeError::InvalidRun(
            "deepestDepth exceeds world depth".to_owned(),
        ));
    }
    if run.bench_tier > 5 {
        return Err(ArcadeError::InvalidRun(
            "benchTier must be between 0 and 5".to_owned(),
        ));
    }
    if run.blocks_mined > 50_000
        || run.ores_smelted > 5_000
        || run.items_crafted > 5_000
        || run.mobs_defeated > 5_000
    {
        return Err(ArcadeError::InvalidRun(
            "blockheads run metrics exceed valid bounds".to_owned(),
        ));
    }

    let score = run
        .days_survived
        .saturating_mul(250)
        .saturating_add(run.blocks_mined.saturating_mul(2))
        .saturating_add(run.ores_smelted.saturating_mul(40))
        .saturating_add(run.items_crafted.saturating_mul(35))
        .saturating_add(run.deepest_depth.saturating_mul(15))
        .saturating_add(run.mobs_defeated.saturating_mul(120))
        .saturating_add(run.bench_tier.saturating_mul(300));

    let detail = format!(
        "{}일 생존 · 채굴 {} · 제련 {} · 깊이 {}m",
        run.days_survived, run.blocks_mined, run.ores_smelted, run.deepest_depth
    );

    Ok(ArcadeEvaluation {
        score,
        stage_reached: run.days_survived,
        detail,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::Simulation;
    use crate::types::{ItemId, SPAWN_X, StationKind, TileId};
    use crate::world::wrap_x;

    #[test]
    fn blockheads_scoring_validates_bounds_and_computes_survival_score() {
        let valid = BlockheadsRunInput {
            days_survived: 4,
            blocks_mined: 120,
            ores_smelted: 8,
            items_crafted: 10,
            deepest_depth: 24,
            mobs_defeated: 3,
            bench_tier: 3,
        };
        let eval = evaluate_blockheads_run(&valid).expect("valid blockheads run");
        assert_eq!(eval.score, 1000 + 240 + 320 + 350 + 360 + 360 + 900);
        assert_eq!(eval.stage_reached, 4);

        let invalid_depth = BlockheadsRunInput {
            deepest_depth: 200,
            ..valid
        };
        assert!(evaluate_blockheads_run(&invalid_depth).is_err());
    }

    #[test]
    fn spherical_world_places_portal_lighting_and_executes_tap_queue_and_craft() {
        let mut sim = Simulation::new(42);
        let sy = sim.world.surface_y[wrap_x(SPAWN_X)];
        assert_eq!(sim.world.tile_at(SPAWN_X, sy - 1), TileId::Portal);
        assert!(sim.world.block_light[(sy - 1) as usize * types::WORLD_W + wrap_x(SPAWN_X)] >= 13);

        // Tap the Spawn Portal to open crafting, step until arrival, then craft Workbench.
        sim.tap_tile(SPAWN_X, sy - 1, false);
        for _ in 0..40 {
            sim.step(0.05, 0.0, 0.0, false);
        }
        assert_eq!(sim.active_station, Some(StationKind::Portal));
        assert!(sim.craft("portal_workbench"));
        assert_eq!(sim.item_count(ItemId::Workbench), 1);

        // Save and restore round-trip preserves inventory & world seed.
        let saved = sim.to_save_json().expect("serialize world");
        let restored = Simulation::from_save_json(&saved).expect("restore world");
        assert_eq!(restored.world.seed, 42);
        assert_eq!(restored.item_count(ItemId::Workbench), 1);
    }
}
