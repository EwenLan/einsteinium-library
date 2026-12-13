//! 业务 Agent 的显式注册表。
//!
//! 业务只提供 descriptor + effect handler；调度、Worker、SSE 由 elib-runtime 负责。

mod export;

use std::sync::Arc;

use elib_app::CatalogService;
use elib_jobs::Agent;

pub use export::{EXPORT_KIND, ExportAgent};

/// 组合根：所有业务 Agent 在此显式注册。
pub fn build_agents(catalog: Arc<CatalogService>) -> Vec<Arc<dyn Agent>> {
    vec![Arc::new(ExportAgent::new(catalog))]
}
