use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use thiserror::Error;
use tokio::sync::oneshot;

type Job = Box<dyn FnOnce() + Send + 'static>;

#[derive(Debug, Error)]
pub enum BlockingError {
    #[error("blocking 线程池不可用")]
    Closed,
    #[error("blocking 任务被取消或 panic")]
    Cancelled,
    #[error("blocking 线程池启动失败: {0}")]
    Start(String),
    #[error("blocking 线程数必须大于 0")]
    Empty,
}

/// 启动时预创建固定数量 OS 线程；不使用 tokio 的按需 blocking 线程。
pub struct BlockingPool {
    sender: Sender<Job>,
    workers: usize,
}

impl BlockingPool {
    pub fn new(workers: usize) -> Result<Arc<Self>, BlockingError> {
        if workers == 0 {
            return Err(BlockingError::Empty);
        }
        let (sender, receiver) = mpsc::channel::<Job>();
        let receiver = Arc::new(Mutex::new(receiver));
        for index in 0..workers {
            let receiver = Arc::clone(&receiver);
            thread::Builder::new()
                .name(format!("elib-blocking-{index}"))
                .spawn(move || worker_loop(receiver))
                .map_err(|error| BlockingError::Start(error.to_string()))?;
        }
        Ok(Arc::new(Self { sender, workers }))
    }

    pub fn workers(&self) -> usize {
        self.workers
    }

    pub async fn run<T, F>(&self, task: F) -> Result<T, BlockingError>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        let (reply, receiver) = oneshot::channel();
        let job: Job = Box::new(move || {
            let _ = reply.send(task());
        });
        self.sender.send(job).map_err(|_| BlockingError::Closed)?;
        receiver.await.map_err(|_| BlockingError::Cancelled)
    }
}

fn worker_loop(receiver: Arc<Mutex<Receiver<Job>>>) {
    loop {
        let job = {
            let receiver = receiver
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            receiver.recv()
        };
        let Ok(job) = job else {
            return;
        };
        // 单个任务 panic 不应让固定池永久少一个线程。
        let _ = catch_unwind(AssertUnwindSafe(job));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[tokio::test]
    async fn runs_task_on_precreated_pool() {
        let pool = BlockingPool::new(2).expect("pool");
        assert_eq!(pool.workers(), 2);
        let value = tokio::time::timeout(Duration::from_secs(1), pool.run(|| 21 * 2))
            .await
            .expect("timeout")
            .expect("task");
        assert_eq!(value, 42);
    }

    #[tokio::test]
    async fn zero_workers_is_rejected() {
        assert!(matches!(BlockingPool::new(0), Err(BlockingError::Empty)));
    }
}
