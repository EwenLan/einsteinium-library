use std::collections::HashMap;
use std::sync::Arc;

use axum::{
    Json,
    body::Body,
    extract::{Path, Query, State},
    http::{HeaderValue, StatusCode, header},
    response::Response,
};
use elib_app::{BookUpdate, CoverError, LookupOutcome};
use elib_domain::Book;
use serde::Serialize;

use crate::auth::{CanAcquire, CanEditBooks, CanExport, CanQuery};
use crate::{ApiError, ApiState, loans, reservations};

const DEFAULT_BOOK_LIMIT: u32 = 20;
const MAX_BOOK_LIMIT: u32 = 100;
const MAX_COVER_BYTES: usize = 3 * 1024 * 1024;
const COVER_CACHE_CONTROL: &str = "public, max-age=86400";

#[derive(Serialize)]
pub(crate) struct BookResponse {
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
pub(crate) struct BookRecordResponse {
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
pub(crate) struct BookWithLoanResponse {
    #[serde(flatten)]
    book: BookRecordResponse,
    available: bool,
    active_loans: Vec<loans::LoanResponse>,
    active_reservations: Vec<reservations::ReservationResponse>,
}

#[derive(serde::Deserialize)]
pub(crate) struct CreateBookRequest {
    isbn: String,
    #[serde(default)]
    add_copy: bool,
}

#[derive(Serialize)]
pub(crate) struct CreateBookResponse {
    created: bool,
    added_copy: bool,
    book: BookRecordResponse,
}

pub(crate) async fn create_book_from_isbn(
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

pub(crate) async fn add_book_copy(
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

pub(crate) async fn remove_book_copy(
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

pub(crate) async fn withdraw_book(
    State(state): State<Arc<ApiState>>,
    auth: CanAcquire,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.catalog.withdraw(&id).await?;
    tracing::info!(book_id = %id, actor = %auth.0.user.username, "下架书目");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(serde::Deserialize)]
pub(crate) struct ListBooksQuery {
    q: Option<String>,
    tag: Option<String>,
    limit: Option<u32>,
}

#[derive(Serialize)]
pub(crate) struct BookListResponse {
    items: Vec<BookWithLoanResponse>,
}

pub(crate) async fn list_books(
    State(state): State<Arc<ApiState>>,
    auth: CanQuery,
    Query(query): Query<ListBooksQuery>,
) -> Result<Json<BookListResponse>, ApiError> {
    let limit = query
        .limit
        .unwrap_or(DEFAULT_BOOK_LIMIT)
        .clamp(1, MAX_BOOK_LIMIT);
    let keyword = query.q.unwrap_or_default();
    let tag = query.tag.unwrap_or_default();
    let books = state.catalog.search(&keyword, Some(&tag), limit).await?;
    let show_details = auth.0.user.can_view_loan_details();
    let loans_by_book = if show_details {
        load_loan_details(state.as_ref()).await?
    } else {
        HashMap::new()
    };
    let reservations_by_book = if show_details {
        load_reservation_details(state.as_ref()).await?
    } else {
        HashMap::new()
    };
    let items = books
        .into_iter()
        .map(|book| book_with_details(book, &loans_by_book, &reservations_by_book))
        .collect();
    Ok(Json(BookListResponse { items }))
}

async fn load_loan_details(
    state: &ApiState,
) -> Result<HashMap<String, Vec<loans::LoanResponse>>, ApiError> {
    let mut by_book: HashMap<String, Vec<loans::LoanResponse>> = HashMap::new();
    for loan in state.loans.list_active().await.map_err(ApiError::from)? {
        by_book
            .entry(loan.book_id.clone())
            .or_default()
            .push(loans::LoanResponse::from(loan));
    }
    Ok(by_book)
}

async fn load_reservation_details(
    state: &ApiState,
) -> Result<HashMap<String, Vec<reservations::ReservationResponse>>, ApiError> {
    let mut by_book: HashMap<String, Vec<reservations::ReservationResponse>> = HashMap::new();
    for reservation in state
        .reservations
        .list_active()
        .await
        .map_err(ApiError::from)?
    {
        by_book
            .entry(reservation.book_id.clone())
            .or_default()
            .push(reservations::ReservationResponse::from(reservation));
    }
    Ok(by_book)
}

fn book_with_details(
    book: Book,
    loans_by_book: &HashMap<String, Vec<loans::LoanResponse>>,
    reservations_by_book: &HashMap<String, Vec<reservations::ReservationResponse>>,
) -> BookWithLoanResponse {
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
}

#[derive(serde::Deserialize)]
pub(crate) struct UpdateBookRequest {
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

pub(crate) async fn get_book_record(
    State(state): State<Arc<ApiState>>,
    _auth: CanQuery,
    Path(id): Path<String>,
) -> Result<Json<BookRecordResponse>, ApiError> {
    let book = state.catalog.find_by_id(&id).await?.ok_or_else(|| {
        ApiError::new(
            StatusCode::NOT_FOUND,
            "BOOK_NOT_FOUND",
            "书目不存在",
            "找不到对应书目",
        )
    })?;
    Ok(Json(BookRecordResponse::from(book)))
}

pub(crate) async fn update_book(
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

pub(crate) async fn list_tags(
    State(state): State<Arc<ApiState>>,
    _auth: CanQuery,
) -> Result<Json<TagListResponse>, ApiError> {
    let tags = state.catalog.list_tags().await?;
    Ok(Json(TagListResponse { items: tags }))
}

#[derive(Serialize)]
pub(crate) struct TagListResponse {
    items: Vec<String>,
}

pub(crate) async fn export_books(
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

pub(crate) async fn get_book(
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

pub(crate) async fn get_cover(
    State(state): State<Arc<ApiState>>,
    Path(isbn): Path<String>,
) -> Result<Response, ApiError> {
    let outcome = state.metadata.lookup(&isbn).await?;
    let cover = state
        .covers
        .fetch(&outcome.book)
        .await
        .map_err(cover_error)?
        .ok_or_else(cover_not_found)?;
    Ok(cover_response(cover))
}

fn cover_error(error: CoverError) -> ApiError {
    match error {
        CoverError::TooLarge => ApiError::new(
            StatusCode::BAD_GATEWAY,
            "COVER_TOO_LARGE",
            "封面过大",
            format!("该封面超过 {} MB，已跳过", MAX_COVER_BYTES / (1024 * 1024)),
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
    }
}

fn cover_not_found() -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        "COVER_NOT_FOUND",
        "没有封面",
        "该书目没有可用的封面图片",
    )
}

fn cover_response(cover: elib_app::CoverImage) -> Response {
    let mut response = Response::new(Body::from(cover.bytes));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&cover.content_type)
            .unwrap_or(HeaderValue::from_static("image/jpeg")),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(COVER_CACHE_CONTROL),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}
