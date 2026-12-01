use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use archive_core::{ArcadeEvaluation, ArcadeGameId, Nickname};
use game_saranghaeyo::{Grade, ScoreError, TourEvaluation};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone)]
pub enum DbLocation {
    InMemory,
    File(PathBuf),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeaderboardPeriod {
    #[default]
    All,
    Daily,
    Weekly,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeaderboardCategory {
    #[default]
    Score,
    Chocolates,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatCounter {
    TotalSlammed,
    TotalSold,
    TotalTours,
}

impl StatCounter {
    fn key(self) -> &'static str {
        match self {
            Self::TotalSlammed => "total_slammed",
            Self::TotalSold => "total_sold",
            Self::TotalTours => "total_tours",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RankedEntry {
    pub rank: u64,
    pub id: i64,
    pub nickname: String,
    pub score: u32,
    pub chocolates_sold: u32,
    pub slammed_count: u32,
    pub perfect_houses: u32,
    pub max_streak: u32,
    pub grade: Grade,
    pub created_at: String,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalStats {
    pub total_slammed: u64,
    pub total_sold: u64,
    pub total_tours: u64,
    pub total_ranked_entries: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArcadeRankedEntry {
    pub rank: u64,
    pub id: i64,
    pub game_id: ArcadeGameId,
    pub nickname: String,
    pub score: u32,
    pub stage_reached: u32,
    pub detail: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameSummary {
    pub game_id: String,
    pub total_entries: u64,
    pub top_score: Option<u32>,
    pub top_nickname: Option<String>,
}

#[derive(Debug)]
pub enum DbError {
    Io(std::io::Error),
    Sqlite(rusqlite::Error),
    Join(tokio::task::JoinError),
    Score(ScoreError),
    LockPoisoned,
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "database directory io error: {err}"),
            Self::Sqlite(err) => write!(f, "sqlite error: {err}"),
            Self::Join(err) => write!(f, "blocking database task failed: {err}"),
            Self::Score(err) => write!(f, "corrupt stored score data: {err}"),
            Self::LockPoisoned => write!(f, "database mutex poisoned"),
        }
    }
}

impl std::error::Error for DbError {}

impl From<std::io::Error> for DbError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<rusqlite::Error> for DbError {
    fn from(err: rusqlite::Error) -> Self {
        Self::Sqlite(err)
    }
}

impl From<tokio::task::JoinError> for DbError {
    fn from(err: tokio::task::JoinError) -> Self {
        Self::Join(err)
    }
}

impl From<ScoreError> for DbError {
    fn from(err: ScoreError) -> Self {
        Self::Score(err)
    }
}

#[derive(Clone)]
pub struct RankingRepository {
    conn: Arc<Mutex<Connection>>,
}

impl RankingRepository {
    pub fn open(location: DbLocation) -> Result<Self, DbError> {
        let conn = match location {
            DbLocation::InMemory => Connection::open_in_memory()?,
            DbLocation::File(path) => {
                if let Some(parent) = path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    fs::create_dir_all(parent)?;
                }
                let connection = Connection::open(path)?;
                connection.execute_batch(
                    "PRAGMA journal_mode = WAL;
                     PRAGMA synchronous = NORMAL;",
                )?;
                connection
            }
        };

        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS scores (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                nickname TEXT NOT NULL,
                score INTEGER NOT NULL,
                chocolates_sold INTEGER NOT NULL,
                slammed_count INTEGER NOT NULL,
                perfect_houses INTEGER NOT NULL,
                max_streak INTEGER NOT NULL,
                grade TEXT NOT NULL,
                created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
            );

            CREATE INDEX IF NOT EXISTS idx_scores_rank
                ON scores (score DESC, chocolates_sold DESC, id ASC);

            CREATE INDEX IF NOT EXISTS idx_scores_choco
                ON scores (chocolates_sold DESC, score DESC, id ASC);

            CREATE INDEX IF NOT EXISTS idx_scores_created_at
                ON scores (created_at DESC);

            CREATE TABLE IF NOT EXISTS global_stats (
                key TEXT PRIMARY KEY,
                value INTEGER NOT NULL DEFAULT 0
            );

            INSERT OR IGNORE INTO global_stats (key, value) VALUES ('total_slammed', 0);
            INSERT OR IGNORE INTO global_stats (key, value) VALUES ('total_sold', 0);
            INSERT OR IGNORE INTO global_stats (key, value) VALUES ('total_tours', 0);

            CREATE TABLE IF NOT EXISTS arcade_scores (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                game_id TEXT NOT NULL,
                nickname TEXT NOT NULL,
                score INTEGER NOT NULL,
                stage_reached INTEGER NOT NULL,
                detail TEXT NOT NULL,
                created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
            );

            CREATE INDEX IF NOT EXISTS idx_arcade_scores_rank
                ON arcade_scores (game_id, score DESC, stage_reached DESC, id ASC);",
        )?;

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    pub async fn add_score(
        &self,
        nickname: Nickname,
        evaluation: TourEvaluation,
        leaderboard_limit: usize,
    ) -> Result<(RankedEntry, GlobalStats, Vec<RankedEntry>), DbError> {
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let guard = conn.lock().map_err(|_| DbError::LockPoisoned)?;
            guard.execute(
                "INSERT INTO scores (
                    nickname, score, chocolates_sold, slammed_count,
                    perfect_houses, max_streak, grade
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    nickname.as_str(),
                    evaluation.score,
                    evaluation.chocolates_sold,
                    evaluation.slammed_count,
                    evaluation.perfect_houses,
                    evaluation.max_streak,
                    evaluation.grade.as_str(),
                ],
            )?;
            let id = guard.last_insert_rowid();

            guard.execute(
                "UPDATE global_stats SET value = value + 1 WHERE key = ?1",
                params![StatCounter::TotalTours.key()],
            )?;

            let created_at: String = guard.query_row(
                "SELECT created_at FROM scores WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )?;

            let rank: i64 = guard.query_row(
                "SELECT COUNT(*) + 1
                 FROM scores
                 WHERE score > ?1
                    OR (score = ?1 AND chocolates_sold > ?2)
                    OR (score = ?1 AND chocolates_sold = ?2 AND id < ?3)",
                params![evaluation.score, evaluation.chocolates_sold, id],
                |row| row.get(0),
            )?;

            let entry = RankedEntry {
                rank: rank.max(1) as u64,
                id,
                nickname: nickname.as_str().to_owned(),
                score: evaluation.score,
                chocolates_sold: evaluation.chocolates_sold,
                slammed_count: evaluation.slammed_count,
                perfect_houses: evaluation.perfect_houses,
                max_streak: evaluation.max_streak,
                grade: evaluation.grade,
                created_at,
            };

            let stats = read_global_stats(&guard)?;
            let leaderboard = read_top_scores(
                &guard,
                leaderboard_limit,
                LeaderboardPeriod::All,
                LeaderboardCategory::Score,
            )?;
            Ok((entry, stats, leaderboard))
        })
        .await?
    }

    pub async fn add_arcade_score(
        &self,
        game_id: ArcadeGameId,
        nickname: Nickname,
        evaluation: ArcadeEvaluation,
        leaderboard_limit: usize,
    ) -> Result<(ArcadeRankedEntry, Vec<ArcadeRankedEntry>), DbError> {
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let guard = conn.lock().map_err(|_| DbError::LockPoisoned)?;
            guard.execute(
                "INSERT INTO arcade_scores (game_id, nickname, score, stage_reached, detail)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    game_id.as_str(),
                    nickname.as_str(),
                    evaluation.score,
                    evaluation.stage_reached,
                    evaluation.detail,
                ],
            )?;
            let id = guard.last_insert_rowid();

            let created_at: String = guard.query_row(
                "SELECT created_at FROM arcade_scores WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )?;

            let rank: i64 = guard.query_row(
                "SELECT COUNT(*) + 1
                 FROM arcade_scores
                 WHERE game_id = ?1
                   AND (
                       score > ?2
                       OR (score = ?2 AND stage_reached > ?3)
                       OR (score = ?2 AND stage_reached = ?3 AND id < ?4)
                   )",
                params![game_id.as_str(), evaluation.score, evaluation.stage_reached, id],
                |row| row.get(0),
            )?;

            let entry = ArcadeRankedEntry {
                rank: rank.max(1) as u64,
                id,
                game_id,
                nickname: nickname.as_str().to_owned(),
                score: evaluation.score,
                stage_reached: evaluation.stage_reached,
                detail: evaluation.detail,
                created_at,
            };

            let leaderboard = read_arcade_leaderboard(&guard, game_id, leaderboard_limit)?;
            Ok((entry, leaderboard))
        })
        .await?
    }

