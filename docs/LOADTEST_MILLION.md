# 百万册递增并发压测报告（2026-12-18）

## 1. 结论

已把测试库从 6 本书扩充到 **1,000,000 本**（数据库 473 MB），然后以 `read` 场景从 16 并发逐级提升：

- **16～4096 并发：0 错误**，但吞吐 16～32 并发后稳定在约 **4,500 RPS**，继续加并发只增加延迟。
- **8192 并发：出现错误**。8 秒测量窗口内 `/api/v1/books?limit=20` 发起 16,384 次，只有 380 次成功，**16,004 次客户端 5 秒超时**；同一窗口 health/ready/metrics/tags 仍为 0 错误。
- 服务端没有返回 HTTP 5xx：系统通过排队/背压吸收请求，客户端在 `-timeout 5s` 后报 `context deadline exceeded (Client.Timeout exceeded while awaiting headers)`。服务日志在 4096/8192 阶段出现大量 `sqlx::pool::acquire` 慢获取警告（8192 阶段 16,252 条，最长等待约 3.59s）。
- 因此本次压测找到的容量边界是：**长时读吞吐约 4.5k RPS；在 5 秒客户端超时口径下，8192 并发开始实际失败**。

## 2. 数据准备

- 原库：6 本书、39 MB、17,964 条历史借阅（当前 active loan 为 0）。
- 使用 Go 工具 `tools/loadtest/seedcsv` 生成 999,994 行合法 ISBN-13/测试书目，CSV 200 MB。
- 停服 → 在线一致性备份 → `sqlite3 .import` → 生成 999,994 条 `book_tags` → `ANALYZE` → 重启。
- 结果：

```text
books:      1,000,000
book_tags:  999,994
isbn unique: 1,000,000
DB size:    473 MB
PRAGMA integrity_check: ok
```

备份：`/tmp/elib-before-million-clean.db`（39 MB，扩充前）；临时 CSV 已删除。

## 3. 测试方法

```bash
# 递增并发：每级 1s warmup + 8s 测量；客户端 5s 超时；出现错误即停止
/tmp/elib-loadtest -ramp \
  -base https://127.0.0.1:8443 \
  -user linlib -password 'Changeme_123' \
  -mode read \
  -concurrency-list 2048,4096,8192 \
  -stage-duration 8s -warmup 1s -timeout 5s \
  -out /tmp/elib-ramp-million-high -journal-unit elib.service
```

`read` 每轮请求：`/health`、`/ready`、`/books?limit=20`、`/tags`、`/metrics`。测试机与服务器同机，排除网络抖动。

## 4. 递增结果

| 并发 | 总请求 | 错误 | RPS | p95 | `/books` p95 |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 16 | 34,445 | 0 | 4,279 | 12.9ms | 16.1ms |
| 32 | 38,160 | 0 | 4,712 | 21.2ms | 25.9ms |
| 64 | 38,025 | 0 | 4,684 | 40.3ms | 50.6ms |
| 128 | 36,970 | 0 | 4,538 | 89.7ms | 103.1ms |
| 256 | 37,115 | 0 | 4,552 | 188.3ms | 217.5ms |
| 512 | 38,395 | 0 | 4,533 | 420.0ms | 499.9ms |
| 1024 | 40,960 | 0 | 4,540 | 914.3ms | 974.7ms |
| 2048 | 40,960 | 0 | 4,534 | 1,919.6ms | 1,950.0ms |
| 4096 | 40,960 | 0 | 4,271 | 4,112.9ms | 4,184.4ms |
| **8192** | 81,920 | **16,004** | 6,647（含失败请求） | **5,004ms** | **5,031ms** |

原始数据：

- 16～1024：`docs/loadtest/ramp-million-low/`
- 2048～8192：`docs/loadtest/ramp-million-high/`
- 8192 服务日志：`docs/loadtest/ramp-million-high/stage-8192/server.log.gz`
- 4096 服务日志：`docs/loadtest/ramp-million-high/stage-4096/server.log.gz`

### 8192 并发的错误分布

| endpoint | 次数 | 成功 | 错误 |
| --- | ---: | ---: | ---: |
| `/api/v1/books?limit=20` | 16,384 | 380 | **16,004**（5s client timeout） |
| `/api/v1/health` | 16,384 | 16,384 | 0 |
| `/api/v1/ready` | 16,384 | 16,384 | 0 |
| `/api/v1/tags` | 16,384 | 16,384 | 0 |
| `/api/v1/metrics` | 16,384 | 16,384 | 0 |

