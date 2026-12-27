//! MCP Streamable HTTP 端点：`POST /mcp`（JSON 或 SSE）、`GET /mcp`、`DELETE /mcp`。

use std::convert::Infallible;
use std::sync::Arc;

use async_stream::stream;
use axum::{
    Json, Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
    routing::{any, post},
};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::tools::ProgressSink;
use crate::{
    JSONRPC_INTERNAL_ERROR, JSONRPC_PARSE_ERROR, McpServer, handle_request, progress_token,
    rpc_error, rpc_success,
};

const SESSION_HEADER: &str = "mcp-session-id";

pub fn router(server: Arc<McpServer>) -> Router {
    Router::new()
        .route(
            "/mcp",
            post(handle_post).get(handle_get).delete(handle_delete),
        )
        .with_state(server)
}

pub fn disabled_router() -> Router {
    Router::new().route(
        "/mcp",
        any(|| async {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({"error": "MCP 服务令牌未配置"})),
            )
                .into_response()
        }),
    )
}

async fn handle_post(
    State(server): State<Arc<McpServer>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(response) = authorize(&server, &headers) {
        return response;
    }
    let request: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(error) => {
            return jsonrpc_response(
                StatusCode::BAD_REQUEST,
                rpc_error(
                    Value::Null,
                    JSONRPC_PARSE_ERROR,
                    &format!("JSON 解析失败: {error}"),
                ),
            );
        }
    };
    if !request.is_object() {
        return jsonrpc_response(
            StatusCode::BAD_REQUEST,
            rpc_error(Value::Null, JSONRPC_PARSE_ERROR, "JSON-RPC 请求必须是对象"),
        );
    }
    let method = request
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let id = request.get("id").cloned();
    if method.is_empty() {
        return jsonrpc_response(
            StatusCode::BAD_REQUEST,
            rpc_error(
                id.unwrap_or(Value::Null),
                JSONRPC_PARSE_ERROR,
                "缺少 method",
            ),
        );
    }
    if method.starts_with("notifications/") || id.is_none() {
        return StatusCode::ACCEPTED.into_response();
    }
    let id = id.unwrap_or(Value::Null);
    let params = request.get("params");
    let wants_sse = wants_sse(&headers) && method == "tools/call";
    if wants_sse {
        return sse_tool_call(server, id, method.to_string(), params.cloned());
    }
    let result = handle_request(&server, method, params, None).await;
    let message = match result {
        Ok(result) => rpc_success(id, result),
        Err(error) => rpc_error(id, JSONRPC_INTERNAL_ERROR, &error.to_string()),
    };
    let mut response = jsonrpc_response(StatusCode::OK, message);
    if method == "initialize" {
        attach_session(&mut response);
    }
    response
}

fn sse_tool_call(
    server: Arc<McpServer>,
    id: Value,
    method: String,
    params: Option<Value>,
) -> Response {
    let (tx, mut rx) = mpsc::channel::<Value>(32);
    let progress = progress_token(params.as_ref()).map(|token| ProgressSink {
        token,
        sender: tx.clone(),
    });
    let stream = stream! {
        let mut future = Box::pin(async move {
            handle_request(&server, &method, params.as_ref(), progress).await
        });
        loop {
            tokio::select! {
                result = &mut future => {
                    while let Ok(notification) = rx.try_recv() {
                        yield Ok::<Event, Infallible>(Event::default().data(notification.to_string()));
                    }
                    let message = match result {
                        Ok(result) => rpc_success(id.clone(), result),
                        Err(error) => rpc_error(id.clone(), JSONRPC_INTERNAL_ERROR, &error.to_string()),
                    };
                    yield Ok(Event::default().data(
                        serde_json::to_string(&message).unwrap_or_else(|_| "{}".to_string())
                    ));
                    break;
                }
                Some(notification) = rx.recv() => {
                    yield Ok(Event::default().data(notification.to_string()));
                }
            }
        }
    };
    let mut response = Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response();
    attach_session(&mut response);
    response
}

