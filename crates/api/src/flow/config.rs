use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct FlowConfig {
    pub enabled: bool,
    pub global_max_inflight: usize,
    pub read_max_inflight: usize,
    pub books_max_inflight: usize,
    pub search_max_inflight: usize,
    pub tags_max_inflight: usize,
    pub metrics_max_inflight: usize,
    pub users_max_inflight: usize,
    pub loan_list_max_inflight: usize,
    pub reservation_list_max_inflight: usize,
    pub login_max_inflight: usize,
    pub command_max_inflight: usize,
    pub export_max_inflight: usize,
    pub metadata_max_inflight: usize,
    pub per_ip_max_inflight: usize,
    pub per_user_max_inflight: usize,
    pub per_ip_qps: f64,
    pub per_ip_burst: f64,
    pub per_user_qps: f64,
    pub per_user_burst: f64,
    pub login_per_ip_per_minute: f64,
    pub mcp_per_minute: f64,
    pub mcp_burst: f64,
    pub mcp_max_inflight: usize,
    pub sse_per_user: usize,
    pub sse_per_ip: usize,
    pub adaptive_enabled: bool,
    pub adaptive_min_read_inflight: usize,
    pub adaptive_high_latency_ms: u64,
    pub adaptive_low_latency_ms: u64,
    pub adaptive_interval_ms: u64,
    pub read_timeout_ms: u64,
    pub search_timeout_ms: u64,
    pub write_timeout_ms: u64,
    pub login_timeout_ms: u64,
    pub metadata_timeout_ms: u64,
    pub retry_after_seconds: u64,
}

impl Default for FlowConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            global_max_inflight: 128,
            read_max_inflight: 64,
            books_max_inflight: 64,
            search_max_inflight: 8,
            tags_max_inflight: 64,
            metrics_max_inflight: 64,
            users_max_inflight: 32,
            loan_list_max_inflight: 32,
            reservation_list_max_inflight: 32,
            login_max_inflight: 4,
            command_max_inflight: 4,
            export_max_inflight: 8,
            metadata_max_inflight: 4,
            per_ip_max_inflight: 64,
            per_user_max_inflight: 64,
            per_ip_qps: 5000.0,
            per_ip_burst: 10000.0,
            per_user_qps: 5000.0,
            per_user_burst: 10000.0,
            login_per_ip_per_minute: 10.0,
            mcp_per_minute: 60.0,
            mcp_burst: 20.0,
            mcp_max_inflight: 8,
            sse_per_user: 8,
            sse_per_ip: 16,
            adaptive_enabled: false,
            adaptive_min_read_inflight: 16,
            adaptive_high_latency_ms: 100,
            adaptive_low_latency_ms: 50,
            adaptive_interval_ms: 1000,
            read_timeout_ms: 1000,
            search_timeout_ms: 1500,
            write_timeout_ms: 1000,
            login_timeout_ms: 3000,
            metadata_timeout_ms: 5000,
            retry_after_seconds: 1,
        }
    }
}

impl FlowConfig {
    pub fn validate(&self) -> Result<(), String> {
        if !self.enabled {
            return Ok(());
        }
        let values = [
            self.global_max_inflight,
            self.read_max_inflight,
            self.books_max_inflight,
            self.search_max_inflight,
            self.tags_max_inflight,
            self.metrics_max_inflight,
            self.users_max_inflight,
            self.loan_list_max_inflight,
            self.reservation_list_max_inflight,
            self.login_max_inflight,
            self.command_max_inflight,
            self.export_max_inflight,
            self.metadata_max_inflight,
            self.per_ip_max_inflight,
            self.per_user_max_inflight,
            self.mcp_max_inflight,
            self.sse_per_user,
            self.sse_per_ip,
            self.adaptive_min_read_inflight,
        ];
        if values.contains(&0) {
            return Err("flow 的并发上限必须大于 0".to_string());
        }
        if self.global_max_inflight < self.read_max_inflight {
            return Err("flow.global_max_inflight 不能小于 read_max_inflight".to_string());
        }
        if self.read_max_inflight < self.books_max_inflight {
            return Err("flow.read_max_inflight 不能小于 books_max_inflight".to_string());
        }
        if self.per_ip_qps <= 0.0
            || self.per_ip_burst <= 0.0
            || self.per_user_qps <= 0.0
            || self.per_user_burst <= 0.0
            || self.login_per_ip_per_minute <= 0.0
            || self.mcp_per_minute <= 0.0
            || self.mcp_burst <= 0.0
        {
            return Err("flow 的速率上限必须大于 0".to_string());
        }
        if self.adaptive_min_read_inflight == 0
            || self.adaptive_min_read_inflight > self.read_max_inflight
            || self.adaptive_high_latency_ms <= self.adaptive_low_latency_ms
            || self.adaptive_interval_ms == 0
        {
            return Err("flow.adaptive 配置不合法".to_string());
        }
        if self.read_timeout_ms == 0
            || self.search_timeout_ms == 0
            || self.write_timeout_ms == 0
            || self.login_timeout_ms == 0
        {
            return Err("flow 超时必须大于 0".to_string());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FlowLimits {
    pub global_max_inflight: usize,
    pub read_max_inflight: usize,
    pub books_max_inflight: usize,
    pub search_max_inflight: usize,
    pub tags_max_inflight: usize,
    pub metrics_max_inflight: usize,
    pub users_max_inflight: usize,
    pub loan_list_max_inflight: usize,
    pub reservation_list_max_inflight: usize,
    pub login_max_inflight: usize,
    pub command_max_inflight: usize,
    pub export_max_inflight: usize,
    pub metadata_max_inflight: usize,
    pub per_ip_max_inflight: usize,
    pub per_user_max_inflight: usize,
    pub per_ip_qps: f64,
    pub per_ip_burst: f64,
    pub per_user_qps: f64,
    pub per_user_burst: f64,
    pub login_per_ip_per_minute: f64,
    pub mcp_per_minute: f64,
    pub mcp_burst: f64,
    pub mcp_max_inflight: usize,
    pub sse_per_user: usize,
    pub sse_per_ip: usize,
    pub adaptive_enabled: bool,
    pub adaptive_current_read_inflight: usize,
    pub adaptive_min_read_inflight: usize,
    pub adaptive_high_latency_ms: u64,
    pub adaptive_low_latency_ms: u64,
    pub adaptive_interval_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct FlowStats {
    pub inflight: usize,
    pub rejected_total: u64,
    pub rejected: BTreeMap<&'static str, u64>,
    pub limits: FlowLimits,
}
