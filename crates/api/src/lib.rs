//! HTTP 接口层：只做协议映射，不写业务规则。

use std::sync::Arc;

use axum::{
    Router, middleware,
    routing::{get, patch, post},
};
use elib_app::{
    AuthService, CatalogService, CoverFetcher, LoanService, MetadataService, ReservationService,
};
use elib_jobs::{ImmediateGate, JobService, Readiness};

mod auth;
mod books;
mod commands;
mod errors;
mod flow;
mod health;
mod jobs;
mod loans;
mod reservations;
mod sse;
mod users;

pub use errors::ApiError;
pub use flow::{FlowConfig, FlowControl, FlowStats};
pub use sse::SseLimiter;

#[derive(Clone)]
pub struct ApiState {
    pub metadata: Arc<MetadataService>,
    pub catalog: Arc<CatalogService>,
    pub auth: Arc<AuthService>,
    pub loans: Arc<LoanService>,
    pub reservations: Arc<ReservationService>,
    pub covers: Arc<dyn CoverFetcher>,
    pub jobs: Arc<dyn JobService>,
    pub immediate_gate: Arc<ImmediateGate>,
    pub mcp_token: Option<String>,
    pub sse_limiter: SseLimiter,
    pub readiness: Arc<dyn Readiness>,
    pub flow: Arc<FlowControl>,
    pub version: &'static str,
    pub lan_url: String,
    pub https_enabled: bool,
    pub proxy_configured: bool,
    pub cookie_secure: bool,
}

pub fn router(state: Arc<ApiState>) -> Router {
    Router::new()
        .route("/api/v1/health", get(health::health))
        .route("/api/v1/ready", get(health::ready))
        .route("/api/v1/metrics", get(health::metrics))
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
        .route("/api/v1/metadata/isbn/{isbn}", get(books::get_book))
        .route("/api/v1/books", get(books::list_books))
        .route("/api/v1/books/export.xlsx", get(books::export_books))
        .route("/api/v1/jobs/export", post(jobs::submit_export))
        .route("/api/v1/jobs/{id}", get(jobs::get_job))
        .route("/api/v1/jobs/{id}/events", get(jobs::events))
        .route("/api/v1/jobs/{id}/download", get(jobs::download))
        .route(
            "/api/v1/books/from-isbn",
            post(books::create_book_from_isbn),
        )
        .route(
            "/api/v1/books/{id}/copies",
            post(books::add_book_copy).delete(books::remove_book_copy),
        )
        .route(
            "/api/v1/books/{id}",
            get(books::get_book_record)
                .patch(books::update_book)
                .delete(books::withdraw_book),
        )
        .route("/api/v1/tags", get(books::list_tags))
        .route("/api/v1/loans", get(loans::list_loans).post(loans::borrow))
        .route("/api/v1/loans/uncoded", post(loans::borrow_uncoded))
        .route("/api/v1/loans/uncoded/return", post(loans::return_uncoded))
        .route("/api/v1/loans/{id}/return", post(loans::return_loan))
        .route(
            "/api/v1/reservations",
            get(reservations::list_reservations).post(reservations::reserve),
        )
        .route(
            "/api/v1/reservations/{id}/release",
            post(reservations::release),
        )
        .route("/api/v1/covers/{isbn}", get(books::get_cover))
        .route("/api/{*rest}", axum::routing::any(errors::api_not_found))
        .with_state(state.clone())
        .layer(middleware::from_fn_with_state(state, flow::flow_middleware))
}
