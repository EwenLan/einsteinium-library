//! 分层流控：边缘信号量优先拒绝，认证后按用户限流。
//!
//! 读请求不排队：拿不到许可直接 429；处理超过超时直接 503。
//! health/ready 和 SSE 不占用读预算（SSE 有独立连接上限）。

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::{
    extract::{ConnectInfo, Request, State},
    http::{HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use elib_app::AuthContext;
use serde::{Deserialize, Serialize};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::auth::{service_context, session_token};
use crate::{ApiError, ApiState};

const MAX_TRACKED_KEYS: usize = 4096;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FlowClass {
    Health,
    Login,
    Read,
    Books,
    Search,
    Tags,
    Metrics,
    Users,
    LoanList,
    ReservationList,
    Command,
    Export,
    Metadata,
    Sse,
    Other,
}

impl FlowClass {
    fn is_read(self) -> bool {
        matches!(
            self,
            Self::Read
                | Self::Books
                | Self::Search
                | Self::Tags
                | Self::Metrics
                | Self::Users
                | Self::LoanList
                | Self::ReservationList
        )
    }

    fn requires_auth(self) -> bool {
        matches!(
            self,
            Self::Read
                | Self::Books
                | Self::Search
                | Self::Tags
                | Self::Metrics
                | Self::Users
                | Self::LoanList
                | Self::ReservationList
                | Self::Command
                | Self::Export
                | Self::Metadata
        )
    }

    fn timeout_ms(self, config: &FlowConfig) -> u64 {
        match self {
            Self::Search => config.search_timeout_ms,
            Self::Command | Self::Export => config.write_timeout_ms,
            Self::Login => config.login_timeout_ms,
            Self::Metadata => config.metadata_timeout_ms,
            _ => config.read_timeout_ms,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum RejectReason {
    Global,
    Route,
    Ip,
    User,
    Timeout,
}

#[derive(Debug, Default)]
struct Rejected {
    global: AtomicU64,
    route: AtomicU64,
    ip: AtomicU64,
    user: AtomicU64,
    timeout: AtomicU64,
}

impl Rejected {
    fn increment(&self, reason: RejectReason) {
        let counter = match reason {
            RejectReason::Global => &self.global,
            RejectReason::Route => &self.route,
            RejectReason::Ip => &self.ip,
            RejectReason::User => &self.user,
            RejectReason::Timeout => &self.timeout,
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }

    fn snapshot(&self) -> BTreeMap<&'static str, u64> {
        BTreeMap::from([
            ("global", self.global.load(Ordering::Relaxed)),
            ("route", self.route.load(Ordering::Relaxed)),
            ("ip", self.ip.load(Ordering::Relaxed)),
            ("user", self.user.load(Ordering::Relaxed)),
            ("timeout", self.timeout.load(Ordering::Relaxed)),
        ])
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
}

#[derive(Debug, Clone, Serialize)]
pub struct FlowStats {
    pub inflight: usize,
    pub rejected_total: u64,
    pub rejected: BTreeMap<&'static str, u64>,
    pub limits: FlowLimits,
}

#[derive(Clone)]
struct KeyedLimiter {
    limit: usize,
    permits: Arc<Mutex<HashMap<String, Arc<Semaphore>>>>,
}

impl KeyedLimiter {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            permits: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn try_acquire(&self, key: &str) -> Option<OwnedSemaphorePermit> {
        let semaphore = {
            let mut permits = self.permits.lock().ok()?;
            if !permits.contains_key(key) && permits.len() >= MAX_TRACKED_KEYS {
                permits.retain(|_, semaphore| semaphore.available_permits() < self.limit);
                if permits.len() >= MAX_TRACKED_KEYS {
                    return None;
                }
            }
            Arc::clone(
                permits
                    .entry(key.to_string())
                    .or_insert_with(|| Arc::new(Semaphore::new(self.limit))),
            )
        };
        semaphore.try_acquire_owned().ok()
    }
}

pub struct FlowControl {
    config: Arc<FlowConfig>,
    global: Arc<Semaphore>,
    read: Arc<Semaphore>,
    books: Arc<Semaphore>,
    search: Arc<Semaphore>,
    tags: Arc<Semaphore>,
    metrics: Arc<Semaphore>,
    users: Arc<Semaphore>,
    loan_list: Arc<Semaphore>,
    reservation_list: Arc<Semaphore>,
    login: Arc<Semaphore>,
    command: Arc<Semaphore>,
    export: Arc<Semaphore>,
    metadata: Arc<Semaphore>,
    per_ip: KeyedLimiter,
    per_user: KeyedLimiter,
    rejected: Rejected,
}

struct EdgeGuard {
    _global: OwnedSemaphorePermit,
    _read: Option<OwnedSemaphorePermit>,
    _route: Option<OwnedSemaphorePermit>,
    _ip: OwnedSemaphorePermit,
}

impl FlowControl {
    pub fn new(config: FlowConfig) -> Self {
        Self {
            global: Arc::new(Semaphore::new(config.global_max_inflight)),
            read: Arc::new(Semaphore::new(config.read_max_inflight)),
            books: Arc::new(Semaphore::new(config.books_max_inflight)),
            search: Arc::new(Semaphore::new(config.search_max_inflight)),
            tags: Arc::new(Semaphore::new(config.tags_max_inflight)),
            metrics: Arc::new(Semaphore::new(config.metrics_max_inflight)),
            users: Arc::new(Semaphore::new(config.users_max_inflight)),
            loan_list: Arc::new(Semaphore::new(config.loan_list_max_inflight)),
            reservation_list: Arc::new(Semaphore::new(config.reservation_list_max_inflight)),
            login: Arc::new(Semaphore::new(config.login_max_inflight)),
            command: Arc::new(Semaphore::new(config.command_max_inflight)),
            export: Arc::new(Semaphore::new(config.export_max_inflight)),
            metadata: Arc::new(Semaphore::new(config.metadata_max_inflight)),
            per_ip: KeyedLimiter::new(config.per_ip_max_inflight),
            per_user: KeyedLimiter::new(config.per_user_max_inflight),
            config: Arc::new(config),
            rejected: Rejected::default(),
        }
    }

    pub fn enabled(&self) -> bool {
        self.config.enabled
    }

    pub fn stats(&self) -> FlowStats {
        let rejected = self.rejected.snapshot();
        let rejected_total = rejected.values().sum();
        FlowStats {
            inflight: self.config.global_max_inflight - self.global.available_permits(),
            rejected_total,
            rejected,
            limits: self.limits(),
        }
    }

    fn limits(&self) -> FlowLimits {
        FlowLimits {
            global_max_inflight: self.config.global_max_inflight,
            read_max_inflight: self.config.read_max_inflight,
            books_max_inflight: self.config.books_max_inflight,
            search_max_inflight: self.config.search_max_inflight,
            tags_max_inflight: self.config.tags_max_inflight,
            metrics_max_inflight: self.config.metrics_max_inflight,
            users_max_inflight: self.config.users_max_inflight,
            loan_list_max_inflight: self.config.loan_list_max_inflight,
            reservation_list_max_inflight: self.config.reservation_list_max_inflight,
            login_max_inflight: self.config.login_max_inflight,
            command_max_inflight: self.config.command_max_inflight,
            export_max_inflight: self.config.export_max_inflight,
            metadata_max_inflight: self.config.metadata_max_inflight,
            per_ip_max_inflight: self.config.per_ip_max_inflight,
            per_user_max_inflight: self.config.per_user_max_inflight,
        }
    }

    fn route_semaphore(&self, class: FlowClass) -> Option<&Arc<Semaphore>> {
        match class {
            FlowClass::Books => Some(&self.books),
            FlowClass::Search => Some(&self.search),
            FlowClass::Tags => Some(&self.tags),
            FlowClass::Metrics => Some(&self.metrics),
            FlowClass::Users => Some(&self.users),
            FlowClass::LoanList => Some(&self.loan_list),
            FlowClass::ReservationList => Some(&self.reservation_list),
            FlowClass::Login => Some(&self.login),
            FlowClass::Command => Some(&self.command),
            FlowClass::Export => Some(&self.export),
            FlowClass::Metadata => Some(&self.metadata),
            FlowClass::Read | FlowClass::Health | FlowClass::Sse | FlowClass::Other => None,
        }
    }

    fn try_edge(&self, class: FlowClass, ip: &str) -> Result<EdgeGuard, RejectReason> {
        let global = Arc::clone(&self.global)
            .try_acquire_owned()
            .map_err(|_| RejectReason::Global)?;
        let ip = self.per_ip.try_acquire(ip).ok_or(RejectReason::Ip)?;
        let read = if class.is_read() {
            Some(
                Arc::clone(&self.read)
                    .try_acquire_owned()
                    .map_err(|_| RejectReason::Route)?,
            )
        } else {
            None
        };
        let route = match self.route_semaphore(class) {
            Some(semaphore) => Some(
                Arc::clone(semaphore)
                    .try_acquire_owned()
                    .map_err(|_| RejectReason::Route)?,
            ),
            None => None,
        };
        Ok(EdgeGuard {
            _global: global,
            _read: read,
            _route: route,
            _ip: ip,
        })
    }

    fn try_user(&self, user_id: &str) -> Result<OwnedSemaphorePermit, RejectReason> {
        self.per_user.try_acquire(user_id).ok_or(RejectReason::User)
    }

    fn record_timeout(&self) {
        self.rejected.increment(RejectReason::Timeout);
    }
}

fn classify(request: &Request) -> FlowClass {
    let path = request.uri().path();
    let method = request.method();
    if path == "/api/v1/health" || path == "/api/v1/ready" {
        return FlowClass::Health;
    }
    if path == "/api/v1/auth/login" && *method == Method::POST {
        return FlowClass::Login;
    }
    if path.ends_with("/events") && path.starts_with("/api/v1/jobs/") {
        return FlowClass::Sse;
    }
    if path == "/api/v1/jobs/export" && *method == Method::POST {
        return FlowClass::Export;
    }
    if path == "/api/v1/books/export.xlsx" {
        return FlowClass::Export;
    }
    if path == "/api/v1/books/from-isbn" && *method == Method::POST {
        return FlowClass::Metadata;
    }
    if path.starts_with("/api/v1/metadata/") || path.starts_with("/api/v1/covers/") {
        return FlowClass::Metadata;
    }
    if *method != Method::GET && *method != Method::HEAD {
        if path.starts_with("/api/v1/") {
            return FlowClass::Command;
        }
        return FlowClass::Other;
    }
    match path {
        "/api/v1/books" => {
            if has_non_empty_query(request.uri().query(), "q") {
                FlowClass::Search
            } else {
                FlowClass::Books
            }
        }
        "/api/v1/tags" => FlowClass::Tags,
        "/api/v1/metrics" => FlowClass::Metrics,
        "/api/v1/users" => FlowClass::Users,
        "/api/v1/loans" => FlowClass::LoanList,
        "/api/v1/reservations" => FlowClass::ReservationList,
        _ if path.starts_with("/api/v1/") => FlowClass::Read,
        _ => FlowClass::Other,
    }
}

fn has_non_empty_query(query: Option<&str>, key: &str) -> bool {
    query.unwrap_or_default().split('&').any(|pair| {
        pair.split_once('=')
            .is_some_and(|(name, value)| name == key && !value.is_empty())
    })
}

fn client_key(request: &Request) -> String {
    if let Some(connect) = request.extensions().get::<ConnectInfo<SocketAddr>>() {
        return connect.0.ip().to_string();
    }
    request
        .headers()
        .get("x-forwarded-for")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or_else(|| {
            request
                .headers()
                .get("x-real-ip")
                .and_then(|value| value.to_str().ok())
        })
        .unwrap_or("unknown")
        .to_string()
}

async fn authenticate(
    state: &Arc<ApiState>,
    context: Option<AuthContext>,
    token: Option<String>,
) -> Result<AuthContext, ApiError> {
    if let Some(context) = context {
        return Ok(context);
    }
    let token = token.ok_or_else(|| ApiError::unauthorized("请先登录"))?;
    state
        .auth
        .authenticate(&token)
        .await
        .map_err(ApiError::from)?
        .ok_or_else(|| ApiError::unauthorized("会话已过期，请重新登录"))
}

fn flow_rejected(state: &Arc<ApiState>, reason: RejectReason) -> Response {
    state.flow.rejected.increment(reason);
    let mut response = ApiError::new(
        StatusCode::TOO_MANY_REQUESTS,
        "FLOW_CONCURRENCY_LIMITED",
        "系统繁忙",
        "当前请求过多，请稍后重试",
    )
    .into_response();
    insert_retry_after(&mut response, state.flow.config.retry_after_seconds);
    response
}

fn flow_timeout(state: &Arc<ApiState>) -> Response {
    state.flow.record_timeout();
    let mut response = ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "FLOW_REQUEST_TIMEOUT",
        "请求处理超时",
        "服务当前繁忙，请稍后重试",
    )
    .into_response();
    insert_retry_after(&mut response, state.flow.config.retry_after_seconds);
    response
}

fn insert_retry_after(response: &mut Response, seconds: u64) {
    if let Ok(value) = HeaderValue::from_str(&seconds.to_string()) {
        response.headers_mut().insert(header::RETRY_AFTER, value);
    }
}

pub async fn flow_middleware(
    State(state): State<Arc<ApiState>>,
    mut request: Request,
    next: Next,
) -> Response {
    let class = classify(&request);
    if !state.flow.enabled()
        || matches!(class, FlowClass::Health | FlowClass::Sse | FlowClass::Other)
    {
        return next.run(request).await;
    }
    let ip = client_key(&request);
    let _edge = match state.flow.try_edge(class, &ip) {
        Ok(guard) => guard,
        Err(reason) => return flow_rejected(&state, reason),
    };
    let mut _user = None;
    if class.requires_auth() {
        let service = service_context(&state, request.headers());
        let token = if service.is_none() {
            session_token(request.headers())
        } else {
            None
        };
        match authenticate(&state, service, token).await {
            Ok(context) => {
                match state.flow.try_user(&context.user.id) {
                    Ok(permit) => _user = Some(permit),
                    Err(reason) => return flow_rejected(&state, reason),
                }
                request.extensions_mut().insert(context);
            }
            Err(error) => return error.into_response(),
        }
    }
    let timeout = Duration::from_millis(class.timeout_ms(&state.flow.config));
    match tokio::time::timeout(timeout, next.run(request)).await {
        Ok(response) => response,
        Err(_) => flow_timeout(&state),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_sane() {
        let config = FlowConfig::default();
        assert!(config.validate().is_ok());
        assert_eq!(config.per_ip_max_inflight, 64);
        assert_eq!(config.per_user_max_inflight, 64);
        assert_eq!(config.read_max_inflight, 64);
    }

    #[test]
    fn keyed_limiter_limits_one_key_only() {
        let limiter = KeyedLimiter::new(1);
        let first = limiter.try_acquire("a").expect("first");
        assert!(limiter.try_acquire("a").is_none());
        assert!(limiter.try_acquire("b").is_some());
        drop(first);
        assert!(limiter.try_acquire("a").is_some());
    }

    #[tokio::test]
    async fn route_budget_rejects_without_waiting() {
        let flow = FlowControl::new(FlowConfig {
            global_max_inflight: 4,
            books_max_inflight: 1,
            per_ip_max_inflight: 4,
            ..FlowConfig::default()
        });
        let first = flow.try_edge(FlowClass::Books, "127.0.0.1").expect("first");
        assert!(flow.try_edge(FlowClass::Books, "127.0.0.1").is_err());
        drop(first);
        assert!(flow.try_edge(FlowClass::Books, "127.0.0.1").is_ok());
    }

    #[tokio::test]
    async fn per_ip_budget_is_independent() {
        let flow = FlowControl::new(FlowConfig {
            per_ip_max_inflight: 1,
            books_max_inflight: 4,
            ..FlowConfig::default()
        });
        let first = flow.try_edge(FlowClass::Books, "127.0.0.1").expect("first");
        assert!(flow.try_edge(FlowClass::Books, "127.0.0.1").is_err());
        assert!(flow.try_edge(FlowClass::Books, "127.0.0.2").is_ok());
        drop(first);
    }

    #[tokio::test]
    async fn user_budget_is_per_user() {
        let flow = FlowControl::new(FlowConfig {
            per_user_max_inflight: 1,
            ..FlowConfig::default()
        });
        let first = flow.try_user("user-a").expect("first");
        assert!(flow.try_user("user-a").is_err());
        assert!(flow.try_user("user-b").is_ok());
        drop(first);
        assert!(flow.try_user("user-a").is_ok());
    }

    #[test]
    fn reject_response_sets_retry_after() {
        let mut response = Response::new(axum::body::Body::empty());
        insert_retry_after(&mut response, 2);
        assert_eq!(
            response
                .headers()
                .get(header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok()),
            Some("2")
        );
    }

    #[test]
    fn query_detection() {
        assert!(has_non_empty_query(Some("q=abc"), "q"));
        assert!(!has_non_empty_query(Some("q="), "q"));
        assert!(!has_non_empty_query(Some("tag=x"), "q"));
    }
}
