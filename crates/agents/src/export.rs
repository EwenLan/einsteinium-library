use std::sync::Arc;

use elib_runtime::{BlockingError, BlockingPool};

use async_trait::async_trait;
use elib_app::{CatalogService, books_to_xlsx};
use elib_jobs::{
    Agent, AgentDescriptor, AgentError, Artifact, EffectContext, EffectOutput, ExecutionClass,
    ExecutionMode, JobPriority, JobProgress, TransitionRule,
};
use serde_json::{Value, json};

pub const EXPORT_KIND: &str = "export_catalog";

const EXPORT_TRANSITIONS: &[TransitionRule] = &[TransitionRule {
    from: "queued",
    event: "start",
    to: "succeeded",
    effects: &["export"],
}];
const EXPORT_EFFECTS: &[&str] = &["export"];
const EXPORT_TERMINAL: &[&str] = &["succeeded"];
const EXPORT_FILENAME: &str = "elib-books.xlsx";
const EXPORT_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

pub struct ExportAgent {
    catalog: Arc<CatalogService>,
    blocking: Arc<BlockingPool>,
    descriptor: AgentDescriptor,
}

impl ExportAgent {
    pub fn new(catalog: Arc<CatalogService>, blocking: Arc<BlockingPool>) -> Self {
        Self {
            catalog,
            blocking,
            descriptor: AgentDescriptor {
                kind: EXPORT_KIND,
                mode: ExecutionMode::Durable,
                class: ExecutionClass::Batch,
                priority: JobPriority::UserExport,
                initial_state: "queued",
                transitions: EXPORT_TRANSITIONS,
                terminal_states: EXPORT_TERMINAL,
                effects: EXPORT_EFFECTS,
            },
        }
    }
}

fn blocking_error(error: BlockingError) -> AgentError {
    AgentError::Retryable(format!("blocking 线程池失败: {error}"))
}

#[async_trait]
impl Agent for ExportAgent {
    fn descriptor(&self) -> &AgentDescriptor {
        &self.descriptor
    }

    async fn execute_effect(
        &self,
        context: &EffectContext,
        effect: &str,
        _payload: &Value,
    ) -> Result<EffectOutput, AgentError> {
        if effect != "export" {
            return Err(AgentError::Terminal(format!("未知 эффект: {effect}")));
        }
        let books = self
            .catalog
            .list_all()
            .await
            .map_err(|error| AgentError::Retryable(format!("读取书目失败: {error}")))?;
        context.progress.report(JobProgress {
            current: 0,
            total: books.len() as u64,
        });
        let export_books = books.clone();
        let blocking = Arc::clone(&self.blocking);
        let bytes = blocking
            .run(move || books_to_xlsx(&export_books))
            .await
            .map_err(blocking_error)?
            .map_err(|error| AgentError::Terminal(format!("生成 Excel 失败: {error}")))?;
        context.progress.report(JobProgress {
            current: books.len() as u64,
            total: books.len() as u64,
        });
        Ok(EffectOutput {
            result: Some(json!({"count": books.len(), "filename": EXPORT_FILENAME})),
            artifact: Some(Artifact {
                filename: EXPORT_FILENAME.to_string(),
                content_type: EXPORT_CONTENT_TYPE.to_string(),
                bytes,
            }),
        })
    }
}