## 5. 分析

1. **饱和点约在 16～32 并发**：吞吐稳定在 4.3k～4.7k RPS，增加并发只线性推高 p95，说明 6 vCPU 上的 Rust/axum + SQLite 读路径已跑满。
2. **`/books` 是尾部瓶颈**：16 并发 p95 16ms，1024 并发 p95 975ms，8192 并发 5s 超时；其他无鉴权或轻量端点仍可返回。
3. **SQLite 连接池排队**：服务端日志证明瓶颈不是 HTTP 框架崩溃，而是 `sqlx` 连接池获取超时；8192 阶段 16,252 条 `slow threshold` 警告，最长 acquire 约 3.59s。
4. **没有主动限流/请求超时**：服务端没有返回 503/429，只无限排队；错误来自客户端 5s timeout。这是过载时“看起来卡死”的原因。
5. **`/books` 每个请求都执行鉴权三次读 + 20 行书目 + 标签子查询 + active loans/reservations 加载**；当前 active loan 为 0，但写进代码的 `load_loan_details`/`load_reservation_details` 会加载全量 active 记录，未来有活跃借阅时会进一步放大。
6. **数据量已达 100 万**，DB 473MB；`/books?limit=20` 依赖 `idx_books_created_at` 提前满足 LIMIT，但 `LIKE '%%'` 与多个子查询仍消耗 CPU；50 万以上实际生产建议避免空关键词全表搜索。

## 6. 优化建议

### P0 — 过载保护

- 给 HTTP 读接口加**请求超时/并发闸门**（如 `/books` 最多 N 个 in-flight，超出返回 `503` 或 `429` + `Retry-After`），避免无限排队；
- 给 `sqlx` 池设置合理的 `acquire_timeout`，超时返回明确的 `503`，不要等到客户端 5s 断连；
- 增加 `/books` 的按需加载开关：列表页不要每次加载全量 active loans/reservations。

### P1 — 降低单请求成本

- `list_books` 只查询当前页 20 本书的 loans/reservations（`WHERE book_id IN (...)`），禁止全量 `list_active()`；
- 空关键词走专用 `list_recent`，不要走带 5 个 `LIKE '%%'` + 多个 EXISTS 子查询的搜索 SQL；
- 鉴权 session/user/tags 短 TTL 缓存，减少每请求 3 次 SQLite 读；
- 评估读连接池 16→32/64 的收益；当前 8192 并发已到池等待，但先做请求级限流以免把 DB 压死。

### P2 — 可观测性

- 当前没有请求级访问日志；本次只能靠 `sqlx` 慢获取警告定位。增加 request_id、路由、status、latency、pool wait、in-flight 指标；
- 对 `/books` 在 100 万册下做 pprof/查询计划回归；
- 在发布前增加短时 ramp smoke test（如 16/64/256 并发，p95 超阈值即失败）。

## 6.5 流控实施后的验证

Phase 1 流控上线后，100 万册 read ramp 结果：

- 64 并发：28,445 请求，0 错误，p95 40.98ms；
- 128 并发：94,295 请求，51,824 成功，42,471 个 `429`，health/ready 0 错误；
- `/metrics` 的 `flow.rejected` 显示拒绝来自 per-IP/read 预算；
- 之前的 8192 并发不再直接进入 SQLx 池等待；超出 64 许可的读请求快速拒绝。

原始结果：`docs/loadtest/flow-ramp/`。设计/实施细节见 `docs/FLOW_CONTROL_DESIGN.md`。

## 6.6 Phase 2 流控验证

QPS/登录/MCP/SSE/导出挂起和 Provider 熔断上线后再次 ramp（64/128 并发）：

- 64 并发：18,560 请求，0 错误，p95 41.64ms；
- 128 并发：27,121 个 `429`，health/ready 0 错误；拒绝来自 per-IP/read 预算；
- 原始结果：`docs/loadtest/flow-phase2/`；
- 自适应限流已实现但默认关闭，Provider 熔断已启用。

## 7. 当前边界

- 本次仅做 `read` ramp；没有在百万册数据上做写入/导出 ramp（1M 导出会生成巨量 XLSX，应单独安排）。
- 测试使用 6 个历史测试书目的库加 999,994 个 seed 书目；seed 的 `source='seed'`，便于后续清理。
- 服务仍为 READY；8192 并发超时后健康检查正常，无崩溃。
- 5 万/百万册的写入、导入、导出容量仍需单独验收；M10-01 保持 DOING。
