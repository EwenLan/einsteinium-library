use std::sync::Arc;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::flow::KeyedLimiter;

#[derive(Clone)]
pub struct SseLimiter {
    global: Arc<Semaphore>,
    per_user: KeyedLimiter,
    per_ip: KeyedLimiter,
}

pub struct SsePermit {
    _global: OwnedSemaphorePermit,
    _user: OwnedSemaphorePermit,
    _ip: OwnedSemaphorePermit,
}

impl SseLimiter {
    pub fn new(limit: usize, per_user: usize, per_ip: usize) -> Self {
        Self {
            global: Arc::new(Semaphore::new(limit)),
            per_user: KeyedLimiter::new(per_user),
            per_ip: KeyedLimiter::new(per_ip),
        }
    }

    pub fn try_acquire(&self, user_id: &str, ip: &str) -> Option<SsePermit> {
        let global = Arc::clone(&self.global).try_acquire_owned().ok()?;
        let user = self.per_user.try_acquire(user_id)?;
        let ip = self.per_ip.try_acquire(ip)?;
        Some(SsePermit {
            _global: global,
            _user: user,
            _ip: ip,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_connections_per_user_and_ip() {
        let limiter = SseLimiter::new(2, 1, 1);
        let first = limiter.try_acquire("user", "ip").expect("first");
        assert!(limiter.try_acquire("user", "ip").is_none());
        assert!(limiter.try_acquire("other", "ip").is_none());
        assert!(limiter.try_acquire("user", "other").is_none());
        drop(first);
        assert!(limiter.try_acquire("user", "ip").is_some());
    }
}
