use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

const MAX_TRACKED_KEYS: usize = 4096;

struct Bucket {
    tokens: f64,
    last: Instant,
}

pub(super) struct KeyedRateLimiter {
    rate_per_second: f64,
    burst: f64,
    buckets: Arc<Mutex<HashMap<String, Bucket>>>,
}

impl KeyedRateLimiter {
    pub(super) fn new(rate_per_second: f64, burst: f64) -> Self {
        Self {
            rate_per_second,
            burst,
            buckets: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub(super) fn allow(&self, key: &str) -> bool {
        let now = Instant::now();
        let Ok(mut buckets) = self.buckets.lock() else {
            return false;
        };
        if !buckets.contains_key(key) && buckets.len() >= MAX_TRACKED_KEYS {
            return false;
        }
        let bucket = buckets.entry(key.to_string()).or_insert(Bucket {
            tokens: self.burst,
            last: now,
        });
        let elapsed = now.saturating_duration_since(bucket.last).as_secs_f64();
        bucket.tokens = (bucket.tokens + elapsed * self.rate_per_second).min(self.burst);
        bucket.last = now;
        if bucket.tokens < 1.0 {
            return false;
        }
        bucket.tokens -= 1.0;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::KeyedRateLimiter;

    #[test]
    fn burst_is_enforced_per_key() {
        let limiter = KeyedRateLimiter::new(1.0, 2.0);
        assert!(limiter.allow("a"));
        assert!(limiter.allow("a"));
        assert!(!limiter.allow("a"));
        assert!(limiter.allow("b"));
    }
}
