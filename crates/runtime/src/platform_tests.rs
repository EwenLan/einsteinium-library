#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use async_trait::async_trait;
    use elib_jobs::{
        Agent, AgentDescriptor, AgentError, EffectContext, EffectOutput, ExecutionClass,
        ExecutionMode, JobPriority, JobState, JobSubmission, TransitionRule,
    };
    use serde_json::{Value, json};
    use tokio::sync::Notify;
    use tokio::time::timeout;

    use crate::{AgentPlatform, RuntimeConfig};

    struct FakeAgent {
        descriptor: AgentDescriptor,
    }

    #[async_trait]
    impl Agent for FakeAgent {
        fn descriptor(&self) -> &AgentDescriptor {
            &self.descriptor
        }

        async fn execute_effect(
            &self,
            _context: &EffectContext,
            effect: &str,
            _payload: &Value,
        ) -> Result<EffectOutput, AgentError> {
            if effect != "work" {
                return Err(AgentError::Terminal("bad effect".to_string()));
            }
            Ok(EffectOutput {
                result: Some(json!({"ok": true})),
                artifact: None,
            })
        }
    }

    fn agent(mode: ExecutionMode, kind: &'static str) -> Arc<dyn Agent> {
        const TRANSITIONS: &[TransitionRule] = &[TransitionRule {
            from: "queued",
            event: "start",
            to: "succeeded",
            effects: &["work"],
        }];
        Arc::new(FakeAgent {
            descriptor: AgentDescriptor {
                kind,
                mode,
                class: ExecutionClass::Batch,
                priority: JobPriority::Batch,
                initial_state: "queued",
                transitions: TRANSITIONS,
                terminal_states: &["succeeded"],
                effects: &["work"],
            },
        })
    }

    fn config() -> RuntimeConfig {
        RuntimeConfig {
            immediate_workers: 1,
            immediate_max_inflight: 1,
            batch_workers: 1,
            maintenance_workers: 1,
            ..RuntimeConfig::default()
        }
    }

    struct FailingAgent {
        descriptor: AgentDescriptor,
    }

    #[async_trait]
    impl Agent for FailingAgent {
        fn descriptor(&self) -> &AgentDescriptor {
            &self.descriptor
        }

        async fn execute_effect(
            &self,
            _context: &EffectContext,
            _effect: &str,
            _payload: &Value,
        ) -> Result<EffectOutput, AgentError> {
            Err(AgentError::Business {
                code: "BOOK_NOT_AVAILABLE".to_string(),
                message: "无可用馆藏".to_string(),
            })
        }
    }

    #[tokio::test]
    async fn immediate_business_error_maps_to_immediate_error() {
        const TRANSITIONS: &[TransitionRule] = &[TransitionRule {
            from: "received",
            event: "start",
            to: "succeeded",
            effects: &["execute"],
        }];
        let agent = Arc::new(FailingAgent {
            descriptor: AgentDescriptor {
                kind: "fail",
                mode: ExecutionMode::Immediate,
                class: ExecutionClass::Immediate,
                priority: JobPriority::Interactive,
                initial_state: "received",
                transitions: TRANSITIONS,
                terminal_states: &["succeeded"],
                effects: &["execute"],
            },
        });
        let platform = AgentPlatform::start(config(), vec![agent])
            .await
            .expect("platform start");
        let error = platform
            .execute_immediate("fail", "u1", json!({}))
            .await
            .expect_err("must fail");
        assert!(matches!(
            error,
            elib_jobs::JobClientError::Immediate { ref code, .. } if code == "BOOK_NOT_AVAILABLE"
        ));
    }

    #[tokio::test]
    async fn durable_job_reaches_success() {
        let platform = AgentPlatform::start(config(), vec![agent(ExecutionMode::Durable, "fake")])
            .await
            .expect("platform start");
        let view = platform
            .submit(JobSubmission {
                kind: "fake".to_string(),
                owner: "u1".to_string(),
                payload: json!({}),
            })
            .await
            .expect("submit");
        let mut subscription = platform.subscribe(&view.id, None).await.expect("subscribe");
        let terminal = timeout(Duration::from_secs(2), async {
            loop {
                if let Ok(event) = subscription.receiver.recv().await
                    && event.state.is_terminal()
                {
                    return event.state;
                }
            }
        })
        .await
        .expect("job timeout");
        assert_eq!(terminal, JobState::Succeeded);
        let job = platform.get(&view.id).await.expect("get").expect("job");
        assert_eq!(job.state, JobState::Succeeded);
        assert_eq!(job.result, Some(json!({"ok": true})));
    }

    #[tokio::test]
    async fn immediate_agent_does_not_create_job() {
        let platform =
            AgentPlatform::start(config(), vec![agent(ExecutionMode::Immediate, "quick")])
                .await
                .expect("platform start");
        let output = platform
            .execute_immediate("quick", "u1", json!({}))
            .await
            .expect("immediate");
        assert!(output.artifact.is_none());
        assert!(platform.kinds().contains(&"quick"));
    }

    #[tokio::test]
    async fn submit_immediate_kind_is_rejected() {
        let platform =
            AgentPlatform::start(config(), vec![agent(ExecutionMode::Immediate, "quick")])
                .await
                .expect("platform start");
        let result = platform
            .submit(JobSubmission {
                kind: "quick".to_string(),
                owner: "u1".to_string(),
                payload: json!({}),
            })
            .await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn cancel_marks_job_terminal() {
        let platform = AgentPlatform::start(config(), vec![agent(ExecutionMode::Durable, "fake")])
            .await
            .expect("platform start");
        let view = platform
            .submit(JobSubmission {
                kind: "fake".to_string(),
                owner: "u1".to_string(),
                payload: json!({}),
            })
            .await
            .expect("submit");
        let cancelled = platform.cancel(&view.id).await.expect("cancel");
        assert_eq!(cancelled.state, JobState::Cancelled);
    }

    struct BlockingAgent {
        descriptor: AgentDescriptor,
        started: Arc<Notify>,
        release: Arc<Notify>,
    }

    #[async_trait]
    impl Agent for BlockingAgent {
        fn descriptor(&self) -> &AgentDescriptor {
            &self.descriptor
        }

        async fn execute_effect(
            &self,
            _context: &EffectContext,
            effect: &str,
            _payload: &Value,
        ) -> Result<EffectOutput, AgentError> {
            if effect != "work" {
                return Err(AgentError::Terminal("bad effect".to_string()));
            }
            self.started.notify_one();
            self.release.notified().await;
            Ok(EffectOutput {
                result: Some(json!({"ok": true})),
                artifact: None,
            })
        }
    }

    #[tokio::test]
    async fn export_pending_limit_rejects_same_owner() {
        const TRANSITIONS: &[TransitionRule] = &[TransitionRule {
            from: "queued",
            event: "start",
            to: "succeeded",
            effects: &["work"],
        }];
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let agent: Arc<dyn Agent> = Arc::new(BlockingAgent {
            descriptor: AgentDescriptor {
                kind: "export_catalog",
                mode: ExecutionMode::Durable,
                class: ExecutionClass::Batch,
                priority: JobPriority::Batch,
                initial_state: "queued",
                transitions: TRANSITIONS,
                terminal_states: &["succeeded"],
                effects: &["work"],
            },
            started: started.clone(),
            release: release.clone(),
        });
        let platform = AgentPlatform::start(
            RuntimeConfig {
                export_max_pending: 1,
                export_per_user_pending: 1,
                ..config()
            },
            vec![agent],
        )
        .await
        .expect("platform start");
        platform
            .submit(JobSubmission {
                kind: "export_catalog".to_string(),
                owner: "u1".to_string(),
                payload: json!({}),
            })
            .await
            .expect("first export");
        started.notified().await;
        let second = platform
            .submit(JobSubmission {
                kind: "export_catalog".to_string(),
                owner: "u1".to_string(),
                payload: json!({}),
            })
            .await;
        assert!(matches!(second, Err(elib_jobs::JobClientError::QueueFull)));
        release.notify_one();
    }
}
