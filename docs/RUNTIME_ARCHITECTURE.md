# 运行时演进方案：单程序、多模块、固定线程、多 Worker、Agent + FSM

> **2026-12-28 更新**：MCP 已改为 `elib serve` 的 `/mcp` Streamable HTTP 端点，使用 HTTPS/Bearer，不再提供 stdio 或独立 `elib-mcp` 二进制。下文涉及“独立 MCP 进程 / stdio / elib mcp”的段落是历史设计记录，不再代表当前部署。

> 状态：设计稿（2026-12-13）
> 适用范围：Einsteinium Library 服务端运行时；不改变现有 HTTP API 的语义，只改变执行模型。
> 关联：`AGENTS.md` 第 8/19 节，`DESIGN.md` 第 3/8 节，`TASKS.md` M11。
>
> **当前版本覆盖说明（2026-12-13）**：Job 状态已改为**内存 JobScheduler**，接受重启丢任务；本文中的 `jobs`/`job_effects`/outbox/lease/fencing/跨重启恢复是未来可选持久化模式，不是当前实现。当前版本只把 `command_idempotency` 落 SQLite。
> 统一 Agent/Worker/FSM 的详细接口与表驱动注册见 [AGENT_PLATFORM_DESIGN.md](AGENT_PLATFORM_DESIGN.md)。

## 1. 目标与边界

目标是把当前“HTTP handler 内直接执行用例、独立 MCP 二进制、SQLite 连接池直接写”的模式，演进为：

- **单程序**：一个可执行文件 `elib`，通过子命令运行 `serve` / `mcp` / `admin`；
- **多模块**：workspace 内按 domain/app/jobs/agents/runtime/infra/api 分层，编译进同一个程序；
- **固定线程数**：启动时确定 tokio worker 线程、blocking 上限、各类 Agent worker 数量，运行期不扩缩容；
- **多 Worker**：采编、批处理、维护等固定 worker 池，每个 worker 一次处理一个 job；
- **异步 Agent + 有限状态自动机（FSM）**：长流程由显式状态机驱动，状态可持久化、可恢复、可取消；
- **可预测的背压与停机**：有界队列、租约、重试、优雅停机，不允许无限 `tokio::spawn`。

不在本方案内：多进程/多机部署、外部消息队列、把 SQLite 换成 PostgreSQL、动态扩缩容。

## 2. 当前实现的差距

| 现状 | 问题 | 演进方向 |
| --- | --- | --- |
| `serve()` 在启动时构造所有服务，handler 直接调用 `CatalogService`/`LoanService` | 长任务占用请求生命周期；无法排队/重试/恢复 | 长任务进入 Job，Agent 执行 |
| `elib-server` 与 `elib-mcp` 是两个 bin | 交付物、配置、数据库连接重复 | 合并为 `elib` 子命令 |
| 直接使用 `SqlitePool` 写业务表 | 多 worker 并发写时 SQLite 锁竞争/`busy` 不可控 | 单写协调器 + 读连接池 |
| 没有持久化 job/lease | 进程崩溃后任务丢失，重复执行不可控 | `jobs` 表 + 租约 + 幂等键 |
| API 直接暴露同步长操作 | 导入/导出/备份无法可靠反馈进度 | 202 + job id + 轮询/事件 |
| 现有 FSM 只存在于领域状态（Item/Loan） | 流程状态散落在函数内，不可恢复 | 显式 Job FSM，每次转移持久化 |

## 3. 单程序拓扑

```text
elib (single OS process)
├─ main / CLI
│  ├─ serve   HTTP + HTTPS + static + runtime
│  ├─ mcp     stdio MCP server
│  └─ admin   create/reset/doctor
├─ tokio runtime (固定 N 个 worker 线程)
│  ├─ HTTP accept/serve tasks
│  ├─ Scheduler (timers/retry/recovery)
│  ├─ WorkerPool::Acquisition   (固定 A 个 async worker)
│  ├─ WorkerPool::Batch         (固定 B 个 async worker)
│  ├─ WorkerPool::Maintenance   (固定 M 个 async worker)
│  ├─ JobQueue + Notify
│  └─ ShutdownCoordinator
├─ DB write coordinator (单写入许可)
├─ DB read pool (只读连接)
└─ AgentRegistry (JobKind -> Arc<dyn Agent>)
```

