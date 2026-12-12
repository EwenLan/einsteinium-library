use axum::{
    Json,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use elib_app::{AuthError, CatalogError, RepositoryError, ServiceError};
use serde::Serialize;

const LOGIN_LOCKOUT_MINUTES: u64 = 15;

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    code: &'static str,
    title: &'static str,
    detail: String,
}

impl ApiError {
    pub fn new(
        status: StatusCode,
        code: &'static str,
        title: &'static str,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            status,
            code,
            title,
            detail: detail.into(),
        }
    }

    pub fn unauthorized(detail: impl Into<String>) -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "AUTH_SESSION_EXPIRED",
            "请先登录",
            detail,
        )
    }
}

impl From<CatalogError> for ApiError {
    fn from(error: CatalogError) -> Self {
        match error {
            CatalogError::Metadata(error) => error.into(),
            CatalogError::Repository(error) => catalog_repository_error(error),
            CatalogError::InvalidIsbn(_) | CatalogError::Validation(_) => {
                catalog_input_error(error)
            }
            _ => catalog_state_error(error),
        }
    }
}

fn catalog_repository_error(error: RepositoryError) -> ApiError {
    match error {
        RepositoryError::Conflict => ApiError::new(
            StatusCode::CONFLICT,
            "BOOK_ALREADY_EXISTS",
            "书目已存在",
            "同一 ISBN 已经录入过，请勿重复提交",
        ),
        RepositoryError::NotFound => book_not_found(),
        other => {
            tracing::error!(%other, "书目保存失败");
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "BOOK_SAVE_FAILED",
                "书目保存失败",
                "数据库写入失败，请查看服务端日志",
            )
        }
    }
}

fn catalog_input_error(error: CatalogError) -> ApiError {
    match error {
        CatalogError::InvalidIsbn(error) => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "INVALID_ISBN",
            "ISBN 格式不正确",
            error.to_string(),
        ),
        CatalogError::Validation(message) => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "INVALID_BOOK",
            "书目信息不合法",
            message,
        ),
        other => catalog_unexpected(other),
    }
}

fn catalog_state_error(error: CatalogError) -> ApiError {
    match error {
        CatalogError::NotFound => book_not_found(),
        CatalogError::InUse => ApiError::new(
            StatusCode::CONFLICT,
            "BOOK_IN_USE",
            "书目仍在使用",
            "该图书还有在借或保留，归还/释放后才能下架",
        ),
        CatalogError::LastCopy => ApiError::new(
            StatusCode::CONFLICT,
            "LAST_COPY",
            "至少保留一册馆藏",
            "不能把馆藏减到 0；如需移除全部馆藏，请使用“下架书目”",
        ),
        CatalogError::NoAvailableCopy => ApiError::new(
            StatusCode::CONFLICT,
            "NO_AVAILABLE_COPY",
            "没有可减少的馆藏",
            "借出或保留中的册数不能减少；请先归还/释放",
        ),
        other => catalog_unexpected(other),
    }
}

fn catalog_unexpected(error: CatalogError) -> ApiError {
    tracing::error!(?error, "未分类的书目错误");
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "BOOK_ERROR",
        "书目操作失败",
        "请查看服务端日志",
    )
}

fn book_not_found() -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        "BOOK_NOT_FOUND",
        "书目不存在",
        "找不到该书目",
    )
}

impl From<AuthError> for ApiError {
    fn from(error: AuthError) -> Self {
        match error {
            AuthError::InvalidCredentials
            | AuthError::TooManyAttempts
            | AuthError::Unauthorized
            | AuthError::Forbidden => auth_access_error(error),
            AuthError::Validation(_) | AuthError::UsernameTaken | AuthError::NotFound => {
                auth_input_error(error)
            }
            AuthError::PasswordHash | AuthError::Repository(_) => auth_internal_error(error),
        }
    }
}

