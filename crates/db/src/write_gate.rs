use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use tokio::sync::oneshot;

/// 写事务优先级；数值越小越优先。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WritePriority {
    Immediate,
    Durable,
}

impl WritePriority {
    fn rank(self) -> u8 {
        match self {
            Self::Immediate => 0,
            Self::Durable => 1,
        }
    }
}

struct Waiter {
    priority: WritePriority,
    reply: oneshot::Sender<()>,
}

struct State {
    active: bool,
    waiters: VecDeque<Waiter>,
}

pub(crate) struct WriteGate {
    state: Mutex<State>,
}

impl WriteGate {
    pub(crate) fn new() -> Self {
        Self {
            state: Mutex::new(State {
                active: false,
                waiters: VecDeque::new(),
            }),
        }
    }

    pub(crate) async fn acquire(self: &Arc<Self>, priority: WritePriority) -> WritePermit {
        loop {
            let receiver = {
                let mut state = self.lock();
                if !state.active {
                    state.active = true;
                    return WritePermit {
                        gate: Arc::clone(self),
                    };
                }
                let (reply, receiver) = oneshot::channel();
                state.waiters.push_back(Waiter { priority, reply });
                receiver
            };
            if receiver.await.is_ok() {
                return WritePermit {
                    gate: Arc::clone(self),
                };
            }
        }
    }

    fn release(&self) {
        let mut state = self.lock();
        while let Some(index) = next_waiter(&state.waiters) {
            if let Some(waiter) = state.waiters.remove(index)
                && waiter.reply.send(()).is_ok()
            {
                return;
            }
        }
        state.active = false;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn next_waiter(waiters: &VecDeque<Waiter>) -> Option<usize> {
    waiters
        .iter()
        .enumerate()
        .min_by_key(|(_, waiter)| waiter.priority.rank())
        .map(|(index, _)| index)
}

pub(crate) struct WritePermit {
    gate: Arc<WriteGate>,
}

impl Drop for WritePermit {
    fn drop(&mut self) {
        self.gate.release();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use tokio::sync::mpsc;

    use super::*;

    #[tokio::test]
    async fn immediate_waiter_jumps_ahead_of_durable() {
        let gate = Arc::new(WriteGate::new());
        let first = gate.acquire(WritePriority::Durable).await;
        let (tx, mut rx) = mpsc::unbounded_channel();
        let durable_gate = Arc::clone(&gate);
        let durable_tx = tx.clone();
        tokio::spawn(async move {
            let _permit = durable_gate.acquire(WritePriority::Durable).await;
            let _ = durable_tx.send("durable");
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        let immediate_gate = Arc::clone(&gate);
        tokio::spawn(async move {
            let _permit = immediate_gate.acquire(WritePriority::Immediate).await;
            let _ = tx.send("immediate");
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        drop(first);
        let first_released = rx.recv().await.expect("waiter");
        assert_eq!(first_released, "immediate");
    }
}
