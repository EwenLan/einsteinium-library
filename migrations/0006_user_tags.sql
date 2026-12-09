-- 一个账号可拥有多个权限标签；users.role 保留为“主标签/兼容列”。
CREATE TABLE IF NOT EXISTS user_tags (
    user_id TEXT NOT NULL REFERENCES users(id),
    tag     TEXT NOT NULL CHECK (tag IN ('admin', 'librarian', 'book_manager', 'reader')),
    PRIMARY KEY (user_id, tag)
);

CREATE INDEX IF NOT EXISTS idx_user_tags_tag ON user_tags (tag);

-- 迁移已有单角色账号。
INSERT OR IGNORE INTO user_tags (user_id, tag)
SELECT id, role FROM users;
