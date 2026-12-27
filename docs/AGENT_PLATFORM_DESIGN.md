# 统一异步 Agent 平台详细设计

> **2026-12-28 更新**：MCP 已并入 `elib serve` 的 `/mcp` HTTPS 端点；不再有独立 stdio `elib-mcp` 进程。下文第 16 节中的独立进程描述为历史设计。

> 状态：设计稿（2026-12-13）
> 关联：`docs/RUNTIME_ARCHITECTURE.md`、`ADR-055`、`TASKS.md` M11
> 核心约束：**统一平台调度，不允许业务模块各自建线程、队列或 Worker。**

## 1. 设计原则

1. **一个平台**：进程内只有一个 `AgentPlatform`，持有全部队列、Worker、调度器、FSM 引擎、效果执行器和停机协调。
2. **业务只声明**：业务模块注册 `AgentDefinition`（状态转移表 + 效果处理器 + 资源键/超时/重试策略），不实现调度循环。
3. **表驱动**：状态转移、效果、Worker 池、优先级、重试策略都是数据/表，不散落在 `if/else` 中。
4. **统一入口**：HTTP、MCP、定时器、启动恢复都通过 `Platform::submit`，不直接 `tokio::spawn` 业务任务。
5. **统一状态（当前版本）**：长流程 Job 状态与内存 outbox 由 `JobScheduler` 管理；程序重启后未完成任务丢失（已确认接受）；只有 Immediate 的 `command_idempotency` 落 SQLite。
6. **固定并发**：线程数、各池 Worker 数、blocking 上限在启动时固定；运行期不扩缩容。
7. **可验证**：启动时校验注册表完整性；测试覆盖 FSM 表、效果幂等、内存队列恢复、背压和停机。

## 2. 总体结构

```text
elib (one executable)
└─ AgentPlatform (one per process)
   ├─ RuntimeConfig (fixed threads/workers)
   ├─ AgentCatalog (registered AgentDefinition)
   │  ├─ AcquisitionAgent
   │  ├─ ExportAgent
   │  ├─ ImportAgent
   │  └─ MaintenanceAgent
   ├─ JobStore (SQLite, elib-db)
   ├─ Scheduler (priority/fairness/retry/recovery)
   ├─ WorkerPools
   │  ├─ InteractivePool (N=2)  -> Acquisition
   │  ├─ BatchPool (N=1)        -> Export/Import
   │  └─ MaintenancePool (N=1)  -> Backup/Prune
   ├─ FsmEngine (table-driven)
   ├─ EffectExecutor (outbox, idempotent)
   ├─ DbWriter (single write lane)
   └─ ShutdownCoordinator
```

- 业务模块没有自己的 `mpsc`、`Semaphore`、`tokio::spawn`、`Runtime`。
- 业务模块不能直接构造 Worker 数；只能声明 `ExecutionClass`（Interactive/Batch/Maintenance）。
- 平台只认识 `JobKind` 和 `AgentDefinition`，不 import 具体 Agent。

## 3. 模块与文件布局

```text
crates/jobs/
  src/lib.rs
  src/job.rs          Job/JobKind/JobState/JobPriority/ExecutionClass
  src/fsm.rs          FsmTable/TransitionRule/EffectSpec/TypedFsm
  src/registry.rs     AgentDefinition/AgentCatalog/registry validation
  src/queue.rs        JobStore trait / claim / lease / outbox
crates/runtime/
  src/lib.rs
  src/platform.rs     AgentPlatform/PlatformBuilder/AgentPlatformHandle
  src/scheduler.rs    priority/fairness/recovery/retry
  src/worker.rs       WorkerSupervisor/WorkerPool/kernel loop
  src/shutdown.rs
  src/metrics.rs
crates/agents/
  src/lib.rs
  src/acquisition.rs  definition() + effect handlers
  src/export.rs
  src/import.rs
  src/maintenance.rs
crates/db/src/
  src/job_store.rs    SqliteJobStore (outbox/lease/claim)
```

依赖：

```text
elib-agents ─> elib-jobs ─> elib-domain
elib-runtime ─> elib-jobs
elib-db ─> elib-jobs / elib-app / elib-domain
elib-server ─> runtime / agents / db / api / infra
```

`elib-api` 只依赖 `JobService`/`AgentPlatformHandle`，不依赖具体 Agent。

## 4. Agent 的抽象

目标：业务只写“状态表 + 效果处理器”，不写“怎么循环、怎么重试、怎么起线程”。

### 4.1 对象安全接口

```rust
pub trait Agent: Send + Sync {
    /// 静态元数据：kind、池、优先级、超时、最大尝试次数。
    fn descriptor(&self) -> &AgentDescriptor;

    /// 执行一个由 FSM 表产生、已进入内存 effect 队列的效果。
    async fn execute_effect(
        &self,
        ctx: &EffectContext,
        effect: &EffectInvocation,
    ) -> Result<EffectOutcome, AgentError>;
}
```

`Agent` **不是**业务自己的 runner；它只执行单个效果。

### 4.2 表驱动定义

```rust
pub enum ExecutionMode {
    /// 请求内执行：同一 Agent/FSM/effect，不持久化 job。
    Immediate,
    /// 进入内存 Job/effect 队列，由 Worker 池执行；重启丢失。
    Durable,
}

pub struct AgentDescriptor {
    pub kind: JobKind,
    pub execution_mode: ExecutionMode,
    pub execution_class: ExecutionClass,
    pub priority: JobPriority,
    pub deadline: Duration,
    pub max_attempts: u32,
    pub payload_version: u16,
    pub transitions: &'static [TransitionRule],
    pub effects: &'static [EffectSpec],
    pub resource_key: fn(&serde_json::Value) -> Option<String>,
}

pub struct TransitionRule {
    pub from: &'static str,
    pub event: &'static str,
    pub to: &'static str,
    pub effects: &'static [&'static str],
}

pub struct EffectSpec {
    pub name: &'static str,
    pub idempotency: IdempotencyScope,
    pub timeout: Duration,
    pub retry: RetryPolicy,
}
```

- 状态/事件用稳定字符串标识，保存在内存 Job 的 `state_json`；当前版本不做跨重启兼容；
- 每个业务 Agent 提供 `descriptor()` 静态表；状态转移是纯数据；
- 效果处理器按名字注册，平台执行时查表；
- 业务不写 `match state` 的调度循环，最多在效果处理器内做局部转换。

### 4.3 Typed Adapter（推荐）

业务用强类型 `State/Event/Effect`，平台用 `serde_json::Value`：

```rust
pub struct TypedAgent<S, E, F> {
    descriptor: AgentDescriptor,
    transitions: &'static [TransitionRule],
    handlers: EffectHandlers<F>,
    _marker: PhantomData<(S, E, F)>,
}

#[async_trait]
pub trait EffectHandler<F>: Send + Sync {
    async fn handle(&self, ctx: &EffectContext, effect: F)
        -> Result<EffectOutcome, AgentError>;
}
```

- `TypedAgent` 负责 `Value -> S`、`F -> Value` 的编解码；
- 业务只实现 `EffectHandler`；
- 所有状态转移仍由公共 `FsmEngine` 按表执行。

### 4.4 业务模块只暴露两样东西

```rust
// agents/export.rs
pub fn descriptor() -> AgentDescriptor { ... }
pub fn handlers(deps: &AgentDeps) -> EffectHandlers<ExportEffect> { ... }
```

没有 `run loop`、没有 `mpsc`、没有 `thread::spawn`。

## 5. FSM 引擎

### 5.1 转移表

```text
Acquisition:
  (Received,  Start)          -> Validating     [NormalizeIsbn]
  (Validating, IsbnValid)     -> LookingUp      [LookupMetadata]
  (LookingUp, MetadataFound)  -> Persisting     [UpsertBook]
  (LookingUp, NotFound)       -> Failed         []
  (Persisting, BookStored)    -> AddingCopies   [AddCopies]
  (AddingCopies, CopiesAdded) -> Completed      []
  (*, TransientError)         -> RetryQueued     []
  (*, PermanentError)         -> Failed         []
```

### 5.2 状态/效果分离

1. `FsmEngine::step(state,event)` 只返回 `next_state + effects`，无 I/O；
2. 平台在一个事务里写入 `next_state` 和 outbox；
3. `EffectExecutor` 按 outbox 顺序执行效果；
4. 效果成功后写入 `EffectDone` 事件，再触发下一步；
5. 效果可重试；重试不会回滚已成功的效果。

