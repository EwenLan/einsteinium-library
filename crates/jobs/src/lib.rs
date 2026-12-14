//! 统一 Agent/Job 契约。
//!
//! 当前版本 Job 状态只存在内存；本 crate 不依赖 sqlx、axum，也不做持久化。

mod agent;
mod descriptor;
mod gate;
mod job;
mod registry;
mod service;

pub use agent::{Agent, AgentError, Artifact, EffectContext, EffectOutput, ProgressReporter};
pub use descriptor::{
    AgentDescriptor, DescriptorError, ExecutionClass, ExecutionMode, JobPriority, TransitionRule,
    validate_descriptor,
};
pub use gate::{GateError, ImmediateGate};
pub use job::{JobErrorView, JobEvent, JobProgress, JobState, JobView};
pub use registry::{AgentRegistry, RegistryError};
pub use service::{
    JobClientError, JobService, JobStats, JobSubmission, JobSubscription, Readiness,
};

#[cfg(test)]
mod descriptor_tests;
