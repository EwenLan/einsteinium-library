use std::sync::Arc;

use axum::{
    Json,
    extract::{FromRequestParts, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use elib_app::AuthContext;
use elib_domain::{Role, User, UserStatus};
use serde::{Deserialize, Serialize};

use crate::{ApiError, ApiState, users::UserResponse};

const COOKIE_NAME: &str = "elib_session";
const SESSION_MAX_AGE_SECONDS: u64 = 12 * 60 * 60;

#[derive(Debug, Clone)]
pub struct AuthUser(pub AuthContext);

#[derive(Debug, Clone)]
pub struct AdminUser(pub AuthContext);

#[derive(Debug, Clone)]
pub struct CanAcquire(pub AuthContext);

#[derive(Debug, Clone)]
pub struct CanManageLoans(pub AuthContext);

#[derive(Debug, Clone)]
pub struct CanQuery(pub AuthContext);

#[derive(Debug, Clone)]
pub struct CanEditBooks(pub AuthContext);

#[derive(Debug, Clone)]
pub struct CanExport(pub AuthContext);

fn validate_write_request(
    parts: &axum::http::request::Parts,
    context: &AuthContext,
    lan_url: &str,
) -> Result<(), ApiError> {
    if matches!(parts.method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return Ok(());
    }
    validate_csrf(parts, context)?;
    validate_origin(parts, lan_url)
}

fn validate_csrf(
    parts: &axum::http::request::Parts,
    context: &AuthContext,
) -> Result<(), ApiError> {
    let csrf = parts
        .headers
        .get("x-csrf-token")
        .and_then(|value| value.to_str().ok());
    if csrf != Some(context.csrf_token.as_str()) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "AUTH_CSRF_INVALID",
            "请求校验失败",
            "缺少或错误的 CSRF token，请刷新页面后重试",
        ));
    }
    Ok(())
}

fn validate_origin(parts: &axum::http::request::Parts, lan_url: &str) -> Result<(), ApiError> {
    let Some(origin) = parts
        .headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
    else {
        return Ok(());
    };
    let host = request_host(parts);
    if origin_matches_host(origin, &host, lan_url) {
        return Ok(());
    }
    tracing::warn!(%origin, %host, "Origin 与 Host 不匹配，拒绝写请求");
    Err(ApiError::new(
        StatusCode::FORBIDDEN,
        "AUTH_CSRF_INVALID",
        "请求来源不合法",
        "跨站请求被拒绝",
    ))
}

impl FromRequestParts<Arc<ApiState>> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &Arc<ApiState>,
    ) -> Result<Self, Self::Rejection> {
        if let Some(context) = parts.extensions.get::<AuthContext>().cloned() {
            if context.session_id != "service:mcp" {
                validate_write_request(parts, &context, &state.lan_url)?;
            }
            return Ok(Self(context));
        }
        if let Some(context) = service_context(state, &parts.headers) {
            return Ok(Self(context));
        }
        let token =
            session_token(&parts.headers).ok_or_else(|| ApiError::unauthorized("请先登录"))?;
        let context = state
            .auth
            .authenticate(&token)
            .await
            .map_err(ApiError::from)?
            .ok_or_else(|| ApiError::unauthorized("会话已过期，请重新登录"))?;

        validate_write_request(parts, &context, &state.lan_url)?;
        Ok(Self(context))
    }
}

impl FromRequestParts<Arc<ApiState>> for AdminUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &Arc<ApiState>,
    ) -> Result<Self, Self::Rejection> {
        let AuthUser(context) = AuthUser::from_request_parts(parts, state).await?;
        if !context.user.can_manage_users() {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "AUTH_FORBIDDEN",
                "没有权限",
                "只有系统管理员可以管理账号",
            ));
        }
        Ok(Self(context))
    }
}

impl FromRequestParts<Arc<ApiState>> for CanAcquire {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &Arc<ApiState>,
    ) -> Result<Self, Self::Rejection> {
        let AuthUser(context) = AuthUser::from_request_parts(parts, state).await?;
        if !context.user.can_acquire() {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "AUTH_FORBIDDEN",
                "没有权限",
                "只有系统管理员或图书馆员可以进行图书采编",
            ));
        }
        Ok(Self(context))
    }
}

impl FromRequestParts<Arc<ApiState>> for CanManageLoans {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &Arc<ApiState>,
    ) -> Result<Self, Self::Rejection> {
        let AuthUser(context) = AuthUser::from_request_parts(parts, state).await?;
        if !context.user.can_manage_loans() {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "AUTH_FORBIDDEN",
                "没有权限",
                "只有系统管理员或图书管理员可以管理借阅/保留",
            ));
        }
        Ok(Self(context))
    }
}