### 5.3 状态与事件（内存模式）

- 当前状态、FSM 事件、effect 游标都保存在内存 `JobScheduler`；
- SSE 事件写入内存环形缓冲，不写数据库；
- 进程重启后 Job 不存在，返回 `404 JOB_LOST`；
- 不承诺跨重启状态迁移或事件重放；
- 未来若引入持久化 JobStore，再新增 `agent_version`/`state_json` 兼容策略。

## 6. 表驱动注册

### 6.1 注册表

```rust
pub struct AgentCatalog {
    agents: HashMap<JobKind, Arc<dyn Agent>>,
}

impl AgentCatalog {
    pub fn build(entries: Vec<AgentRegistration>) -> Result<Self, CatalogError> {
        // 1. kind 唯一
        // 2. 每个 transition 的 from/to 都在状态表
        // 3. 每个 effects 名称都有 handler
        // 4. 终态没有出边
        // 5. payload_version 唯一/连续
        // 6. 资源键函数存在
    }
}
```

### 6.2 组合根表

`elib-server` 的 `agents/mod.rs` 维护一张显式表：

```rust
fn build_catalog(deps: &AgentDeps) -> Result<AgentCatalog, CatalogError> {
    AgentCatalog::build(vec![
        acquisition::registration(deps),
        export::registration(deps),
        import::registration(deps),
        maintenance::registration(deps),
    ])
}
```

采用**显式注册表**而非全局 `inventory`/隐藏扫描：

- 启动顺序、依赖注入、测试替换都可见；
- 漏注册在启动时失败，不会运行到一半才发现；
- Agent 表可以按许可证/部署裁剪。

### 6.3 启动校验

平台在打开 HTTP 之前完成：

- 注册表构建成功；
- FSM 表每个状态可达（从 initial 做图遍历）；
- 每个非终态都有出边；
- 终态无出边；
- 每个效果都有 handler；
- 每个 handler 的 timeout/retry 已配置；
- 所有 `JobKind` 都有 `ExecutionClass` 和并发上限；
- 失败直接退出并打印缺失项，不允许“运行时再发现”。

## 7. 统一调度平台

### 7.1 只有平台拥有 Worker

```rust
pub struct AgentPlatform {
    store: Arc<dyn JobStore>,
    catalog: Arc<AgentCatalog>,
    scheduler: Scheduler,
    pools: Vec<WorkerPool>,
    effects: EffectExecutor,
    shutdown: ShutdownCoordinator,
    metrics: PlatformMetrics,
}
```

业务模块拿不到 `AgentPlatform` 内部的队列或 spawn 权限；只能通过 `AgentPlatformHandle::submit(command)` 提交 Job。

### 7.2 Worker 池

| 池 | 默认 Worker | Agent | 并发上限 |
| --- | --- | --- | --- |
| Interactive | 2 | Acquisition | 2 |
| Batch | 1 | Export/Import | 1 |
| Maintenance | 1 | Backup/Prune | 1 |

- Worker 数固定；
- 同一池内多 Agent 共享 Worker；
- 每个 Agent 的 `max_in_flight` 由中央信号量/DB 资源键控制；
- 业务模块不能声明自己的池，只能引用已有 `ExecutionClass`。

### 7.3 调度算法

1. `submit`：写 `jobs`（queued），通知 Scheduler；
2. Worker 从 DB `claim`：
   ```sql
   ORDER BY priority DESC, available_at ASC, enqueue_seq ASC
   ```
3. `resource_key` 部分唯一索引保证互斥；
4. 同优先级按 `enqueue_seq`，避免饥饿；
5. 批处理池按权重轮询不同 kind，防止 Import 长期占用；
6. 失败/重试由平台写 `available_at`，Worker 不 `sleep`；
7. 队列满时 `submit` 返回 `QueueFull`，API 503。

### 7.4 公平与优先级

- P0 采编（用户等待）；
- P1 用户导出；
- P2 导入；
- P3 维护；
- 批处理池每执行 4 个 P2，至少执行 1 个 P3（可配置）；
- 同一 `resource_key` 只允许一个 active job。

## 8. Job 状态：内存 JobScheduler（当前版本）

### 8.1 当前决策

当前版本**不使用 `jobs` / `job_effects` / `job_events` 表**。

`JobScheduler` 在进程内维护：

```rust
struct JobScheduler {
    jobs: HashMap<JobId, Job>,
    queues: HashMap<ExecutionClass, BinaryHeap<QueuedJob>>,
    effects: HashMap<JobId, VecDeque<EffectInvocation>>,
    events: JobEventHub,
    completed: LruCache<JobId, JobResult>,
}
```

- Job 状态、FSM 状态、效果队列都在内存；
- Worker 从内存队列 claim，不需要 DB lease；
- 不需要 `lease_version` / fencing；
- `JobId` 只在进程生命周期内有效；
- 进程重启后所有未完成 Job 丢失；
- 已完成的最近结果只保留在内存 LRU 中，重启也丢失。

### 8.2 重启语义

```text
进程启动
  -> JobScheduler 为空
  -> 不存在恢复扫描
  -> 旧 Job ID 查询返回 404 JOB_LOST
```

- 前端提示“服务已重启，任务丢失，请重新提交”；
- MCP 工具返回 `JOB_LOST`；
- 不承诺跨重启 SSE 重放；
- 导入/导出中断后由用户重新提交；
- 采编依赖 ISBN 幂等，导入依赖行去重，导出依赖唯一文件名/覆盖策略。

### 8.3 为什么可以接受

- 借出/归还/保留走 Immediate Agent，不进入 Job；
- Durable 任务都可重新提交；
- 单机单进程，没有 HA 要求；
- 去掉 Job 表后减少 SQLite 写入和恢复复杂度。

### 8.4 不做的保证

- 崩溃恢复；
- 租约/fencing；
- 跨重启 Job 历史；
- 跨进程共享队列；
- 跨重启 SSE `Last-Event-ID`；
- 跨重启 Durable 幂等。

这些能力如果未来需要，必须新增 `SqliteJobStore` 适配器；当前不预留复杂度。

## 9. 效果执行器

- 效果状态、pending 队列都在内存；同一 job 串行；
- 每个效果有 `timeout`，超时视为可重试；
- 效果结束写 `done`，再推进 FSM；
- 效果返回：
  - `Done`：推进；
  - `Retryable`：按 `EffectSpec.retry` 退避；
  - `Terminal`：job failed；
  - `Cancelled`：停止后续效果；
- 效果处理器必须幂等；不允许在 handler 内自行 `sleep` 重试；
- CPU 密集效果通过平台的 blocking lane 执行，不直接 `spawn_blocking`。

## 10. 统一 API / MCP 接入

- HTTP handler 只做认证/DTO/`platform.submit()`；
- `AgentPlatformHandle` 暴露：
  ```rust
  submit(command) -> JobId
  get(job_id) -> JobView
  cancel(job_id)
  ```
- MCP 作为 `elib mcp`，只调用同一 `AgentPlatformHandle` 或 `elib serve` 的本地 API；
- 当前 `elib-mcp` 已改为本地 HTTP 客户端，使用 `Authorization: Bearer <ELIB_MCP_TOKEN>`；不再打开 SQLite/启动 Worker。
- **不允许** MCP 自己启动 Worker/连接池写数据库；
- 若 MCP 是独立进程，推荐让它代理到 `elib serve`，而不是再建一个平台。

### 10.1 借出/归还/保留：统一 Agent，不统一成持久化 Job

**不要维护两份业务代码。** 借出/归还/保留也注册为 Agent，但 `ExecutionMode::Immediate`：

```rust
AgentDescriptor {
    kind: JobKind::Borrow,
    execution_mode: ExecutionMode::Immediate,
    // 转移表、效果、超时、资源键仍然共用同一套 Agent 抽象
}
```

平台提供两个语义，但共用同一个 `Agent`/`FsmEngine`/effect handler：

```rust
// Immediate：请求内执行，返回最终结果；不写 jobs/outbox/lease
platform.execute(BorrowCommand { ... }).await?;

// Durable：写 jobs/outbox，Worker 池执行，返回 job id
platform.submit(ExportCommand { ... }).await?;
```

