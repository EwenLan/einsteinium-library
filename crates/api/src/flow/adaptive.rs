//! 延迟驱动的读预算自适应：平均延迟高则减 1 个许可，低则加 1 个。
//! 默认关闭；启用后仅在 [adaptive_min_read_inflight, read_max_inflight] 内调整。

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use tokio::sync::Semaphore;

use super::config::FlowConfig;

pub(super) struct AdaptiveState {
    current: AtomicUsize,
    minimum: usize,
    maximum: usize,
    high_latency_ms: f64,
    low_latency_ms: f64,
    interval: Duration,
    latency_micros: AtomicU64,
    latency_count: AtomicU64,
}

impl AdaptiveState {
    pub(super) fn new(config: &FlowConfig) -> Self {
        Self {
            current: AtomicUsize::new(config.read_max_inflight),
            minimum: config.adaptive_min_read_inflight,
            maximum: config.read_max_inflight,
            high_latency_ms: config.adaptive_high_latency_ms as f64,
            low_latency_ms: config.adaptive_low_latency_ms as f64,
            interval: Duration::from_millis(config.adaptive_interval_ms),
            latency_micros: AtomicU64::new(0),
            latency_count: AtomicU64::new(0),
        }
    }

    pub(super) fn record(&self, duration: Duration) {
        let micros = duration.as_micros().min(u64::MAX as u128) as u64;
        self.latency_micros.fetch_add(micros, Ordering::Relaxed);
        self.latency_count.fetch_add(1, Ordering::Relaxed);
    }

    pub(super) fn current(&self) -> usize {
        self.current.load(Ordering::Relaxed)
    }

    pub(super) fn adjust(&self, semaphore: &Arc<Semaphore>) {
        let count = self.latency_count.swap(0, Ordering::Relaxed);
        let micros = self.latency_micros.swap(0, Ordering::Relaxed);
        if count == 0 {
            return;
        }
        let average_ms = micros as f64 / count as f64 / 1000.0;
        let current = self.current.load(Ordering::Relaxed);
        if average_ms > self.high_latency_ms && current > self.minimum {
            let drop = 1usize.min(semaphore.available_permits());
            if drop > 0 {
                let forgotten = semaphore.forget_permits(drop);
                self.current.store(current - forgotten, Ordering::Relaxed);
            }
        } else if average_ms < self.low_latency_ms && current < self.maximum {
            semaphore.add_permits(1);
            self.current.store(current + 1, Ordering::Relaxed);
        }
    }

    pub(super) fn spawn(self: &Arc<Self>, semaphore: Arc<Semaphore>) {
        let state = Arc::clone(self);
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        handle.spawn(async move {
            let mut ticker = tokio::time::interval(state.interval);
            loop {
                ticker.tick().await;
                state.adjust(&semaphore);
            }
        });
    }
}
