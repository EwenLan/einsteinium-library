use std::sync::Arc;

use async_trait::async_trait;
use elib_app::{CommandError, ImmediateCommands};
use elib_jobs::{
    Agent, AgentDescriptor, AgentError, EffectContext, EffectOutput, ExecutionClass, ExecutionMode,
    JobPriority, TransitionRule,
};
use serde_json::Value;

pub const BORROW_KIND: &str = "borrow";
pub const BORROW_UNCODED_KIND: &str = "borrow_uncoded";
pub const RETURN_UNCODED_KIND: &str = "return_uncoded";
pub const RETURN_KIND: &str = "return_loan";
pub const RESERVE_KIND: &str = "reserve";
pub const RELEASE_KIND: &str = "release";

const TRANSITIONS: &[TransitionRule] = &[TransitionRule {
    from: "received",
    event: "start",
    to: "succeeded",
    effects: &["execute"],
}];
const EFFECTS: &[&str] = &["execute"];
const TERMINAL: &[&str] = &["succeeded"];

#[derive(Clone, Copy)]
enum Operation {
    Borrow,
    BorrowUncoded,
    Return,
    ReturnUncoded,
    Reserve,
    Release,
}

pub struct ImmediateAgent {
    commands: Arc<dyn ImmediateCommands>,
    descriptor: AgentDescriptor,
    operation: Operation,
}

impl ImmediateAgent {
    fn new(commands: Arc<dyn ImmediateCommands>, kind: &'static str, operation: Operation) -> Self {
        Self {
            commands,
            operation,
            descriptor: AgentDescriptor {
                kind,
                mode: ExecutionMode::Immediate,
                class: ExecutionClass::Immediate,
                priority: JobPriority::Interactive,
                initial_state: "received",
                transitions: TRANSITIONS,
                terminal_states: TERMINAL,
                effects: EFFECTS,
            },
        }
    }

    async fn execute(&self, payload: &Value) -> Result<Value, AgentError> {
        let key = field(payload, "idempotency_key")?;
        let hash = field(payload, "request_hash")?;
        match self.operation {
            Operation::Borrow => {
                let result = self
                    .commands
                    .borrow(
                        &field(payload, "owner")?,
                        &field(payload, "book_id")?,
                        &field(payload, "borrower_name")?,
                        &key,
                        &hash,
                    )
                    .await
                    .map_err(command_error)?;
                to_value(&result.value)
            }
            Operation::BorrowUncoded => {
                let result = self
                    .commands
                    .borrow_uncoded(
                        &field(payload, "owner")?,
                        &field(payload, "isbn13")?,
                        &field(payload, "borrower_name")?,
                        &key,
                        &hash,
                    )
                    .await
                    .map_err(command_error)?;
                to_value(&result.value)
            }
            Operation::ReturnUncoded => {
                let result = self
                    .commands
                    .return_uncoded(
                        &field(payload, "owner")?,
                        &field(payload, "isbn13")?,
                        &field(payload, "borrower_name")?,
                        &key,
                        &hash,
                    )
                    .await
                    .map_err(command_error)?;
                to_value(&result.value)
            }
            Operation::Return => {
                let result = self
                    .commands
                    .return_loan(
                        &field(payload, "owner")?,
                        &field(payload, "loan_id")?,
                        &key,
                        &hash,
                    )
                    .await
                    .map_err(command_error)?;
                to_value(&result.value)
            }
            Operation::Reserve => {
                let result = self
                    .commands
                    .reserve(
                        &field(payload, "owner")?,
                        &field(payload, "book_id")?,
                        &field(payload, "holder_name")?,
                        &key,
                        &hash,
                    )
                    .await
                    .map_err(command_error)?;
                to_value(&result.value)
            }
            Operation::Release => {
                let result = self
                    .commands
                    .release(
                        &field(payload, "owner")?,
                        &field(payload, "reservation_id")?,
                        &key,
                        &hash,
                    )
                    .await
                    .map_err(command_error)?;
                to_value(&result.value)
            }
        }
    }
}

#[async_trait]
impl Agent for ImmediateAgent {
    fn descriptor(&self) -> &AgentDescriptor {
        &self.descriptor
    }

    async fn execute_effect(
        &self,
        _context: &EffectContext,
        effect: &str,
        payload: &Value,
    ) -> Result<EffectOutput, AgentError> {
        if effect != "execute" {
            return Err(AgentError::Terminal(format!("未知效果: {effect}")));
        }
        Ok(EffectOutput {
            result: Some(self.execute(payload).await?),
            artifact: None,
        })
    }
}

pub fn build_immediate_agents(commands: Arc<dyn ImmediateCommands>) -> Vec<Arc<dyn Agent>> {
    vec![
        Arc::new(ImmediateAgent::new(
            commands.clone(),
            BORROW_KIND,
            Operation::Borrow,
        )),
        Arc::new(ImmediateAgent::new(
            commands.clone(),
            BORROW_UNCODED_KIND,
            Operation::BorrowUncoded,
        )),
        Arc::new(ImmediateAgent::new(
            commands.clone(),
            RETURN_KIND,
            Operation::Return,
        )),
        Arc::new(ImmediateAgent::new(
            commands.clone(),
            RETURN_UNCODED_KIND,
            Operation::ReturnUncoded,
        )),
        Arc::new(ImmediateAgent::new(
            commands.clone(),
            RESERVE_KIND,
            Operation::Reserve,
        )),
        Arc::new(ImmediateAgent::new(
            commands,
            RELEASE_KIND,
            Operation::Release,
        )),
    ]
}

fn field(payload: &Value, name: &str) -> Result<String, AgentError> {
    payload
        .get(name)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| AgentError::Business {
            code: "COMMAND_INVALID".to_string(),
            message: format!("缺少字段 {name}"),
        })
}

fn to_value<T: serde::Serialize>(value: &T) -> Result<Value, AgentError> {
    serde_json::to_value(value).map_err(|error| AgentError::Terminal(error.to_string()))
}

fn command_error(error: CommandError) -> AgentError {
    let code = match &error {
        CommandError::BookNotFound => "BOOK_NOT_FOUND",
        CommandError::LoanNotFound => "LOAN_NOT_FOUND",
        CommandError::ReservationNotFound => "RESERVATION_NOT_FOUND",
        CommandError::NotAvailable => "BOOK_NOT_AVAILABLE",
        CommandError::BookWithdrawn => "BOOK_WITHDRAWN",
        CommandError::NotActive => "COMMAND_NOT_ACTIVE",
        CommandError::InvalidBorrower | CommandError::InvalidHolder => "INVALID_NAME",
        CommandError::UncodedAlreadyBorrowed => "UNCODED_ALREADY_BORROWED",
        CommandError::NoUncodedCopy => "NO_UNCODED_COPY",
        CommandError::UncodedLoanNotFound => "UNCODED_LOAN_NOT_FOUND",
        CommandError::IdempotencyConflict => "IDEMPOTENCY_CONFLICT",
        CommandError::IdempotencyInProgress => "IDEMPOTENCY_IN_PROGRESS",
        CommandError::Database(_) => "COMMAND_FAILED",
    };
    AgentError::Business {
        code: code.to_string(),
        message: error.to_string(),
    }
}