**单程序不等于单 crate。** 仍然保留 workspace 分层，但最终只产出一个 `elib` 可执行文件；`elib-mcp` 只作为过渡期的薄别名，最终由 `elib mcp` 取代。

## 4. 模块拆分

| 模块 | 职责 | 允许依赖 |
| --- | --- | --- |
| `elib-domain` | 实体、值对象、领域规则、领域错误、FSM 状态枚举（纯业务） | 无 I/O |
| `elib-jobs`（新） | `Job`/`JobKind`/`JobState`/优先级/租约/幂等键；`JobQueue`/`JobStore` 端口；`Fsm` trait | domain |
| `elib-app` | 现有用例、应用端口、事务边界；新增 `JobService` 提交/查询 | domain/jobs |
| `elib-agents`（新） | Acquisition/Export/Import/Maintenance Agent 与 FSM 转移表；不直接持有 sqlx | jobs/app/domain |
| `elib-runtime`（新） | RuntimeBuilder、固定线程配置、WorkerPool、Scheduler、Shutdown、指标 | jobs |
| `elib-db`（已落地） | 唯一 SQLite 池/迁移入口；全部 Repository 与未来 `SqliteJobStore`/单写协调器 | app/jobs/domain |
| `elib-infra` | Provider、封面、Argon2、时钟；禁止引入 sqlx | app/jobs/domain |
| `elib-api` | axum 路由、认证、DTO、`JobService` 提交/查询、202 响应 | app/jobs |
| `elib-server` | CLI、配置、TLS、静态资源、组装 Runtime/Agents/Infra、`mcp` 子命令 | 全部 |

依赖方向：

```text
elib-api ──> elib-app ──> elib-domain
                 │              ▲
                 └──> elib-jobs ┘
elib-agents ──> elib-app / elib-jobs / elib-domain
elib-runtime ─> elib-jobs
elib-db ─────> elib-app / elib-jobs / elib-domain
elib-infra ──> elib-app / elib-jobs / elib-domain
elib-server ─> 全部
```

禁止：

- `elib-api` 直接 `tokio::spawn` 长任务；
- `elib-agents` 直接写 SQL；
- 除 `elib-db` 外任何 crate `use sqlx`；
- `elib-runtime` 依赖 `elib-infra`（由 server 注入）；
- 在 handler 内创建无界通道或无限并发。

## 5. 固定线程与进程调度

### 5.1 线程模型

```toml
[runtime]
worker_threads = 4          # tokio 工作线程，启动时固定
blocking_threads = 8        # spawn_blocking 上限，启动时固定
db_writer_threads = 1       # 单写协调
acquisition_workers = 2     # 异步 worker 数（不是 OS 线程）
batch_workers = 1
maintenance_workers = 1
job_queue_capacity = 512
shutdown_grace_seconds = 30
```

- 使用 `tokio::runtime::Builder::new_multi_thread()` 显式设置 `worker_threads` / `max_blocking_threads`；
- 不使用默认 `#[tokio::main]` 的自动线程数；启动日志打印 effective 配置；
- `worker_threads` 只决定 tokio 调度线程；Agent worker 是异步任务，不是线程；
- `spawn_blocking` 只能通过一个固定信号量（`blocking_threads`）进入，防止阻塞线程被占满；
- CPU 密集（导入解析、Excel 生成、VACUUM/备份）必须走 blocking 池，且受并发上限约束；
- 运行期不创建新线程池、不做自动扩缩容；配置变更需重启。

### 5.2 进程调度

- 一个 OS 进程；由 launchd/systemd 负责拉起与重启；
- 不使用子进程池；外部 Provider 调用是网络异步任务；
- 信号：
  - `SIGINT`/`SIGTERM` → `ShutdownCoordinator::begin()`；
  - 第二次信号 → 立即退出（保留日志）；
  - 正常退出顺序：停止接收新 job → 停止 HTTP accept → 等待在途 job（grace）→ 取消租约 → flush DB writer → 关闭连接池。
- 进程退出前必须：renew/释放租约、完成已提交事务、刷新指标；不允许后台脱离进程的写任务。

## 6. Worker 池与调度算法

