use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::{
    extract::{ConnectInfo, Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use elib_app::AuthContext;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::adaptive::AdaptiveState;
use super::class::{FlowClass, classify};
use super::config::{FlowConfig, FlowLimits, FlowStats};
use super::rate::KeyedRateLimiter;
use crate::auth::{service_context, session_token};
use crate::{ApiError, ApiState};

const MAX_TRACKED_KEYS: usize = 4096;
#[derive(Debug, Clone, Copy)]
pub(super) enum RejectReason {
    Global,
    Route,
    Ip,
    User,
    Rate,
    Timeout,
}

#[derive(Debug, Default)]
struct Rejected {
    global: AtomicU64,
    route: AtomicU64,
    ip: AtomicU64,
    user: AtomicU64,
    rate: AtomicU64,
    timeout: AtomicU64,
}

impl Rejected {
    fn increment(&self, reason: RejectReason) {
        let counter = match reason {
            RejectReason::Global => &self.global,
            RejectReason::Route => &self.route,
            RejectReason::Ip => &self.ip,
            RejectReason::User => &self.user,
            RejectReason::Rate => &self.rate,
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
            ("rate", self.rate.load(Ordering::Relaxed)),
            ("timeout", self.timeout.load(Ordering::Relaxed)),
        ])
    }
}

#[derive(Clone)]
pub(crate) struct KeyedLimiter {
    limit: usize,
    permits: Arc<Mutex<HashMap<String, Arc<Semaphore>>>>,
}

impl KeyedLimiter {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            limit,
            permits: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub(crate) fn try_acquire(&self, key: &str) -> Option<OwnedSemaphorePermit> {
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
    mcp: KeyedLimiter,
    per_ip_rate: KeyedRateLimiter,
    per_user_rate: KeyedRateLimiter,
    login_ip_rate: KeyedRateLimiter,
    mcp_rate: KeyedRateLimiter,
    adaptive: Option<Arc<AdaptiveState>>,
    rejected: Rejected,
}

pub(super) struct EdgeGuard {
    _global: OwnedSemaphorePermit,
    _read: Option<OwnedSemaphorePermit>,
    _route: Option<OwnedSemaphorePermit>,
    _ip: OwnedSemaphorePermit,
}

impl FlowControl {
    pub fn new(config: FlowConfig) -> Self {
        let flow = Self {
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
            mcp: KeyedLimiter::new(config.mcp_max_inflight),
            per_ip_rate: KeyedRateLimiter::new(config.per_ip_qps, config.per_ip_burst),
            per_user_rate: KeyedRateLimiter::new(config.per_user_qps, config.per_user_burst),
            login_ip_rate: KeyedRateLimiter::new(
                config.login_per_ip_per_minute / 60.0,
                config.login_per_ip_per_minute,
            ),
            mcp_rate: KeyedRateLimiter::new(config.mcp_per_minute / 60.0, config.mcp_burst),
            adaptive: config
                .adaptive_enabled
                .then(|| Arc::new(AdaptiveState::new(&config))),
            config: Arc::new(config),
            rejected: Rejected::default(),
        };
        if let Some(adaptive) = &flow.adaptive {
            adaptive.spawn(Arc::clone(&flow.read));
        }
        flow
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
            per_ip_qps: self.config.per_ip_qps,
            per_ip_burst: self.config.per_ip_burst,
            per_user_qps: self.config.per_user_qps,
            per_user_burst: self.config.per_user_burst,
            login_per_ip_per_minute: self.config.login_per_ip_per_minute,
            mcp_per_minute: self.config.mcp_per_minute,
            mcp_burst: self.config.mcp_burst,
            mcp_max_inflight: self.config.mcp_max_inflight,
            sse_per_user: self.config.sse_per_user,
            sse_per_ip: self.config.sse_per_ip,
            adaptive_enabled: self.config.adaptive_enabled,
            adaptive_min_read_inflight: self.config.adaptive_min_read_inflight,
            adaptive_high_latency_ms: self.config.adaptive_high_latency_ms,
            adaptive_low_latency_ms: self.config.adaptive_low_latency_ms,
            adaptive_interval_ms: self.config.adaptive_interval_ms,
            adaptive_current_read_inflight: self
                .adaptive
                .as_ref()
                .map_or(self.config.read_max_inflight, |adaptive| adaptive.current()),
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

    pub(super) fn try_edge(&self, class: FlowClass, ip: &str) -> Result<EdgeGuard, RejectReason> {
        let global = Arc::clone(&self.global)
            .try_acquire_owned()
            .map_err(|_| RejectReason::Global)?;
        let ip_key = ip;
        let ip_permit = self.per_ip.try_acquire(ip_key).ok_or(RejectReason::Ip)?;
        let allowed = if matches!(class, FlowClass::Login) {
            self.login_ip_rate.allow(ip_key)
        } else {
            self.per_ip_rate.allow(ip_key)
        };
        if !allowed {
            return Err(RejectReason::Rate);
        }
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
            _ip: ip_permit,
        })
    }

    pub(super) fn try_user(
        &self,
        user_id: &str,
        is_service: bool,
    ) -> Result<OwnedSemaphorePermit, RejectReason> {
        let allowed = if is_service {
            self.mcp_rate.allow(user_id)
        } else {
            self.per_user_rate.allow(user_id)
        };
        if !allowed {
            return Err(RejectReason::Rate);
        }
        let permit = if is_service {
            self.mcp.try_acquire(user_id)
        } else {
            self.per_user.try_acquire(user_id)
        };
        permit.ok_or(RejectReason::User)
    }

    fn record_timeout(&self) {
        self.rejected.increment(RejectReason::Timeout);
    }

    fn record_latency(&self, elapsed: Duration) {
        if let Some(adaptive) = &self.adaptive {
            adaptive.record(elapsed);
        }
    }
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
    let (code, title, detail) = if matches!(reason, RejectReason::Rate) {
        (
            "FLOW_RATE_LIMITED",
            "请求过于频繁",
            "已超过速率限制，请稍后重试",
        )
    } else {
        (
            "FLOW_CONCURRENCY_LIMITED",
            "系统繁忙",
            "当前请求过多，请稍后重试",
        )
    };
    let mut response =
        ApiError::new(StatusCode::TOO_MANY_REQUESTS, code, title, detail).into_response();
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

pub(super) fn insert_retry_after(response: &mut Response, seconds: u64) {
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
                match state
                    .flow
                    .try_user(&context.user.id, context.session_id == "service:mcp")
                {
                    Ok(permit) => _user = Some(permit),
                    Err(reason) => return flow_rejected(&state, reason),
                }
                request.extensions_mut().insert(context);
            }
            Err(error) => return error.into_response(),
        }
    }
    let timeout = Duration::from_millis(class.timeout_ms(&state.flow.config));
    let started = Instant::now();
    let outcome = tokio::time::timeout(timeout, next.run(request)).await;
    if class.is_read() {
        state.flow.record_latency(started.elapsed());
    }
    match outcome {
        Ok(response) => response,
        Err(_) => flow_timeout(&state),
    }
}