| 模式 | 适用 | 状态持久化 | 调度 | 返回值 |
| --- | --- | --- | --- | --- |
| `Immediate` | 借出/归还/保留、短账号写 | 否，仅内存 FSM | 请求内直接执行；共享 DbWriter | 同步最终结果 |
| `Durable` | 采编、导出、导入、备份 | 内存 Job/effect 队列；重启丢失 | 固定 Worker 池 | 202 + job id |

这样：

- 业务逻辑只有一份 Agent 定义；
- 状态转移表、效果处理器、超时、资源键全部复用；
- Immediate 只是同一个 `AgentKernel` 的“不持久化执行模式”，不是另一套 Command 实现；
- 借还保留不需要 202/轮询、租约和 outbox，不会因队列/Worker 排队变慢；
- 长任务仍统一进入 Durable AgentLane。

**判定标准**：本地、无外部 I/O、p95 < 100ms、需要立即返回业务冲突 → `Immediate`；有网络/文件/批量、可能 >1s、需要重试/恢复/进度 → `Durable`。

## 11. 固定线程与进程调度

```toml
[runtime]
worker_threads = 4
blocking_threads = 8
interactive_workers = 2
batch_workers = 1
maintenance_workers = 1
job_queue_capacity = 512
shutdown_grace_seconds = 30
```

- 一个 `tokio` runtime，线程数固定；
- 平台启动时校验 `pools.len()`/worker 数与配置一致；
- 业务模块不得调用 `tokio::spawn`/`thread::spawn`/`spawn_blocking`；
- CI/代码审查禁止这些调用出现在 `elib-agents`/`elib-api`/业务模块；只有 `elib-runtime` 可以 spawn；
- 进程信号、优雅停机、内存队列取消由平台统一处理。

## 12. 可观测性

- `agent_platform_workers{pool}`（固定值）；
- `jobs_queued{kind,priority}`、`jobs_running{kind}`；
- `job_state_transitions_total{kind,from,to}`；
- `effect_duration_seconds{effect}`、`effect_retries_total`；
- `job_lease_expired_total`；
- `worker_utilization{pool}`；
- 所有日志字段带 `job_id`/`state`/`effect`/`worker_id`；
- `/api/v1/ready` 检查注册表、DB writer、迁移和 Worker 存活。

## 13. 测试矩阵

| 测试 | 断言 |
| --- | --- |
| 注册表完整性 | 缺 effect/重复 kind/不可达状态/终态出边 → 启动失败 |
| FSM 表 | 每个合法转移；非法事件返回错误；终态不可再转移 |
| 幂等 | 同 idempotency key 只产生一个 job；效果重复执行结果一致 |
| 内存队列 | worker 崩溃/panic 后 job 重新入队；进程崩溃则全部丢失 |
| outbox | 效果执行前崩溃可重放；已 done 不重放 |
| 背压 | Durable 队列满返回 `QueueFull`/503；Immediate 不受队列影响 |
| 取消 | 取消后不执行后续效果 |
| 停机 | SIGTERM 后停止 claim、完成 grace、清理内存队列 |
| 线程 | 启动后线程/worker 数与配置一致 |
| 性能 | 5 万行导入、导出吞吐、采编 p95 |

## 14. 迁移阶段（在 M11 内细分）

1. **M11-01a**：`elib-jobs` 定义 `AgentDescriptor`/`TransitionRule`/`EffectSpec`/`JobKind`；
2. **M11-01b**：`AgentCatalog` + 启动校验 + 表驱动单测；
3. **M11-02**：`AgentPlatform` 固定线程/Worker，空 Agent 可启动；
4. **M11-03**：jobs/outbox/lease/SqliteJobStore；
5. **M11-04**：DbWriter 单写；
6. **M11-05**：ExportAgent 首个业务表；
7. **M11-06**：AcquisitionAgent；
8. **M11-07**：Import/Maintenance；
9. **M11-08**：单二进制和 MCP 代理。

## 15. 需要用户确认（历史记录）

> 本节为早期评审记录；当前最终基线见第 23 节。第 6/7 条已被内存 Job + SSE 决策覆盖。

以下问题会改变实现边界，建议先确认：

1. **长任务范围**：采编、导出、导入、维护是否都异步 Job？借出/归还是否保持同步？
2. **MCP 进程模型**：`elib mcp` 作为 `elib serve` 的本地客户端（共享同一平台/调度），还是允许独立进程各建平台？若要“统一调度”，推荐前者。
3. **“其他进程访问数据库”**：是要求一个独立 DB 服务进程（IPC），还是仅指同进程其他模块/独立 MCP 通过 `elib-db` 库访问？当前实现是库边界，不是跨进程 DB daemon。
4. **表驱动注册方式**：显式编译期注册表（推荐，启动校验）还是运行时插件/配置文件注册？
5. **固定线程默认值**：是否接受 `worker_threads=4, blocking=8, interactive=2, batch=1, maintenance=1`？是否允许配置覆盖但仍不自动扩缩容？
6. **持久化与一致性**：是否接受 outbox + 至少一次效果（幂等）语义？是否要求跨进程 exactly-once（成本高，不建议）？
7. **采编默认模式**：202 异步，还是保留 HTTP 等待 Job 完成的兼容模式？
8. **队列满行为**：503 + Retry-After，还是阻塞等待（不推荐）？

## 16. 用户确认结论评审（2026-12-13）

### 16.1 结论表

| # | 确认结论 | 评估 | 必要修正/补充 |
| --- | --- | --- | --- |
| 1 | 长任务范围按讨论 | 可接受 | Durable：采编、导出、导入、维护；Immediate：借出、归还、保留、短账号写 |
| 2 | MCP HTTP 接口收编到 elib server，内部用异步状态机 | 基本可接受，需澄清进程模型 | MCP 不应自己建平台；作为 `elib serve` 的本地客户端，工具调用映射到 HTTP Command/Job |
| 3 | elib-db 也用异步状态机并收编平台统一调度，Worker 间通信 | **不可按字面实施** | 改成平台持有的 `DbService` actor；生命周期可用 FSM，每条 SQL 不是 Job；事务句柄不能跨 Worker |
| 4 | 编译时显性注册 | 可接受 | 启动完整性校验 + 表驱动测试；feature/裁剪也要有独立注册表测试 |
| 5 | 4 / 8 / 2 / 1 / 1 | 有条件接受 | 固定启动值但允许配置覆盖；低核机器警告；SQLite 单写必须保留 |
| 6 | jobs + outbox + 至少一次幂等效果 | **已被内存模式覆盖** | 改为内存 JobScheduler；仅 command_idempotency 落 SQLite；重启丢任务 |
| 7 | 采编提交后轮询 Job | **已改为 SSE** | 202 + job_id + SSE；MCP 300s progress；不轮询 |
| 8 | 队列满 503 + Retry-After | 可接受 | 仅 Durable 队列；Immediate 不应因 Job 队列满被拒绝；保留每池预留容量 |

### 16.2 第 3 条为什么不能字面实施

如果每一条数据库操作都是一个 Agent/Job：

1. **事务无法成立**
   - 一个业务事务通常包含多条 SQL；拆成多个 Job 后，`BEGIN`/`COMMIT` 无法跨 Worker/Job 持有。
   - 要么每个 effect 只能单条 SQL，要么引入“事务 Job 持有所有语句”，等于把整个业务塞进一个 Job，失去拆分意义。

2. **读请求被无谓排队**
   - `GET /books` 也会变成 Job，需要入队、租约、状态机和 Worker；p95 显著变差。
   - 读操作没有长任务语义，不需要恢复/重试。

3. **嵌套调度/死锁风险**
   - Agent Worker 等待 DB Job，DB Worker 又可能需要平台调度；如果共享 Worker 池，很容易互相占满。
   - 即使使用独立 Db Worker，也会增加多一次队列延迟和取消传播复杂度。

4. **Job 状态与业务写入无法原子**
   - outbox 要求“状态转移 + 业务写入 + 效果入队”在同一事务；如果 DB 操作本身是 Job，就无法保持这个原子边界。

5. **无法保证顺序**
   - 同一 Job 的 effect 需要串行；DB 操作 Job 若并行执行，会破坏 Read-Your-Writes 和状态机顺序。

### 16.3 正确形态：平台持有的 DbService