### 6.1 池划分

| 池 | 默认 worker | 作业 | 特点 |
| --- | --- | --- | --- |
| `Acquisition` | 2 | 扫码/ISBN 采编、加副本 | 用户等待，优先级最高 |
| `Batch` | 1 | 导入、导出、批量补全 | 长任务，可暂停/取消 |
| `Maintenance` | 1 | 备份、缓存清理、重建索引 | 夜间/低频 |

**同一书目/同一导出目标不能并发执行冲突作业**：用 `resource_key`（如 `book:{id}`、`export:all`）做互斥租约。

### 6.2 队列

- 每个池一个有界优先队列（`BinaryHeap` + `Notify`），或每个优先级的独立队列 + 加权轮询；
- 排序键：`(priority, available_at, enqueue_seq)`，避免同优先级饥饿；
- 优先级：
  - `P0` 用户等待的采编；
  - `P1` 用户触发的导出；
  - `P2` 导入；
  - `P3` 维护；
- 反饥饿：批处理池每处理 N 个高优先级 job，至少取 1 个低优先级；具体 N 配置化（默认 4）。
- 队列满时 `JobQueue::enqueue` 返回 `QueueFull`，API 映射 503 `RUNTIME_BUSY`；不允许阻塞 handler 等待腾出空间。

### 6.3 Worker 循环

```text
loop:
  select shutdown.cancelled -> break
  job = queue.claim(pool, worker_id, lease=60s) or wait Notify
  if none -> continue
  ctx = JobContext { job_id, attempt, deadline, cancellation, reporter }
  outcome = registry[job.kind].execute(ctx, job.payload).await
  match outcome:
    Success      -> queue.complete(job, result)
    Retryable(e) -> queue.retry(job, e, backoff(attempt))
    Terminal(e)  -> queue.fail(job, e)
    Cancelled    -> queue.cancel(job)
  heartbeat task stops
```

- worker 一次只处理一个 job；
- 每个 job 有独立 `CancellationToken` 和 deadline；
- Agent 内部禁止再 spawn 不受监管的后台任务；需要并发时必须使用 `JoinSet` 并在当前 job 的 ctx 内等待。

### 6.4 租约与恢复

- `claim` 在 SQLite 事务中把 `queued → leased`，写入 `lease_until`、`worker_id`；
- worker 每 10s 心跳续租；超过 60s 未续租视为失联；
- 启动恢复：
  - `leased/running` 且 `lease_until < now` → `queued`，`attempt += 1`；
  - 达到 `max_attempts` → `failed(LEASE_EXPIRED)`；
- job 转移和业务写入同一事务；外部 Provider 调用不在事务内。

## 7. Rust 接口定义

以下为接口草案；签名以实际实现为准，语义与错误分类必须保持。

```rust
pub type JobId = Uuid;
pub type WorkerId = Uuid;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum JobKind {
    AcquireBook,
    ExportCatalog,
    ImportCatalog,
    Maintenance,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobPriority { P0, P1, P2, P3 }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkerPoolKind { Acquisition, Batch, Maintenance }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum JobState {
    Queued,
    Leased,
    Running,
    Waiting,
    Retry,
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug)]
pub struct Job {
    pub id: JobId,
    pub kind: JobKind,
    pub priority: JobPriority,
    pub pool: WorkerPoolKind,
    pub state: JobState,
    pub payload: serde_json::Value,
    pub idempotency_key: String,
    pub resource_key: Option<String>,
    pub attempt: u32,
    pub max_attempts: u32,
    pub available_at: DateTime<Utc>,
    pub lease_until: Option<DateTime<Utc>>,
    pub worker_id: Option<WorkerId>,
}
```

```rust
#[async_trait]
pub trait JobQueue: Send + Sync {
    async fn enqueue(&self, new: NewJob) -> Result<JobId, QueueError>;
    async fn claim(
        &self,
        pool: WorkerPoolKind,
        worker: WorkerId,
        lease: Duration,
    ) -> Result<Option<Job>, QueueError>;
    async fn heartbeat(&self, id: JobId, worker: WorkerId, lease: Duration)
        -> Result<(), QueueError>;
    async fn complete(&self, id: JobId, result: JobResult) -> Result<(), QueueError>;
    async fn retry(&self, id: JobId, error: JobError, at: DateTime<Utc>)
        -> Result<(), QueueError>;
    async fn fail(&self, id: JobId, error: JobError) -> Result<(), QueueError>;
    async fn cancel(&self, id: JobId) -> Result<(), QueueError>;
}
```

