//! 业务 Agent 的显式注册表。
//!
//! 业务只提供 descriptor + effect handler；调度、Worker、SSE 由 elib-runtime 负责。

mod export;
mod immediate;

use std::sync::Arc;

use elib_app::{CatalogService, ImmediateCommands};
use elib_jobs::Agent;
use elib_runtime::BlockingPool;

pub use export::{EXPORT_KIND, ExportAgent};
pub use immediate::{
    BORROW_KIND, BORROW_UNCODED_KIND, RELEASE_KIND, RESERVE_KIND, RETURN_KIND, RETURN_UNCODED_KIND,
    build_immediate_agents,
};

/// 组合根：所有业务 Agent 在此显式注册。
pub fn build_agents(
    catalog: Arc<CatalogService>,
    commands: Arc<dyn ImmediateCommands>,
    blocking: Arc<BlockingPool>,
) -> Vec<Arc<dyn Agent>> {
    let mut agents = build_immediate_agents(commands);
    agents.push(Arc::new(ExportAgent::new(catalog, blocking)));
    agents
}