```text
AgentPlatform
├─ AgentLane (jobs/outbox/worker)
├─ ImmediateLane (request-bound Agent)
└─ DbService (platform-owned actor)
   ├─ DbCommand (typed request/reply)
   ├─ read pool
   ├─ single write lane
   ├─ transaction handle
   └─ lifecycle FSM: Starting -> Migrating -> Ready -> Draining -> Closed
```

- `DbService` 是**基础设施服务**，不是业务 Agent；
- 生命周期可以用 FSM（启动/迁移/就绪/排空/关闭），但**单条 SQL 不是 Job**；
- Agent 通过 `DbClient` 异步请求/响应交互，事务句柄只在一次 effect/Command 内使用；
- Worker 间不直接随意通信；只通过平台定义的 typed command + oneshot reply；
- 所有 SQL 仍在 `elib-db`，符合“数据库访问模块”边界；
- DbService 的队列有界，满载返回 `DbBusy`，由上层映射 503/重试。

### 16.4 第 2 条：MCP 进程模型

推荐：

```text
elib serve  ── owns AgentPlatform + DbService + HTTP
    ▲
    │ local HTTP / Unix socket (service token)
    │
elib mcp    ── stdio protocol adapter only
```

- `elib mcp` 不打开数据库、不跑 Worker、不执行 FSM；
- MCP 工具调用映射到 HTTP：
  - 短操作 -> CommandLane；
  - 长操作 -> submit Job + 轮询/长轮询；
- 使用本地服务 token 或 loopback + IP 限制，不复用用户 Cookie/CSRF；
- 如果一定要独立进程直连 DB，则会出现第二个 DbService/平台，违背统一调度，不建议。

### 16.5 第 5 条：固定线程风险

4/8/2/1/1 在 4 核以上机器可用，但存在：

- 2 核机器上 4 个 tokio worker + 8 个 blocking 会过度订阅；
- SQLite 单写下，2 个 Interactive Worker 仍可能排队；
- 采编突发（连扫）会占满 Interactive 池，导出/导入等待。

建议：

- 默认值保持 4/8/2/1/1；
- 允许配置覆盖，但运行期不自动扩缩容；
- 启动时打印 effective 值，并在 `worker_threads > CPU` 时告警；
- 为 Immediate 保留独立执行容量，不与 Durable 争 Worker；
- 监控 `db_writer_queue_depth`、`interactive_queue_depth`、`jobs_queued`。

### 16.6 第 6/7/8 条的风险

- **至少一次**：effect 可能重复，必须给每个 effect 生成稳定幂等键；文件导出使用唯一输出名；Provider 查询可重复但无副作用。
- **轮询**：固定 250ms 会放大 API 负载；实现 `wait_seconds` 长轮询或 SSE；前端按指数退避。
- **503**：只针对 Durable 队列；Immediate 不应被 Job 队列满影响；`Retry-After` 建议 5–30s，并暴露队列指标。

## 17. Job 状态主动推送（SSE，不轮询）

### 17.1 选型：SSE 而不是 WebSocket（已确认）

推荐 **Server-Sent Events（SSE）** 作为 Job 状态的主动推送通道：

- 服务端到客户端的单向事件流足够；取消/提交仍走普通 POST；
- 浏览器原生 `EventSource` 自动重连、自动带 `Last-Event-ID`；
- 复用现有 Cookie 会话/HTTPS/同源，不需要新增协议握手；
- 比 WebSocket 简单，代理/HTTP/2 兼容性好，故障面小；
- 只有未来需要双向高频交互（如协同编辑）再引入 WebSocket。

### 17.2 API

```text
POST /api/v1/jobs/{kind}            -> 202 {job_id, events_url}
GET  /api/v1/jobs/{id}              -> 当前内存快照（断线兜底）
GET  /api/v1/jobs/{id}/events       -> SSE 事件流
POST /api/v1/jobs/{id}/cancel       -> 取消
```

SSE 事件：

```text
id: 42
event: job
data: {"job_id":"...","seq":42,"state":"Running","progress":{"current":120,"total":500},"result":null,"error":null}

id: 43
event: job
data: {"job_id":"...","seq":43,"state":"Succeeded","progress":{"current":500,"total":500},"result":{"download_url":"..."},"error":null}
```

- 终态事件后服务端关闭连接；
- 每条事件带单调递增 `seq`；
- `Last-Event-ID` 只用于**进程生命周期内**的短期重放；
- 初始连接先 GET 内存快照，再订阅实时事件；
- 进程重启后旧 Job 不存在，返回 `404 JOB_LOST`。

### 17.3 事件产生与内存重放

- Job 状态转移在内存 `JobScheduler` 中完成；
- 事件写入 `JobEventHub` 的有界环形缓冲（例如每 Job 256 条/全局 4096 条）；
- 不写 `job_events` 表；
- 不存在“提交后、发布前崩溃再重放”的持久化保证；
- 客户端重连时先 GET 内存快照；若 Job 已丢失，返回 404；
- `Last-Event-ID` 只能在进程存活且缓冲未淘汰时重放；
- 事件缓冲按 Job 完成/超时清理。

### 17.4 EventHub

```rust
pub struct JobEventHub {
    sender: tokio::sync::broadcast::Sender<JobEvent>,
    // 每个 Job 的有界环形缓冲；不持久化
    recent: Mutex<HashMap<JobId, VecDeque<JobEvent>>>,
}

pub struct JobEvent {
    pub job_id: JobId,
    pub seq: u64,
    pub state: JobState,
    pub progress: Option<Progress>,
    pub result: Option<serde_json::Value>,
    pub error: Option<JobErrorView>,
    pub occurred_at: DateTime<Utc>,
}
```

- 广播容量固定（例如 1024）；
- 慢客户端使用 `RecvError::Lagged` 时，服务端发送 `event: resync`，客户端立即 GET 快照并重连；
- 不允许 SSE 消费者阻塞 Worker；事件只做 clone 后 `try_send`/broadcast。

### 17.5 SSE 实现约束

- `Content-Type: text/event-stream`
- `Cache-Control: no-cache`
- `X-Accel-Buffering: no`（防 nginx 缓冲）
- 每 15 秒 `: keepalive`
- 单连接有最大生命周期（例如 30 分钟），到期客户端自动重连
- 每用户/每 IP 限制并发 SSE 连接数
- 终态后关闭；客户端不得无限保持死连接
- 认证复用 Cookie；作业可见性按创建者/权限标签校验
- MCP 内部客户端使用 Bearer service token，不复用用户 Cookie

### 17.6 MCP 不轮询

`elib mcp` 是本地 HTTP 客户端，不直接运行平台：

1. 调用 `POST /jobs/...` 获取 `job_id`；
2. 打开 `GET /jobs/{id}/events` SSE；
3. 把事件转换成 MCP `notifications/progress`（若客户端提供 `progressToken`）；
4. 终态时返回正常 MCP tool result；
5. 客户端取消时调用 `POST /jobs/{id}/cancel`；
6. MCP 工具调用设置最大等待时间 **5 分钟（300 秒）**，超时返回 `job_id` + `state` + `timed_out:true`，而不是无限挂起；
7. 超时**不自动取消** Job：工具返回后 Job 继续运行，调用方如需停止必须显式调用 `POST /jobs/{id}/cancel`；
8. 超时后 MCP 关闭 SSE 连接，避免占用；后续可通过 job 快照/重新订阅获取结果。

如果 MCP 客户端不支持 progress notification，仍然可以等待终态事件；**不需要轮询**。

MCP 工具调用的硬上限是 300 秒；导出/导入等可能超过 5 分钟的作业，工具会返回 `job_id`，由调用方用 SSE 继续跟踪或取消。

### 17.7 前端

- 提交 Job 后用 `EventSource` 连接 `events_url`；
- 事件按 `seq` 幂等应用，重复/乱序事件丢弃；
- `onerror` 不立即轮询：先 GET 快照，再按退避重连 SSE；
- 组件卸载/页面关闭时关闭 EventSource；
- Job 终态后关闭；
- 对多 Job 页面，可后续增加 `GET /api/v1/events` 聚合流，首版先每 Job 一条流。

### 17.8 测试