```rust
#[async_trait]
pub trait Agent: Send + Sync {
    fn kind(&self) -> JobKind;
    fn pool(&self) -> WorkerPoolKind;
    async fn execute(&self, ctx: JobContext, payload: JobPayload)
        -> Result<JobOutcome, AgentError>;
}

pub struct JobContext {
    pub job_id: JobId,
    pub attempt: u32,
    pub deadline: Option<Instant>,
    pub cancellation: CancellationToken,
    pub reporter: Arc<dyn JobReporter>,
}
```

```rust
pub trait Fsm {
    type State: Clone + Serialize + DeserializeOwned + Send + Sync;
    type Event;
    type Effect;
    type Error;

    fn state(&self) -> &Self::State;
    fn apply(&mut self, event: Self::Event)
        -> Result<Transition<Self::State, Self::Effect>, Self::Error>;
}

pub struct Transition<S, E> {
    pub next: S,
    pub effects: Vec<E>,
}
```

约定：

- `Agent` 无共享可变状态；状态在 `JobContext`/FSM 实例中；
- `Fsm::apply` 是纯函数式转移（除自身状态外无副作用），效果由 Agent 异步执行；
- 每次 FSM 转移后持久化 `state_json`，再执行效果；效果必须幂等；
- `JobOutcome` 区分 `Success` / `Retryable` / `Terminal` / `Cancelled`；
- 错误分类决定重试，不允许 Agent 自己 `sleep` 重试。

## 8. Agent 与 FSM 设计

### 8.1 AcquisitionAgent

```text
Received
  -> Validating        (normalize_isbn)
  -> LookingUp         (cache/provider)
  -> PersistingBook    (idempotent upsert by isbn)
  -> AddingCopies      (if copies > 1)
  -> Completed

任意执行态:
  transient error -> RetryQueued (exponential backoff)
  validation/permanent -> Failed
  cancellation -> Cancelled
```

- 资源键：`book:{isbn13}`，避免同一 ISBN 并发采编；
- 效果键：`{job_id}:{state}`，重复执行只产生一次副作用；
- Provider 调用不放在 SQLite 事务内；持久化阶段单独事务。

### 8.2 ExportAgent

```text
Queued -> Snapshotting (read-only snapshot)
       -> Rendering    (spawn_blocking; rust_xlsxwriter)
       -> Storing
       -> Completed
```

- 资源键 `export:catalog`；
- 渲染在 blocking 池，受 `blocking_threads` 信号量限制；
- 输出路径/下载 token 持久化，进程重启后可恢复下载。

### 8.3 ImportAgent

```text
Parsing -> ValidatingRows -> WritingBatch(500 行/批)
        -> Enriching(可选) -> Completed
```

- 每批提交后记录 `batch_cursor`；崩溃从 cursor 恢复；
- 分批事务，禁止 5 万行单事务；
- 错误行写 `import_rows`，不阻断整批。

### 8.4 MaintenanceAgent

```text
BackingUp -> Verifying -> Pruning -> Completed
```

- 备份用 `VACUUM INTO`，不与写事务并发；
- 资源键 `maintenance:backup`；
- 失败只告警，不阻断 HTTP。

### 8.5 不进入 Agent 的路径

借出/归还/保留是低延迟交互，继续同步执行；但所有写操作必须经过同一 `DbWriter`，并用 `Idempotency-Key` 防重。未来若需要跨设备离线队列，再把它们升级为短 job。

## 9. 作业持久化与数据库写模型

### 9.1 jobs 表

