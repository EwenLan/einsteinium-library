use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use elib_app::{NewAccount, UpdateAccount};
use elib_domain::{Role, User, UserStatus};
use serde::{Deserialize, Serialize};

use crate::auth::AdminUser;
use crate::{ApiError, ApiState};

#[derive(Debug, Serialize)]
pub struct UserResponse {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub user_code: Option<String>,
    pub tags: Vec<String>,
    pub status: String,
    pub created_at: String,
    pub last_login_at: Option<String>,
}

impl From<User> for UserResponse {
    fn from(user: User) -> Self {
        Self {
            id: user.id,
            username: user.username,
            display_name: user.display_name,
            user_code: user.user_code,
            tags: user
                .tags
                .iter()
                .map(|tag| tag.as_str().to_string())
                .collect(),
            status: user.status.as_str().to_string(),
            created_at: user.created_at,
            last_login_at: user.last_login_at,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct UserListResponse {
    pub items: Vec<UserResponse>,
}

pub async fn list_users(
    State(state): State<Arc<ApiState>>,
    AdminUser(admin): AdminUser,
) -> Result<Json<UserListResponse>, ApiError> {
    let users = state
        .auth
        .list_accounts(&admin.user)
        .await
        .map_err(ApiError::from)?;
    Ok(Json(UserListResponse {
        items: users.into_iter().map(UserResponse::from).collect(),
    }))
}

#[derive(Debug, Deserialize)]
pub struct CreateUserRequest {
    pub username: String,
    pub display_name: String,
    pub password: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub role: Option<String>,
}

pub async fn create_user(
    State(state): State<Arc<ApiState>>,
    AdminUser(admin): AdminUser,
    Json(request): Json<CreateUserRequest>,
) -> Result<(StatusCode, Json<UserResponse>), ApiError> {
    let raw_tags = if request.tags.is_empty() {
        request.role.into_iter().collect()
    } else {
        request.tags
    };
    let tags = parse_tags(raw_tags)?;

    let user = state
        .auth
        .create_account(
            &admin.user,
            NewAccount {
                username: request.username,
                display_name: request.display_name,
                password: request.password,
                tags,
            },
        )
        .await
        .map_err(ApiError::from)?;

    Ok((StatusCode::CREATED, Json(UserResponse::from(user))))
}

#[derive(Debug, Deserialize)]
pub struct UpdateUserRequest {
    pub display_name: Option<String>,
    pub status: Option<String>,
    pub password: Option<String>,
    pub tags: Option<Vec<String>>,
}

pub async fn update_user(
    State(state): State<Arc<ApiState>>,
    AdminUser(admin): AdminUser,
    Path(id): Path<String>,
    Json(request): Json<UpdateUserRequest>,
) -> Result<Json<UserResponse>, ApiError> {
    let status = match request.status.as_deref() {
        Some(value) => Some(value.parse::<UserStatus>().map_err(|_| {
            ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "INVALID_STATUS",
                "状态不合法",
                "status 只能是 active 或 disabled",
            )
        })?),
        None => None,
    };

    let tags = request.tags.map(parse_tags).transpose()?;

    let user = state
        .auth
        .update_account(
            &admin.user,
            &id,
            UpdateAccount {
                display_name: request.display_name,
                status,
                password: request.password,
                tags,
            },
        )
        .await
        .map_err(ApiError::from)?;

    Ok(Json(UserResponse::from(user)))
}

fn parse_tags(raw: Vec<String>) -> Result<Vec<Role>, ApiError> {
    if raw.is_empty() {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "INVALID_TAGS",
            "请至少选择一个权限标签",
            "tags 不能为空",
        ));
    }
    let mut tags = Vec::new();
    for value in raw {
        let tag = value.parse::<Role>().map_err(|_| {
            ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "INVALID_TAG",
                "权限标签不合法",
                format!("未知标签: {value}"),
            )
        })?;
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    Ok(tags)
}

pub async fn delete_user(
    State(state): State<Arc<ApiState>>,
    AdminUser(admin): AdminUser,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state
        .auth
        .delete_account(&admin.user, &id)
        .await
        .map_err(ApiError::from)?;
    Ok(StatusCode::NO_CONTENT)
}