impl FromRequestParts<Arc<ApiState>> for CanQuery {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &Arc<ApiState>,
    ) -> Result<Self, Self::Rejection> {
        let AuthUser(context) = AuthUser::from_request_parts(parts, state).await?;
        if !context.user.can_query() {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "AUTH_FORBIDDEN",
                "没有权限",
                "当前账号没有书目查询标签",
            ));
        }
        Ok(Self(context))
    }
}

impl FromRequestParts<Arc<ApiState>> for CanEditBooks {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &Arc<ApiState>,
    ) -> Result<Self, Self::Rejection> {
        let AuthUser(context) = AuthUser::from_request_parts(parts, state).await?;
        if !context.user.can_edit_books() {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "AUTH_FORBIDDEN",
                "没有权限",
                "只有图书馆员标签可以编辑书目信息",
            ));
        }
        Ok(Self(context))
    }
}

impl FromRequestParts<Arc<ApiState>> for CanExport {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &Arc<ApiState>,
    ) -> Result<Self, Self::Rejection> {
        let AuthUser(context) = AuthUser::from_request_parts(parts, state).await?;
        if !context.user.can_export() {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "AUTH_FORBIDDEN",
                "没有权限",
                "只有图书馆员或图书管理员标签可以导出书目",
            ));
        }
        Ok(Self(context))
    }
}

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Serialize)]
pub struct LoginResponse {
    pub user: UserResponse,
    pub csrf_token: String,
}

pub async fn login(
    State(state): State<Arc<ApiState>>,
    Json(request): Json<LoginRequest>,
) -> Result<Response, ApiError> {
    let outcome = state
        .auth
        .login(&request.username, &request.password)
        .await
        .map_err(ApiError::from)?;

    let body = LoginResponse {
        user: outcome.context.user.clone().into(),
        csrf_token: outcome.context.csrf_token.clone(),
    };

    let mut response = Json(body).into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        session_cookie(&outcome.token, state.cookie_secure),
    );
    Ok(response)
}

pub async fn me(auth: AuthUser) -> Result<Json<LoginResponse>, ApiError> {
    Ok(Json(LoginResponse {
        user: auth.0.user.clone().into(),
        csrf_token: auth.0.csrf_token,
    }))
}

pub async fn logout(
    State(state): State<Arc<ApiState>>,
    auth: AuthUser,
) -> Result<Response, ApiError> {
    state
        .auth
        .logout(&auth.0.session_id)
        .await
        .map_err(ApiError::from)?;
    let mut response = StatusCode::NO_CONTENT.into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, clear_cookie(state.cookie_secure));
    Ok(response)
}

#[derive(Debug, Deserialize)]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
}

pub async fn change_password(
    State(state): State<Arc<ApiState>>,
    auth: AuthUser,
    Json(request): Json<ChangePasswordRequest>,
) -> Result<Response, ApiError> {
    state
        .auth
        .change_password(
            &auth.0.user.id,
            &request.current_password,
            &request.new_password,
        )
        .await
        .map_err(ApiError::from)?;

    let mut response = StatusCode::NO_CONTENT.into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, clear_cookie(state.cookie_secure));
    Ok(response)
}

/// 比较 Origin 与请求 Host 的主机名。
///
/// 只比较 host（忽略大小写、端口与末尾的点）：
/// - 手机可能用 `.local`、IP、大小写不同的主机名访问；
/// - HTTP/2 的 `:authority` 与 Origin 大小写不保证一致；
/// - 反向代理/开发代理可能改写 Host，因此也接受配置的局域网主机名；
/// - 真正的 CSRF 防线是会话绑定的 X-CSRF-Token，Origin 是额外一层。
fn request_host(parts: &axum::http::request::Parts) -> String {
    // HTTP/2 的 :authority 不一定是 Host 头；优先读 Host，再读代理头/URI。
    let header_host = parts
        .headers
        .get(header::HOST)
        .or_else(|| parts.headers.get("x-forwarded-host"))
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Some(host) = header_host {
        return host.to_string();
    }
    parts
        .uri
        .authority()
        .map(|authority| authority.as_str().to_string())
        .unwrap_or_default()
}