- 提交后只靠 SSE 收到 Running → Succeeded，不产生轮询请求；
- SSE 断线后，进程存活时 `Last-Event-ID` 可从内存缓冲重放；
- 重复事件被客户端按 seq 去重；
- 慢客户端 Lagged 触发 resync，不阻塞 Worker；
- 事务回滚不产生事件；
- 进程重启后旧 Job 返回 `JOB_LOST`，不承诺事件重放；
- MCP 收到 progress notification 并最终返回 tool result；
- SSE 连接在终态后关闭；心跳可观测。

## 18. 方案复审：遗漏与隐患（2026-12-13）

总体方向可行，但以下问题必须在实现前定案；否则会在生产中出现事务不原子、重复执行或越权。

### 18.1 高优先级（必须先解决）

#### H1. Immediate 命令没有固定并发闸门

- 问题：Immediate 不走 Worker 队列，但 HTTP handler 数量不受固定线程数限制；突发请求会同时压 DbWriter，反而拖慢主场景。
- 风险：SQLite 写队列暴涨、`busy_timeout`、p95 抖动。
- 方案：
  - `ImmediateGate` 固定许可（例如 4/8）由平台持有；
  - 超过许可的请求排队但设置短超时，超时返回 503/429；
  - DbWriter 队列按优先级排序：Immediate > Durable effect；
  - 监控 `immediate_inflight`、`immediate_wait_ms`。

#### H2. 没有单实例锁，两个 serve 会同时调度

- 问题：两个 `elib serve` 会各自启动内存 JobScheduler/Worker/DbService；内存队列无法跨进程协调。
- 风险：重复执行、资源键冲突、迁移竞争、SSE 事件重复。
- 方案：
  - 启动时获取 OS 文件锁（如 `data/elib.lock`）；拿不到锁直接退出；
  - `elib admin` CLI 不启动平台，但要与 serve 协调迁移/写锁；
  - MCP 只代理，不开 DB。

#### H3. DbService actor 还缺少“事务句柄”接口

- 问题：当前 `elib-db` Repository 各自从 pool 取连接；effect 内多条 SQL 无法原子执行。
- 风险：job 状态与业务写入分离；outbox 状态不一致。
- 方案：
  - `DbClient::begin_write()` 返回 `DbTransaction`；
  - Repository 方法接受 `&mut DbTransaction` 或在 transaction 上执行；
  - 一个 effect 只能持有一个事务，禁止跨 effect/跨 Worker；
  - 事务内禁止外部 I/O 和 `spawn_blocking`；
  - 读写分离：读使用 read pool，写使用单写 lane。

#### H4. 租约 fencing（仅未来持久化模式适用；当前内存模式不需要）

- 当前内存模式：单进程内 claim 由 Mutex/mpsc 保证，不存在跨 Worker 租约，因此不需要 fencing。
- 如果未来引入 `SqliteJobStore` 持久化模式，必须补：
  - `jobs.lease_version`（单调递增）；
  - claim 返回 `(job, lease_version)`；
  - 所有 heartbeat/complete/retry/fail 更新都带 `WHERE lease_version = ? AND worker_id = ?`；
  - 旧 worker 更新 0 行必须放弃结果；
  - 效果幂等键包含 `job_id + effect_seq`，仍可重放。

#### H5. Immediate 命令缺少幂等语义

- 问题：借出/归还/保留是主场景；HTTP 超时后客户端重试可能重复借出/重复归还。
- 风险：重复借阅、重复释放、用户投诉。
- 方案：
  - 所有 Immediate 写接口强制 `Idempotency-Key`；
  - 平台维护 `command_idempotency` 表（或复用 jobs 的唯一键）；
  - 短 TTL（如 24h）；同 key 返回首次结果；
  - 借出/归还的业务唯一约束作为第二道防线。

### 18.2 中优先级（实现时补齐）

#### M1. Agent 版本与在途 Job

- 发布新代码后，旧 job 的 `state_json` 可能不再匹配新转移表。
- 方案：`jobs.agent_version`；注册表保留至少一个旧版本（或明确 TTL/迁移）；不支持版本进入 `failed(UNSUPPORTED_VERSION)`，不得静默执行。

#### M2. SSE 重放的竞态

- 先查历史事件再订阅实时流，中间可能漏事件。
- 方案：先订阅（缓存）→ GET 内存快照 → 按 `seq` 去重合并；重启后 Job 不存在，返回 404。
- 事件保留期（例如 7 天）与清理任务必须实现。

#### M3. SSE 连接与隐私

- 每 Job 一条长连接可能触发浏览器/代理连接上限；
- Job 事件可能含书名、借阅人、下载 token。
- 方案：连接数/时长限制；job 可见性按创建者+标签校验；结果下载使用短期 token；日志不打印敏感 payload。

#### M4. MCP service token 与审计

- MCP 是本地 HTTP 客户端，必须解决“以谁的身份提交 Job”。
- 方案：
  - 专用 service principal（只授予书目/Job 权限）；
  - Bearer token 放 header，不入 URL；
  - 只监听 loopback / Unix socket；
  - Job 记录 `actor=service:mcp`，审计可追溯；
  - token 轮换与最小权限。

#### M5. Worker panic 与 supervisor

- 固定 Worker 如果 panic，池会少一个消费者；不能靠“进程还活着”。
- 方案：
  - `JoinSet`/supervisor 捕获 `JoinError`；
  - 记录 `worker_restart_total`；
  - 连续 panic 触发 readiness 失败/进程退出，由 systemd/launchd 重启；
  - Job 回到内存 queued；进程崩溃则直接丢失。

#### M6. blocking_threads 是上限，不是预创建

- `tokio::max_blocking_threads` 只限制上限，线程按需创建；若要求“固定线程”，需要明确“固定上限 + 首次按需”。
- 方案：启动日志说明；如必须固定，使用固定大小阻塞执行器（独立线程池）并在启动时创建。

#### M7. DbService 与 CLI 的迁移竞争

- `elib admin` 与 `elib serve` 同时打开 DB 可能竞争迁移。
- 方案：迁移只在单实例锁内执行；CLI 检测 serve 锁或使用只读/短事务；
- 生产发布顺序：停 serve → 迁移/备份 → 启动新版本。

#### M8. 优先级反转

- Immediate 的 DB 写可能排在批量导入的 effect 后面。
- 方案：DbWriter 队列分优先级；Immediate 保留配额；批量 effect 单批限流。

### 18.3 低优先级

- 事件/Job 历史保留与清理；
- 队列深度、Worker 利用率、SSE 连接数指标；
- 多客户端 SSE 测试；
- 取消传播（HTTP → MCP → Job）；
- 备份与 Job 运行并发；
- 结果文件生命周期和下载 token 过期；
- 审计日志写入（当前尚未实现）。

### 18.4 复审结论

- 架构方向不变；
- **H1–H5 必须在 M11 前三个迭代内完成**；
- M1–M8 在对应 Agent/SSE/MCP 实现时完成；
- 当前仍处于设计阶段，不应开始写业务 Agent 代码，先把平台骨架与 DbService 事务接口定稳。

## 19. H3：DbService 事务接口的落地方案

### 19.1 结论

**采用“闭包作用域事务”，不允许事务句柄逃逸到 Agent/Worker 外部。**

推荐 API：

```rust
db.write_transaction(|tx| async move {
    let book = book_repo.find_by_id(tx, book_id).await?;
    let loan = loan_repo.create(tx, &loan).await?;
    job_store.mark_effect_done(tx, job_id, effect_seq).await?;
    Ok(loan)
})
.await?;
```

原则：

- 事务在 `DbService` 的单一写线程/任务内打开和提交；
- 闭包内可以使用 `DbTransaction`，但不能把 `DbTransaction` 返回出去；
- 一个 effect / Immediate Command 只能持有一个事务；
- 事务内禁止外部 HTTP、文件、`spawn_blocking`；
- 事务内禁止 `sleep`、等待其它 Job、向平台提交新 Job；
- 事务超时由平台统一控制，超时后回滚并返回 `DbTimeout`。

### 19.2 对外接口

```rust
pub struct DbClient { /* handle */ }

impl DbClient {
    pub async fn read<T, F, Fut>(&self, f: F) -> Result<T, DbError>
    where
        F: FnOnce(&DbRead) -> Fut,
        Fut: Future<Output = Result<T, DbError>>;

    pub async fn write_transaction<T, F, Fut>(&self, f: F) -> Result<T, DbError>
    where
        F: FnOnce(&mut DbTransaction) -> Fut,
        Fut: Future<Output = Result<T, DbError>>;
}

pub struct DbTransaction { /* 只在闭包内有效 */ }

impl DbTransaction {
    pub async fn execute(&mut self, query: Query) -> Result<SqliteQueryResult, DbError>;
    pub async fn fetch_optional(...);
    pub async fn fetch_all(...);
    pub async fn commit(self) -> Result<(), DbError>;
}
```

