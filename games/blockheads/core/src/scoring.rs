use archive_core::{ArcadeError, ArcadeEvaluation};
use serde::{Deserialize, Serialize};

pub const MAX_DAYS_SURVIVED: u32 = 9_999;
pub const MAX_DEEPEST_DEPTH: u32 = 256;
pub const MAX_BENCH_TIER: u32 = 10;
pub const MAX_BLOCKS_MINED: u32 = 50_000;
pub const MAX_AUX_METRIC: u32 = 5_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockheadsRunInput {
    pub days_survived: u32,
    pub blocks_mined: u32,
    pub ores_smelted: u32,
    pub items_crafted: u32,
    pub deepest_depth: u32,
    pub mobs_defeated: u32,
    pub bench_tier: u32,
    #[serde(default)]
    pub custom_rules_enabled: bool,
}

pub fn evaluate_blockheads_run(run: &BlockheadsRunInput) -> Result<ArcadeEvaluation, ArcadeError> {
    if run.custom_rules_enabled {
        return Err(ArcadeError::InvalidRun(
            "custom rules runs are unranked".to_owned(),
        ));
    }
    if run.days_survived == 0 || run.days_survived > MAX_DAYS_SURVIVED {
        return Err(ArcadeError::InvalidRun(
            "daysSurvived must be between 1 and 9999".to_owned(),
        ));
    }
    if run.deepest_depth > MAX_DEEPEST_DEPTH {
        return Err(ArcadeError::InvalidRun(
            "deepestDepth exceeds world depth limit (256)".to_owned(),
        ));
    }
    if run.bench_tier > MAX_BENCH_TIER {
        return Err(ArcadeError::InvalidRun(
            "benchTier must be between 0 and 10".to_owned(),
        ));
    }
    if run.blocks_mined > MAX_BLOCKS_MINED
        || run.ores_smelted > MAX_AUX_METRIC
        || run.items_crafted > MAX_AUX_METRIC
        || run.mobs_defeated > MAX_AUX_METRIC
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
        "Day {} · Mined {} · Smelted {} · Depth {}m",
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

    #[test]
    fn scoring_validates_bounds_and_rejects_custom_rules() {
        let valid = BlockheadsRunInput {
            days_survived: 5,
            blocks_mined: 200,
            ores_smelted: 6,
            items_crafted: 12,
            deepest_depth: 30,
            mobs_defeated: 2,
            bench_tier: 3,
            custom_rules_enabled: false,
        };
        let eval = evaluate_blockheads_run(&valid).expect("standard run should evaluate");
        assert_eq!(eval.score, 3900);
        assert_eq!(eval.stage_reached, 5);
        assert!(!eval.detail.chars().any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c)));

        let max_bounds = BlockheadsRunInput {
            deepest_depth: 256,
            bench_tier: 10,
            ..valid.clone()
        };
        assert!(evaluate_blockheads_run(&max_bounds).is_ok());

        let over_depth = BlockheadsRunInput {
            deepest_depth: 257,
            ..valid.clone()
        };
        assert!(matches!(
            evaluate_blockheads_run(&over_depth),
            Err(ArcadeError::InvalidRun(_))
        ));

        let over_tier = BlockheadsRunInput {
            bench_tier: 11,
            ..valid.clone()
        };
        assert!(matches!(
            evaluate_blockheads_run(&over_tier),
            Err(ArcadeError::InvalidRun(_))
        ));

        let custom = BlockheadsRunInput {
            custom_rules_enabled: true,
            ..valid
        };
        assert_eq!(
            evaluate_blockheads_run(&custom),
            Err(ArcadeError::InvalidRun(
                "custom rules runs are unranked".to_owned()
            ))
        );
    }

    #[test]
    fn legacy_json_without_custom_rules_defaults_to_ranked() {
        let legacy_json = r#"{
            "daysSurvived": 5,
            "blocksMined": 200,
            "oresSmelted": 6,
            "itemsCrafted": 12,
            "deepestDepth": 30,
            "mobsDefeated": 2,
            "benchTier": 3
        }"#;
        let parsed: BlockheadsRunInput =
            serde_json::from_str(legacy_json).expect("deserialize legacy payload");
        assert!(!parsed.custom_rules_enabled);
        assert_eq!(evaluate_blockheads_run(&parsed).expect("eval").score, 3900);
    }
}
