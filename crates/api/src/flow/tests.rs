use std::sync::Arc;
use std::time::Duration;

use axum::http::header;
use axum::response::Response;
use tokio::sync::Semaphore;

use super::adaptive::AdaptiveState;
use super::class::{FlowClass, has_non_empty_query};
use super::config::FlowConfig;
use super::control::{FlowControl, KeyedLimiter, insert_retry_after};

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
    let first = flow.try_user("user-a", false).expect("first");
    assert!(flow.try_user("user-a", false).is_err());
    assert!(flow.try_user("user-b", false).is_ok());
    drop(first);
    assert!(flow.try_user("user-a", false).is_ok());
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

#[test]
fn adaptive_reduces_and_recovers_read_budget() {
    let config = FlowConfig {
        read_max_inflight: 4,
        adaptive_min_read_inflight: 2,
        adaptive_high_latency_ms: 10,
        adaptive_low_latency_ms: 5,
        ..FlowConfig::default()
    };
    let state = AdaptiveState::new(&config);
    let semaphore = Arc::new(Semaphore::new(4));
    state.record(Duration::from_millis(20));
    state.adjust(&semaphore);
    assert_eq!(state.current(), 3);
    assert_eq!(semaphore.available_permits(), 3);
    state.record(Duration::from_millis(1));
    state.adjust(&semaphore);
    assert_eq!(state.current(), 4);
    assert_eq!(semaphore.available_permits(), 4);
}

#[test]
fn service_token_has_separate_mcp_budget() {
    let flow = FlowControl::new(FlowConfig {
        mcp_max_inflight: 1,
        mcp_per_minute: 60.0,
        mcp_burst: 20.0,
        ..FlowConfig::default()
    });
    let first = flow.try_user("service:mcp", true).expect("first");
    assert!(flow.try_user("service:mcp", true).is_err());
    drop(first);
    assert!(flow.try_user("service:mcp", true).is_ok());
}