- `DbTransaction` 不实现 `Clone`，生命周期限于闭包；
- Repository 方法签名改为接受 `&mut DbTransaction`；
- 读方法接受 `&DbRead`，不拿写事务；
- 平台、Agent、Repository 都不能拿到 `SqlitePool`。

### 19.3 DbService 内部

```text
DbService actor
  ├─ read requests  -> read pool（可并发）
  └─ write requests -> 单写任务（mpsc 有界队列）
       ├─ BEGIN IMMEDIATE
       ├─ execute closure
       ├─ COMMIT / ROLLBACK
       └─ oneshot reply
```

- 写请求带优先级：Immediate > Durable effect > maintenance；
- 队列有界，满时返回 `DbBusy`；
- 写任务固定一个，不允许并发写事务；
- 事务失败自动回滚；
- 事务提交后才向调用方返回；
- 发送方取消时，DbService 在下一个语句前检查 cancellation，并回滚。

### 19.4 与 Agent/outbox 的结合

Durable effect：

```text
1. FSM 产生 next_state + effects（全部在内存）
2. 平台把 next_state/effects 写入内存 JobScheduler；不发 DB job 表
3. 发布内存 SSE 事件
4. effect 执行：
   - 纯 DB effect：db.write_transaction(|tx| ...)
   - 外部 effect：先执行外部 I/O，成功后在内存标记 done
5. 不把外部 I/O 和 DB 写入放进同一个事务
```

`EffectSpec` 增加：

```rust
pub enum EffectAccess {
    Transactional, // 必须在 DbTransaction 内执行
    External,      // 不得持有事务，成功后单独提交 effect 状态
}
```

启动校验：`Transactional` handler 不能调用 `DbClient::write_transaction`（会嵌套），只能使用传入的 `tx`。

### 19.5 需要改动的现有 Repository

- `BookRepository`、`LoanRepository`、`ReservationRepository`、`UserRepository`、`SessionRepository`、`JobStore` 的写方法接受 `&mut DbTransaction`；
- 读方法接受 `&DbRead`（或内部 `read`）；
- `Database` 不再暴露 `pool()` 给任何调用方；
- 现有 `elib-db` 的 Repository 是同一 crate 内实现，改造成本可控；
- 迁移顺序：先加 `DbClient`/`DbTransaction` 包装，再逐个仓储迁移，最后删除 pool 暴露。

## 20. H5：Immediate 命令幂等建议

### 20.1 结论

**所有 Immediate 写接口必须强制 `Idempotency-Key`。**

适用：

- `POST /loans` 借出
- `POST /loans/{id}/return` 归还
- `POST /reservations` 保留
- `POST /reservations/{id}/release` 释放
- 账号创建/修改/重置密码等短写操作

### 20.2 表设计

```sql
CREATE TABLE command_idempotency (
  actor_id TEXT NOT NULL,
  idempotency_key TEXT NOT NULL,
  endpoint TEXT NOT NULL,
  request_hash TEXT NOT NULL,
  status TEXT NOT NULL,          -- completed / failed
  response_status INTEGER,
  response_json TEXT,
  created_at TEXT NOT NULL,
  expires_at TEXT NOT NULL,
  PRIMARY KEY (actor_id, idempotency_key)
);
```

- 同一 actor + key 唯一；
- `request_hash` 防止同 key 不同请求体；
- `response_json` 保存首次响应；
- TTL 24h，后台清理；
- 失败也记录，避免同一 key 反复执行（是否需要按错误类型重试需明确）。

### 20.3 执行流程

```text
BEGIN IMMEDIATE
  INSERT command_idempotency (actor,key,... status='completed' placeholder)
    ON CONFLICT:
      - 已存在且 request_hash 相同 -> 返回 response_json
      - 已存在且 hash 不同 -> 409 IDEMPOTENCY_CONFLICT
  execute business write (loan/return/reservation)
  UPDATE command_idempotency SET status='completed', response=...
COMMIT
```

- 业务写和幂等记录在**同一事务**；失败则整体回滚，重试可以重新执行；
- 并发同 key：SQLite 单写事务串行化，后到者等待并读已完成结果；
- 不允许先提交业务再写幂等记录，否则会重复；
- 响应序列化只存必要字段，不存密码/敏感 token。

### 20.4 客户端约定

- 每次用户动作生成一个 UUID 作为 `Idempotency-Key`；
- 网络重试/超时重试复用同一 key；
- 用户重新点击视为新动作，生成新 key；
- 前端按钮在请求未完成时禁用，但后端仍必须兜底；
- 移动端/管理端/ MCP 都遵守。

### 20.5 测试

- 同 key 同 body 并发两次，只产生一次借出；
- 同 key 不同 body 返回 409；
- 业务失败后重试同 key 可以重新执行（如果失败未写记录）；
- 成功响应丢失后重试返回首次结果；
- 过期 key 清理后可重新使用（按产品定义）。

## 21. H1/H2/H4 的确认状态

### H1 固定 Immediate/Durable 并发

配置增加：

```toml
[runtime]
worker_threads = 4
blocking_threads = 8
immediate_workers = 2          # 独立 Worker，Durable 不得占用
immediate_max_inflight = 4
batch_workers = 1
maintenance_workers = 1
db_writer_priority = "immediate_first"
```

- Immediate 池和 Durable 池是两个独立队列/Worker 集合；
- Immediate 的 Worker 永远不被 Durable Job 占用；
- DbWriter 对 Immediate 写优先；
- 队列满仅影响 Durable，Immediate 有自己的闸门。

### H2 单实例锁（已确认）

- 启动时 `data/elib.lock` OS 排他锁；
- 锁随进程退出自动释放；
- 拿不到锁立即退出，不自动删除锁；
- `elib admin` 不启动平台，但要检测锁，避免与 serve 迁移竞争；
- MCP 只代理，不打开 DB。

### H4 租约 fencing（仅未来持久化模式）

- `jobs.lease_version` 单调递增；
- 所有状态更新带 `lease_version + worker_id` 条件；
- 旧 worker 更新 0 行必须丢弃结果；
- effect 幂等键 `job_id + effect_seq`；
- 增加 `lease_expired_total` 指标。

## 21. command_idempotency 的两阶段实施

### 21.1 结论

按“SQLite 先行、缓存后置”推进：

| 阶段 | 实现 | 是否保证幂等 |
| --- | --- | --- |
| Phase 1（当前版本） | 仅 SQLite `command_idempotency`，业务写与记录同事务 | ✅ |
| Phase 2（后续 Backlog） | 内存缓存已完成响应 + SQLite write-through | ✅ |
| Phase 3（不采用） | 异步 write-behind 用于命令幂等 | ❌ |

**Phase 2 不能改变 Phase 1 的持久化语义。**

### 21.2 Phase 1：SQLite 同事务

```text
BEGIN IMMEDIATE
  INSERT command_idempotency ...
  execute business write
  UPDATE command_idempotency response
COMMIT
```

- 记录与业务写同事务；
- commit 后才返回 HTTP 响应；
- 进程重启后仍可重放；
- 无需缓存，逻辑最简单；
- 每次 Immediate 命令会多一次表写入，但换取正确性。

### 21.3 Phase 2：内存缓存 + write-through

允许缓存：

- `(actor_id, idempotency_key)`；
- `request_hash`；
- 已完成响应；
- TTL。

流程：

```text
1. 先查内存缓存
   - hit + hash 相同 -> 直接返回首次响应
   - hit + hash 不同 -> 409
2. miss -> 查 SQLite
3. 执行业务 + 幂等记录（同事务）
4. commit 成功后写入缓存
5. 返回响应
```

关键：

- **先 commit，再写 cache**；不能先写 cache 再异步 commit；
- cache 只是读加速，不是事实源；
- cache miss 可以从 SQLite 恢复；
- 单实例内用 per-key singleflight，防止同 key 并发穿透；
- cache TTL 必须小于等于 DB TTL；
- 重启后 cache 为空，从 SQLite 重建即可。