fn auth_access_error(error: AuthError) -> ApiError {
    match error {
        AuthError::InvalidCredentials => auth_invalid_credentials(),
        AuthError::TooManyAttempts => auth_rate_limited(),
        AuthError::Unauthorized => ApiError::unauthorized("会话已过期，请重新登录"),
        _ => auth_forbidden(),
    }
}

fn auth_input_error(error: AuthError) -> ApiError {
    match error {
        AuthError::Validation(message) => auth_validation(message),
        AuthError::UsernameTaken => auth_username_taken(),
        _ => auth_not_found(),
    }
}

fn auth_internal_error(error: AuthError) -> ApiError {
    match error {
        AuthError::Repository(message) => auth_repository(message),
        _ => auth_password_hash(),
    }
}

fn auth_invalid_credentials() -> ApiError {
    ApiError::new(
        StatusCode::UNAUTHORIZED,
        "AUTH_INVALID_CREDENTIALS",
        "用户名或密码错误",
        "请检查用户名和密码后重试",
    )
}

fn auth_rate_limited() -> ApiError {
    ApiError::new(
        StatusCode::TOO_MANY_REQUESTS,
        "AUTH_RATE_LIMITED",
        "登录过于频繁",
        format!("请等待 {LOGIN_LOCKOUT_MINUTES} 分钟后再试"),
    )
}

fn auth_forbidden() -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        "AUTH_FORBIDDEN",
        "没有权限",
        "当前账号没有执行该操作的权限",
    )
}

fn auth_validation(message: String) -> ApiError {
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "VALIDATION_ERROR",
        "参数不合法",
        message,
    )
}

fn auth_username_taken() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "USERNAME_TAKEN",
        "用户名已存在",
        "请更换一个用户名",
    )
}

fn auth_not_found() -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        "USER_NOT_FOUND",
        "用户不存在",
        "找不到该账号",
    )
}

fn auth_password_hash() -> ApiError {
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "PASSWORD_HASH_ERROR",
        "密码处理失败",
        "请查看服务端日志",
    )
}

fn auth_repository(message: String) -> ApiError {
    tracing::error!(%message, "认证数据库错误");
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "AUTH_DATABASE_ERROR",
        "认证服务异常",
        "数据库操作失败，请查看服务端日志",
    )
}

impl From<ServiceError> for ApiError {
    fn from(error: ServiceError) -> Self {
        match &error {
            ServiceError::InvalidIsbn(_) => Self::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "INVALID_ISBN",
                "ISBN 格式不正确",
                error.to_string(),
            ),
            ServiceError::NotFound { isbn13, .. } => {
                tracing::info!(isbn = %isbn13, "书目源未找到");
                Self::new(
                    StatusCode::NOT_FOUND,
                    "BOOK_NOT_FOUND",
                    "未找到书目",
                    format!("ISBN {isbn13} 未在书目源中找到；请检查条码或尝试手工录入"),
                )
            }
            ServiceError::ProvidersUnavailable {
                isbn13,
                provider_errors,
            } => {
                tracing::error!(isbn = %isbn13, errors = ?provider_errors, "所有书目源不可用");
                Self::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "PROVIDERS_UNAVAILABLE",
                    "书目源暂时不可用",
                    "请检查网络连接后重试；已成功的查询会写入本地缓存",
                )
            }
            ServiceError::Cache(_) => Self::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "CACHE_ERROR",
                "本地缓存异常",
                "数据库读写失败，请查看服务端日志",
            ),
        }
    }
}

#[derive(Serialize)]
struct Problem {
    #[serde(rename = "type")]
    kind: String,
    title: &'static str,
    status: u16,
    code: &'static str,
    detail: String,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self.status;
        let problem = Problem {
            kind: format!(
                "https://einsteinium.local/problems/{}",
                self.code.to_lowercase()
            ),
            title: self.title,
            status: status.as_u16(),
            code: self.code,
            detail: self.detail,
        };
        let mut response = (status, Json(problem)).into_response();
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/problem+json"),
        );
        response
    }
}

pub(crate) async fn api_not_found() -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        "API_NOT_FOUND",
        "接口不存在",
        "请求的 API 路径不存在",
    )
}
