use async_trait::async_trait;
use elib_jobs::{
    Artifact, JobClientError, JobService, JobStats, JobSubmission, JobSubscription, JobView,
};
use serde_json::Value;

use crate::AgentPlatform;

#[async_trait]
impl JobService for AgentPlatform {
    async fn submit(&self, submission: JobSubmission) -> Result<JobView, JobClientError> {
        AgentPlatform::submit(self, submission).await
    }

    async fn get(&self, id: &str) -> Result<Option<JobView>, JobClientError> {
        AgentPlatform::get(self, id).await
    }

    async fn cancel(&self, id: &str) -> Result<JobView, JobClientError> {
        AgentPlatform::cancel(self, id).await
    }

    async fn subscribe(
        &self,
        id: &str,
        last_event_id: Option<u64>,
    ) -> Result<JobSubscription, JobClientError> {
        AgentPlatform::subscribe(self, id, last_event_id).await
    }

    async fn artifact(&self, id: &str) -> Result<Option<Artifact>, JobClientError> {
        AgentPlatform::artifact(self, id).await
    }

    async fn execute_immediate(
        &self,
        kind: &str,
        owner: &str,
        payload: Value,
    ) -> Result<Value, JobClientError> {
        let output = AgentPlatform::execute_immediate(self, kind, owner, payload).await?;
        Ok(output.result.unwrap_or(Value::Null))
    }

    fn kinds(&self) -> Vec<&'static str> {
        AgentPlatform::kinds(self)
    }

    async fn stats(&self) -> Result<JobStats, JobClientError> {
        Ok(AgentPlatform::stats(self).await)
    }
}
