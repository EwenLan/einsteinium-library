# 流控方案设计

> 状态：**Phase 1/2/3 已实施（2026-12-18）**；自适应限流已实现但默认关闭，DB acquire timeout 仍待补。前文第 1～12 节保留完整目标设计，实际落地字段和差异见第 15 节。基于 2026-12-18 的 100 万册 read ramp 结果：16～4096 并发无错误，吞吐约 4.5k RPS；8192 并发时 `/api/v1/books` 出现 16,004 次 5 秒客户端超时，服务端无 HTTP 5xx，但 SQLx 连接池出现 16,252 条 slow acquire 警告（最长约 3.59s）。

## 1. 目标与非目标

### 目标

1. 在系统接近容量时**快速拒绝**，而不是让请求在 SQLite 连接池里排队数秒；
2. 保护 SQLite 单写者、读连接池、HTTP 工作线程和内存，避免级联退化；
3. 优先保证 `/health`、`/ready` 和交互式借还，限制批量导出和搜索；
4. 给客户端稳定、可识别的错误语义：`429` / `503` + `Retry-After`；
5. 让每一次拒绝都有指标和日志，能够回答“为什么被拒绝”；
6. 保持现有语义：Job 内存模式、SSE 连接上限、Immediate 命令幂等不变。

### 非目标

- 不做跨进程/多实例的分布式限流（当前单实例 + SQLite + 单实例锁）；
- 不引入 Redis/外部限流服务；
- 不在本方案中解决索引、查询重写等 SQL 性能问题（见前置优化）；
- 不承诺绝对公平；先保证“可预测、可观测、可回退”。

## 2. 现状与容量基线

| 已有机制 | 当前值/行为 |
| --- | --- |
| HTTP worker threads | 4 |
| SQLite 写 | DbActor 单写；Immediate 优先；写队列容量 256 |
| SQLite 读 | `[data].max_connections = 16`；默认 acquire timeout 很长 |
| Immediate 命令闸门 | `immediate_max_inflight = 4`；等待 250ms 后返回 `503 COMMAND_BUSY` |
| Job 队列 | `job_queue_capacity = 512`；满时 `503 JOB_QUEUE_FULL` |
| 完成 Job/产物 | 内存 LRU 128；重启丢失 |
| SSE | `sse_max_connections = 64`；内存事件重放 256 条/Job |
| 登录限流 | 用户名连续失败 5 次锁定 15 分钟 |

100 万册实测：

| 并发 | 吞吐 | p95 | 结论 |
| ---: | ---: | ---: | --- |
| 16 | 4,279 RPS | 12.9ms | 健康区间 |
| 32 | 4,712 RPS | 21.2ms | 接近饱和 |
| 64 | 4,684 RPS | 40.3ms | 可用，建议上限 |
| 128 | 4,538 RPS | 89.7ms | 尾部偏大 |
| 4096 | 4,271 RPS | 4.11s | 已严重排队 |
| 8192 | 含超时 | 5.0s | `/books` 大面积客户端超时 |

**结论：读路径的默认并发上限应低于 128；建议总读在途 64，按路由再分预算。**

## 3. 分层模型

从外到内四层，任一层拒绝后不再进入下一层：

```text
[1] 接入层（无 DB）
    ├─ 请求分类 / 请求 ID
    ├─ IP 令牌桶（登录/高频接口）
    ├─ 全局在途信号量
    └─ 路由级在途信号量
          ↓
[2] 认证与授权（需要 DB）
    └─ session/user/tags 查询；登录接口单独限流
          ↓
[3] 业务执行
    ├─ Immediate 命令：ImmediateGate → DbActor Immediate lane
    ├─ 搜索/列表：读连接池；读超时
    ├─ 导出：Job 队列 + 每用户/全局挂起上限
    └─ 外部 Provider：独立并发/超时/熔断
          ↓
[4] 存储与事件
    ├─ SQLite 读连接池（acquire timeout）
    ├─ DbActor 有界队列（不无限堆积）
    └─ SSE 连接表 / Job 内存产物
```