    pub async fn get_arcade_leaderboard(
        &self,
        game_id: ArcadeGameId,
        limit: usize,
    ) -> Result<Vec<ArcadeRankedEntry>, DbError> {
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let guard = conn.lock().map_err(|_| DbError::LockPoisoned)?;
            read_arcade_leaderboard(&guard, game_id, limit)
        })
        .await?
    }

    pub async fn get_hub_summary(&self) -> Result<Vec<GameSummary>, DbError> {
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let guard = conn.lock().map_err(|_| DbError::LockPoisoned)?;
            let mut summaries = Vec::with_capacity(3);

            let saranghaeyo_count: i64 =
                guard.query_row("SELECT COUNT(*) FROM scores", [], |row| row.get(0))?;
            let saranghaeyo_top: Option<(u32, String)> = guard
                .query_row(
                    "SELECT score, nickname FROM scores
                     ORDER BY score DESC, chocolates_sold DESC, id ASC
                     LIMIT 1",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            summaries.push(GameSummary {
                game_id: "saranghaeyo".to_owned(),
                total_entries: saranghaeyo_count.max(0) as u64,
                top_score: saranghaeyo_top.as_ref().map(|(s, _)| *s),
                top_nickname: saranghaeyo_top.map(|(_, n)| n),
            });

            for game_id in [ArcadeGameId::Maze, ArcadeGameId::Blockheads] {
                let count: i64 = guard.query_row(
                    "SELECT COUNT(*) FROM arcade_scores WHERE game_id = ?1",
                    params![game_id.as_str()],
                    |row| row.get(0),
                )?;
                let top: Option<(u32, String)> = guard
                    .query_row(
                        "SELECT score, nickname FROM arcade_scores
                         WHERE game_id = ?1
                         ORDER BY score DESC, stage_reached DESC, id ASC
                         LIMIT 1",
                        params![game_id.as_str()],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()?;
                summaries.push(GameSummary {
                    game_id: game_id.as_str().to_owned(),
                    total_entries: count.max(0) as u64,
                    top_score: top.as_ref().map(|(s, _)| *s),
                    top_nickname: top.map(|(_, n)| n),
                });
            }

            Ok(summaries)
        })
        .await?
    }

    pub async fn increment_counter(
        &self,
        counter: StatCounter,
        amount: u64,
    ) -> Result<GlobalStats, DbError> {
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let guard = conn.lock().map_err(|_| DbError::LockPoisoned)?;
            guard.execute(
                "UPDATE global_stats SET value = value + ?1 WHERE key = ?2",
                params![amount as i64, counter.key()],
            )?;
            read_global_stats(&guard)
        })
        .await?
    }

    pub async fn get_leaderboard_and_stats(
        &self,
        limit: usize,
    ) -> Result<(Vec<RankedEntry>, GlobalStats), DbError> {
        self.get_filtered_leaderboard_and_stats(
            limit,
            LeaderboardPeriod::All,
            LeaderboardCategory::Score,
        )
        .await
    }

    pub async fn get_filtered_leaderboard_and_stats(
        &self,
        limit: usize,
        period: LeaderboardPeriod,
        category: LeaderboardCategory,
    ) -> Result<(Vec<RankedEntry>, GlobalStats), DbError> {
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let guard = conn.lock().map_err(|_| DbError::LockPoisoned)?;
            let leaderboard = read_top_scores(&guard, limit, period, category)?;
            let stats = read_global_stats(&guard)?;
            Ok((leaderboard, stats))
        })
        .await?
    }

    pub async fn get_global_stats(&self) -> Result<GlobalStats, DbError> {
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let guard = conn.lock().map_err(|_| DbError::LockPoisoned)?;
            read_global_stats(&guard)
        })
        .await?
    }

    pub async fn checkpoint(&self) -> Result<(), DbError> {
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let guard = conn.lock().map_err(|_| DbError::LockPoisoned)?;
            guard.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
            Ok(())
        })
        .await?
    }
}