### 21.4 什么是安全的“异步 DB 写入”

安全形态：

```text
HTTP handler
  -> submit DbCommand 到 DbService 队列
  -> DbService 在单写 lane 执行事务
  -> 事务 commit
  -> oneshot 返回结果
  -> HTTP 返回
```

这是“异步执行 + 同步确认”，可以释放调用线程的阻塞，但**不减少一次持久化写入**。

不安全形态：

```text
HTTP handler
  -> 更新内存缓存
  -> 返回 200
  -> 后台异步写 SQLite
```

崩溃窗口：

- 业务可能已经提交，但幂等记录未落库；
- 客户端重试时缓存已丢，SQLite 查不到；
- 借出/归还可能重复执行。

因此 **write-behind 不能用于 command_idempotency 的正确性路径**。

### 21.5 如果要减少 IO，正确方向

1. **缓存读**：已完成 key 的响应命中内存，避免重复查 SQLite；
2. **singleflight**：同 key 并发只执行一次；
3. **短 TTL + 定期清理**：避免表无限增长；
4. **复用 DbService 单写队列**：合并提交、减少锁竞争，但不能跳过 commit；
5. **测量收益**：先看 `command_idempotency` 写入占比，再决定是否值得缓存；
6. 不要把异步 write-behind 当成“减少 IO 又不丢数据”的银弹。

### 21.6 当前版本范围

当前版本只实现 Phase 1：

- 建 `command_idempotency` 表；
- `Idempotency-Key` 强制校验；
- 业务写与幂等记录同事务；
- 同 key 重放首次响应；
- 409 冲突；
- 24h TTL，暂不做缓存；
- 不做内存缓存、不做异步 write-behind；
- Phase 2 等 IO/性能数据出来后再做。

### 21.7 风险

- 缓存与 DB 不一致时，DB 永远是权威；
- 多进程部署时本地缓存不共享，SQLite 唯一键仍是最终防线；
- `response_json` 可能含敏感数据，缓存和 DB 都要有 TTL/访问控制；
- 缓存淘汰/重启不能影响已提交业务，只能回退到 DB 查询。

## 22. 关于“先返回成功、后异步落库”的明确评估

### 22.1 结论

该方案**不适用于借出/归还/保留**的 command_idempotency。

它只能作为：

- 非关键统计/审计的 write-behind；
- 可接受重复的旁路缓存；
- best-effort 去重。

不能作为主场景的幂等事实源。

### 22.2 失败窗口

```text
1. 业务写 loan 已提交
2. HTTP 返回 200 成功
3. 把 idempotency 记录放入内存缓存
4. 异步写 SQLite（尚未完成）
   -> 进程崩溃 / 队列丢失 / DB 写入失败
5. 客户端超时重试同一 Idempotency-Key
6. 内存缓存为空，SQLite 没有记录
7. 再次执行借出/保留
```

结果：

- 借出可能多出一册；
- 保留可能重复；
- 归还可能重复（通常会被状态约束挡住，但会返回错误而非首次成功）；
- 账号操作可能重复尝试。

### 22.3 内存数据库缓存的边界

即使使用独立的内存数据库（Redis 等）：

- 进程/缓存重启会丢失；
- 缓存持久化（RDB/AOF）不是同步事务，仍有窗口；
- 引入网络跳转和新的故障域；
- 业务写与缓存写仍然不是同一事务；
- 不能保证“业务提交”和“幂等记录提交”原子。

因此它不能替代 SQLite 同事务记录。

### 22.4 如果一定要 write-behind

必须明确降级承诺：

- 不保证跨重启幂等；
- 不保证崩溃窗口不重复；
- 需要业务侧额外唯一约束/对账；
- 借出/归还/保留必须接受重复风险；
- 需要补偿/人工对账流程。

这不可以作为默认实现。

### 22.5 推荐做法

1. **Phase 1 保持 SQLite 同事务**；
2. Phase 2 只做**已完成响应的读缓存**（write-through）；
3. 使用 DbService 异步执行、但响应等待 commit；
4. 如果延迟仍高，先测量：
   - `command_idempotency` 插入耗时；
   - 业务事务耗时；
   - SQLite WAL/checkpoint；
   - DbWriter 队列等待；
5. 再决定优化点，不能用牺牲正确性换 IO。

**最终决策：借出/归还/保留的 command_idempotency 不得使用 write-behind。**


## 23. 当前版本实现基线（2026-12-13 确认）

### 23.1 已确认

- Job 状态由内存 `JobScheduler` 管理；重启丢任务，接受；
- 借出/归还/保留 = Immediate Agent；
- `DbTransaction` 只在闭包内有效；
- `command_idempotency` 当前只落 SQLite，不缓存、不 write-behind；
- MCP 是 `elib serve` 的本地 HTTP 客户端，使用专用 service principal；
- SSE 主动推送 Job 状态；
- Job 持久化/lease/fencing/跨重启重放**不在当前版本**。

### 23.2 固定并发

```toml
[runtime]
worker_threads = 4
blocking_threads = 8          # 启动时预创建独立线程池，不是 tokio 上限
immediate_workers = 2         # 独立，Durable 永不得占用
immediate_max_inflight = 4
batch_workers = 1
maintenance_workers = 1
job_queue_capacity = 512
```

- Immediate 与 Durable 使用独立队列、独立 Worker；
- Durable 队列满只影响 Durable，Immediate 不受影响；
- `blocking_threads` 是预创建的 OS 线程池；CPU 密集任务只能进入该池；
- 默认值固定，允许配置覆盖，但不自动扩缩容；
- MacBook 当前配置先以 4/8/2/1/1 跑起来；低核机器通过配置调低。

### 23.3 内存 Job 语义

```text
Job 提交 -> 内存队列 -> 内存 claim -> 内存状态机 -> 内存 effect 队列 -> 完成
进程重启 -> 全部丢失 -> 404 JOB_LOST
```

- 不创建 jobs/job_effects/job_events 表；
- 不实现 lease/fencing；
- 不实现跨重启恢复；
- 最近完成结果只保留内存 LRU；
- SSE 只做进程内短期重放。

### 23.4 剩余后续项

- Phase 2 command_idempotency 内存缓存（Backlog）；
- 如需持久化 Job，另立 ADR 和 `SqliteJobStore` 适配器；
- Agent 版本兼容、跨重启 SSE、跨进程 Job 共享均不在当前版本。

## 24. 第一版实现状态（2026-12-13）

### 24.1 已实现

- 新增 `elib-jobs`：Job/FSM/AgentDescriptor/Registry 契约与表驱动校验；
- 新增 `elib-runtime`：内存 `JobScheduler`、固定 Immediate/Batch/Maintenance Worker、优先级队列、取消、SSE 事件广播；
- 新增 `elib-agents`：`ExportAgent`，表驱动单步 FSM；
- `elib-server` 启动时创建 Agent 平台，`ApiState` 注入 `JobService`；
- API：
  - `POST /api/v1/jobs/export` -> 202；
  - `GET /api/v1/jobs/{id}`；
  - `GET /api/v1/jobs/{id}/events` SSE（snapshot + job 事件）；
  - `GET /api/v1/jobs/{id}/download`；
- 管理端“导出 Excel”改为提交 Job + SSE 等待 + 下载产物；
- 单元测试覆盖 FSM 校验、运行时提交/成功/取消、Immediate 不走 Job。

### 24.2 第一版未实现

- 借出/归还/保留已包装成 `ExecutionMode::Immediate` Agent，并接入 `AgentPlatform::execute_immediate`；
- `command_idempotency` 已落库（Phase 1，仅成功响应）；
- MCP 尚未改为 `elib serve` 本地客户端；
- DbService actor（单实例锁/Immediate 闸门/DbTransaction/命令幂等/blocking 预创建/自定义 RuntimeBuilder 已完成）；
- Job/SSE 产物只存在内存，重启丢失；
- `elib mcp` 仍是独立 binary，未迁移。

### 24.3 验证方式

```bash
cargo test --workspace
pnpm typecheck
pnpm build:web
```

手工：

```bash
# 以 librarian/book_manager 登录后
curl -k -b cookie -H "X-CSRF-Token: ..." -X POST \
  https://127.0.0.1:8443/api/v1/jobs/export
# 返回 job_id 后可 GET /events 或 /download
```