**关键原则：HTTP 层不排队。** 读请求拿不到许可立即拒绝；命令只允许很短的等待（现有 250ms）；真正需要排队的只有 DbActor 写队列和导出 Job 队列，且二者必须有界并返回明确错误。

## 4. 路由分类与默认预算

预算按“在途请求数”而不是 QPS 优先；QPS 令牌桶用于抗突发。

| 类别 | 路由 | 在途上限 | 单请求超时 | 行为 |
| --- | --- | ---: | ---: | --- |
| Health | `/health`、`/ready` | 独立 8（ready 4） | 500ms | 不受全局读预算影响；ready 查 DB 超时返回 503 |
| Login | `POST /auth/login` | 4 | 3s | 独立 IP/用户名令牌桶；Argon2 不能占满 blocking pool |
| Read | `/books`、`/tags`、`/metrics`、列表类 GET | **总 64** | 1s | 超时/许可不足返回 503，不排队 |
| Search | `/books?q=...`（非空 q） | 8 | 1.5s | 100 万册下 LIKE 全表扫描代价高；独立更小预算 |
| Write | `/loans`、`/loans/{id}/return`、`/reservations` | **4**（复用 ImmediateGate） | 1s | 保留现有 `COMMAND_BUSY`；DbActor Immediate 优先 |
| Export | `POST /jobs/export` | 队列 512 硬上限 + **挂起 32** | 提交 1s | 每用户最多 2 个挂起；队列满返回 503 |
| SSE | `/jobs/{id}/events` | **64**（现有） | 长连接 | 每用户 8、每 IP 16；断开立即释放 |
| MCP | `Authorization: Bearer` 调用 | 每 token **8** | 5s | 与浏览器请求共享 HTTP 预算，但单独计费 |
| Provider | ISBN/封面外部查找 | 4 | 5s | 失败熔断；MCP/采编不能被慢 Provider 拖死 |

路由级预算建议：

```text
GET /api/v1/books       64
GET /api/v1/books?q=     8   （覆盖上面的总预算，按更严格者执行）
GET /api/v1/tags        64
GET /api/v1/metrics      64
GET /api/v1/users        32
GET /api/v1/loans        32
GET /api/v1/reservations 32
总 Read                 64
```

> 健康/就绪必须绕过认证和读预算，否则过载时无法探测服务。登录接口不进入读预算，但要有独立 IP 令牌桶和并发上限。

## 5. 准入算法

### 5.1 在途信号量

每类持有一个 `Arc<Semaphore>`，使用 `try_acquire_owned()`：

- 读：无等待，失败立即 `429 FLOW_CONCURRENCY_LIMITED`；
- 登录：无等待或最多 50ms，失败 `429`；
- 命令：沿用 250ms 有界等待，失败 `503 COMMAND_BUSY`；
- 导出：只检查队列容量/挂起数，不占读许可；
- SSE：由流生命周期持有许可，不能用普通 middleware 在响应头返回后释放。

**父级/子级预算**：先尝试全局 `max_inflight`（建议 128，不含 health/ready），再尝试路由 semaphore；任一失败立即释放已获取的许可。这样即使路由预算之和大于全局，总并发仍可控。

### 5.2 速率限制

使用每 IP / 每用户的令牌桶，作为在途限制的补充：

```text
per_ip_qps:         200/s（burst 400）
per_user_qps:       100/s（burst 200）
login_per_ip:       10 次/分钟
login_per_username: 保留 5 次失败锁 15 分钟
mcp_per_token:      60 次/分钟（burst 20），并发 8
```

- 浏览器用户按 session 关联用户 ID；
- MCP 按 service token 的 synthetic principal 计数；
- 反向代理/局域网场景下要配置可信代理，避免全部用户落在同一 IP；本机/局域网部署默认取连接源 IP；
- 429 响应带 `Retry-After: 1`，错误体使用现有 problem+json。

### 5.3 为什么不在 HTTP 层排队