fn origin_matches_host(origin: &str, host: &str, lan_url: &str) -> bool {
    let Ok(origin_uri) = origin.parse::<axum::http::Uri>() else {
        return false;
    };
    let Some(origin_host) = origin_uri.host() else {
        return false;
    };
    let origin_host = origin_host.trim_end_matches('.').to_ascii_lowercase();

    if !host.is_empty() {
        let authority = format!("http://{host}");
        if let Ok(request_uri) = authority.parse::<axum::http::Uri>()
            && let Some(request_host) = request_uri.host()
            && origin_host.eq_ignore_ascii_case(request_host.trim_end_matches('.'))
        {
            return true;
        }
    }

    if host.is_empty() && is_lan_host(&origin_host) {
        // HTTP/2 可能没有 Host 头；Origin 仍是局域网地址时放行。
        // CSRF 的真正防线仍是会话绑定的 X-CSRF-Token。
        return true;
    }

    if is_loopback(&origin_host) {
        if host.is_empty() {
            return true;
        }
        if let Ok(request_uri) = format!("http://{host}").parse::<axum::http::Uri>()
            && let Some(request_host) = request_uri.host()
            && is_loopback(request_host)
        {
            return true;
        }
    }

    if let Ok(lan_uri) = lan_url.parse::<axum::http::Uri>()
        && let Some(lan_host) = lan_uri.host()
        && origin_host.eq_ignore_ascii_case(lan_host.trim_end_matches('.'))
    {
        return true;
    }

    false
}

fn is_loopback(host: &str) -> bool {
    let host = host.trim_matches(['[', ']']);
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

fn is_lan_host(host: &str) -> bool {
    let host = host.trim_matches(['[', ']']).to_ascii_lowercase();
    if host == "localhost" || host.ends_with(".local") {
        return true;
    }
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(address)) => {
            address.is_private() || address.is_link_local() || address.is_loopback()
        }
        Ok(std::net::IpAddr::V6(address)) => {
            address.is_unique_local() || address.is_unicast_link_local() || address.is_loopback()
        }
        Err(_) => false,
    }
}

pub(crate) fn service_context(state: &ApiState, headers: &HeaderMap) -> Option<AuthContext> {
    let expected = state.mcp_token.as_deref()?;
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let token = value.strip_prefix("Bearer ")?;
    if token != expected {
        return None;
    }
    Some(AuthContext {
        user: User {
            id: "service:mcp".to_string(),
            username: "mcp".to_string(),
            display_name: "MCP Service".to_string(),
            user_code: None,
            tags: vec![Role::Librarian],
            status: UserStatus::Active,
            created_at: String::new(),
            last_login_at: None,
        },
        session_id: "service:mcp".to_string(),
        csrf_token: String::new(),
    })
}

pub(crate) fn session_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|pair| {
            let pair = pair.trim();
            pair.strip_prefix(&format!("{COOKIE_NAME}="))
                .map(str::trim)
                .filter(|token| !token.is_empty())
                .map(str::to_string)
        })
}

fn session_cookie(token: &str, secure: bool) -> HeaderValue {
    let mut value = format!(
        "{COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={SESSION_MAX_AGE_SECONDS}"
    );
    if secure {
        value.push_str("; Secure");
    }
    HeaderValue::from_str(&value).unwrap_or_else(|_| HeaderValue::from_static(""))
}

fn clear_cookie(secure: bool) -> HeaderValue {
    let mut value = format!("{COOKIE_NAME}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0");
    if secure {
        value.push_str("; Secure");
    }
    HeaderValue::from_str(&value).unwrap_or_else(|_| HeaderValue::from_static(""))
}

#[cfg(test)]
mod tests {
    use super::origin_matches_host;

    #[test]
    fn accepts_same_host_with_different_case_and_port() {
        assert!(origin_matches_host(
            "https://Yuwens-MacBook-Pro.local:8443",
            "yuwens-macbook-pro.local:8443",
            "https://192.168.1.29:8443/m/"
        ));
        assert!(origin_matches_host(
            "https://192.168.1.29:8443",
            "192.168.1.29",
            "https://192.168.1.29:8443/m/"
        ));
        assert!(origin_matches_host(
            "http://127.0.0.1:8787",
            "127.0.0.1:8787",
            "http://127.0.0.1:8787/m/"
        ));
        assert!(origin_matches_host(
            "http://localhost:5173",
            "127.0.0.1:8787",
            "http://127.0.0.1:8787/m/"
        ));
        assert!(origin_matches_host(
            "https://192.168.1.29:8443",
            "192.168.1.29:8443",
            "https://192.168.1.29:8443/m/"
        ));
    }

    #[test]
    fn rejects_other_hosts_and_invalid_origins() {
        assert!(!origin_matches_host(
            "https://evil.example",
            "192.168.1.29:8443",
            "https://192.168.1.29:8443/m/"
        ));
        assert!(!origin_matches_host(
            "null",
            "192.168.1.29:8443",
            "https://192.168.1.29:8443/m/"
        ));
        assert!(origin_matches_host("https://192.168.1.29:8443", "", ""));
        assert!(origin_matches_host("https://10.0.0.5:8443", "", ""));
        assert!(!origin_matches_host("https://evil.example", "", ""));
    }
}