fn wants_sse(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.contains("text/event-stream"))
}

fn authorize(server: &McpServer, headers: &HeaderMap) -> Result<(), Response> {
    if server.token().is_empty() {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": "MCP 服务令牌未配置"})),
        )
            .into_response());
    }
    let expected = format!("Bearer {}", server.token());
    let supplied = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok());
    if supplied == Some(expected.as_str()) {
        return Ok(());
    }
    let mut response = (
        StatusCode::UNAUTHORIZED,
        Json(json!({"error": "unauthorized"})),
    )
        .into_response();
    response
        .headers_mut()
        .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    Err(response)
}

fn jsonrpc_response(status: StatusCode, message: Value) -> Response {
    (status, Json(message)).into_response()
}

fn attach_session(response: &mut Response) {
    if let Ok(value) = HeaderValue::from_str(&uuid::Uuid::now_v7().to_string()) {
        response
            .headers_mut()
            .insert(HeaderName::from_static(SESSION_HEADER), value);
    }
}

async fn handle_get() -> Response {
    let mut response = (
        StatusCode::METHOD_NOT_ALLOWED,
        Json(json!({"error": "MCP 只接受 POST 请求；SSE 通过 POST tools/call 返回"})),
    )
        .into_response();
    response
        .headers_mut()
        .insert(header::ALLOW, HeaderValue::from_static("POST, DELETE"));
    response
}

async fn handle_delete() -> Response {
    StatusCode::NO_CONTENT.into_response()
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::Request;
    use serde_json::json;
    use tower::ServiceExt;

    use super::*;
    use crate::McpServer;

    fn server() -> Arc<McpServer> {
        Arc::new(McpServer::new(
            reqwest::Client::new(),
            "http://127.0.0.1:8443".to_string(),
            "secret".to_string(),
        ))
    }

    fn request(body: Value, token: Option<&str>) -> Request<Body> {
        let mut builder = Request::builder()
            .method("POST")
            .uri("/mcp")
            .header("content-type", "application/json");
        if let Some(token) = token {
            builder = builder.header("authorization", format!("Bearer {token}"));
        }
        builder.body(Body::from(body.to_string())).expect("request")
    }

    #[tokio::test]
    async fn requires_bearer_token() {
        let app = router(server());
        let response = app
            .clone()
            .oneshot(request(
                json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
                None,
            ))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn tool_call_can_stream_sse() {
        let app = router(server());
        let request = Request::builder()
            .method("POST")
            .uri("/mcp")
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("authorization", "Bearer secret")
            .body(Body::from(
                json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"missing"}})
                    .to_string(),
            ))
            .expect("request");
        let response = app.oneshot(request).await.expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            response
                .headers()
                .get("content-type")
                .and_then(|value| value.to_str().ok())
                .is_some_and(|value| value.starts_with("text/event-stream"))
        );
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        assert!(String::from_utf8_lossy(&body).contains("data:"));
    }

    #[tokio::test]
    async fn initialize_and_tools_list_work() {
        let app = router(server());
        let response = app
            .clone()
            .oneshot(request(
                json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}),
                Some("secret"),
            ))
            .await
            .expect("initialize");
        assert_eq!(response.status(), StatusCode::OK);
        assert!(response.headers().get("mcp-session-id").is_some());
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let parsed: Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(parsed["result"]["serverInfo"]["name"], "elib-catalog");

        let response = app
            .oneshot(request(
                json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
                Some("secret"),
            ))
            .await
            .expect("tools/list");
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let parsed: Value = serde_json::from_slice(&body).expect("json");
        let names: Vec<&str> = parsed["result"]["tools"]
            .as_array()
            .expect("tools")
            .iter()
            .filter_map(|tool| tool["name"].as_str())
            .collect();
        assert_eq!(names.len(), 6);
        assert!(names.contains(&"search_books"));
    }
}
