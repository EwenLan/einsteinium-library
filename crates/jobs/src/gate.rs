use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

const DEFAULT_ACQUIRE_TIMEOUT_MS: u64 = 250;

/// Immediate 短事务并发闸门；Durable Worker 不占用这些许可。
#[derive(Clone)]
pub struct ImmediateGate {
    permits: Arc<Semaphore>,
}

#[derive(Debug, thiserror::Error)]
pub enum GateError {
    #[error("Immediate 并发已达上限")]
    Busy,
}

impl ImmediateGate {
    pub fn new(limit: usize) -> Self {
        Self {
            permits: Arc::new(Semaphore::new(limit)),
        }
    }

    pub fn limit(&self) -> usize {
        self.permits.available_permits()
    }

    pub async fn acquire(&self) -> Result<OwnedSemaphorePermit, GateError> {
        let timeout = tokio::time::timeout(
            Duration::from_millis(DEFAULT_ACQUIRE_TIMEOUT_MS),
            Arc::clone(&self.permits).acquire_owned(),
        )
        .await
        .map_err(|_| GateError::Busy)?;
        timeout.map_err(|_| GateError::Busy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn gate_limits_concurrency() {
        let gate = ImmediateGate::new(1);
        let first = gate.acquire().await.expect("first");
        assert!(gate.acquire().await.is_err());
        drop(first);
        assert!(gate.acquire().await.is_ok());
    }
}
