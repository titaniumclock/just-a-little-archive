use archive_core::{ArcadeError, ArcadeEvaluation};
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MazeRunInput {
    pub stage: u32,
    pub dots: u32,
    pub pellets: u32,
    pub ghosts: u32,
    pub fruits: u32,
}

pub fn evaluate_maze_run(run: &MazeRunInput) -> Result<ArcadeEvaluation, ArcadeError> {
    if run.stage == 0 || run.stage > 99 {
        return Err(ArcadeError::InvalidRun(
            "stage must be between 1 and 99".to_owned(),
        ));
    }
    let max_dots = run.stage.saturating_mul(260);
    let max_pellets = run.stage.saturating_mul(4);
    let max_ghosts = run.pellets.saturating_mul(4);
    let max_fruits = run.stage.saturating_mul(2);

    if run.dots > max_dots
        || run.pellets > max_pellets
        || run.ghosts > max_ghosts
        || run.fruits > max_fruits
    {
        return Err(ArcadeError::InvalidRun(
            "maze run metrics exceed stage capacity".to_owned(),
        ));
    }

    let score = run
        .dots
        .saturating_mul(10)
        .saturating_add(run.pellets.saturating_mul(50))
        .saturating_add(run.ghosts.saturating_mul(400))
        .saturating_add(run.fruits.saturating_mul(300))
        .saturating_add((run.stage - 1).saturating_mul(500));

    let detail = format!(
        "스테이지 {} · 유령 {} · 닷 {}",
        run.stage, run.ghosts, run.dots
    );

    Ok(ArcadeEvaluation {
        score,
        stage_reached: run.stage,
        detail,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maze_scoring_recomputes_and_rejects_impossible_ghost_counts() {
        let valid = MazeRunInput {
            stage: 2,
            dots: 180,
            pellets: 4,
            ghosts: 6,
            fruits: 1,
        };
        let eval = evaluate_maze_run(&valid).expect("valid maze run");
        assert_eq!(eval.score, 1800 + 200 + 2400 + 300 + 500);
        assert_eq!(eval.stage_reached, 2);

        let spoofed = MazeRunInput {
            stage: 1,
            dots: 50,
            pellets: 1,
            ghosts: 9,
            fruits: 0,
        };
        assert!(evaluate_maze_run(&spoofed).is_err());
    }
}
