use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use rusqlite::{Connection, params};
use serde::Serialize;

use crate::scoring::{Grade, Nickname, ScoreError, TourEvaluation};

#[derive(Debug, Clone)]
pub enum DbLocation {
    InMemory,
    File(PathBuf),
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

            CREATE TABLE IF NOT EXISTS global_stats (
                key TEXT PRIMARY KEY,
                value INTEGER NOT NULL DEFAULT 0
            );

            INSERT OR IGNORE INTO global_stats (key, value) VALUES ('total_slammed', 0);
            INSERT OR IGNORE INTO global_stats (key, value) VALUES ('total_sold', 0);
            INSERT OR IGNORE INTO global_stats (key, value) VALUES ('total_tours', 0);",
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
            let leaderboard = read_top_scores(&guard, leaderboard_limit)?;
            Ok((entry, stats, leaderboard))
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
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let guard = conn.lock().map_err(|_| DbError::LockPoisoned)?;
            let leaderboard = read_top_scores(&guard, limit)?;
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

fn read_top_scores(conn: &Connection, limit: usize) -> Result<Vec<RankedEntry>, DbError> {
    let clamped = limit.clamp(1, 50) as i64;
    let mut stmt = conn.prepare(
        "SELECT id, nickname, score, chocolates_sold, slammed_count,
                perfect_houses, max_streak, grade, created_at
         FROM scores
         ORDER BY score DESC, chocolates_sold DESC, id ASC
         LIMIT ?1",
    )?;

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
