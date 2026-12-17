use serde::Deserialize;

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
