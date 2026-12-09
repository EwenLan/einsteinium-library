//! HTTP 接口层：只做协议映射，不写业务规则。

use std::collections::HashMap;
use std::sync::Arc;

use axum::{
    Json, Router,
    body::Body,
    extract::{Path, Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use elib_app::{
    AuthError, AuthService, BookUpdate, CatalogError, CatalogService, CoverError, CoverFetcher,
    LoanService, LookupOutcome, MetadataService, RepositoryError, ReservationService, ServiceError,
};
use elib_domain::Book;
use serde::Serialize;

mod auth;
mod loans;
mod reservations;
mod users;

use auth::{CanAcquire, CanEditBooks, CanExport, CanQuery};

#[derive(Clone)]
pub struct ApiState {
    pub metadata: Arc<MetadataService>,
    pub catalog: Arc<CatalogService>,
    pub auth: Arc<AuthService>,
    pub loans: Arc<LoanService>,
    pub reservations: Arc<ReservationService>,
    pub covers: Arc<dyn CoverFetcher>,
    pub version: &'static str,
    pub lan_url: String,
    pub https_enabled: bool,
    pub proxy_configured: bool,
    pub cookie_secure: bool,
}

pub fn router(state: Arc<ApiState>) -> Router {
    Router::new()
        .route("/api/v1/health", get(health))
        .route("/api/v1/auth/login", post(auth::login))
        .route("/api/v1/auth/logout", post(auth::logout))
        .route("/api/v1/auth/me", get(auth::me))
        .route("/api/v1/auth/password", post(auth::change_password))
        .route(
            "/api/v1/users",
            get(users::list_users).post(users::create_user),
        )
        .route(
            "/api/v1/users/{id}",
            patch(users::update_user).delete(users::delete_user),
        )
        .route("/api/v1/metadata/isbn/{isbn}", get(get_book))
        .route("/api/v1/books", get(list_books))
        .route("/api/v1/books/export.xlsx", get(export_books))
        .route("/api/v1/books/from-isbn", post(create_book_from_isbn))
        .route(
            "/api/v1/books/{id}/copies",
            post(add_book_copy).delete(remove_book_copy),
        )
        .route(
            "/api/v1/books/{id}",
            patch(update_book).delete(withdraw_book),
        )
        .route("/api/v1/tags", get(list_tags))
        .route("/api/v1/loans", get(loans::list_loans).post(loans::borrow))
        .route("/api/v1/loans/{id}/return", post(loans::return_loan))
        .route(
            "/api/v1/reservations",
            get(reservations::list_reservations).post(reservations::reserve),
        )
        .route(
            "/api/v1/reservations/{id}/release",
            post(reservations::release),
        )
        .route("/api/v1/covers/{isbn}", get(get_cover))
        .route("/api/{*rest}", axum::routing::any(api_not_found))
        .with_state(state)
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    version: &'static str,
    providers: Vec<&'static str>,
    https_enabled: bool,
    proxy_configured: bool,
    lan_url: String,
}

async fn health(State(state): State<Arc<ApiState>>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        version: state.version,
        providers: state.metadata.provider_names(),
        https_enabled: state.https_enabled,
        proxy_configured: state.proxy_configured,
        lan_url: state.lan_url.clone(),
    })
}

#[derive(Serialize)]
struct BookResponse {
    isbn13: String,
    title: String,
    subtitle: Option<String>,
    authors: Vec<String>,
    publisher: Option<String>,
    published_year: Option<i32>,
    pages: Option<i32>,
    price: Option<String>,
    summary: Option<String>,
    cover_url: Option<String>,
    source: String,
    cached: bool,
    stale: bool,
}

impl From<LookupOutcome> for BookResponse {
    fn from(outcome: LookupOutcome) -> Self {
        let book = outcome.book;
        let cover_url = book
            .cover_url
            .as_ref()
            .map(|_| format!("/api/v1/covers/{}", book.isbn13));

        Self {
            isbn13: book.isbn13,
            title: book.title,
            subtitle: book.subtitle,
            authors: book.authors,
            publisher: book.publisher,
            published_year: book.published_year,
            pages: book.pages,
            price: book.price,
            summary: book.summary,
            cover_url,
            source: book.source,
            cached: outcome.cached,
            stale: outcome.stale,
        }
    }
}