fn read_arcade_leaderboard(
    conn: &Connection,
    game_id: ArcadeGameId,
    limit: usize,
) -> Result<Vec<ArcadeRankedEntry>, DbError> {
    let clamped = limit.clamp(1, 50) as i64;
    let mut stmt = conn.prepare(
        "SELECT id, nickname, score, stage_reached, detail, created_at
         FROM arcade_scores
         WHERE game_id = ?1
         ORDER BY score DESC, stage_reached DESC, id ASC
         LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![game_id.as_str(), clamped], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, u32>(2)?,
            row.get::<_, u32>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
        ))
    })?;

    let mut entries = Vec::new();
    for (idx, row_result) in rows.enumerate() {
        let (id, nickname, score, stage_reached, detail, created_at) = row_result?;
        entries.push(ArcadeRankedEntry {
            rank: (idx + 1) as u64,
            id,
            game_id,
            nickname,
            score,
            stage_reached,
            detail,
            created_at,
        });
    }
    Ok(entries)
}

fn read_top_scores(
    conn: &Connection,
    limit: usize,
    period: LeaderboardPeriod,
    category: LeaderboardCategory,
) -> Result<Vec<RankedEntry>, DbError> {
    let clamped = limit.clamp(1, 50) as i64;
    // Period boundaries use KST (UTC+9) calendar midnight converted back to UTC ISO-8601
    // so created_at index ordering matches lexicographical string comparison.
    let sql = match (period, category) {
        (LeaderboardPeriod::All, LeaderboardCategory::Score) => {
            "SELECT id, nickname, score, chocolates_sold, slammed_count,
                    perfect_houses, max_streak, grade, created_at
             FROM scores
             ORDER BY score DESC, chocolates_sold DESC, id ASC
             LIMIT ?1"
        }
        (LeaderboardPeriod::All, LeaderboardCategory::Chocolates) => {
            "SELECT id, nickname, score, chocolates_sold, slammed_count,
                    perfect_houses, max_streak, grade, created_at
             FROM scores
             ORDER BY chocolates_sold DESC, score DESC, id ASC
             LIMIT ?1"
        }
        (LeaderboardPeriod::Daily, LeaderboardCategory::Score) => {
            "SELECT id, nickname, score, chocolates_sold, slammed_count,
                    perfect_houses, max_streak, grade, created_at
             FROM scores
             WHERE created_at >= strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '+9 hours', 'start of day', '-9 hours')
             ORDER BY score DESC, chocolates_sold DESC, id ASC
             LIMIT ?1"
        }
        (LeaderboardPeriod::Daily, LeaderboardCategory::Chocolates) => {
            "SELECT id, nickname, score, chocolates_sold, slammed_count,
                    perfect_houses, max_streak, grade, created_at
             FROM scores
             WHERE created_at >= strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '+9 hours', 'start of day', '-9 hours')
             ORDER BY chocolates_sold DESC, score DESC, id ASC
             LIMIT ?1"
        }
        (LeaderboardPeriod::Weekly, LeaderboardCategory::Score) => {
            "SELECT id, nickname, score, chocolates_sold, slammed_count,
                    perfect_houses, max_streak, grade, created_at
             FROM scores
             WHERE created_at >= strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '+9 hours', 'start of day', '-6 days', '-9 hours')
             ORDER BY score DESC, chocolates_sold DESC, id ASC
             LIMIT ?1"
        }
        (LeaderboardPeriod::Weekly, LeaderboardCategory::Chocolates) => {
            "SELECT id, nickname, score, chocolates_sold, slammed_count,
                    perfect_houses, max_streak, grade, created_at
             FROM scores
             WHERE created_at >= strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '+9 hours', 'start of day', '-6 days', '-9 hours')
             ORDER BY chocolates_sold DESC, score DESC, id ASC
             LIMIT ?1"
        }
    };

    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params![clamped], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, u32>(2)?,
            row.get::<_, u32>(3)?,
            row.get::<_, u32>(4)?,
            row.get::<_, u32>(5)?,
            row.get::<_, u32>(6)?,
            row.get::<_, String>(7)?,
            row.get::<_, String>(8)?,
        ))
    })?;

    let mut entries = Vec::new();
    for (idx, row_result) in rows.enumerate() {
        let (
            id,
            nickname,
            score,
            chocolates_sold,
            slammed_count,
            perfect_houses,
            max_streak,
            grade_str,
            created_at,
        ) = row_result?;
        entries.push(RankedEntry {
            rank: (idx + 1) as u64,
            id,
            nickname,
            score,
            chocolates_sold,
            slammed_count,
            perfect_houses,
            max_streak,
            grade: Grade::from_db_str(&grade_str)?,
            created_at,
        });
    }

    Ok(entries)
}

