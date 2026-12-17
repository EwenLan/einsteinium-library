use axum::extract::Request;
use axum::http::Method;

use super::config::FlowConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FlowClass {
    Health,
    Login,
    Read,
    Books,
    Search,
    Tags,
    Metrics,
    Users,
    LoanList,
    ReservationList,
    Command,
    Export,
    Metadata,
    Sse,
    Other,
}

impl FlowClass {
    pub(super) fn is_read(self) -> bool {
        matches!(
            self,
            Self::Read
                | Self::Books
                | Self::Search
                | Self::Tags
                | Self::Metrics
                | Self::Users
                | Self::LoanList
                | Self::ReservationList
        )
    }

    pub(super) fn requires_auth(self) -> bool {
        matches!(
            self,
            Self::Read
                | Self::Books
                | Self::Search
                | Self::Tags
                | Self::Metrics
                | Self::Users
                | Self::LoanList
                | Self::ReservationList
                | Self::Command
                | Self::Export
                | Self::Metadata
        )
    }

    pub(super) fn timeout_ms(self, config: &FlowConfig) -> u64 {
        match self {
            Self::Search => config.search_timeout_ms,
            Self::Command | Self::Export => config.write_timeout_ms,
            Self::Login => config.login_timeout_ms,
            Self::Metadata => config.metadata_timeout_ms,
            _ => config.read_timeout_ms,
        }
    }
}

pub(super) fn classify(request: &Request) -> FlowClass {
    let path = request.uri().path();
    let method = request.method();
    if path == "/api/v1/health" || path == "/api/v1/ready" {
        return FlowClass::Health;
    }
    if path == "/api/v1/auth/login" && *method == Method::POST {
        return FlowClass::Login;
    }
    if path.ends_with("/events") && path.starts_with("/api/v1/jobs/") {
        return FlowClass::Sse;
    }
    if path == "/api/v1/jobs/export" && *method == Method::POST {
        return FlowClass::Export;
    }
    if path == "/api/v1/books/export.xlsx" {
        return FlowClass::Export;
    }
    if path == "/api/v1/books/from-isbn" && *method == Method::POST {
        return FlowClass::Metadata;
    }
    if path.starts_with("/api/v1/metadata/") || path.starts_with("/api/v1/covers/") {
        return FlowClass::Metadata;
    }
    if *method != Method::GET && *method != Method::HEAD {
        if path.starts_with("/api/v1/") {
            return FlowClass::Command;
        }
        return FlowClass::Other;
    }
    match path {
        "/api/v1/books" => {
            if has_non_empty_query(request.uri().query(), "q") {
                FlowClass::Search
            } else {
                FlowClass::Books
            }
        }
        "/api/v1/tags" => FlowClass::Tags,
        "/api/v1/metrics" => FlowClass::Metrics,
        "/api/v1/users" => FlowClass::Users,
        "/api/v1/loans" => FlowClass::LoanList,
        "/api/v1/reservations" => FlowClass::ReservationList,
        _ if path.starts_with("/api/v1/") => FlowClass::Read,
        _ => FlowClass::Other,
    }
}

pub(super) fn has_non_empty_query(query: Option<&str>, key: &str) -> bool {
    query.unwrap_or_default().split('&').any(|pair| {
        pair.split_once('=')
            .is_some_and(|(name, value)| name == key && !value.is_empty())
    })
}