#[derive(Serialize)]
struct BookRecordResponse {
    id: String,
    isbn13: String,
    title: String,
    subtitle: Option<String>,
    authors: Vec<String>,
    tags: Vec<String>,
    publisher: Option<String>,
    published_year: Option<i32>,
    pages: Option<i32>,
    price: Option<String>,
    summary: Option<String>,
    cover_url: Option<String>,
    source: String,
    status: String,
    total_copies: i64,
    borrowed_copies: i64,
    available_copies: i64,
    reserved_copies: i64,
    created_at: String,
    updated_at: String,
}

impl From<Book> for BookRecordResponse {
    fn from(book: Book) -> Self {
        let cover_url = book
            .cover_url
            .as_ref()
            .map(|_| format!("/api/v1/covers/{}", book.isbn13));
        Self {
            id: book.id,
            isbn13: book.isbn13,
            title: book.title,
            subtitle: book.subtitle,
            authors: book.authors,
            tags: book.tags,
            publisher: book.publisher,
            published_year: book.published_year,
            pages: book.pages,
            price: book.price,
            summary: book.summary,
            cover_url,
            source: book.source,
            status: book.status.as_str().to_string(),
            total_copies: book.total_copies,
            borrowed_copies: book.borrowed_copies,
            available_copies: book.available_copies,
            reserved_copies: book.reserved_copies,
            created_at: book.created_at,
            updated_at: book.updated_at,
        }
    }
}

#[derive(Serialize)]
struct BookWithLoanResponse {
    #[serde(flatten)]
    book: BookRecordResponse,
    available: bool,
    active_loans: Vec<loans::LoanResponse>,
    active_reservations: Vec<reservations::ReservationResponse>,
}

#[derive(serde::Deserialize)]
struct CreateBookRequest {
    isbn: String,
    #[serde(default)]
    add_copy: bool,
}

#[derive(Serialize)]
struct CreateBookResponse {
    created: bool,
    added_copy: bool,
    book: BookRecordResponse,
}

async fn create_book_from_isbn(
    State(state): State<Arc<ApiState>>,
    auth: CanAcquire,
    Json(request): Json<CreateBookRequest>,
) -> Result<(StatusCode, Json<CreateBookResponse>), ApiError> {
    let outcome = state.catalog.create_from_isbn(&request.isbn).await?;
    let created = outcome.created();
    let mut book = outcome.book().clone();
    let mut added_copy = false;

    // 重复 ISBN：只有明确确认后才增加一册，避免手机端误触。
    if !created && request.add_copy {
        book = state.catalog.add_copy(&book.id).await?;
        added_copy = true;
    }
    let response_book = BookRecordResponse::from(book);

    tracing::info!(
        isbn = %response_book.isbn13,
        created,
        added_copy,
        source = %response_book.source,
        actor = %auth.0.user.username,
        "扫码录入/增加馆藏"
    );

    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((
        status,
        Json(CreateBookResponse {
            created,
            added_copy,
            book: response_book,
        }),
    ))
}

async fn add_book_copy(
    State(state): State<Arc<ApiState>>,
    auth: CanAcquire,
    Path(id): Path<String>,
) -> Result<Json<BookRecordResponse>, ApiError> {
    let book = state.catalog.add_copy(&id).await?;
    tracing::info!(
        book_id = %id,
        isbn = %book.isbn13,
        actor = %auth.0.user.username,
        "增加一册馆藏"
    );
    Ok(Json(BookRecordResponse::from(book)))
}

async fn remove_book_copy(
    State(state): State<Arc<ApiState>>,
    auth: CanAcquire,
    Path(id): Path<String>,
) -> Result<Json<BookRecordResponse>, ApiError> {
    let book = state.catalog.remove_copy(&id).await?;
    tracing::info!(
        book_id = %id,
        isbn = %book.isbn13,
        actor = %auth.0.user.username,
        "减少一册馆藏"
    );
    Ok(Json(BookRecordResponse::from(book)))
}

async fn withdraw_book(
    State(state): State<Arc<ApiState>>,
    auth: CanAcquire,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.catalog.withdraw(&id).await?;
    tracing::info!(book_id = %id, actor = %auth.0.user.username, "下架书目");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(serde::Deserialize)]
struct ListBooksQuery {
    q: Option<String>,
    tag: Option<String>,
    limit: Option<u32>,
}

#[derive(Serialize)]
struct BookListResponse {
    items: Vec<BookWithLoanResponse>,
}

