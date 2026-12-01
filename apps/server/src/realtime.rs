use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tokio::sync::broadcast;

use crate::db::{GlobalStats, RankedEntry};

const MAX_RECENT_TICKER: usize = 15;
const BROADCAST_CAPACITY: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TickerKind {
    Sold,
    Slammed,
    Rank,
}

#[derive(Debug, Clone, Serialize)]
pub struct TickerEvent {
    pub id: String,
    pub kind: TickerKind,
    pub message: String,
    pub ts: u64,
}

#[derive(Debug, Clone)]
pub enum StreamEvent {
    Presence {
        online_count: usize,
    },
    Leaderboard {
        leaderboard: Vec<RankedEntry>,
        stats: GlobalStats,
    },
    Stats {
        stats: GlobalStats,
    },
    Ticker(TickerEvent),
}

impl StreamEvent {
    pub fn event_name(&self) -> &'static str {
        match self {
            Self::Presence { .. } => "presence",
            Self::Leaderboard { .. } => "leaderboard",
            Self::Stats { .. } => "stats",
            Self::Ticker(_) => "ticker",
        }
    }

    pub fn to_json_payload(&self) -> Result<String, serde_json::Error> {
        match self {
            Self::Presence { online_count } => {
                serde_json::to_string(&serde_json::json!({ "onlineCount": online_count }))
            }
            Self::Leaderboard { leaderboard, stats } => serde_json::to_string(
                &serde_json::json!({ "leaderboard": leaderboard, "stats": stats }),
            ),
            Self::Stats { stats } => serde_json::to_string(&serde_json::json!({ "stats": stats })),
            Self::Ticker(event) => serde_json::to_string(event),
        }
    }
}

pub struct RealtimeHub {
    online_count: AtomicUsize,
    next_event_seq: AtomicU64,
    tx: broadcast::Sender<StreamEvent>,
    recent_ticker: RwLock<VecDeque<TickerEvent>>,
}

impl RealtimeHub {
    pub fn new() -> Arc<Self> {
        let (tx, _) = broadcast::channel(BROADCAST_CAPACITY);
        Arc::new(Self {
            online_count: AtomicUsize::new(0),
            next_event_seq: AtomicU64::new(1),
            tx,
            recent_ticker: RwLock::new(VecDeque::with_capacity(MAX_RECENT_TICKER)),
        })
    }

    pub fn online_count(&self) -> usize {
        self.online_count.load(Ordering::SeqCst)
    }

    pub fn connect(self: &Arc<Self>) -> (PresenceGuard, broadcast::Receiver<StreamEvent>) {
        let rx = self.tx.subscribe();
        let count = self.online_count.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = self.tx.send(StreamEvent::Presence {
            online_count: count,
        });
        (
            PresenceGuard {
                hub: Arc::clone(self),
            },
            rx,
        )
    }

    pub fn broadcast_leaderboard(&self, leaderboard: Vec<RankedEntry>, stats: GlobalStats) {
        let _ = self
            .tx
            .send(StreamEvent::Leaderboard { leaderboard, stats });
    }

    pub fn broadcast_stats(&self, stats: GlobalStats) {
        let _ = self.tx.send(StreamEvent::Stats { stats });
    }

    pub fn push_ticker(&self, kind: TickerKind, message: String) -> TickerEvent {
        let seq = self.next_event_seq.fetch_add(1, Ordering::Relaxed);
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let entry = TickerEvent {
            id: format!("{ts}-{seq}"),
            kind,
            message,
            ts,
        };

        if let Ok(mut guard) = self.recent_ticker.write() {
            guard.push_front(entry.clone());
            while guard.len() > MAX_RECENT_TICKER {
                guard.pop_back();
            }
        }

        let _ = self.tx.send(StreamEvent::Ticker(entry.clone()));
        entry
    }

    pub fn recent_ticker(&self) -> Vec<TickerEvent> {
        self.recent_ticker
            .read()
            .map(|guard| guard.iter().cloned().collect())
            .unwrap_or_default()
    }
}

pub struct PresenceGuard {
    hub: Arc<RealtimeHub>,
}

impl Drop for PresenceGuard {
    fn drop(&mut self) {
        let prev = self.hub.online_count.fetch_sub(1, Ordering::SeqCst);
        let current = prev.saturating_sub(1);
        let _ = self.hub.tx.send(StreamEvent::Presence {
            online_count: current,
        });
    }
}