8192 并发的根因不是“请求数太多”，而是请求在 SQLx 池里等连接。给 HTTP 加一个无界等待队列会把问题从客户端转移到服务端内存。读请求应尽量快速拒绝；只有写命令保留很短的 250ms 等待，以便吸收瞬时争用。

## 6. 数据库与外部依赖流控

### 6.1 读连接池

- 设置 `acquire_timeout` 为 500～750ms；超过后返回 `503 DB_POOL_BUSY`；
- 统计池 acquire 等待直方图；若 slow acquire 持续出现，说明路由预算仍大于 DB 承受能力；
- 保持 `max_connections=16` 作为起点；是否提高到 32/64 必须基于路由限流后的复测，而不是在 8192 并发下盲目增加连接。

### 6.2 DbActor 写队列

- 保持单写者；Immediate 优先于 Durable；
- 队列满/等待超过 250ms 时让调用方收到明确的 `SERVICE_BUSY`/`COMMAND_BUSY`，而不是无限 `send().await`；
- 记录 `write_queue_depth`、`write_queue_wait_ms`、`commit_ms`；
- 维护/清理任务不得占用 Immediate 许可，也不得让 maintenance 队列长期 starvation。

### 6.3 Provider 与 MCP

- 外部 Provider 调用独立 semaphore（4）和超时（5s）；连续失败后短时熔断（如 30s），避免 `create_book_from_isbn` 把 HTTP worker 长期占住；
- MCP 工具是同步 HTTP，调用方要有 5s 超时；不得因为 MCP 调用把全部读预算占满；
- MCP 工具仍不新增 Job 工具，progress 只覆盖现有长工具。

### 6.4 导出 Job

- 保留 `job_queue_capacity=512` 但新增更严格的导出挂起上限（建议 32）；
- 每用户最多 2 个 pending export；
- 提交接口在入队前检查，满时返回 `503 JOB_QUEUE_FULL` 或 `429`，不丢弃已接受 Job；
- 产物 LRU 128 保留；后续增加 TTL（避免慢客户端/大文件长期占内存）；百万册导出应单独限制最大行数/产物大小。

## 7. 错误语义

### 7.1 状态码

| 场景 | HTTP | code | 说明 |
| --- | ---: | --- | --- |
| 速率/IP/用户桶超限 | 429 | `FLOW_RATE_LIMITED` | `Retry-After` |
| 路由/全局在途满 | 429 | `FLOW_CONCURRENCY_LIMITED` | 不排队 |
| Immediate 闸门忙 | 503 | `COMMAND_BUSY` | 沿用现有 |
| Job 队列满 | 503 | `JOB_QUEUE_FULL` | 沿用现有 |
| DB 池 acquire 超时 | 503 | `DB_POOL_BUSY` | 不暴露内部地址 |
| 请求处理超时 | 503 | `SERVICE_BUSY` 或 `504` | 推荐 503 + Retry-After |
| 登录失败/锁定 | 401/429 | 沿用现有 | 不泄露用户存在 |
| 未就绪 | 503 | `NOT_READY` | 沿用现有 |

统一响应仍为 `application/problem+json`，带 `request_id`；不把 SQL 错误、连接池内部名称直接返回给客户端。

### 7.2 语义边界

- `429` 表示**可重试的准入拒绝**，不是业务失败；
- `503` 表示**依赖/容量暂时不可用**，不是“请求非法”；
- 被拒绝的请求不应写入业务数据，也不应消耗 Idempotency 记录；
- 客户端重试必须使用同一 Idempotency-Key；服务端成功响应仍可重放；
- 客户端要尊重 `Retry-After`，带指数退避 + 抖动；不得无限立即重试。

## 8. 优先级与公平性

1. **Health/Ready 最高**：独立预算，永远不受读预算影响。
2. **Immediate 写优先**：保留独立 4 许可和 DbActor Immediate lane，避免导出/维护阻塞借还。
3. **交互式读其次**：`/books`、`/tags` 等按路由预算；搜索单独更小预算。
4. **Durable Job 最后**：导出队列与读/写预算隔离，不能占满 HTTP worker。
5. **用户公平**：per-user/per-token 桶保证一个客户端不能耗尽全局；Web 客户端与 MCP 分桶。
6. **不采用**“先到先得无限队列”；只在任务队列内保持有界排队，HTTP 读层快速拒绝。