async fn list_books(
    State(state): State<Arc<ApiState>>,
    auth: CanQuery,
    Query(query): Query<ListBooksQuery>,
) -> Result<Json<BookListResponse>, ApiError> {
    let limit = query.limit.unwrap_or(20).clamp(1, 100);
    let keyword = query.q.unwrap_or_default();
    let tag = query.tag.unwrap_or_default();
    let books = state.catalog.search(&keyword, Some(&tag), limit).await?;
    let show_details = auth.0.user.can_view_loan_details();

    let mut loans_by_book: HashMap<String, Vec<loans::LoanResponse>> = HashMap::new();
    if show_details {
        for loan in state.loans.list_active().await.map_err(ApiError::from)? {
            loans_by_book
                .entry(loan.book_id.clone())
                .or_default()
                .push(loans::LoanResponse::from(loan));
        }
    }

    let mut reservations_by_book: HashMap<String, Vec<reservations::ReservationResponse>> =
        HashMap::new();
    if show_details {
        for reservation in state
            .reservations
            .list_active()
            .await
            .map_err(ApiError::from)?
        {
            reservations_by_book
                .entry(reservation.book_id.clone())
                .or_default()
                .push(reservations::ReservationResponse::from(reservation));
        }
    }

    let items = books
        .into_iter()
        .map(|book| {
            let available = book.is_available();
            let book_id = book.id.clone();
            BookWithLoanResponse {
                available,
                active_loans: loans_by_book.get(&book_id).cloned().unwrap_or_default(),
                active_reservations: reservations_by_book
                    .get(&book_id)
                    .cloned()
                    .unwrap_or_default(),
                book: BookRecordResponse::from(book),
            }
        })
        .collect();

    Ok(Json(BookListResponse { items }))
}

#[derive(serde::Deserialize)]
struct UpdateBookRequest {
    title: Option<String>,
    subtitle: Option<Option<String>>,
    authors: Option<Vec<String>>,
    publisher: Option<Option<String>>,
    published_year: Option<Option<i32>>,
    pages: Option<Option<i32>>,
    price: Option<Option<String>>,
    summary: Option<Option<String>>,
    tags: Option<Vec<String>>,
}

async fn update_book(
    State(state): State<Arc<ApiState>>,
    auth: CanEditBooks,
    Path(id): Path<String>,
    Json(request): Json<UpdateBookRequest>,
) -> Result<Json<BookRecordResponse>, ApiError> {
    let book = state
        .catalog
        .update_book(
            &id,
            BookUpdate {
                title: request.title,
                subtitle: request.subtitle,
                authors: request.authors,
                publisher: request.publisher,
                published_year: request.published_year,
                pages: request.pages,
                price: request.price,
                summary: request.summary,
                tags: request.tags,
            },
        )
        .await?;
    tracing::info!(book_id = %id, actor = %auth.0.user.username, "编辑书目信息");
    Ok(Json(BookRecordResponse::from(book)))
}

async fn list_tags(
    State(state): State<Arc<ApiState>>,
    _auth: CanQuery,
) -> Result<Json<TagListResponse>, ApiError> {
    let tags = state.catalog.list_tags().await?;
    Ok(Json(TagListResponse { items: tags }))
}

#[derive(Serialize)]
struct TagListResponse {
    items: Vec<String>,
}

async fn export_books(
    State(state): State<Arc<ApiState>>,
    auth: CanExport,
) -> Result<Response, ApiError> {
    let books = state.catalog.list_all().await?;
    let bytes = elib_app::books_to_xlsx(&books).map_err(|error| {
        tracing::error!(%error, "导出 Excel 失败");
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "EXPORT_FAILED",
            "导出失败",
            "生成 Excel 时出错，请查看服务端日志",
        )
    })?;
    tracing::info!(count = books.len(), actor = %auth.0.user.username, "导出馆藏书目 Excel");

    let mut response = Response::new(Body::from(bytes));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        ),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"elib-books.xlsx\""),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    Ok(response)
}

async fn get_book(
    State(state): State<Arc<ApiState>>,
    Path(isbn): Path<String>,
) -> Result<Json<BookResponse>, ApiError> {
    let outcome = state.metadata.lookup(&isbn).await?;
    tracing::info!(
        isbn = %outcome.book.isbn13,
        source = %outcome.book.source,
        cached = outcome.cached,
        stale = outcome.stale,
        "书目查询成功"
    );
    Ok(Json(outcome.into()))
}

