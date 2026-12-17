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