## 9. 配置草案（完整目标；Phase 1 实际字段见 §15）

```toml
[flow]
enabled = true
global_max_inflight = 128
health_max_inflight = 8
ready_max_inflight = 4
read_max_inflight = 64
books_max_inflight = 64
search_max_inflight = 8
tags_max_inflight = 64
metrics_max_inflight = 64
users_max_inflight = 32
loan_list_max_inflight = 32
reservation_list_max_inflight = 32
login_max_inflight = 4
command_max_inflight = 4          # 与 runtime.immediate_max_inflight 对齐
export_max_pending = 32
export_per_user_pending = 2
sse_per_user = 8
sse_per_ip = 16
mcp_max_inflight = 8
per_ip_qps = 200
per_ip_burst = 400
per_user_qps = 100
per_user_burst = 200
login_per_ip_per_minute = 10
mcp_per_minute = 60
read_timeout_ms = 1000
search_timeout_ms = 1500
write_timeout_ms = 1000
db_acquire_timeout_ms = 750
write_queue_wait_ms = 250
retry_after_seconds = 1
```

校验规则：

- `global_max_inflight >= read_max_inflight + command_max_inflight`；
- `read_max_inflight` 不超过实测可维持 p95 的并发（当前 100 万册建议 64）；
- 各路由预算 `<= read_max_inflight`；
- 所有值和超时必须 >0；
- `flow.enabled=false` 时仅记录不拒绝，用于观察阶段；
- 配置修改暂通过重启生效；是否热更新留到下一阶段。

> 以上是**建议默认值**，不是已经生效的配置。正式上线前需用 100 万册数据重新 ramp，确认 p95/拒绝率和健康检查。

## 10. 可观测性

### 10.1 指标

```text
elib_flow_inflight{class="read|command|search|sse|job"}
elib_flow_rejected_total{class,reason="rate|inflight|queue|timeout"}
elib_flow_limit{class}                         # 当前配置上限

elib_http_requests_total{route,status}
elib_http_request_seconds{route}               # histogram
elib_http_inflight{route}
elib_db_pool_acquire_seconds                   # histogram
elib_db_pool_acquire_timeout_total
elib_db_write_queue_depth
elib_db_write_queue_wait_seconds
elib_jobs_queued{kind}
elib_jobs_pending_total
elib_sse_connections_active
elib_sse_rejected_total
```

当前 `/api/v1/metrics` 只有 JobStats，建议先扩展为上述 JSON（或同时提供 Prometheus 文本格式）。访问日志至少包含：`request_id`、method、path（不含敏感 query）、status、latency、actor、flow_reason。

### 10.2 告警阈值

- `flow_rejected_total` 5 分钟拒绝率 > 1%；
- `/api/v1/ready` 连续失败；
- `db_pool_acquire` p95 > 200ms；
- `jobs_queued` > 80% 容量；
- SSE 连接数 > 80%；
- `/books` p95 > 100ms。

## 11. 回归与压测验收

必须用 `tools/loadtest -ramp` 复测，不能只看单并发：

| 验收项 | 目标 |
| --- | --- |
| 100 万册 read ramp 16→8192 | 超限时返回 429/503，不出现 5s 客户端 timeout |
| 未被拒绝请求的 `/books` p95 | < 100ms |
| health/ready | 过载期间持续 200（ready 在 DB 真不可用时才 503） |
| SQLx slow acquire | 不再出现持续 > 1s 的排队 |
| 拒绝原因可解释 | 每个 429/503 有 flow_reason，访问日志可追溯 |
| 命令幂等 | 被拒绝请求不写业务数据；同 key 重试可安全重放 |
| 单用户公平 | 一个客户端打满后，另一个用户仍能得到服务 |
| SSE 断开 | 连接释放，许可不泄漏 |
| MCP | token 限流生效，不占用浏览器全部预算 |
| 退避 | 客户端遵守 Retry-After，不立即重试风暴 |