```sql
CREATE TABLE jobs (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  priority INTEGER NOT NULL,
  pool TEXT NOT NULL,
  state TEXT NOT NULL,
  payload_json TEXT NOT NULL,
  state_json TEXT NOT NULL DEFAULT '{}',
  idempotency_key TEXT NOT NULL UNIQUE,
  resource_key TEXT,
  attempt INTEGER NOT NULL DEFAULT 0,
  max_attempts INTEGER NOT NULL DEFAULT 3,
  available_at TEXT NOT NULL,
  lease_until TEXT,
  worker_id TEXT,
  last_error TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX idx_jobs_claim ON jobs(pool, state, available_at, priority);
CREATE UNIQUE INDEX ux_jobs_resource_active
  ON jobs(resource_key) WHERE resource_key IS NOT NULL AND state IN ('leased','running');
```

- `idempotency_key` 唯一：同一请求重放返回原 job；
- `resource_key` 部分唯一索引保证冲突作业不并行；
- 状态转移和 `job_events`（可选）同事务；
- 不物理删除历史 job；按保留期归档/清理终态。

### 9.2 SQLite 单写协调器

- 读：`SqlitePool` 只读连接（WAL）；
- 写：`DbWriter` 接收有界命令队列（容量 256），单许可执行 `BEGIN IMMEDIATE`；
- 写命令返回 `oneshot` 结果，超时/队列满返回 `RUNTIME_BUSY`；
- 所有 job 状态转移、业务写、审计写走同一 writer；
- 长事务禁止：Provider/文件/Excel 不在事务内；
- `busy_timeout=5000` 仍保留作为最后防线；
- 迁移步骤：先引入 writer 包装现有仓储，再逐步把直接 pool 写移入 writer。

### 9.3 一致性

- job 状态转移：`claim/heartbeat/complete` 都用条件更新 + `rows_affected`；
- 业务效果幂等：ISBN 唯一、job effect key 唯一、资源锁；
- 至少一次执行 + 幂等效果，不承诺 exactly-once；
- 恢复时只重放未完成状态，已完成状态不重复执行。

## 10. API 与 MCP 接入

### 10.1 API

保留现有同步接口作为兼容层；新增长任务接口：

```text
POST /api/v1/jobs/acquire        -> 202 {job_id, state}
POST /api/v1/jobs/export         -> 202 {job_id, state}
POST /api/v1/jobs/import         -> 202 {job_id, state}
GET  /api/v1/jobs/{id}           -> {state, progress, error, result}
POST /api/v1/jobs/{id}/cancel    -> 202
```

- `Idempotency-Key` 映射 job 的 `idempotency_key`；
- 队列满返回 503 + `Retry-After`；
- 权限标签不变：`librarian` 才能采编/导出，`book_manager` 才能借还；
- SSE/WebSocket 作为后续，不阻塞本方案；先轮询。

### 10.2 MCP

- 合并为 `elib mcp`（stdio），使用同一 `JobService`/DB；
- `create_book_from_isbn` 可等待 job 完成（默认 30s），超时返回 `{job_id, state:"queued"}`；
- MCP 仍不暴露账号/借还/保留；
- Harness 配置从 `cargo run -p elib-mcp` 迁移到 `target/release/elib mcp`。

## 11. 背压、重试、取消

- 每个池队列有界；全局 `job_queue_capacity`；
- 每类 job `max_in_flight`（Acquisition 2、Export 1、Import 1、Maintenance 1）；
- 重试：指数退避 `1s, 4s, 16s` + 抖动，最多 3 次；429/5xx 可重试，ISBN 非法/权限错误终态；
- 取消：HTTP 取消只设置 token；Agent 在状态边界检查；已提交效果不回滚；
- 超时：每类 job 有 deadline（采编 60s、导出 5min、导入 30min、维护 10min）；
- 熔断：Provider 连续失败按 provider 熔断 60s，避免拖垮采编池。

## 12. 可观测性与健康

- 指标：
  - `runtime_worker_threads` / `agent_workers{pool}`（启动时固定）；
  - `jobs_queued{pool,priority}`、`jobs_in_flight{pool}`、`jobs_failed_total{reason}`；
  - `job_duration_seconds{kind,state}`、`job_retries_total`；
  - `db_writer_queue_depth`、`db_write_latency_seconds`；
  - `provider_requests_total{provider,result}`。
- tracing span：`job{job_id,kind,attempt}` → `state{name}` → `effect`；
- `/api/v1/health` 保持轻量；新增 `/api/v1/ready` 检查 DB writer、队列可用、迁移完成；
- 启动日志打印 effective thread/worker config，便于确认“固定线程数”。

