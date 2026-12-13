-- 命令级幂等：同一 actor + key 只执行一次短事务。
-- 当前版本只保存成功响应；失败事务整体回滚，不写记录。
CREATE TABLE IF NOT EXISTS command_idempotency (
    actor_id        TEXT NOT NULL,
    idempotency_key TEXT NOT NULL,
    endpoint        TEXT NOT NULL,
    request_hash    TEXT NOT NULL,
    response_status INTEGER NOT NULL,
    response_json   TEXT NOT NULL,
    created_at      TEXT NOT NULL,
    expires_at      TEXT NOT NULL,
    PRIMARY KEY (actor_id, idempotency_key)
);

CREATE INDEX IF NOT EXISTS idx_command_idempotency_expires
    ON command_idempotency (expires_at);
