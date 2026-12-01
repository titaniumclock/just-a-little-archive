use std::fmt;

use serde::{Deserialize, Serialize};

pub const TOUR_LENGTH: usize = 6;
pub const MAX_NICKNAME_CHARS: usize = 12;

const NOTE_PERFECT_POINTS: u32 = 100;
const NOTE_GOOD_POINTS: u32 = 50;
const PERFECT_HOUSE_BONUS: u32 = 150;
const STREAK_STEP_BONUS: u32 = 50;
const CHOCOLATE_SOLD_BONUS: u32 = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageId {
    SubNormal,
    MoaiArtist,
    PineChoco,
    ShellNap,
    AnchorGym,
    ShipSpooky,
    ChocoFan,
    KrustyKrab,
    SandysDome,
    ChumBucket,
}

impl StageId {
    pub fn display_house_name(self) -> &'static str {
        match self {
            Self::SubNormal => "잠수함 깡통집",
            Self::MoaiArtist => "모아이 석상집",
            Self::PineChoco => "파인애플 하우스",
            Self::ShellNap => "조개껍데기 저택",
            Self::AnchorGym => "강철 닻 하우스",
            Self::ShipSpooky => "유령 난파선",
            Self::ChocoFan => "초콜릿 광팬의 집",
            Self::KrustyKrab => "집게리아 뒷문",
            Self::SandysDome => "유리 돔 하우스",
            Self::ChumBucket => "미끼 식당",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteGrade {
    Perfect,
    Good,
    Off,
    Miss,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Grade {
    S,
    A,
    B,
    C,
}

impl Grade {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::S => "S",
            Self::A => "A",
            Self::B => "B",
            Self::C => "C",
        }
    }

    pub fn from_db_str(raw: &str) -> Result<Self, ScoreError> {
        match raw {
            "S" => Ok(Self::S),
            "A" => Ok(Self::A),
            "B" => Ok(Self::B),
            "C" => Ok(Self::C),
            other => Err(ScoreError::InvalidStoredGrade(other.to_owned())),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Nickname(String);

impl Nickname {
    pub fn parse(raw: &str) -> Result<Self, ScoreError> {
        let normalized = sanitize_nickname_text(raw);
        if normalized.is_empty() {
            return Err(ScoreError::EmptyNickname);
        }
        Ok(Self(normalized))
    }

    pub fn parse_or_default(raw: Option<&str>, fallback: &str) -> Self {
        let Some(input) = raw else {
            return Self(fallback.to_owned());
        };
        let normalized = sanitize_nickname_text(input);
        if normalized.is_empty() {
            return Self(fallback.to_owned());
        }
        Self(normalized)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoundInput {
    pub stage_id: StageId,
    pub notes: [NoteGrade; 4],
    #[serde(default)]
    pub sold_chocolate: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoundOutcome {
    Sold,
    Slammed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoundEvaluation {
    pub stage_id: StageId,
    pub is_perfect_house: bool,
    pub outcome: RoundOutcome,
    pub next_streak: u32,
    pub round_score: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TourEvaluation {
    pub score: u32,
    pub chocolates_sold: u32,
    pub slammed_count: u32,
    pub perfect_houses: u32,
    pub max_streak: u32,
    pub grade: Grade,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScoreError {
    EmptyNickname,
    WrongRoundCount { expected: usize, actual: usize },
    InvalidStoredGrade(String),
}

impl fmt::Display for ScoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyNickname => write!(f, "nickname must contain 1 to 12 non-control characters"),
            Self::WrongRoundCount { expected, actual } => {
                write!(f, "tour submission must contain exactly {expected} rounds, got {actual}")
            }
            Self::InvalidStoredGrade(value) => write!(f, "invalid stored grade: {value}"),
        }
    }
}

impl std::error::Error for ScoreError {}

pub fn sanitize_nickname_text(raw: &str) -> String {
    let mut collapsed = String::with_capacity(raw.len());
    let mut prev_space = false;

    for ch in raw.chars() {
        if ch.is_whitespace() {
            if !prev_space && !collapsed.is_empty() {
                collapsed.push(' ');
                prev_space = true;
            }
            continue;
        }
        if ch.is_control() {
            continue;
        }
        collapsed.push(ch);
        prev_space = false;
    }

    let trimmed = collapsed.trim_end();
    trimmed.chars().take(MAX_NICKNAME_CHARS).collect()
}

pub fn evaluate_round(round: &RoundInput, prev_perfect_streak: u32) -> RoundEvaluation {
    let mut perfect_notes = 0_u32;
    let mut bad_notes = 0_u32;
    let mut note_score = 0_u32;

    for grade in round.notes {
        match grade {
            NoteGrade::Perfect => {
                perfect_notes += 1;
                note_score += NOTE_PERFECT_POINTS;
            }
            NoteGrade::Good => {
                note_score += NOTE_GOOD_POINTS;
            }
            NoteGrade::Off | NoteGrade::Miss => {
                bad_notes += 1;
            }
        }
    }

    let is_perfect_house = perfect_notes == 4;
    let eligible_for_sale = is_perfect_house || (round.stage_id == StageId::ChocoFan && bad_notes == 0);
    let outcome = if round.sold_chocolate && eligible_for_sale {
        RoundOutcome::Sold
    } else {
        RoundOutcome::Slammed
    };

    let next_streak = if is_perfect_house {
        prev_perfect_streak + 1
    } else {
        0
    };
    let perfect_bonus = if is_perfect_house { PERFECT_HOUSE_BONUS } else { 0 };
    let streak_bonus = if is_perfect_house && next_streak >= 2 {
        STREAK_STEP_BONUS * (next_streak - 1)
    } else {
        0
    };
    let sale_bonus = match outcome {
        RoundOutcome::Sold => CHOCOLATE_SOLD_BONUS,
        RoundOutcome::Slammed => 0,
    };

    RoundEvaluation {
        stage_id: round.stage_id,
        is_perfect_house,
        outcome,
        next_streak,
        round_score: note_score + perfect_bonus + streak_bonus + sale_bonus,
    }
}

pub fn evaluate_tour(rounds: &[RoundInput]) -> Result<TourEvaluation, ScoreError> {
    if rounds.len() != TOUR_LENGTH {
        return Err(ScoreError::WrongRoundCount {
            expected: TOUR_LENGTH,
            actual: rounds.len(),
        });
    }

    let mut score = 0_u32;
    let mut chocolates_sold = 0_u32;
    let mut slammed_count = 0_u32;
    let mut perfect_houses = 0_u32;
    let mut streak = 0_u32;
    let mut max_streak = 0_u32;

    for round in rounds {
        let evaluated = evaluate_round(round, streak);
        score += evaluated.round_score;
        match evaluated.outcome {
            RoundOutcome::Sold => chocolates_sold += 1,
            RoundOutcome::Slammed => slammed_count += 1,
        }
        if evaluated.is_perfect_house {
            perfect_houses += 1;
        }
        streak = evaluated.next_streak;
        if streak > max_streak {
            max_streak = streak;
        }
    }

    Ok(TourEvaluation {
        score,
        chocolates_sold,
        slammed_count,
        perfect_houses,
        max_streak,
        grade: compute_grade(score, chocolates_sold),
    })
}

pub fn compute_grade(score: u32, chocolates_sold: u32) -> Grade {
    if score >= 3800 || (score >= 3400 && chocolates_sold >= 2) {
        Grade::S
    } else if score >= 2700 {
        Grade::A
    } else if score >= 1700 {
        Grade::B
    } else {
        Grade::C
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn perfect_tour(sold_indices: &[usize]) -> Vec<RoundInput> {
        let stages = [
            StageId::SubNormal,
            StageId::MoaiArtist,
            StageId::PineChoco,
            StageId::ShellNap,
            StageId::AnchorGym,
            StageId::ShipSpooky,
        ];
        stages
            .into_iter()
            .enumerate()
            .map(|(idx, stage_id)| RoundInput {
                stage_id,
                notes: [NoteGrade::Perfect; 4],
                sold_chocolate: sold_indices.contains(&idx),
            })
            .collect()
    }

    #[test]
    fn non_perfect_regular_round_cannot_sell_chocolate() {
        let round = RoundInput {
            stage_id: StageId::PineChoco,
            notes: [
                NoteGrade::Perfect,
                NoteGrade::Good,
                NoteGrade::Perfect,
                NoteGrade::Perfect,
            ],
            sold_chocolate: true,
        };
        let res = evaluate_round(&round, 0);
        assert_eq!(res.outcome, RoundOutcome::Slammed);
        assert_eq!(res.round_score, 350);
    }

    #[test]
    fn choco_fan_buys_on_good_but_rejects_off() {
        let good_round = RoundInput {
            stage_id: StageId::ChocoFan,
            notes: [
                NoteGrade::Good,
                NoteGrade::Good,
                NoteGrade::Perfect,
                NoteGrade::Good,
            ],
            sold_chocolate: true,
        };
        let good_res = evaluate_round(&good_round, 0);
        assert_eq!(good_res.outcome, RoundOutcome::Sold);
        assert_eq!(good_res.round_score, 550);

        let off_round = RoundInput {
            stage_id: StageId::ChocoFan,
            notes: [
                NoteGrade::Good,
                NoteGrade::Off,
                NoteGrade::Perfect,
                NoteGrade::Good,
            ],
            sold_chocolate: true,
        };
        let off_res = evaluate_round(&off_round, 0);
        assert_eq!(off_res.outcome, RoundOutcome::Slammed);
    }

    #[test]
    fn perfect_tour_scores_match_contract() {
        let eval = evaluate_tour(&perfect_tour(&[2, 5])).expect("six valid rounds");
        assert_eq!(eval.score, 4650);
        assert_eq!(eval.chocolates_sold, 2);
        assert_eq!(eval.slammed_count, 4);
        assert_eq!(eval.perfect_houses, 6);
        assert_eq!(eval.max_streak, 6);
        assert_eq!(eval.grade, Grade::S);
    }

    #[test]
    fn nickname_normalizes_whitespace_strips_controls_and_caps_length() {
        let nick = Nickname::parse("  뚱이\n스타\t\u{0007} ").expect("valid nickname");
        assert_eq!(nick.as_str(), "뚱이 스타");

        let long = Nickname::parse("123456789012345").expect("truncated nickname");
        assert_eq!(long.as_str().chars().count(), 12);

        assert_eq!(Nickname::parse(" \n\t "), Err(ScoreError::EmptyNickname));
    }

    #[test]
    fn phase6_stages_require_perfect_round_to_sell_chocolate() {
        let new_stages = [
            (StageId::KrustyKrab, "집게리아 뒷문"),
            (StageId::SandysDome, "유리 돔 하우스"),
            (StageId::ChumBucket, "미끼 식당"),
        ];

        for (stage_id, expected_name) in new_stages {
            assert_eq!(stage_id.display_house_name(), expected_name);

            let good_round = RoundInput {
                stage_id,
                notes: [
                    NoteGrade::Perfect,
                    NoteGrade::Good,
                    NoteGrade::Perfect,
                    NoteGrade::Perfect,
                ],
                sold_chocolate: true,
            };
            assert_eq!(evaluate_round(&good_round, 0).outcome, RoundOutcome::Slammed);

            let perfect_round = RoundInput {
                stage_id,
                notes: [NoteGrade::Perfect; 4],
                sold_chocolate: true,
            };
            let res = evaluate_round(&perfect_round, 0);
            assert_eq!(res.outcome, RoundOutcome::Sold);
            assert_eq!(res.round_score, 850);
        }
    }
}
