//! 外部书目 Provider 的保护层：并发上限、超时和连续失败熔断。

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use elib_app::{MetadataProvider, ProviderError};
use elib_domain::BookMetadata;
use tokio::sync::Semaphore;

const DEFAULT_MAX_INFLIGHT: usize = 4;
const DEFAULT_FAILURE_THRESHOLD: u32 = 5;
const DEFAULT_OPEN_SECONDS: u64 = 30;

struct BreakerState {
    failures: u32,
    open_until: Option<Instant>,
}

pub struct ProtectedProvider {
    inner: Arc<dyn MetadataProvider>,
    permits: Arc<Semaphore>,
    breaker: Mutex<BreakerState>,
    timeout: Duration,
    failure_threshold: u32,
    open_for: Duration,
}

impl ProtectedProvider {
    pub fn new(inner: Arc<dyn MetadataProvider>, timeout: Duration) -> Self {
        Self {
            inner,
            permits: Arc::new(Semaphore::new(DEFAULT_MAX_INFLIGHT)),
            breaker: Mutex::new(BreakerState {
                failures: 0,
                open_until: None,
            }),
            timeout,
            failure_threshold: DEFAULT_FAILURE_THRESHOLD,
            open_for: Duration::from_secs(DEFAULT_OPEN_SECONDS),
        }
    }

    fn allow(&self) -> bool {
        let Ok(mut breaker) = self.breaker.lock() else {
            return false;
        };
        if let Some(until) = breaker.open_until {
            if Instant::now() < until {
                return false;
            }
            breaker.open_until = None;
            breaker.failures = 0;
        }
        true
    }

    fn success(&self) {
        if let Ok(mut breaker) = self.breaker.lock() {
            breaker.failures = 0;
            breaker.open_until = None;
        }
    }

    fn failure(&self) {
        if let Ok(mut breaker) = self.breaker.lock() {
            breaker.failures = breaker.failures.saturating_add(1);
            if breaker.failures >= self.failure_threshold {
                breaker.open_until = Some(Instant::now() + self.open_for);
            }
        }
    }
}

#[async_trait]
impl MetadataProvider for ProtectedProvider {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    async fn lookup(&self, isbn13: &str) -> Result<Option<BookMetadata>, ProviderError> {
        if !self.allow() {
            return Err(ProviderError::Upstream(format!(
                "{} 暂时熔断",
                self.inner.name()
            )));
        }
        let _permit = tokio::time::timeout(self.timeout, Arc::clone(&self.permits).acquire_owned())
            .await
            .map_err(|_| ProviderError::Upstream("Provider 并发已满".to_string()))?
            .map_err(|_| ProviderError::Upstream("Provider 并发已关闭".to_string()))?;
        let result = tokio::time::timeout(self.timeout, self.inner.lookup(isbn13)).await;
        match result {
            Ok(Ok(value)) => {
                self.success();
                Ok(value)
            }
            Ok(Err(error)) => {
                self.failure();
                Err(error)
            }
            Err(_) => {
                self.failure();
                Err(ProviderError::Upstream(format!(
                    "{} 查询超时",
                    self.inner.name()
                )))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;
    use elib_app::MetadataProvider;

    struct FailingProvider {
        calls: AtomicU32,
    }

    #[async_trait]
    impl MetadataProvider for FailingProvider {
        fn name(&self) -> &'static str {
            "failing"
        }

        async fn lookup(&self, _isbn13: &str) -> Result<Option<BookMetadata>, ProviderError> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            Err(ProviderError::Http("boom".to_string()))
        }
    }

    #[tokio::test]
    async fn opens_after_consecutive_failures() {
        let inner = Arc::new(FailingProvider {
            calls: AtomicU32::new(0),
        });
        let guard = ProtectedProvider::new(inner.clone(), Duration::from_secs(1));
        for _ in 0..DEFAULT_FAILURE_THRESHOLD {
            assert!(guard.lookup("9780000000000").await.is_err());
        }
        assert_eq!(
            inner.calls.load(Ordering::Relaxed),
            DEFAULT_FAILURE_THRESHOLD
        );
        assert!(guard.lookup("9780000000000").await.is_err());
        assert_eq!(
            inner.calls.load(Ordering::Relaxed),
            DEFAULT_FAILURE_THRESHOLD
        );
    }
}