fn read_global_stats(conn: &Connection) -> Result<GlobalStats, DbError> {
    let mut stmt = conn.prepare("SELECT key, value FROM global_stats")?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })?;

    let mut stats = GlobalStats::default();
    for row_result in rows {
        let (key, value) = row_result?;
        let count = value.max(0) as u64;
        match key.as_str() {
            "total_slammed" => stats.total_slammed = count,
            "total_sold" => stats.total_sold = count,
            "total_tours" => stats.total_tours = count,
            _ => {}
        }
    }

    let ranked_count: i64 =
        conn.query_row("SELECT COUNT(*) FROM scores", [], |row| row.get(0))?;
    stats.total_ranked_entries = ranked_count.max(0) as u64;

    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn leaderboard_filters_by_period_and_category() {
        let repo = RankingRepository::open(DbLocation::InMemory).expect("in-memory sqlite");

        {
            let conn = repo.conn.lock().expect("db lock");
            conn.execute(
                "INSERT INTO scores (nickname, score, chocolates_sold, slammed_count, perfect_houses, max_streak, grade, created_at)
                 VALUES ('오늘점수왕', 4350, 1, 5, 6, 6, 'S', strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))",
                [],
            )
            .expect("insert today score");
            conn.execute(
                "INSERT INTO scores (nickname, score, chocolates_sold, slammed_count, perfect_houses, max_streak, grade, created_at)
                 VALUES ('오늘초코왕', 3900, 3, 3, 4, 4, 'S', strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))",
                [],
            )
            .expect("insert today choco");
            conn.execute(
                "INSERT INTO scores (nickname, score, chocolates_sold, slammed_count, perfect_houses, max_streak, grade, created_at)
                 VALUES ('주간고수', 4650, 2, 4, 6, 6, 'S', strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-3 days'))",
                [],
            )
            .expect("insert weekly score");
            conn.execute(
                "INSERT INTO scores (nickname, score, chocolates_sold, slammed_count, perfect_houses, max_streak, grade, created_at)
                 VALUES ('전설의뚱이', 4950, 4, 2, 6, 6, 'S', strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-20 days'))",
                [],
            )
            .expect("insert old score");
        }

        let (daily_score, _) = repo
            .get_filtered_leaderboard_and_stats(10, LeaderboardPeriod::Daily, LeaderboardCategory::Score)
            .await
            .expect("daily score");
        let daily_names: Vec<&str> = daily_score.iter().map(|e| e.nickname.as_str()).collect();
        assert_eq!(daily_names, vec!["오늘점수왕", "오늘초코왕"]);

        let (daily_choco, _) = repo
            .get_filtered_leaderboard_and_stats(10, LeaderboardPeriod::Daily, LeaderboardCategory::Chocolates)
            .await
            .expect("daily choco");
        let daily_choco_names: Vec<&str> = daily_choco.iter().map(|e| e.nickname.as_str()).collect();
        assert_eq!(daily_choco_names, vec!["오늘초코왕", "오늘점수왕"]);

        let (weekly_score, _) = repo
            .get_filtered_leaderboard_and_stats(10, LeaderboardPeriod::Weekly, LeaderboardCategory::Score)
            .await
            .expect("weekly score");
        let weekly_names: Vec<&str> = weekly_score.iter().map(|e| e.nickname.as_str()).collect();
        assert_eq!(weekly_names, vec!["주간고수", "오늘점수왕", "오늘초코왕"]);

        let (all_choco, _) = repo
            .get_filtered_leaderboard_and_stats(10, LeaderboardPeriod::All, LeaderboardCategory::Chocolates)
            .await
            .expect("all choco");
        let all_choco_names: Vec<&str> = all_choco.iter().map(|e| e.nickname.as_str()).collect();
        assert_eq!(
            all_choco_names,
            vec!["전설의뚱이", "오늘초코왕", "주간고수", "오늘점수왕"]
        );
    }

    #[tokio::test]
    async fn arcade_scores_rank_per_game_and_feed_hub_summary() {
        let repo = RankingRepository::open(DbLocation::InMemory).expect("in-memory sqlite");

        let (e1, _) = repo
            .add_arcade_score(
                ArcadeGameId::Maze,
                Nickname::parse("팩맨초보").expect("nick"),
                ArcadeEvaluation {
                    score: 1200,
                    stage_reached: 1,
                    detail: "스테이지 1".to_owned(),
                },
                10,
            )
            .await
            .expect("insert maze 1");
        assert_eq!(e1.rank, 1);

        let (e2, lb) = repo
            .add_arcade_score(
                ArcadeGameId::Maze,
                Nickname::parse("미로고수").expect("nick"),
                ArcadeEvaluation {
                    score: 3400,
                    stage_reached: 2,
                    detail: "스테이지 2".to_owned(),
                },
                10,
            )
            .await
            .expect("insert maze 2");
        assert_eq!(e2.rank, 1);
        assert_eq!(lb.len(), 2);
        assert_eq!(lb[0].nickname, "미로고수");

        let _ = repo
            .add_arcade_score(
                ArcadeGameId::Blockheads,
                Nickname::parse("광부").expect("nick"),
                ArcadeEvaluation {
                    score: 2150,
                    stage_reached: 3,
                    detail: "3일 생존".to_owned(),
                },
                10,
            )
            .await
            .expect("insert bh");

        let summary = repo.get_hub_summary().await.expect("hub summary");
        assert_eq!(summary.len(), 3);
        let maze_summary = summary.iter().find(|g| g.game_id == "maze").expect("maze");
        assert_eq!(maze_summary.total_entries, 2);
        assert_eq!(maze_summary.top_score, Some(3400));
        assert_eq!(maze_summary.top_nickname.as_deref(), Some("미로고수"));

        let bh_summary = summary.iter().find(|g| g.game_id == "blockheads").expect("bh");
        assert_eq!(bh_summary.total_entries, 1);
        assert_eq!(bh_summary.top_score, Some(2150));
    }
}
