use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Admin,
    Librarian,
    BookManager,
    Reader,
}

impl Role {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::Librarian => "librarian",
            Self::BookManager => "book_manager",
            Self::Reader => "reader",
        }
    }

    /// 系统管理员标签：只负责账号管理，不再默认拥有采编/流通权限。
    pub const fn can_manage_users(self) -> bool {
        matches!(self, Self::Admin)
    }

    /// 图书馆员：采编、编辑书目、导出、查询。
    pub const fn can_acquire(self) -> bool {
        matches!(self, Self::Librarian)
    }

    pub const fn can_edit_books(self) -> bool {
        matches!(self, Self::Librarian)
    }

    pub const fn can_export(self) -> bool {
        matches!(self, Self::Librarian | Self::BookManager)
    }

    /// 图书管理员：借出、归还、保留、导出、查询。
    pub const fn can_manage_loans(self) -> bool {
        matches!(self, Self::BookManager)
    }

    /// 有查询标签才能访问书目；纯 admin 账号只能管理账号。
    pub const fn can_query(self) -> bool {
        matches!(self, Self::Librarian | Self::BookManager | Self::Reader)
    }

    /// 是否可以看到借阅人/保留人姓名（读者只看数量）。
    pub const fn can_view_loan_details(self) -> bool {
        matches!(self, Self::Librarian | Self::BookManager)
    }
}

impl FromStr for Role {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "admin" => Ok(Self::Admin),
            "librarian" => Ok(Self::Librarian),
            "book_manager" | "book-manager" | "manager" => Ok(Self::BookManager),
            "reader" => Ok(Self::Reader),
            _ => Err(()),
        }
    }
}

impl fmt::Display for Role {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UserStatus {
    Active,
    Disabled,
}

impl UserStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Disabled => "disabled",
        }
    }

    pub const fn is_active(self) -> bool {
        matches!(self, Self::Active)
    }
}

impl FromStr for UserStatus {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "active" => Ok(Self::Active),
            "disabled" => Ok(Self::Disabled),
            _ => Err(()),
        }
    }
}

/// 对 API 暴露的用户信息，不包含密码哈希。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub id: String,
    pub username: String,
    pub display_name: String,
    /// PT-XXXXXXXX-CC；系统服务身份可为空。
    pub user_code: Option<String>,
    /// 权限标签并集；一个账号可有多个。
    pub tags: Vec<Role>,
    pub status: UserStatus,
    pub created_at: String,
    pub last_login_at: Option<String>,
}

impl User {
    pub fn has_tag(&self, tag: Role) -> bool {
        self.tags.contains(&tag)
    }

    pub fn has_any_tag(&self, tags: &[Role]) -> bool {
        tags.iter().any(|tag| self.has_tag(*tag))
    }

    pub fn can_manage_users(&self) -> bool {
        self.tags.iter().any(|tag| tag.can_manage_users())
    }

    pub fn can_acquire(&self) -> bool {
        self.tags.iter().any(|tag| tag.can_acquire())
    }

    pub fn can_edit_books(&self) -> bool {
        self.tags.iter().any(|tag| tag.can_edit_books())
    }

    pub fn can_export(&self) -> bool {
        self.tags.iter().any(|tag| tag.can_export())
    }

    pub fn can_manage_loans(&self) -> bool {
        self.tags.iter().any(|tag| tag.can_manage_loans())
    }

    pub fn can_query(&self) -> bool {
        self.tags.iter().any(|tag| tag.can_query())
    }

    pub fn can_view_loan_details(&self) -> bool {
        self.tags.iter().any(|tag| tag.can_view_loan_details())
    }

    /// 展示用主标签：admin 优先，其次 librarian/book_manager/reader。
    pub fn primary_tag(&self) -> Role {
        for tag in [
            Role::Admin,
            Role::Librarian,
            Role::BookManager,
            Role::Reader,
        ] {
            if self.has_tag(tag) {
                return tag;
            }
        }
        Role::Reader
    }

    pub fn primary_role_str(&self) -> &'static str {
        self.primary_tag().as_str()
    }
}

#[cfg(test)]
mod tests {
    use super::Role;

    #[test]
    fn role_permissions_match_workflow() {
        assert!(Role::Admin.can_manage_users());
        assert!(!Role::Librarian.can_manage_users());
        assert!(Role::Librarian.can_acquire());
        assert!(!Role::Librarian.can_manage_loans());
        assert!(Role::BookManager.can_manage_loans());
        assert!(!Role::BookManager.can_acquire());
        assert!(Role::Reader.can_query());
        assert!(!Role::Reader.can_acquire());
        assert!(!Role::Reader.can_manage_loans());
    }
}
