use std::collections::HashMap;
use std::sync::Arc;

use thiserror::Error;

use crate::{Agent, AgentDescriptor, DescriptorError, validate_descriptor};

pub struct AgentRegistry {
    agents: HashMap<&'static str, Arc<dyn Agent>>,
}

#[derive(Debug, Error)]
pub enum RegistryError {
    #[error("重复注册 Agent: {0}")]
    Duplicate(&'static str),
    #[error("Agent 描述非法: {0}")]
    Descriptor(#[from] DescriptorError),
}

impl AgentRegistry {
    pub fn build(agents: Vec<Arc<dyn Agent>>) -> Result<Self, RegistryError> {
        let mut map = HashMap::new();
        for agent in agents {
            let descriptor = agent.descriptor();
            validate_descriptor(descriptor)?;
            let kind = descriptor.kind;
            if map.insert(kind, agent).is_some() {
                return Err(RegistryError::Duplicate(kind));
            }
        }
        Ok(Self { agents: map })
    }

    pub fn get(&self, kind: &str) -> Option<Arc<dyn Agent>> {
        self.agents.get(kind).cloned()
    }

    pub fn kinds(&self) -> Vec<&'static str> {
        self.agents.keys().copied().collect()
    }

    pub fn descriptors(&self) -> Vec<&AgentDescriptor> {
        let mut values: Vec<_> = self
            .agents
            .values()
            .map(|agent| agent.descriptor())
            .collect();
        values.sort_by_key(|descriptor| descriptor.kind);
        values
    }
}
