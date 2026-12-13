use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Immediate 在请求内执行；Durable 进入内存队列由 Worker 执行。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionMode {
    Immediate,
    Durable,
}

/// 平台固定 Worker 池的类别。业务不能自行创建池。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionClass {
    Immediate,
    Batch,
    Maintenance,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobPriority {
    Interactive,
    UserExport,
    Batch,
    Maintenance,
}

impl JobPriority {
    pub fn rank(self) -> u8 {
        match self {
            Self::Interactive => 0,
            Self::UserExport => 1,
            Self::Batch => 2,
            Self::Maintenance => 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransitionRule {
    pub from: &'static str,
    pub event: &'static str,
    pub to: &'static str,
    pub effects: &'static [&'static str],
}

#[derive(Debug, Clone, Copy)]
pub struct AgentDescriptor {
    pub kind: &'static str,
    pub mode: ExecutionMode,
    pub class: ExecutionClass,
    pub priority: JobPriority,
    pub initial_state: &'static str,
    pub transitions: &'static [TransitionRule],
    pub terminal_states: &'static [&'static str],
    pub effects: &'static [&'static str],
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum DescriptorError {
    #[error("Agent kind 为空")]
    EmptyKind,
    #[error("Agent {0} 的初始状态为空")]
    EmptyInitialState(&'static str),
    #[error("Agent {0} 没有 start 转移")]
    MissingStart(&'static str),
    #[error("Agent {0} 的转移目标 {1} 不在状态表")]
    UnknownTarget(&'static str, &'static str),
    #[error("Agent {0} 的终态 {1} 不在状态表")]
    UnknownTerminal(&'static str, &'static str),
    #[error("Agent {0} 的 effect {1} 未声明")]
    UnknownEffect(&'static str, &'static str),
    #[error("Agent {0} 的终态 {1} 不应有出边")]
    TerminalOutgoing(&'static str, &'static str),
}

impl fmt::Display for ExecutionClass {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Immediate => formatter.write_str("immediate"),
            Self::Batch => formatter.write_str("batch"),
            Self::Maintenance => formatter.write_str("maintenance"),
        }
    }
}

impl AgentDescriptor {
    pub fn start_transition(&self) -> Option<&TransitionRule> {
        self.transitions
            .iter()
            .find(|rule| rule.from == self.initial_state && rule.event == "start")
    }
}

/// 启动时校验：至少保证“表驱动”不会在运行到一半才缺 effect/状态。
pub fn validate_descriptor(descriptor: &AgentDescriptor) -> Result<(), DescriptorError> {
    if descriptor.kind.trim().is_empty() {
        return Err(DescriptorError::EmptyKind);
    }
    if descriptor.initial_state.is_empty() {
        return Err(DescriptorError::EmptyInitialState(descriptor.kind));
    }
    let start = descriptor
        .start_transition()
        .ok_or(DescriptorError::MissingStart(descriptor.kind))?;
    let mut states = vec![descriptor.initial_state];
    for rule in descriptor.transitions {
        states.push(rule.to);
        for effect in rule.effects {
            if !descriptor.effects.contains(effect) {
                return Err(DescriptorError::UnknownEffect(descriptor.kind, effect));
            }
        }
    }
    for terminal in descriptor.terminal_states {
        if !states.contains(terminal) {
            return Err(DescriptorError::UnknownTerminal(descriptor.kind, terminal));
        }
        if descriptor
            .transitions
            .iter()
            .any(|rule| rule.from == *terminal)
        {
            return Err(DescriptorError::TerminalOutgoing(descriptor.kind, terminal));
        }
    }
    if !states.contains(&start.to) {
        return Err(DescriptorError::UnknownTarget(descriptor.kind, start.to));
    }
    Ok(())
}
