use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const PRUNE_THRESHOLD: usize = 1024;

struct Bucket {
    count: u32,
    reset_at: Instant,
}

pub struct RateLimiter {
    window: Duration,
    max_hits: u32,
    buckets: Mutex<HashMap<IpAddr, Bucket>>,
}

impl RateLimiter {
    pub fn new(window: Duration, max_hits: u32) -> Self {
        Self {
            window,
            max_hits,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    pub fn allow(&self, ip: IpAddr) -> bool {
        let now = Instant::now();
        let Ok(mut guard) = self.buckets.lock() else {
            return false;
        };

        if guard.len() >= PRUNE_THRESHOLD {
            guard.retain(|_, bucket| now < bucket.reset_at);
        }

        match guard.get_mut(&ip) {
            Some(bucket) if now < bucket.reset_at => {
                if bucket.count >= self.max_hits {
                    return false;
                }
                bucket.count += 1;
                true
            }
            _ => {
                guard.insert(
                    ip,
                    Bucket {
                        count: 1,
                        reset_at: now + self.window,
                    },
                );
                true
            }
        }
    }
}