压测工具需要在报告中区分 `success`、`flow_rejected`、`server_error`、`client_timeout`；不能把预期的 429/503 与真正的 5xx/连接错误混成一个 `errors`。

## 12. 分阶段实施

### Phase 0：观测先行

- 加 request_id、访问日志、HTTP latency/状态指标；
- 加 DB pool acquire 等待/写队列指标；
- 压测证明 8192 的瓶颈和拒绝可观测；
- 不改拒绝行为。

### Phase 1：读与 DB 保护

- 引入全局/路由 read semaphore；
- 把 SQLx acquire timeout 改为 500～750ms；
- 实现 429/503 语义和 Retry-After；
- 用 1M 数据 ramp 复测，目标是无客户端 5s timeout。

### Phase 2：命令、Job、SSE、MCP 与公平性

- 统一 ImmediateGate 配置/指标；
- 导出挂起上限（全局 + 每用户）；
- SSE 每用户/每 IP 限额与断开释放；
- MCP token 限额；
- 登录 IP 令牌桶。

### Phase 3：自适应与外部依赖保护

- Provider 并发/超时/熔断；
- 依据池等待/CPU 的自适应限流（AIMD 或基于延迟的降载），未验证前保持关闭；
- 根据生产数据调整 64/32/8 默认值。

## 13. 实施涉及的代码位置

| 位置 | 改动 |
| --- | --- |
| `crates/api/src/flow.rs`（新增） | 路由分类、semaphore、IP/user 桶、middleware、problem 错误映射 |
| `crates/api/src/errors.rs` | 统一 `429`/`503` code 与 `Retry-After` |
| `crates/api/src/lib.rs` | 注入 FlowControlState；路由层顺序；health/ready 绕过 |
| `crates/api/src/auth.rs` | 登录 IP 限流；MCP service token 计数；可选认证后用户桶 |
| `crates/api/src/jobs.rs` | 导出挂起上限；SSE 每用户/每 IP 计数；拒绝映射 |
| `crates/api/src/books.rs` | 空查询走 `list_recent`；按页加载 loans/reservations（前置性能优化） |
| `crates/db/src/actor.rs` | 有界队列等待/拒绝、队列指标 |
| `crates/db/src/lib.rs` | `acquire_timeout` 配置、池等待指标 |
| `crates/jobs/src/gate.rs` | 闸门指标、可配置等待时间 |
| `crates/runtime/src/config.rs` | `job_queue_capacity` 等现有配置；可增加观测 |
| `crates/server/src/config.rs` | `[flow]` 配置加载/校验/注入 |
| `tools/loadtest` | 报告增加 `flow_rejected` 分类；保留 `-ramp` |

**前置性能项（不属于流控本身但影响参数）**：

- `/books` 空关键词不要走 `LIKE '%%'` 搜索 SQL，改专用 `list_recent`；
- 列表只查询当前页的 active loans/reservations；
- session/user/tags 增加短 TTL 缓存；
- 这些完成后重新标定并发上限，流控值以实测为准。

## 14. 决策点（需确认）

1. 是否接受“过载时读接口直接 429/503，而不是等待”？
2. 是否启用 per-IP/per-user 上限？默认值（64/32）是否合适？
3. 允许的拒绝比例是多少？压测验收是“无超时”还是“成功请求 p95 < 100ms”？
4. 导出挂起上限 32、每用户 2 是否满足业务峰值？
5. 是否允许后续引入自适应限流，还是坚持固定配置？
6. 流控配置修改是否需要热更新（当前设计为重启生效）？

在这些问题确认前，建议先按 Phase 0/Phase 1 实施可观测性和读保护，不一次性启用所有用户级限流。


## 15. Phase 1 实际实施（2026-12-18）

已实现：

