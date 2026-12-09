use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DomainError {
    #[error("ISBN 不能为空")]
    EmptyIsbn,
    #[error("ISBN 长度必须为 10 或 13 位数字")]
    InvalidLength,
    #[error("ISBN-10 校验位不正确")]
    InvalidIsbn10,
    #[error("ISBN-13 校验位不正确")]
    InvalidIsbn13,
    #[error("仅支持 978/979 开头的图书 ISBN")]
    NotBookIsbn,
}
