//! 分层流控：边缘信号量优先拒绝，认证后按用户限流。
//!
//! 读请求不排队：拿不到许可直接 429；处理超过超时直接 503。
//! health/ready 和 SSE 不占用读预算（SSE 有独立连接上限）。

mod adaptive;
mod class;
mod config;
mod control;
mod rate;
#[cfg(test)]
mod tests;

pub use config::{FlowConfig, FlowStats};
pub(crate) use control::KeyedLimiter;
pub use control::{FlowControl, flow_middleware};

pub(crate) fn client_ip(
    headers: &axum::http::HeaderMap,
    connect: Option<&axum::extract::ConnectInfo<std::net::SocketAddr>>,
) -> String {
    if let Some(connect) = connect {
        return connect.0.ip().to_string();
    }
    headers
        .get("x-forwarded-for")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or_else(|| {
            headers
                .get("x-real-ip")
                .and_then(|value| value.to_str().ok())
        })
        .unwrap_or("unknown")
        .to_string()
}