- `crates/api/src/flow.rs`：接入层 global、read 父预算、路由预算、per-IP、认证后 per-user；
- `FlowConfig` 通过 `[flow]` 配置加载，修改需重启（按确认结果不做热更新）；
- 读请求无等待，许可不足返回 `429 FLOW_CONCURRENCY_LIMITED`；配置 `Retry-After`；
- 处理超时返回 `503 FLOW_REQUEST_TIMEOUT`；`health`/`ready` 跳过流控；
- 认证中间件在流控后执行一次，`AuthUser` 复用扩展中的 `AuthContext`；
- HTTPS/HTTP 均注入 `ConnectInfo<SocketAddr>`，per-IP 使用真实对端 IP；
- `/api/v1/metrics` 保留 JobStats 字段并新增 `flow` 统计。

实际默认值：

| 配置 | 值 |
| --- | ---: |
| global_max_inflight | 128 |
| read_max_inflight（所有读共享） | 64 |
| books_max_inflight | 64 |
| search_max_inflight | 8 |
| tags_max_inflight | 64 |
| metrics_max_inflight | 64 |
| users_max_inflight | 32 |
| loan_list_max_inflight / reservation_list_max_inflight | 32 |
| login_max_inflight | 4 |
| command_max_inflight | 4 |
| export_max_inflight | 8 |
| metadata_max_inflight | 4（ISBN/封面外部查询） |
| per_ip_max_inflight | **64** |
| per_user_max_inflight | **64** |
| read_timeout_ms / search_timeout_ms / write_timeout_ms | 1000 / 1500 / 1000 |
| metadata_timeout_ms | 5000（外部书目查询） |
| retry_after_seconds | 1 |

验证结果（100 万册，`docs/loadtest/flow-ramp/`）：

| 并发 | 总请求 | 成功 | 429 | p95 | 说明 |
| ---: | ---: | ---: | ---: | ---: | --- |
| 64 | 28,445 | 28,445 | 0 | 40.98ms | 全部通过 |
| 128 | 94,295 | 51,824 | 42,471 | 35.16ms | 拒绝来自 per-IP/read 预算，health/ready 0 错误 |

- 8192 并发将由 64 个许可内的请求执行，其余快速 429；不再等 SQLx 连接池 5 秒；
- 429 的拒绝来源会出现在 `/metrics` 的 `flow.rejected`，例如 `ip` 计数；
- Phase 1 仅实现固定并发；Phase 2/3 的实际落地见第 16 节。


## 16. Phase 2/3 落地（2026-12-18）

### 新增控制

- **QPS 令牌桶**：per-IP 默认 5000/s（burst 10000）、per-user 5000/s（burst 10000）；根据 100 万册 4.5k RPS 实测调高，避免与 64 在途预算冲突。
- **登录**：per-IP 10 次/分钟；保留用户名失败锁定。
- **MCP**：service token 独立 8 并发、60 次/分钟（burst 20）；使用 service:mcp 独立预算，不占浏览器用户桶。
- **SSE**：全局 64、per-user 8、per-IP 16；许可由流生命周期持有，断开即释放。
- **导出 Job**：全局挂起 32、每用户挂起 2；提交时原子检查，超限返回 503 JOB_QUEUE_FULL。
- **Provider**：每个 Provider 4 并发、5 秒超时、连续 5 次失败熔断 30 秒；超时/错误计入失败，成功清零。
- **自适应读预算**：`adaptive_enabled` 默认 false；开启后每秒根据读请求平均延迟调整 1 个读许可（平均 >100ms 减、<50ms 加，范围 16～64）。未验证前按设计保持关闭。

### 验证

- 91 个 Rust 测试通过，clippy 通过；
- 100 万册 read ramp（Phase 2 配置）：64 并发 18,560 请求，0 错误，p95 41.64ms；128 并发 27,121 个 429，health/ready 0 错误；
- 原始结果：`docs/loadtest/flow-phase2/`；
- 尚未实施：DB acquire timeout、ImmediateGate 指标、导出产物 TTL、访问日志、MCP Job 工具、自适应默认启用。
