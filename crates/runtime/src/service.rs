use async_trait::async_trait;
use elib_jobs::{Artifact, JobClientError, JobService, JobSubmission, JobSubscription, JobView};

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

    async fn subscribe(&self, id: &str) -> Result<JobSubscription, JobClientError> {
        AgentPlatform::subscribe(self, id).await
    }

    async fn artifact(&self, id: &str) -> Result<Option<Artifact>, JobClientError> {
        AgentPlatform::artifact(self, id).await
    }

    fn kinds(&self) -> Vec<&'static str> {
        AgentPlatform::kinds(self)
    }
}