## 13. 迁移阶段

### Phase 0：契约与骨架（不改行为）

- 新建 `elib-jobs` / `elib-runtime` / `elib-agents` crate；
- 定义 `Job`、`JobState`、`Fsm`、`Agent`、`JobQueue` trait；
- 为 FSM 写表驱动单测（不接 DB）。

### Phase 1：固定运行时

- `RuntimeBuilder` 显式设置线程数；
- worker 数量固定并打印；
- 暂不接 job，只建立 supervisor/shutdown/health；
- 验收：启动后线程/worker 与配置一致。

### Phase 2：Job 基础设施

- `jobs` 迁移、`SqliteJobStore`、`JobService`；
- `DbWriter` 包装现有写仓储；
- `GET /jobs/{id}`、`POST /jobs/{id}/cancel`；
- 验收：队列满 503、租约恢复、幂等重放。

### Phase 3：ExportAgent

- 导出先迁移到 job（低风险、长任务）；
- 保留旧同步导出一个版本兼容期；
- 验收：导出过程可取消、重启可恢复、文件 SHA 校验。

### Phase 4：AcquisitionAgent

- 采编迁移到 FSM；旧同步接口内部等待 job 或保留兼容；
- 验收：重复 ISBN、Provider 失败、重试、并发同 ISBN 互斥。

### Phase 5：Import/Maintenance

- 导入分批 FSM、备份/清理；
- 验收：5 万行导入中断恢复、备份校验。

### Phase 6：单二进制

- `elib-mcp` 改成库，`elib mcp` 子命令；
- 发布包只保留 `elib`（或过渡期别名）；
- 更新 Harness 配置与文档。

## 14. 验收与测试

- **固定线程**：启动断言 `runtime.metrics().worker_threads == config.worker_threads`，Agent worker 数等于配置；
- **FSM**：每个状态转移表驱动测试；非法事件返回错误；终态不可再转移；
- **幂等**：同一 `idempotency_key` 提交两次只产生一个 job；效果执行两次结果一致；
- **租约**：模拟 worker 崩溃，启动恢复后 job 回到队列且 attempt+1；
- **背压**：队列满时 API 返回 503，不无限增长；
- **取消**：取消后不再执行下一个状态；已提交效果保留；
- **重启**：job 在 `running` 时 kill -9，重启后恢复；
- **数据库**：单写协调器下并发写不出现 `database is locked`；
- **性能**：5 万行导入在预算内；采编 p95、导出吞吐记录；
- **进程**：SIGTERM 优雅退出，无丢失 job；
- **单程序**：`elib serve` / `elib mcp` / `elib admin` 都能启动；发布包只含一个可执行文件。

## 15. 风险与取舍

| 风险 | 影响 | 对策 |
| --- | --- | --- |
| SQLite 单写成为瓶颈 | 导入/采编吞吐受限 | 分批事务、单写队列、读连接池、后续评估外置 DB |
| 固定线程过多 | 上下文切换/内存 | 默认 4 worker + 8 blocking，按机器配置覆盖 |
| 少线程导致长任务阻塞 | 交互延迟 | 长任务入 Agent 池，CPU 任务走 blocking 信号量 |
| Job 重复执行 | 重复加副本/重复导出 | 幂等键 + 资源锁 + effect key |
| 崩溃丢状态 | 任务丢失/卡 running | 持久化 FSM + 租约恢复 |
| 过度拆分 | 维护成本 | 单程序内保持 crate 边界，但只允许 server 做组装 |
| MCP 合并后协议退出 | Harness 配置失效 | 过渡期保留 `elib-mcp` 别名并更新 Skill |

## 16. 待拍板事项

1. `worker_threads` / Agent worker 默认值是否按机器 CPU 自动计算一次，还是固定写死 4/2/1/1？
2. 采编是否必须异步（202 + 轮询），还是保留“HTTP 等待 job 完成”的兼容模式？
3. 导入/导出是否需要持久化到 `jobs` 表（推荐）还是仅内存队列？
4. 是否接受单写协调器带来的写延迟（推荐，先保证 SQLite 稳定）？
5. `elib-mcp` 过渡期保留多久，Harness 配置何时切换为 `elib mcp`？