### 24.4 下一步

1. 单实例锁 + Immediate 闸门；
2. `command_idempotency` 迁移与借还保留接入；
3. MCP -> local HTTP client；
4. blocking 预创建池与 RuntimeBuilder；
5. Acquisition/Import Agent。


## 26. 预创建 blocking 线程池（2026-12-13）

- `BlockingPool::new(blocking_threads)` 启动时创建固定 OS 线程；
- Excel 生成通过 `BlockingPool::run` 执行，不占 tokio worker；
- 单任务 panic 由 `catch_unwind` 隔离，线程不丢失；
- `worker_threads`/`max_blocking_threads` 已由自定义 Tokio RuntimeBuilder 应用；启动日志打印 effective 值。

## 25. Immediate 命令幂等实现（2026-12-13）

### 25.1 已实现

- 新增迁移 `0008_command_idempotency.sql`；
- `elib-app::ImmediateCommands` 端口；
- `elib-db::SqliteImmediateCommands`：
  - `Database::write_transaction` 闭包事务；
  - 借出/归还/保留/释放与幂等记录同事务；
  - 同 key 同 body 重放首次响应；
  - 同 key 不同 body -> `IDEMPOTENCY_CONFLICT`；
  - 失败事务回滚，不写成功响应；
  - 24h TTL，claim 时清理过期记录。
- API 四个写接口强制 `Idempotency-Key`；
- 前端 `borrowBook` / `returnLoan` / `reserveBook` / `releaseReservation` 自动生成 key。

### 25.2 运行时加固

- `data/elib.lock` 已实现：`serve` 和 `admin` 启动时取 OS 排他锁；第二个进程立即退出；
- Immediate 短事务有 `ImmediateGate`：默认上限 `immediate_max_inflight=4`，拿不到许可 250ms 后返回 503 `COMMAND_BUSY`；
- `keep` 说明：锁文件常驻，锁随进程退出释放，不按 PID 删除。

### 25.3 Immediate Agent 已接入

- `elib-agents` 新增 Borrow/Return/Reserve/Release 四个 `ExecutionMode::Immediate` Agent；
- API 不再直接调用 `commands`，统一走 `JobService::execute_immediate`；
- Agent 包装 `ImmediateCommands`，业务错误映射为 `AgentError::Business`；
- `AgentPlatform` 执行同一套 descriptor/effect，不创建 Job；
- API 仍保留 `ImmediateGate` 与命令幂等。

### 25.4 写优先级

- `Database` 增加 `WriteGate`：同一时刻只允许一个写事务；
- `WritePriority::Immediate` 优先于 `WritePriority::Durable`；
- Immediate 命令使用 `write_transaction_with_priority(Immediate, ...)`；
- 普通 Repository 写仍走默认 `Durable`，后续再统一接入。

### 25.5 尚未完成

- 旧 Repository 全部改走 `write_transaction`；
- 幂等表后台清理任务；
- MCP 调用方必须遵守 Idempotency-Key（后续接入）。

### 25.6 验证

```text
borrow 同 key 两次 -> 同一 loan id，loans 只有一行
同 key 不同 body -> 409 IDEMPOTENCY_CONFLICT
return 重放 -> 首次 returned 结果
reserve/release 重放 -> 首次结果
缺 key -> 400 IDEMPOTENCY_KEY_REQUIRED
```


## 27. 运行时收尾（2026-12-14）

- Job 完成记录 LRU：`runtime.completed_job_limit` 默认 128；移除旧 Job 同时删除 artifact；
- `command_idempotency` 启动时清理过期记录；
- SSE 全局连接上限 `runtime.sse_max_connections` 默认 64，满时 503 `SSE_BUSY`；
- 新增 `scripts/systemd/elib.service` 与安装说明，支持用户级 systemd 和 `ELIB_MCP_TOKEN` 环境文件；Linux 192.168.1.25 已安装并启用 `elib.service`（linger=yes）。


## 28. SSE 重放、readiness 与 metrics（2026-12-15）

- 每个 Job 在内存保留最近 256 条事件；`subscribe(id, Last-Event-ID)` 返回 replay + live；
- API SSE 支持 `Last-Event-ID` 请求头；无重放时先发 snapshot；
- `/api/v1/ready` 检查数据库 `SELECT 1` 和 JobService 可用；
- `/api/v1/metrics`（需 CanQuery）返回 JobStats：queued/running/completed_cached；
- 进程重启后 Job/事件仍丢失（已接受的内存模式）。


## 29. DbActor 与 Repository 事务化（2026-12-15）

- `Database` 内部改为独立 `DbActor` 任务：mpsc 双优先级（Immediate/Durable）+ oneshot；
- 写事务在 actor 内 begin/commit/rollback，类型通过 `Any` 返回，错误支持 `E: From<DbError>`；
- `write_transaction` API 保持不变；Immediate 命令使用 Immediate 通道；
- Book/User/Session/Loan/Reservation/MetadataCache 的所有写方法已改走 `write_transaction`；
- 读仍走 `pool`；不再使用 `WriteGate`。


## 30. MCP progress 与最终收尾（2026-12-15）

- `elib-mcp` 支持 tools/call 的 `_meta.progressToken`；
- `create_book_from_isbn` / `add_book_copies` 按步骤发送 `notifications/progress`；
- MCP 工具仍全部是同步 HTTP，未新增 Job 工具；
- 远程服务器需拉取最新代码并重建 release；systemd 服务已就绪。


## 31. Go 压测与 SSE 修复（2026-12-15）

- 新增 `tools/loadtest`：Go 标准库并发压测，读/写/导出/混合场景，记录 p50/p95/p99 与错误分类，并收集 systemd 日志；
- 压测发现 SSE 事件为全局广播，导致订阅者收到其他 Job 的终态；已按 `job_id` 过滤，导出下载 404 从 21/951 降为 0；
- `AuthService` 每请求多次 DB 读，SQLite 读连接池由 5 提升到可配置 16，读压测 3258→6092 RPS、p95 41.35→3.52ms；
- 5 万册完整基准仍待按 M10-01 补齐。


## 32. 百万册递增压测（2026-12-18）

- 测试库扩到 1,000,000 本、999,994 标签、DB 473MB；
- `read` 并发 16→4096 全部成功，吞吐平台约 4.5k RPS；
- 8192 并发下 `/books` 16,004 次 5s 客户端超时；服务端无 5xx，SQLx 连接池 slow acquire 16,252 条；
- 过载保护方案：请求超时/在途队列上限/503 或 429、按页查询 active loans、空关键词专用 list_recent、鉴权缓存；
- 写/导入/导出的百万册容量仍未测。


## 33. 流控方案（2026-12-18，设计稿）

- 详见 `docs/FLOW_CONTROL_DESIGN.md`；
- HTTP 层不排队：读请求获得许可否则 429，命令保留 250ms 有界等待；
- 建议默认：全局 128、read 64、/books 32、search 8、command 4、export 挂起 32、SSE 64；
- DB 读池 acquire timeout 500～750ms；DbActor 写队列有界并返回 503；
- 目标：8192 并发不再出现 5s 客户端超时，而是快速 429/503；health/ready 保持可用；
- **尚未实施**，先做 Phase 0 观测与 Phase 1 读保护。


## 34. 流控 Phase 1 落地（2026-12-18）

- `flow.rs`：global 128、read 64、路由预算、per-IP 64、per-user 64；读快速 429，处理超时 503；
- HTTP/HTTPS 注入 ConnectInfo，per-IP 使用真实对端地址；认证中间件注入 Context，AuthUser 复用；
- `/metrics` 增加 flow 统计；100 万册 64 并发 0 错误、p95 40.98ms；128 并发 42,471 个快速 429，health/ready 0 错误；
- 后续：QPS 令牌桶、DB acquire timeout、Provider 熔断、Job/SSE 用户级限额。


## 35. 流控 Phase 2/3 落地（2026-12-18）

- QPS 令牌桶、登录 IP 限流、MCP 8/60、SSE 8/16、导出挂起 32/每用户 2；
- Provider 保护层：4 并发、5s 超时、5 次连续失败熔断 30s；
- 自适应读预算（AIMD 风格）实现，`adaptive_enabled` 默认关闭；
- 100 万册 64 并发 0 错误；128 并发快速 429；91 个 Rust 测试。