async fn get_cover(
    State(state): State<Arc<ApiState>>,
    Path(isbn): Path<String>,
) -> Result<Response, ApiError> {
    let outcome = state.metadata.lookup(&isbn).await?;
    let cover = state
        .covers
        .fetch(&outcome.book)
        .await
        .map_err(|error| match error {
            CoverError::TooLarge => ApiError::new(
                StatusCode::BAD_GATEWAY,
                "COVER_TOO_LARGE",
                "封面过大",
                "该封面超过 3 MB，已跳过",
            ),
            other => {
                tracing::warn!(error = %other, "封面抓取失败");
                ApiError::new(
                    StatusCode::BAD_GATEWAY,
                    "COVER_UNAVAILABLE",
                    "封面不可用",
                    other.to_string(),
                )
            }
        })?
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::NOT_FOUND,
                "COVER_NOT_FOUND",
                "没有封面",
                "该书目没有可用的封面图片",
            )
        })?;

    let mut response = Response::new(Body::from(cover.bytes));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&cover.content_type)
            .unwrap_or(HeaderValue::from_static("image/jpeg")),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=86400"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    Ok(response)
}

async fn api_not_found() -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        "API_NOT_FOUND",
        "接口不存在",
        "请求的 API 路径不存在",
    )
}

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
            CatalogError::InvalidIsbn(domain_error) => Self::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "INVALID_ISBN",
                "ISBN 格式不正确",
                domain_error.to_string(),
            ),
            CatalogError::Metadata(service_error) => service_error.into(),
            CatalogError::Validation(message) => Self::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "INVALID_BOOK",
                "书目信息不合法",
                message,
            ),
            CatalogError::NotFound => Self::new(
                StatusCode::NOT_FOUND,
                "BOOK_NOT_FOUND",
                "书目不存在",
                "找不到该书目",
            ),
            CatalogError::InUse => Self::new(
                StatusCode::CONFLICT,
                "BOOK_IN_USE",
                "书目仍在使用",
                "该图书还有在借或保留，归还/释放后才能下架",
            ),
            CatalogError::LastCopy => Self::new(
                StatusCode::CONFLICT,
                "LAST_COPY",
                "至少保留一册馆藏",
                "不能把馆藏减到 0；如需移除全部馆藏，请使用“下架书目”",
            ),
            CatalogError::NoAvailableCopy => Self::new(
                StatusCode::CONFLICT,
                "NO_AVAILABLE_COPY",
                "没有可减少的馆藏",
                "借出或保留中的册数不能减少；请先归还/释放",
            ),
            CatalogError::Repository(RepositoryError::Conflict) => Self::new(
                StatusCode::CONFLICT,
                "BOOK_ALREADY_EXISTS",
                "书目已存在",
                "同一 ISBN 已经录入过，请勿重复提交",
            ),
            CatalogError::Repository(RepositoryError::NotFound) => Self::new(
                StatusCode::NOT_FOUND,
                "BOOK_NOT_FOUND",
                "书目不存在",
                "找不到该书目",
            ),
            CatalogError::Repository(other) => {
                tracing::error!(%other, "书目保存失败");
                Self::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "BOOK_SAVE_FAILED",
                    "书目保存失败",
                    "数据库写入失败，请查看服务端日志",
                )
            }
        }
    }
}

impl From<AuthError> for ApiError {
    fn from(error: AuthError) -> Self {
        match error {
            AuthError::InvalidCredentials => Self::new(
                StatusCode::UNAUTHORIZED,
                "AUTH_INVALID_CREDENTIALS",
                "用户名或密码错误",
                "请检查用户名和密码后重试",
            ),
            AuthError::TooManyAttempts => Self::new(
                StatusCode::TOO_MANY_REQUESTS,
                "AUTH_RATE_LIMITED",
                "登录过于频繁",
                "请等待 15 分钟后再试",
            ),
            AuthError::Unauthorized => Self::unauthorized("会话已过期，请重新登录"),
            AuthError::Forbidden => Self::new(
                StatusCode::FORBIDDEN,
                "AUTH_FORBIDDEN",
                "没有权限",
                "当前账号没有执行该操作的权限",
            ),
            AuthError::Validation(message) => Self::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "VALIDATION_ERROR",
                "参数不合法",
                message,
            ),
            AuthError::UsernameTaken => Self::new(
                StatusCode::CONFLICT,
                "USERNAME_TAKEN",
                "用户名已存在",
                "请更换一个用户名",
            ),
            AuthError::NotFound => Self::new(
                StatusCode::NOT_FOUND,
                "USER_NOT_FOUND",
                "用户不存在",
                "找不到该账号",
            ),
            AuthError::PasswordHash => Self::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "PASSWORD_HASH_ERROR",
                "密码处理失败",
                "请查看服务端日志",
            ),
            AuthError::Repository(message) => {
                tracing::error!(%message, "认证数据库错误");
                Self::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "AUTH_DATABASE_ERROR",
                    "认证服务异常",
                    "数据库操作失败，请查看服务端日志",
                )
            }
        }
    }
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
