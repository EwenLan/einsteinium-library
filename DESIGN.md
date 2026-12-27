# DESIGN.md — 系统结构与算法设计

> 版本：0.9 · 2026-12-13 · 对应 `AGENTS.md` v0.12
> 本文描述**目标架构**；扫码、书目录入、多权限标签与多册计数借还已实现（见 `TASKS.md` 的初始功能纵切片），v1 完整业务尚未实现。

## 1. 目标与非目标

### 1.1 目标

- 单机自包含：管理员 Mac 上启动一个 Rust 进程，浏览器打开管理端，手机连同一 Wi-Fi 打开扫码端。
- 支撑 5 万册馆藏、数千借阅人、每年数万次流通，长期运行不退化。
- 工程级：分层清晰、契约优先、迁移可回滚（逻辑上）、有测试与 CI、可观测、可备份恢复。
- 可迭代：v1 之外的能力（读者账号、预约、罚款、报表）通过端口与模块边界预留，不推倒重来。

### 1.2 非目标（v1）

公网部署、多租户、离线优先、实时协同编辑、全文检索相关性排序、MARC 标准兼容、移动原生 App、高可用集群。

## 2. 规模假设与约束

| 项 | 假设 |
| --- | --- |
| 馆藏 | ≤ 50,000 册（items），书目 ≤ 50,000 条 |
| 借阅人 | ≤ 5,000 |
| 并发 | 同一时刻 1–3 个浏览器/手机，写操作 ≤ 2 次/秒 |
| 借阅记录 | 5 年累计 ≤ 200,000 条 |
| 数据库体积 | 约 150–300 MB（含索引与审计） |
| 运行环境 | macOS 14+（Apple Silicon / Intel），Rust 单进程 |
| 手机 | iOS Safari 16+ / Android Chrome 110+，同一局域网 |
| 网络 | 局域网稳定；外网仅用于 ISBN 书目查询 |
| 时间 | 业务时区 `Asia/Shanghai`，存储 UTC |
| 可用性 | 单机；停机可接受，但每日自动备份必须开启 |

部署形态决定了三个硬约束：

1. **没有独立数据库服务**：SQLite 是唯一事实源，备份即文件备份。
2. **手机必须能访问 Mac 的局域网 IP**：服务默认监听 `0.0.0.0`，由管理员控制是否开放。
3. **手机摄像头实时取景需要安全上下文**：必须 HTTPS（自签证书）或 `localhost`；HTTP 下退化为拍照识别。

## 3. 总体架构

### 3.1 运行时拓扑

```mermaid
flowchart LR
  subgraph Mac["管理员 Mac（单机）"]
    A["管理端 SPA<br/>https://127.0.0.1:8443/"]
    B["elib-server<br/>Rust / axum"]
    D[("SQLite<br/>WAL")]
    L["本地备份目录"]
    A -->|"/api/v1 (cookie)"| B
    B --> D
    B -->|"VACUUM INTO 每日 03:00"| L
  end
  P["手机浏览器<br/>https://192.168.x.x:8443/m/"] -->|"/api/v1 (cookie)"| B
  B -->|"ISBN 查询 / HTTPS"| E["Google Books<br/>Open Library"]
```

- 一个进程同时提供 API、管理端静态资源、手机端静态资源。
- 开发期由 Vite 提供前端热更新，代理 `/api` 到 `8787`；生产期由 Rust 直接托管 `web/admin` 与 `web/mobile`。
- 手机与 Mac 之间没有中间件；手机直接访问 Mac 的 HTTPS 端口。

### 3.1.1 运行时演进目标

当前仍是“handler 内执行用例”的模型；目标演进为**单程序、多模块、固定线程、多 Worker、异步 Agent + FSM**。完整方案见 [docs/RUNTIME_ARCHITECTURE.md](docs/RUNTIME_ARCHITECTURE.md)；统一平台、表驱动注册、Worker 调度与 outbox 细节见 [docs/AGENT_PLATFORM_DESIGN.md](docs/AGENT_PLATFORM_DESIGN.md)。

关键约束：

- 一个 `elib` 可执行文件，子命令 `serve` / `mcp` / `admin`；
- tokio worker 线程、blocking 上限、Agent worker 数在启动时固定；
- 长任务进入有界 Job 队列，FSM 状态持久化，支持租约恢复与幂等；
- SQLite 写路径单写协调，读走只读连接池。

### 3.2 逻辑分层

```mermaid
flowchart TB
  subgraph Edge["接口层"]
    API["elib-api<br/>axum 路由 / 认证 / DTO / OpenAPI"]
    WEB["React SPA<br/>admin + mobile"]
  end
  subgraph Core["应用层"]
    APP["elib-app<br/>用例 / 端口 / 事务编排"]
    DOM["elib-domain<br/>实体 / 规则 / 错误"]
  end
  subgraph Adapters["适配层"]
    DB["elib-db<br/>SqlitePool / 迁移 / Repository"]
    INFRA["elib-infra<br/>Provider / 封面 / Argon2 / 时钟"]
    SRV["elib-server<br/>配置 / TLS / 静态资源 / CLI"]
  end
  WEB --> API
  API --> APP
  APP --> DOM
  DB --> APP
  DB --> DOM
  INFRA --> APP
  SRV --> API
  SRV --> DB
  SRV --> INFRA
```

依赖规则由 `AGENTS.md` 第 8 节强制：`domain` 无 I/O，`app` 不依赖具体实现，`api` 不写 SQL；所有 SQLite 访问集中在 `elib-db`。

### 3.3 关键设计取向

| 问题 | 取向 | 理由 |
| --- | --- | --- |
| 事务一致性 | SQLite 单写者 + `BEGIN IMMEDIATE` + 条件更新 | 借出/归还必须原子；单机无需分布式事务 |
| 身份认证 | 服务端不透明会话 + HttpOnly Cookie | 可即时吊销；比 JWT 简单且更适合单机 |
| API 契约 | utoipa 生成 OpenAPI，前端生成类型 | 避免 Rust DTO 与 TS 类型漂移 |
| 书目补全 | Provider 端口 + 缓存 + 异步 Job | 外部源不稳定、限流；不能阻塞用户操作 |
| 标签 | 浏览器打印，服务端只出数据 | 避免 PDF 中文字体嵌入；浏览器分页已足够 |
| 盘点 | 会话快照对账，不自动改状态 | 扫描错误不能污染馆藏状态；人工确认后处理 |
| 审计 | 与业务写同事务、append-only | 事后追责与排错；不能出现“操作成功但无日志” |

## 4. 仓库结构（目标）

```
einsteinium-library/
├── AGENTS.md  DESIGN.md  DECISION.md  TASKS.md  HANDOFF.md
├── Cargo.toml                 # workspace
├── rust-toolchain.toml
├── package.json               # pnpm workspace 根，命令入口
├── pnpm-workspace.yaml
├── crates/
│   ├── domain/                # elib-domain
│   ├── application/           # elib-app
│   ├── infrastructure/        # elib-infra
│   ├── api/                   # elib-api
│   ├── server/                # elib-server（bin: elib）
│   └── tools/                 # elib-tools（seed / import CLI）
├── migrations/                # sqlx 迁移
├── apps/
│   ├── admin-web/             # @elib/admin-web
│   └── mobile-web/            # @elib/mobile-web
├── packages/
│   ├── api-client/            # 生成的 OpenAPI 类型 + fetch 封装
│   ├── shared/                # 纯函数：ISBN/馆藏码/格式化
│   └── config/                # tsconfig / eslint / prettier 预设
├── scripts/                   # dev.sh / build.sh / gen-cert.sh / gen-cert.ps1 / backup.sh
├── config.toml                # 启动目录配置（代理、端口、Provider 顺序）
├── certs/                     # 本地证书（gitignore）
├── docs/                      # perf.md / ops.md（后续）
└── test/e2e/                  # Playwright
```

## 5. 领域模型

### 5.1 术语

| 术语 | 含义 |
| --- | --- |
| 书目 Book | 一种书的元数据（ISBN、书名、作者……），与副本一对多 |
| 馆藏 Item | 可借出的物理副本，拥有唯一馆藏码、位置、状态 |
| 借阅人 Borrower | 工作室成员，由馆员维护；v1 不登录 |
| 馆员 User | 系统账号，多权限标签 admin/librarian/book_manager/reader |
| 借阅 Loan | 一次“馆藏 × 借阅人”的借出记录 |
| 盘点会话 InventorySession | 一次按位置范围的扫架对账 |
| 标签 Label | 打印在 A4 不干胶上的馆藏二维码标签 |

### 5.2 实体关系

```mermaid
erDiagram
  BOOKS ||--o{ ITEMS : has
  ITEMS ||--o{ LOANS : lent_as
  BORROWERS ||--o{ LOANS : borrows
  USERS ||--o{ LOANS : operates
  LOCATIONS ||--o{ ITEMS : holds
  INVENTORY_SESSIONS ||--o{ INVENTORY_SCANS : contains
  ITEMS ||--o{ INVENTORY_SCANS : matched
  USERS ||--o{ AUDIT_LOGS : acts
  BOOKS {
    text id PK
    text isbn13 UK
    text title
    text authors
    text metadata_status
  }
  ITEMS {
    text id PK
    text code UK
    text book_id FK
    text location_code FK
    text status
  }
  LOANS {
    text id PK
    text item_id FK
    text borrower_id FK
    text due_at
    text status
  }
```

### 5.3 状态机

**Item.status**

```
available ──借出──> on_loan ──归还──> available
    │                  │
    │                  └──登记遗失──> lost
    ├──送修──> repair ──修复──> available
    └──注销──> withdrawn（终态）
lost ──找回（人工确认）──> available
```

**Loan.status**

```
active ──归还──> returned
   └────登记遗失──> lost
```

逾期不是状态：`active && due_at < now` 即时派生，避免后台任务与状态漂移。

**InventorySession.status**：`open → closed`（单向，关闭后只读；需要重盘则新建会话）。

## 6. 数据模型

SQLite 3.40+；主键为 UUIDv7 文本；时间 RFC 3339 UTC 文本；布尔用 `INTEGER 0/1`。

```sql
-- 馆员账号
CREATE TABLE users (
  id                  TEXT PRIMARY KEY,
  username            TEXT NOT NULL UNIQUE,
  display_name        TEXT NOT NULL,
  password_hash       TEXT NOT NULL,
  role                TEXT NOT NULL CHECK (role IN ('admin','librarian','book_manager','reader')),
  status              TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','disabled')),
  must_change_password INTEGER NOT NULL DEFAULT 1,
  created_at          TEXT NOT NULL,
  updated_at          TEXT NOT NULL,
  last_login_at       TEXT
);

CREATE TABLE sessions (
  id            TEXT PRIMARY KEY,
  user_id       TEXT NOT NULL REFERENCES users(id),
  token_hash    TEXT NOT NULL UNIQUE,       -- SHA-256(token)
  csrf_token    TEXT NOT NULL,
  created_at    TEXT NOT NULL,
  last_seen_at  TEXT NOT NULL,
  expires_at    TEXT NOT NULL,
  revoked_at    TEXT,
  ip            TEXT,
  user_agent    TEXT
);
CREATE INDEX idx_sessions_user ON sessions(user_id);
CREATE INDEX idx_sessions_expires ON sessions(expires_at);

-- 借阅人（v1 不登录，由馆员维护）
CREATE TABLE borrowers (
  id          TEXT PRIMARY KEY,
  code        TEXT NOT NULL UNIQUE,          -- BRW-000001，预留借书证
  name        TEXT NOT NULL,
  type        TEXT NOT NULL CHECK (type IN ('member','intern','guest')),
  phone       TEXT,
  email       TEXT,
  note        TEXT,
  status      TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','inactive')),
  created_at  TEXT NOT NULL,
  updated_at  TEXT NOT NULL
);
CREATE INDEX idx_borrowers_name ON borrowers(name);
CREATE INDEX idx_borrowers_status ON borrowers(status);

-- 书目
CREATE TABLE books (
  id              TEXT PRIMARY KEY,
  isbn13          TEXT UNIQUE,               -- NULL 允许（手工录入无 ISBN）
  isbn10          TEXT,
  title           TEXT NOT NULL DEFAULT '',
  subtitle        TEXT NOT NULL DEFAULT '',
  authors         TEXT NOT NULL DEFAULT '',  -- 展示用，'; ' 分隔
  publisher       TEXT NOT NULL DEFAULT '',
  published_year  INTEGER,
  language        TEXT NOT NULL DEFAULT '',
  category        TEXT NOT NULL DEFAULT '',  -- 中图法或自定义分类
  pages           INTEGER,
  price_cents     INTEGER,
  summary         TEXT NOT NULL DEFAULT '',
  cover_url       TEXT NOT NULL DEFAULT '',
  metadata_status TEXT NOT NULL DEFAULT 'pending'
                    CHECK (metadata_status IN ('pending','complete','not_found')),
  source          TEXT NOT NULL DEFAULT 'manual'
                    CHECK (source IN ('manual','isbn_lookup','import')),
  search_text     TEXT GENERATED ALWAYS AS (
                    lower(title || ' ' || subtitle || ' ' || authors || ' ' ||
                          publisher || ' ' || category || ' ' || coalesce(isbn13,''))
                  ) STORED,
  version         INTEGER NOT NULL DEFAULT 1, -- 乐观并发
  created_at      TEXT NOT NULL,
  updated_at      TEXT NOT NULL
);
CREATE INDEX idx_books_isbn10 ON books(isbn10);
CREATE INDEX idx_books_category ON books(category);
CREATE INDEX idx_books_metadata_status ON books(metadata_status);

-- 位置（书架/房间）
CREATE TABLE locations (
  code       TEXT PRIMARY KEY,               -- A-01
  name       TEXT NOT NULL,
  note       TEXT,
  sort_order INTEGER NOT NULL DEFAULT 0
);

-- 馆藏副本
CREATE TABLE items (
  id            TEXT PRIMARY KEY,
  book_id       TEXT NOT NULL REFERENCES books(id),
  code          TEXT NOT NULL UNIQUE,        -- EIN-00000001-95
  accession_no  TEXT,
  location_code TEXT NOT NULL REFERENCES locations(code),
  status        TEXT NOT NULL DEFAULT 'available'
                  CHECK (status IN ('available','on_loan','lost','repair','withdrawn')),
  condition     TEXT NOT NULL DEFAULT 'good' CHECK (condition IN ('good','fair','poor')),
  acquired_at   TEXT,
  price_cents   INTEGER,
  note          TEXT NOT NULL DEFAULT '',
  created_at    TEXT NOT NULL,
  updated_at    TEXT NOT NULL
);
CREATE INDEX idx_items_book ON items(book_id);
CREATE INDEX idx_items_location_status ON items(location_code, status);

-- 借阅
CREATE TABLE loans (
  id               TEXT PRIMARY KEY,
  item_id          TEXT NOT NULL REFERENCES items(id),
  borrower_id      TEXT NOT NULL REFERENCES borrowers(id),
  borrowed_at      TEXT NOT NULL,
  due_at           TEXT NOT NULL,
  returned_at      TEXT,
  renew_count      INTEGER NOT NULL DEFAULT 0,
  status           TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','returned','lost')),
  loan_days        INTEGER NOT NULL,         -- 规则快照
  max_renewals     INTEGER NOT NULL,
  renew_days       INTEGER NOT NULL,
  checkout_user_id TEXT NOT NULL REFERENCES users(id),
  return_user_id   TEXT REFERENCES users(id),
  return_condition TEXT,
  note             TEXT NOT NULL DEFAULT '',
  created_at       TEXT NOT NULL
);
CREATE INDEX idx_loans_item ON loans(item_id, status);
CREATE INDEX idx_loans_borrower ON loans(borrower_id, status);
CREATE INDEX idx_loans_due ON loans(status, due_at);
CREATE UNIQUE INDEX ux_loans_active_item ON loans(item_id) WHERE status = 'active';

-- 盘点
CREATE TABLE inventory_sessions (
  id              TEXT PRIMARY KEY,
  name            TEXT NOT NULL,
  scope_locations TEXT NOT NULL,             -- JSON 数组
  status          TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open','closed')),
  started_by      TEXT NOT NULL REFERENCES users(id),
  started_at      TEXT NOT NULL,
  closed_at       TEXT,
  expected_count  INTEGER NOT NULL DEFAULT 0,
  scanned_count   INTEGER NOT NULL DEFAULT 0,
  summary_json    TEXT
);

CREATE TABLE inventory_expected (
  session_id    TEXT NOT NULL REFERENCES inventory_sessions(id),
  item_id       TEXT NOT NULL REFERENCES items(id),
  location_code TEXT NOT NULL,
  PRIMARY KEY (session_id, item_id)
);

CREATE TABLE inventory_scans (
  id            TEXT PRIMARY KEY,
  session_id    TEXT NOT NULL REFERENCES inventory_sessions(id),
  raw_code      TEXT NOT NULL,
  item_id       TEXT REFERENCES items(id),
  location_code TEXT,                        -- 扫描时所在位置
  result        TEXT NOT NULL
                  CHECK (result IN ('found','misplaced','unknown','out_of_scope','duplicate')),
  scanned_at    TEXT NOT NULL,
  scanned_by    TEXT NOT NULL REFERENCES users(id)
);
CREATE INDEX idx_inventory_scans_session ON inventory_scans(session_id, result);

-- 导入批次
CREATE TABLE import_batches (
  id             TEXT PRIMARY KEY,
  filename       TEXT NOT NULL,
  fingerprint    TEXT NOT NULL UNIQUE,       -- 文件哈希 + 选项
  status         TEXT NOT NULL DEFAULT 'preview'
                   CHECK (status IN ('preview','running','paused','done','failed','cancelled')),
  options_json   TEXT NOT NULL,
  total_rows     INTEGER NOT NULL DEFAULT 0,
  valid_rows     INTEGER NOT NULL DEFAULT 0,
  invalid_rows   INTEGER NOT NULL DEFAULT 0,
  duplicate_rows INTEGER NOT NULL DEFAULT 0,
  created_books  INTEGER NOT NULL DEFAULT 0,
  created_items  INTEGER NOT NULL DEFAULT 0,
  created_by     TEXT NOT NULL REFERENCES users(id),
  created_at     TEXT NOT NULL,
  started_at     TEXT,
  finished_at    TEXT,
  error          TEXT
);

CREATE TABLE import_rows (
  id            TEXT PRIMARY KEY,
  batch_id      TEXT NOT NULL REFERENCES import_batches(id),
  row_no        INTEGER NOT NULL,
  raw_isbn      TEXT NOT NULL,
  isbn13        TEXT,
  outcome       TEXT NOT NULL
                  CHECK (outcome IN ('created','merged','duplicate_in_file','invalid','skipped','failed')),
  book_id       TEXT REFERENCES books(id),
  error_code    TEXT,
  error_message TEXT
);
CREATE INDEX idx_import_rows_batch ON import_rows(batch_id, outcome);
CREATE UNIQUE INDEX ux_import_rows_batch_row ON import_rows(batch_id, row_no);

-- 异步任务（导入 / 补全 / 备份共用）
CREATE TABLE jobs (
  id            TEXT PRIMARY KEY,
  kind          TEXT NOT NULL,               -- import | enrich | backup
  status        TEXT NOT NULL DEFAULT 'pending'
                  CHECK (status IN ('pending','running','paused','done','failed','cancelled')),
  payload_json  TEXT NOT NULL,
  progress_done INTEGER NOT NULL DEFAULT 0,
  progress_total INTEGER NOT NULL DEFAULT 0,
  cursor        TEXT,
  attempts      INTEGER NOT NULL DEFAULT 0,
  last_error    TEXT,
  heartbeat_at  TEXT,
  created_at    TEXT NOT NULL,
  started_at    TEXT,
  finished_at   TEXT
);
CREATE INDEX idx_jobs_status ON jobs(kind, status, created_at);

-- 书目查询缓存（正/负缓存）
CREATE TABLE metadata_cache (
  isbn13     TEXT PRIMARY KEY,
  provider   TEXT NOT NULL,
  status     TEXT NOT NULL CHECK (status IN ('hit','miss','error')),
  payload_json TEXT,
  fetched_at TEXT NOT NULL,
  expires_at TEXT NOT NULL
);

-- 审计（append-only，触发器保护）
CREATE TABLE audit_logs (
  id           TEXT PRIMARY KEY,
  occurred_at  TEXT NOT NULL,
  actor_user_id TEXT,
  actor_name   TEXT NOT NULL,
  action       TEXT NOT NULL,                -- auth.login / loan.checkout / item.update ...
  entity_type  TEXT NOT NULL,
  entity_id    TEXT,
  summary      TEXT NOT NULL DEFAULT '',
  detail_json  TEXT,
  request_id   TEXT,
  ip           TEXT
);
CREATE INDEX idx_audit_time ON audit_logs(occurred_at DESC);
CREATE INDEX idx_audit_entity ON audit_logs(entity_type, entity_id);
CREATE INDEX idx_audit_actor ON audit_logs(actor_user_id, occurred_at DESC);

CREATE TRIGGER trg_audit_no_update BEFORE UPDATE ON audit_logs
BEGIN SELECT RAISE(ABORT, 'audit_logs is append-only'); END;
CREATE TRIGGER trg_audit_no_delete BEFORE DELETE ON audit_logs
BEGIN SELECT RAISE(ABORT, 'audit_logs is append-only'); END;

-- 配置
CREATE TABLE settings (
  key        TEXT PRIMARY KEY,
  value_json TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  updated_by TEXT REFERENCES users(id)
);

-- 业务序号
CREATE TABLE sequences (
  name       TEXT PRIMARY KEY,
  next_value INTEGER NOT NULL
);

-- 幂等键
CREATE TABLE idempotency_keys (
  key             TEXT NOT NULL,
  user_id         TEXT NOT NULL,
  method          TEXT NOT NULL,
  path            TEXT NOT NULL,
  request_hash    TEXT NOT NULL,
  response_status INTEGER NOT NULL,
  response_json   TEXT NOT NULL,
  created_at      TEXT NOT NULL,
  expires_at      TEXT NOT NULL,
  PRIMARY KEY (key, user_id)
);
CREATE INDEX idx_idempotency_expires ON idempotency_keys(expires_at);
```

### 6.1 约束与不变量

- 一个 `item` 最多一条 `active` loan：部分唯一索引 `ux_loans_active_item` 兜底并发。
- `items.code` 全局唯一且永不复用；序号只增。
- `books.isbn13` 唯一；同一 ISBN 的多个物理册必须挂在同一书目下。
- 审计不可更新/删除；业务删除一律状态化。
- `loans` 保存借阅规则快照（`loan_days` / `max_renewals` / `renew_days`），规则变更不影响在借记录。
- `inventory_expected` 是会话开始时的冻结集合；会话关闭后只读。

### 6.2 索引与容量

50k 规模下主要查询都有索引覆盖：馆藏码/ISBN 精确查、位置+状态、借阅人+状态、到期时间、审计时间。`search_text` 的 `%kw%` 查询不做索引，50k 行全扫描在本机约 20–50 ms，满足预算；若基准超 100 ms，再引入 FTS5（见 9.3）。

### 6.3 当前已落地的书目表

`migrations/0002_books.sql` 先落了书目子集，用于“扫码录入”：

```sql
CREATE TABLE books (
  id TEXT PRIMARY KEY,          -- UUIDv7
  isbn13 TEXT NOT NULL UNIQUE,
  title TEXT NOT NULL,
  subtitle TEXT,
  authors_json TEXT NOT NULL DEFAULT '[]',
  publisher TEXT,
  published_year INTEGER,
  pages INTEGER,
  price TEXT,
  summary TEXT,
  cover_url TEXT,
  source TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
```

尚未包含 `items`（副本）、位置、状态、`search_text`、`version`；M3 按 §6.1 扩展，不修改已应用迁移，只追加新迁移。

### 6.4 当前已落地的认证、馆藏与借阅表

- `users`：`id`、`username`（NOCASE 唯一）、`display_name`、`password_hash`（Argon2id PHC）、`role`（保留为主标签/兼容列）、`status`（active/disabled）、时间戳、`last_login_at`。
- `user_tags`：`user_id` + `tag`（admin/librarian/book_manager/reader），一个账号可多行，权限取并集；初始化迁移从 `users.role` 回填。
- `sessions`：`id`、`user_id`、`token_hash`（SHA-256）、`csrf_token`、`created_at`、`last_seen_at`、`expires_at`。
- `books` 增加馆藏计数：`status`（active/withdrawn）、`total_copies`、`borrowed_copies`、`available_copies`、`reserved_copies`、`updated_at`；不变量为 `total = available + borrowed + reserved`。
- `book_tags`：`book_id` + `tag`，类型标签（数学/科幻/冒险等），支持按标签筛选。
- `loans`：`id`、`book_id`、`borrower_name`、`borrowed_at`、`due_at`（30 天）、`returned_at`、`status`、`operator_id`、`return_operator_id`。同一书目可有**多条 active 借阅**（对应多册）。
- `reservations`：`id`、`book_id`、`holder_name`、`reserved_at`、`released_at`、`status`（active/released）、操作者、时间戳；同一书目可有多条 active 保留。
- 触发器维护计数：借出/归还、保留/释放自动调整 `books` 的四个计数，并在计数为负或总和不符时 `ABORT`；并发下不会出现负可借数。
- `audit_logs`：表已建，但尚未写入事件（v1 目标）。

与目标 schema 的差异：没有 `items` 副本/馆藏码/位置；借阅和保留直接指向 `books`，以计数表达多册；借阅人/保留人暂存文本姓名，尚未建 `borrowers` 表；没有 `must_change_password`。

## 7. 权限模型（标签并集）

一个账号通过 `user_tags` 获得多个标签，权限取并集。**admin 标签只有账号管理**，不再隐含查询/采编/借还。

| 能力 | reader | librarian | book_manager | admin |
| --- | --- | --- | --- | --- |
| 查询书目/馆藏/类型标签 | ✅ | ✅ | ✅ | ❌ |
| 查看借阅人/保留人姓名 | ❌ | ✅ | ✅ | ❌ |
| 按 ISBN 采编、增/减馆藏、下架 | ❌ | ✅ | ❌ | ❌ |
| 编辑题名/简介/作者/类型标签等 | ❌ | ✅ | ❌ | ❌ |
| 导出全量 Excel | ❌ | ✅ | ✅ | ❌ |
| 借出/归还/保留/释放 | ❌ | ❌ | ✅ | ❌ |
| 账号新建/编辑/删除/重置密码/标签 | ❌ | ❌ | ❌ | ✅ |
| 审计/设置（目标） | ❌ | ❌ | ❌ | 目标 |

- 账号可以同时有 `librarian + book_manager`，即同时拥有采编和流通。
- `admin + reader` 可以管理账号并查询；纯 `admin` 无法访问 `/books`。
- 服务端提取器：`CanQuery`、`CanAcquire`、`CanEditBooks`、`CanManageLoans`、`CanExport`、`AdminUser`。
- 前端隐藏按钮只是体验；所有权限在服务端按标签并集校验。

## 8. 核心流程

### 8.1 启动与首次初始化

1. `elib-server serve` 读取启动目录 `config.toml`，创建数据目录、打开 SQLite（WAL、foreign_keys、busy_timeout）。
2. 执行所有待应用的迁移。
3. 首次使用运行 `elib-server admin create --username admin --display-name 管理员`（交互输入密码），或 `reset-password` 重置已有账号。当前版本不在启动时强制检查管理员是否存在。
4. 启动 HTTP/HTTPS 监听；打印管理端地址、手机端地址、局域网 IP。
5. 启动后台任务循环（导入/补全/备份，尚未实现）。

> 当前版本的密码策略：Argon2id + 随机盐，12–128 字符，禁止与用户名/显示名称相同、禁止常见口令；管理员创建的账号也不在首次登录强制改密（v1 目标）。

### 8.2 登录

```mermaid
sequenceDiagram
  participant U as 浏览器
  participant A as API
  participant D as SQLite
  U->>A: POST /auth/login {username,password}
  A->>A: 用户名限流检查（进程内 5 次/15 分钟）
  A->>D: 查 users，Argon2id 校验
  alt 失败
    A-->>U: 401 AUTH_INVALID_CREDENTIALS（统一文案）
  else 成功
    A->>D: 插入 session（SHA-256(token)、csrf_token）
    A-->>U: Set-Cookie elib_session=...; {user, csrf_token}
  end
```

- 会话有效期 12 小时；`last_seen_at` 最多每 5 分钟更新一次；过期后需重新登录。
- Cookie：`HttpOnly; SameSite=Lax; Path=/`；配置 `cookie_secure=true` 时加 `Secure`。当前版本同时提供 HTTP 管理端，默认 `false`。
- 前端把 `csrf_token` 保存在内存；登录后的所有非 GET 请求带 `X-CSRF-Token`（登录请求豁免）。
- Origin 校验按主机名比较，容忍手机 `.local`/IP/大小写/代理改写；真正的防重放依赖 CSRF token。
- 修改/重置密码会删除该用户全部会话（含当前会话），必须重新登录。
- 登录失败超过 5 次锁定 15 分钟；错误响应不区分“用户不存在/密码错误”。

### 8.3 ISBN 录入新书（桌面）

1. 输入框获得焦点，扫码枪/手工输入 ISBN（EAN-13 或 ISBN-10）。
2. 前端调用 `GET /metadata/isbn/{isbn}`；服务端先查 `books`，命中直接返回；否则查 `metadata_cache`，再按 Provider 顺序查询。
3. 返回预填表单；用户确认位置、复本数、价格后提交 `POST /books`（含首个副本）或 `POST /books/from-isbn`。
4. 事务内：规范化 ISBN → 插入 `books`（`metadata_status=complete`，`source=isbn_lookup`）→ 生成 N 个馆藏码 → 插入 `items` → 审计。若该 ISBN 已存在，返回 `409 ISBN_ALREADY_EXISTS` 并引导“为已有书目增加副本”，不静默合并。
5. 若 Provider 无结果：表单留空，用户手填，`source=manual`；允许先以 `pending` 状态入库，之后补全。手工建书必须填 `title`；只有导入或 ISBN 未命中的待补全记录允许空标题。

### 8.3.1 手机扫码采编（已实现）

1. 手机扫描 EAN-13（摄像头或拍照）→ 扫描器只启用 EAN-13（忽略书旁二维码），先从扫描串提取主 ISBN（忽略 EAN 附加码/前后噪声），再并行请求 `GET /api/v1/metadata/isbn/{isbn}` 与 `GET /api/v1/books?q={isbn}`，得到书目预览和已有馆藏计数。
2. **新 ISBN：扫码成功后自动调用** `POST /api/v1/books/from-isbn {isbn}` 写入书目（1 册），不需要再点确认。
3. **重复 ISBN：不自动增加**。页面显示馆藏/可借/借出/保留数量，并提供“馆藏 +1 / 馆藏 -1”按钮；点击后先弹出二次确认（显示操作后数量），确认后才调用 `POST /api/v1/books/{id}/copies` 或 `DELETE /api/v1/books/{id}/copies`。
4. 服务端：规范化 ISBN → 查 `books.isbn13`：
   - 不存在：走 Provider 链取元数据 → 生成 UUIDv7 → 插入 `books`（`total=available=1`）→ `201 {created:true, book}`；
   - 已存在：返回 `200 {created:false, book}`，其中 `book` 带四个计数；
   - 已下架：返回 0 计数，确认增加一册会恢复为 active。
5. 并发录入同一 ISBN 由唯一约束兜底；增加/减少馆藏由 `books` 计数触发器保证不超借、不为负。
6. 减册只减可借册；有借出/保留导致可借为 0 时返回 `NO_AVAILABLE_COPY`；不能减到 0，最后一册须走“下架”并返回 `LAST_COPY`。手机端和桌面端都必须二次确认。
6. 手机端仅 `admin`/`librarian` 显示采编/增藏按钮；`book_manager`/`reader` 只查询。
7. 扫码生命周期：识别成功后不立即 `stop()` 摄像头，由结果页卸载时停止；摄像头启动期间显示加载层，8 秒无画面降级；拍照识别 8 秒超时；非 ISBN 条码返回查询首页显示错误，避免停留在黑屏取景页。

> 变更原因：早期版本扫码后需要再点“录入馆藏”，实际使用中容易被忽略（ADR-034）；本轮进一步加入重复 ISBN 计数确认，避免误加馆藏（ADR-036）。扫码附加码提取见 ADR-040，二维码误识别修复见 ADR-041。

### 8.3.2 桌面采编实时提醒（已实现）

- 图书馆员/图书管理员/管理员登录桌面端后，`CatalogPanel` 每 3 秒轮询 `GET /books`（当前搜索词，最多 100 条）。
- 前端保存上一轮快照（馆藏/借出/可借/保留）；发现新增书目或计数增加时，在「实时动态」卡片显示书名、ISBN、变化量，并自动刷新表格。
- 首次加载/主动搜索不产生提醒；自己的操作通过操作结果提示，不重复弹实时事件。
- 这是近实时轮询，不是 SSE/WebSocket；5 万册规模下只取当前页，后续可替换为事件流。

### 8.3.3 手机端图书管理员流通（已实现）

1. 图书管理员登录手机端 → 首页标题为“扫码查询”。
2. 扫码或手工输入 ISBN → 同时查询元数据与 `GET /books?q={isbn}`，得到四项计数、当前借出与保留明细。
3. 可借 > 0 时显示“借出”“保留”：填写借阅人/保留人姓名，分别调用 `POST /loans` / `POST /reservations`。
4. “当前借出”每条显示借阅人与应还日期，可点“归还”；“当前保留”每条可点“释放”。
5. 操作后重新拉取该书目，计数立即刷新；图书管理员没有“录入馆藏/增加馆藏”按钮。
6. 图书馆员手机端只有采编/增藏；读者没有任何写操作。服务端 `CanManageLoans` 兜底，越权返回 403。

### 8.4 批量导入（ISBN 清单）

```mermaid
sequenceDiagram
  participant U as 管理端
  participant A as API
  participant J as Job Worker
  participant D as SQLite
  U->>A: POST /imports (file + options)
  A->>A: 解析、计数、抽样、指纹去重
  A-->>U: 201 {batch_id, preview}
  U->>A: POST /imports/{id}/start
  A->>D: 创建 job + 设置 batch=running
  J->>D: 按 500 行/批插入 books/items，记录 import_rows
  J-->>A: 更新进度（每 100 行）
  U->>A: GET /jobs/{id} 轮询进度
  J->>D: 完成后 batch=done；可选入队 enrich job
```

细节见 9.6。

### 8.5 借出（含批量）

> **当前已实现多册计数借阅**：`POST /loans {book_id, borrower_name}`，借期 30 天；同一书目可有 `available_copies` 条 active 借阅，借出/归还由触发器增减计数。尚未使用 `borrowers`/`items`，也没有批量/续借；下面的批量流程是 v1 目标。



```mermaid
sequenceDiagram
  participant M as 桌面/手机
  participant A as API
  participant D as SQLite
  M->>A: POST /loans/batch {borrower_id, item_codes[], idempotency_key}
  A->>D: BEGIN IMMEDIATE
  A->>D: 校验借阅人 active、在借数 + N ≤ 上限
  A->>D: 逐册 UPDATE items SET status='on_loan' WHERE code=? AND status='available'
  alt 任一失败
    A->>D: ROLLBACK
    A-->>M: 409 {code, item_code, reason}
  else 全部成功
    A->>D: INSERT loans（due_at = 当地到期日 23:59:59）
    A->>D: INSERT audit_logs
    A->>D: COMMIT
    A-->>M: 201 {loans[]}
  end
```

- 单册借出是批量的 N=1 特例，复用同一用例。
- 到期日：`borrowed_at` 的当地日期 + `loan_days`，取当地 23:59:59 转 UTC。
- 借阅上限按 **册数** 计算，`active` 借阅计数；同一书目多册可同时借出（v1 允许）。

### 8.6 归还

1. 扫馆藏码 → `GET /items/by-code/{code}`（或 `/scan/resolve`）取得 `active_loan`，再 `POST /loans/{id}/return`。
2. 事务内：`UPDATE loans SET returned_at=?, status='returned' WHERE id=? AND status='active'`；`rows_affected=1` 才继续。
3. 更新 `items.status`：默认 `available`；若用户在归还时选择“破损”，置 `repair`；选择“遗失”走遗失流程。
4. 审计记录操作者、借阅人、逾期天数（若逾期）。

### 8.7 续借

规则（全部满足才允许）：

- 借阅为 `active`；
- `due_at >= now`（逾期不可续借）；
- `renew_count < max_renewals`（快照值）。

新到期日 = 原 `due_at` + `renew_days`，仍取当地 23:59:59。这样提前续借不会损失天数。

### 8.8 盘点

1. 创建会话：选择位置范围（可多个），系统把范围内 `status != 'withdrawn'` 的馆藏冻结进 `inventory_expected`，记录 `expected_count`。
2. 扫描：管理员选择“当前所在位置”，逐册扫码；每次扫描提交 `{code, location_code}`。
3. 分类：`found`（在预期集合且位置一致）、`misplaced`（在预期集合但位置不一致）、`out_of_scope`（存在但不在预期集合：在借、注销、范围外）、`unknown`（无此馆藏码）、`duplicate`（本会话已扫过）。
4. 关闭：汇总并冻结 `summary_json`，会话只读；导出缺失/错架/未知清单。
5. **不自动修改馆藏状态**；管理员根据报告人工处理（改位置、登记遗失、注销）。

### 8.9 标签打印

1. 选择范围：按位置/状态/书目/导入批次，或直接粘贴馆藏码列表。
2. 服务端返回标签数据（≤ 500 条/批）：馆藏码、书名、位置、二维码 payload。
3. 前端按模板渲染 A4 网格，`window.print()` 或“另存为 PDF”。
4. 首版必须打印一张校准页，用手机扫回验证二维码可读、边距对齐。

### 8.10 备份与恢复

- 每日 03:00（本地）执行 `VACUUM INTO '<data>/backups/library-YYYYMMDD-HHMMSS.db'`，保留 14 份；迁移前强制备份一次。
- 启动时若距上次成功备份超过 24 小时，立即补一次（覆盖关机错过 03:00 的情况）。
- 备份后以只读方式打开并 `PRAGMA integrity_check`，失败则标记任务失败并保留现场。
- 恢复流程（写入部署文档）：停止服务 → 备份当前库 → 替换 `library.db` → 删除 `-wal`/`-shm` → 启动 → 健康检查 → 抽查。

## 9. 算法

### 9.1 ISBN 规范化与校验

```
normalize(raw):
  s = upper(trim(raw))
  s = remove all chars except [0-9X]
  if len(s) == 10:
      validate isbn10: sum((10-i) * digit_i) % 11 == 0（X=10，仅末位）
      core = "978" + s[0..9]
      return core + ean13_check(core)
  if len(s) == 13:
      require prefix 978/979
      require ean13_check(s[12]) == s[12]
      return s
  else error ISBN_INVALID
```

- `ean13_check`: 前 12 位奇偶加权（奇数位 ×1、偶数位 ×3）→ `(10 - sum % 10) % 10`。
- 归一化后的 13 位作为唯一键；ISBN-10 仅作展示/搜索别名。
- 批量导入时同一文件内按 `isbn13` 去重；重复行数计入报告。

### 9.2 馆藏码与二维码

**格式**

- 序号：8 位十进制，从 `00000001` 开始，只增不复用。
- 校验：ISO 7064 MOD 97-10。设序号数值为 `n`，`check = 98 - ((n * 100) mod 97)`，两位十进制（02–98）。
- 馆藏码文本：`EIN-` + 8 位序号 + `-` + 2 位校验，如 `EIN-00000001-95`。
- 二维码 payload：`ELIB1:I:` + 8 位序号 + 2 位校验，如 `ELIB1:I:0000000195`。
- 校验算法：取 10 位数字整体 `v`，要求 `v mod 97 == 1`。

**为什么不用 ISBN 当馆藏码**：同一 ISBN 有多册，必须区分；且 ISBN 可能重复/缺失。

**为什么加校验位**：手工输入与廉价扫码枪误读可被拦截，避免把 A 册借到 B 册。

**解析优先级**（服务端 `resolve_code`）：

1. 去空白、转大写；
2. 匹配 `^ELIB1:I:(\d{10})$` → 馆藏码，校验 MOD 97；
3. 纯 13 位且 978/979 开头 → ISBN；
4. 去掉 `EIN-` 与分隔符后为 10 位 → 馆藏码；
5. 其余 → `ITEM_CODE_INVALID`。

**版本化**：payload 前缀含 `ELIB1`；未来格式变更使用 `ELIB2`，解析器同时兼容旧版，旧标签不失效。

**预留**：`ELIB1:B:` 借阅人卡、`ELIB1:L:` 位置码，v1 不生成。

### 9.3 搜索与排序

输入 `q`（trim，1–100 字符）：

1. 若 `q` 解析为馆藏码 → 精确返回该册（附带书目）。
2. 若 `q` 为 10/13 位数字 → 先精确匹配 `items.code` / `books.isbn13`，命中则置顶。
3. 否则对 `books.search_text` 做 `LIKE '%' || :q || '%'`（`q` 先 trim，ASCII 转小写；转义 `%`、`_`、`\`），排序：

```sql
ORDER BY CASE
  WHEN isbn13 = :q THEN 100
  WHEN title = :q THEN 90
  WHEN title LIKE :q || '%' THEN 80
  WHEN title LIKE '%' || :q || '%' THEN 70
  WHEN authors LIKE '%' || :q || '%' THEN 60
  ELSE 50
END DESC, updated_at DESC
```

4. 同时返回馆藏聚合：总册数、在架数、在借数（子查询或预聚合）。
5. 分页 `page/page_size`，默认 20，最大 100；`total` 单独 count。

性能：50k 行全表 LIKE 约 20–50 ms（本机 SSD）；若基准 > 100 ms，增加 FTS5 `trigram` 虚表（SQLite ≥ 3.34），由迁移启用，查询走 `MATCH`，保留 LIKE 作为短查询兜底。**不引入外部搜索引擎。**

### 9.4 并发与事务

- 单进程、单 SQLite 写者；所有写事务 `BEGIN IMMEDIATE`，避免读升级写导致的 `SQLITE_BUSY`。
- 借出核心是条件更新：

```sql
UPDATE items SET status='on_loan', updated_at=:now
WHERE id=:id AND status='available';
-- rows_affected == 1 才成功
```

- 部分唯一索引 `ux_loans_active_item` 作为最后防线：即使逻辑判断被绕过，数据库也拒绝第二笔 active 借阅。
- 批量借出全部成功或全部回滚；任一册不可借则返回 409 并指出具体馆藏码。
- 书目编辑用 `version` 乐观锁：`UPDATE ... WHERE id=? AND version=?`，失败返回 `CONFLICT_VERSION`。
- 连接池：读多写少，`max_connections=8`；SQLite `busy_timeout=5000`。`foreign_keys`、`busy_timeout`、`cache_size` 是**连接级** PRAGMA，必须在池的 `after_connect` 中对每个连接执行；`journal_mode=WAL` 是数据库级，启动时设置一次并校验返回值。

### 9.5 逾期判定

```sql
status = 'active' AND due_at < now
```

- 不落库、不跑定时任务；列表与仪表盘实时计算。
- 逾期天数按当地日历日差：`date(now, 'localtime') - date(due_at, 'localtime')`。
- 分类：`1–7 天`、`8–30 天`、`>30 天`，用于筛选与导出。

### 9.6 导入管线与去重

**阶段 1：上传与预览**

- 接收 `.csv` / `.xlsx`（≤ 20 MB，≤ 100,000 行），自动识别首行表头；只要求一列 ISBN，也兼容含 `isbn`、`title` 等列的文件（多余列忽略，v1 不导入元数据）。
- 逐行规范化 ISBN；统计：总行、有效、无效、文件内重复、库内已存在。
- 生成 `fingerprint = sha256(file_bytes + canonical(options))`，同指纹已存在则拒绝重复导入（可显式 `force=true`）。
- 抽样返回前 20 行预览与错误原因。

**阶段 2：执行**

- 按 `isbn13` 分组；默认 `duplicate_mode=merge`：
  - 库中不存在 → 建 `books`（`metadata_status=pending`，`title=''`，`source=import`），建 **1** 个 `items`；
  - 库中已存在 → 复用书目，**追加 1** 个 `items`（视为补一册复本）；
  - 文件内同一 ISBN 的多行 → 只建 1 册，其余行标记 `duplicate_in_file` 并计入报告，**不按重复行扩册**，避免把脏数据放大；
  - 可选 `duplicate_mode=skip_existing`：库中已存在则跳过，只建新书目。
- 预览明确展示“将新建 N 条书目 / 向 M 条已有书目各追加 1 册”，用户确认后才执行。
- 每 500 行一个事务；`import_rows` 记录每行结果，失败不中断整批。
- 进度写 `jobs.progress_done/total`，UI 轮询；支持暂停/继续/取消。

**为什么默认一册**：清单“只有 ISBN 一列，复本数未知”。把重复行当复本会把重复录入放大成虚假馆藏；报告重复行，由管理员用“增加复本”修正更安全。

**书目暂缺元数据时**：`title=''` 的记录在列表与详情中显示 ISBN + “待补全”标签；搜索仍可按 ISBN 命中；补全成功或人工编辑后消失。

**阶段 3：补全（可选）**

导入完成后可一键把 `pending` 书目加入 enrich 队列（见 9.7）。

**进程重启后的恢复**：启动时把 `status='running'` 且 `heartbeat_at` 超过 2 分钟的 job 置为 `paused`，由用户点“继续”。导入使用 `ux_import_rows_batch_row` 与 `import_rows.outcome` 跳过已成功行，恢复不会重复建册；补全按 `metadata_status='pending'` 重新挑选，天然幂等。

### 9.7 书目补全队列

- 端口：`trait MetadataProvider { async fn lookup(&self, isbn) -> Result<Option<BookMetadata>, ProviderError>; }`
- 顺序：Google Books → Open Library → 豆瓣作为最后回退；任一命中即停。Provider 可配置/禁用。豆瓣源只用于可行性验证，见 ADR-026。
- 缓存：`metadata_cache` 正缓存 30 天，未命中缓存 7 天，错误缓存 1 小时（避免打爆外部源）。
- Job：只处理 `metadata_status='pending'` 且有 ISBN 的书目，按 `created_at` 升序；并发 2，令牌桶 1 req/s（可配置）。
- 429/5xx：指数退避（1s、4s、16s，最多 3 次）；仍失败则跳过并记录，`attempts` 超限后置 `failed`，不阻塞后续。
- 命中后填充空字段（不覆盖人工已填内容），`metadata_status=complete`；未命中置 `not_found`，可手工补录。
- 进度与 ETA 写 job，UI 展示。

**配额现实**：5 万条按 1 req/s 约需 14 小时；免费 API 通常按天限流（数百至数千次量级），全量在线补全可能需要数十天，且可能违反服务条款。因此：

- 全量补全定位为**后台慢任务**，不是导入前置条件；
- 优先补全“最近新增/最常借阅”的子集；
- 用户可选择付费 API、提供元数据表格，或仅补全部分；
- 这一点必须在 UI 与文档中明示，不能承诺“一键补全 5 万册”。

### 9.8 盘点对账

```text
expected = inventory_expected(session)
scan 分类：
  若 code 无效 → unknown
  若 item 不存在 → unknown
  若本次会话已扫过该 item → duplicate
  若 item ∈ expected：
       scan.location == expected.location → found
       否则 → misplaced
  否则（存在但不在 expected）→ out_of_scope
```

- 关闭时计算：`missing = expected - distinct(found|misplaced)`。
- 汇总：`expected / found / missing / misplaced / out_of_scope / unknown / duplicate`。
- `out_of_scope` 常见原因：在借、已注销、位置范围外、会话开始后归还。报告中标注 `item.status` 帮助判断。
- 幂等：同一会话同一馆藏码重复扫描只记一次 `found`，后续标记 `duplicate`，不改变结果。

### 9.9 标签排版计算

A4 = 210 × 297 mm；`@page { size: A4; margin: 0 }`。

预设（可在设置中改，含 `margin_top`、`margin_left`、`gap_x`、`gap_y`）：

| 预设 | 标签 mm | 列 × 行 | 每页 | 默认边距（起点值） |
| --- | --- | --- | --- | --- |
| A（默认） | 64 × 34 | 3 × 8 | 24 | 上 12.5 / 左 9，间距 0 |
| B | 48.3 × 25.4 | 4 × 10 | 40 | 居中计算 |
| C | 99.1 × 38.1 | 2 × 5 | 10 | 居中计算 |

布局：

```
page_count = ceil(n / (cols*rows))
x = margin_left + col * (label_w + gap_x)
y = margin_top + row * (label_h + gap_y)
```

- 实际不干胶的边距通常**不是居中**的；表中“居中计算”只是起点，必须用校准页实测后写入设置。不要假设 210×297 内自动居中就能对齐。
- 打印时必须关闭“缩放以适应页面”，选择 100%，页边距设为无。
- 每个标签：二维码 18×18 mm（纠错级别 M，静区 ≥ 2 模块）、书名（最多 2 行，省略号）、馆藏码文本（8 pt 等宽）、位置码。
- 单批 ≤ 500 个标签，避免一次渲染数千 DOM；超出分批打印。
- 提供“校准页”（只打第 1 页并标注边框），用于调整打印机边距与偏移。

### 9.10 幂等

- 客户端为每次“借出/归还/扫描”生成 `Idempotency-Key`（UUIDv7）。
- 服务端在事务内写入 `(key, user_id, method, path, request_hash, response)`；同 key 同 hash 直接回放首次响应（24h）；同 key 不同 hash 返回 `409 IDEMPOTENCY_CONFLICT`。
- 目的：手机在弱网下重试不会重复借出/归还。

### 9.11 出站代理与 Provider 优先级

- 优先级：`google_books` → `open_library` → `douban`，由 `[metadata].providers` 决定。
- Google Books / Open Library 使用 `proxied_client`（`reqwest::Proxy::all(proxy_url)`）；豆瓣使用 `direct_client`。
- Google Books 请求可带 `key`：配置 `[metadata].google_api_key` 或环境变量 `GOOGLE_BOOKS_API_KEY`。无 key 的匿名请求当前返回 `RESOURCE_EXHAUSTED`（默认项目配额 0），代码会自动回退。
- 代理地址来自启动目录 `config.toml` 的 `[metadata].proxy_url`；启动时校验，非法则拒绝启动。
- 封面按域名选择客户端：`*.doubanio.com` 直连并带 `Referer`；其他书目封面走代理。
- 任一 Provider 失败只记录日志并继续下一个；全部失败才返回 503（有缓存时优先返回旧缓存）。
- 健康检查只暴露 `proxy_configured: bool`；日志只打印 `scheme://host:port`，不打印 userinfo。
- Google Books 429（配额）属于可恢复的上游错误，会导致回退到 Open Library，不应让整个扫码失败。

## 10. API 设计

### 10.1 约定

- Base：`/api/v1`
- 认证：Cookie `elib_session`；写请求另需 `X-CSRF-Token`
- 分页：`page`、`page_size`；响应 `{items, total, page, page_size}`
- 时间：RFC 3339 UTC；前端转本地
- 错误：`application/problem+json`（见第 13 节）

### 10.2 端点

| 方法 | 路径 | 角色 | 说明 |
| --- | --- | --- | --- |
| POST | `/auth/login` | 匿名 | 登录，设置 Cookie |
| POST | `/auth/logout` | 登录 | 吊销当前会话 |
| GET | `/auth/me` | 登录 | 当前用户 + CSRF token |
| POST | `/auth/password` | 登录 | 修改自己的密码 |
| GET | `/users` | admin | 用户列表 |
| POST | `/users` | admin | 新建账号（admin/librarian/book_manager/reader） |
| PATCH | `/users/{id}` | admin | 改显示名/状态/密码（重置，删除全部会话） |
| DELETE | `/users/{id}` | admin | 删除账号（软删除：status=disabled，立即踢出会话；不能删除自己） |
| GET | `/borrowers` | 登录 | 搜索/分页 |
| POST | `/borrowers` | librarian+ | 新建借阅人 |
| GET | `/borrowers/{id}` | 登录 | 详情 + 在借 |
| PATCH | `/borrowers/{id}` | librarian+ | 编辑/停用 |
| GET | `/books` | 有查询标签 | 书目搜索 `q`/`tag`，含馆藏/可借/借出/保留计数与类型标签；读者不返回借阅人明细 |
| POST | `/books` | librarian+ | 手工新建书目（可带首册，M3） |
| POST | `/books/from-isbn` | librarian+ | 扫码/手输 ISBN 录入书目；`add_copy:true` 时重复 ISBN 增 1 册 |
| GET | `/books/{id}` | 登录 | 详情 + 副本聚合 |
| PATCH | `/books/{id}` | librarian | 编辑题名/简介/作者/出版信息/类型标签 |
| POST | `/books/{id}/copies` | librarian+ | 当前版本：增加 1 册馆藏；已下架则恢复 1 册 |
| DELETE | `/books/{id}/copies` | librarian+ | 当前版本：减少 1 册可借馆藏；有借出/保留或只剩 1 册时 409 |
| DELETE | `/books/{id}` | librarian | 下架书目（软删除；有在借/保留时 409） |
| GET | `/tags` | 有查询标签 | 返回馆藏中已有的类型标签 |
| GET | `/books/export.xlsx` | librarian 或 book_manager | 导出全部 active 书目 Excel |
| POST | `/books/{id}/items` | librarian+ | 目标：增加 N 个副本 |
| GET | `/books/{id}/items` | 登录 | 副本列表 |
| GET | `/items` | 登录 | 馆藏搜索/筛选 |
| GET | `/items/{id}` | 登录 | 详情 + 借阅历史 |
| GET | `/items/by-code/{code}` | 登录 | 扫码精确查 |
| PATCH | `/items/{id}` | librarian+ | 改位置/条件/备注；不允许直接设 `on_loan`/`lost`/`withdrawn`，这些必须走专用端点 |
| POST | `/items/{id}/withdraw` | librarian+ | 注销（需无 active 借阅，终态） |
| POST | `/items/{id}/mark-lost` | librarian+ | 登记遗失（关闭 active 借阅） |
| POST | `/items/{id}/mark-repair` | librarian+ | 送修（available → repair，需无 active 借阅） |
| POST | `/items/{id}/mark-found` | librarian+ | 找回/修复完成（lost/repair → available，需无 active 借阅） |
| POST | `/scan/resolve` | 登录 | 扫码解析（item/isbn/unknown） |
| POST | `/loans` | book_manager+ | 当前版本：`{book_id, borrower_name}`，按可借计数借出 |
| POST | `/loans/batch` | librarian+ | 批量借出（原子） |
| GET | `/loans` | book_manager+ | 当前版本：当前在借列表 |
| GET | `/loans/{id}` | 登录 | 详情 |
| POST | `/loans/{id}/return` | book_manager+ | 归还并恢复可借计数 |
| GET | `/reservations` | book_manager+ | 当前保留列表 |
| POST | `/reservations` | book_manager+ | 保留 1 册 `{book_id, holder_name}` |
| POST | `/reservations/{id}/release` | book_manager+ | 释放保留并恢复可借计数 |
| POST | `/loans/{id}/renew` | librarian+ | 续借 |
| GET | `/metadata/isbn/{isbn}` | 匿名 | 查询/缓存书目（当前版本公开，供扫码预览） |
| GET | `/imports` | librarian+ | 批次列表 |
| POST | `/imports` | librarian+ | 上传 + 预览 |
| GET | `/imports/{id}` | librarian+ | 批次详情 |
| POST | `/imports/{id}/start` | librarian+ | 开始导入 |
| POST | `/imports/{id}/pause` | librarian+ | 暂停 |
| POST | `/imports/{id}/cancel` | librarian+ | 取消 |
| GET | `/imports/{id}/errors.csv` | librarian+ | 错误行导出 |
| GET | `/jobs/{id}` | 登录 | 任务进度 |
| POST | `/inventory/sessions` | librarian+ | 创建盘点会话 |
| GET | `/inventory/sessions` | 登录 | 会话列表 |
| GET | `/inventory/sessions/{id}` | 登录 | 详情 + 进度 |
| POST | `/inventory/sessions/{id}/scan` | librarian+ | 扫描一册（`code` + `location_code`） |
| POST | `/inventory/sessions/{id}/close` | librarian+ | 关闭并冻结报告 |
| GET | `/inventory/sessions/{id}/report` | 登录 | 汇总 + 明细 |
| GET | `/inventory/sessions/{id}/export.csv` | librarian+ | 缺失/错架/未知导出 |
| POST | `/labels/data` | librarian+ | 取标签数据（≤ 500） |
| GET | `/audit` | admin | 审计查询 |
| GET | `/audit/export.csv` | admin | 审计导出 |
| GET | `/settings` | 登录 | 读取配置 |
| PUT | `/settings` | admin | 更新配置 |
| GET | `/system/info` | 登录 | 版本/规模/备份状态 |
| POST | `/system/backup` | admin | 立即备份 |
| GET | `/healthz` | 匿名 | 存活 + DB 检查（不含敏感信息） |

### 10.3 关键响应示例

`POST /scan/resolve`：

```json
{
  "kind": "item",
  "item": {
    "id": "0193...",
    "code": "EIN-00000001-95",
    "status": "available",
    "location": {"code": "A-01", "name": "书架 A-01"},
    "book": {"id": "0193...", "title": "…", "authors": "…", "isbn13": "978…"}
  },
  "active_loan": null
}
```

`POST /loans/batch` 冲突：

```json
{
  "type": "https://einsteinium.local/problems/item-not-available",
  "title": "馆藏当前不可借",
  "status": 409,
  "code": "ITEM_NOT_AVAILABLE",
  "detail": "EIN-00000001-95 当前状态为 on_loan",
  "item_code": "EIN-00000001-95",
  "request_id": "…"
}
```

### 10.6 MCP / Harness Skill（已实现）

`elib serve` 通过 `/mcp` 的 MCP Streamable HTTP 端点提供工具（HTTPS 复用现有 8443 监听器）；不再提供 stdio 二进制：

- `search_books`: query/tag/limit
- `get_book`: id/isbn
- `create_book_from_isbn`: isbn/copies
- `add_book_copies`: id/count
- `update_book`: 题名/副题名/作者/出版社/年份/页数/价格/简介/类型标签
- `list_tags`

工具集中**没有**账号管理、借出、归还、保留/释放。Skill 文件在 `skills/elib-catalog/SKILL.md`，MCP 注册示例在 `mcp.example.json`。端点必须使用 Bearer service token；生产环境使用 HTTPS。

## 11. 前端架构

### 11.1 两个 SPA

| | 管理端 | 手机端 |
| --- | --- | --- |
| 入口 | `/` | `/m` |
| 构建 base | `/` | `/m/` |
| UI 库 | Ant Design 6 | antd-mobile 5 |
| 主要场景 | 编目、导入、盘点、标签、审计 | 扫码查书、借还、扫 ISBN 建书 |
| 布局 | 左侧导航 + 内容区 | 单列、底部操作栏 |
| 最低宽度 | 1024 px（推荐 1280） | 360 px |

共享：`packages/api-client`、`packages/shared`（ISBN/馆藏码校验、格式化）、类型定义、错误码文案。

### 11.2 管理端路由

```
/login
/                       仪表盘（今日借还、逾期、在架、待补全书目）
/catalog                书目列表（搜索/筛选）
/catalog/new            新建书目（ISBN 查询 + 手工）
/catalog/:id            书目详情 + 副本
/items                  馆藏列表
/borrowers              借阅人
/borrowers/:id
/circulation            借出 / 归还 / 续借工作台
/inventory              盘点会话列表
/inventory/:id          盘点执行 + 报告
/labels                 标签打印
/labels/print           打印视图（独立布局，无导航/侧边栏）
/imports                导入批次
/imports/:id
/audit                  审计（admin）
/settings               设置（admin）
/users                  用户（admin）
```

### 11.3 手机端路由

```
/m/login
/m                      首页：扫码按钮、手工输入、最近操作
/m/scan?mode=lookup|checkout|return|add
/m/book/:id
/m/borrower/:id         选择借阅人（借出前）
/m/result               操作结果
```

### 11.4 状态与数据流

- TanStack Query 管服务端状态；`staleTime`：列表 30s、详情 10s、设置 5min。
- Query key：

```
['me']
['books', {q,page,...}]
['book', id]
['items', {q,status,location,...}]
['item', id]
['borrowers', {q,page}]
['loans', {status,overdue,borrower_id,...}]
['inventory', id]
['imports', page]
['job', id]
['settings']
['audit', filters]
```

- 借出/归还成功后失效：`loans`、`items`、`item`、`book`、仪表盘。
- 时间统一用 dayjs + `timezone` 插件按 `Asia/Shanghai` 格式化，不随设备时区变化；相对时间（“3 天前”）仅用于辅助展示。
- 表单：AntD Form；提交按钮 loading 防重复；错误映射 `code → 中文文案`。
- 全局错误边界 + 路由级 Suspense；会话过期统一跳登录。

### 11.5 扫码模块

```
features/scanner/
├── ScannerPage.tsx        # 全屏取景 + 状态机
├── useQrScanner.ts        # @zxing/browser 封装
├── decodeImage.ts         # 拍照/相册图片解码
├── parsePayload.ts        # 客户端预解析（仅提示，服务端为准）
└── ScannerFallback.tsx    # 手工输入
```

状态机：`idle → requesting → scanning → resolving → result → (continue | error)`。

- 允许格式：`QR_CODE`、`EAN_13`（ISBN）。其他格式忽略。
- 去重：同一 payload 1.5s 内只处理一次。
- 成功后震动 50ms + 短音（WebAudio，需用户手势后解锁）。
- 权限被拒：展示浏览器设置指引 + 拍照/手工入口。
- 非 `window.isSecureContext`：不启动实时取景，直接进入拍照/手工模式。
- 手电筒：`track.applyConstraints({advanced:[{torch:true}]})`，不支持则隐藏。
- 所有解析结果以服务端 `/scan/resolve` 为准，客户端解析只用于提前提示。

### 11.6 打印视图

- 独立路由 `/labels/print`（不套管理端布局），只用打印 CSS，避免导航/阴影进入纸张。
- `@page { size: A4; margin: 0 }`；标签容器 `break-inside: avoid`。
- 打印前 `window.print()`；提示用户关闭页眉页脚、缩放 100%。
- 二维码用 `qrcode` npm 包生成 SVG（矢量，打印清晰），不请求服务端图片。

### 11.8 登录二维码与导出入口

- 登录页与顶栏「手机端」按钮使用 `qrcode.react` 渲染 `/health.lan_url` 二维码。
- 图书馆员/图书管理员在书目页看到「导出 Excel」，调用 `GET /books/export.xlsx`，浏览器下载 `elib-books.xlsx`。

## 12. 移动扫码与 HTTPS

### 12.1 为什么必须 HTTPS

浏览器只在**安全上下文**（HTTPS 或 `http://localhost`）暴露 `navigator.mediaDevices.getUserMedia`。若手机通过明文 `http://192.168.x.x` 访问：

- 实时取景不可用；
- `<input type="file" accept="image/*" capture="environment">` 仍可调起系统相机拍照（不受安全上下文限制），拍照后在前端解码。

当前版本默认走**单端口 HTTPS**（`enable_https = true` → 8443）：管理端与手机端同源，手机打开
`https://<IP>:8443/m/` 即处于安全上下文，实时扫码可用；只有把 `enable_https` 关掉（退回 `http_port`）时，
才需要靠下面的拍照兜底。
因此 v1 同时提供两条路径：

1. **主路径**：HTTPS + 自签证书 + 实时扫码；
2. **兜底**：任意协议下的拍照识别 + 手工输入。

### 12.2 证书生成与信任

**运行期生成**（`crates/server/src/certgen.rs`，P-256 / ECDSA-SHA256，`rcgen` + ring）：

- 启动时 `[tls].auto_generate = true`（默认）且证书缺失 → 生成自签 CA（10 年）+ 服务器证书（825 天）
  + iOS `mobileconfig`，写到 `certs/`；私钥 POSIX 下 0600。
- CA 一旦生成就复用；手机只需安装 / 信任一次。
- 服务器证书的 SAN = `localhost`、`127.0.0.1`、`[server].public_host`（未配置时为探测到的局域网 IPv4；
  若填主机名则用 DNS SAN）。**不再写入 `<hostname>.local`**：手机主线走局域网 IP。
- `[server].public_host` 是单一事实源：同时决定证书 SAN、`/api/v1/health` 的 `lan_url`、二维码与 `/setup` 页 URL。
  支持写 `192.168.1.20`、`https://192.168.1.20:8443/m/` 等写法（自动去掉协议/端口/路径）。
- `[tls].regenerate_on_ip_change = true`（默认）：启动时比对现有叶证书的 SAN，缺当前地址就用**原 CA** 重签，
  手机无需重装；证书过期或无法解析时也会自愈重签。只做"必需项子集"判断，证书里多出的旧地址不会触发轮换。
- `[tls].auto_generate = false`：完全交给外部 CA 管理——不生成、不探测 IP、不重签，只按 `cert_path`/`key_path`
  是否存在决定是否启用 HTTPS。
- 生成失败不阻断启动：已有证书则继续用，没有则降级 HTTP 并在日志说明原因。
- 旧版脚本生成的 **RSA CA** 可以继续复用：`rcgen` + ring 能从 PEM 读入 RSA 私钥并签发（PKCS#1 v1.5 + SHA-256），
  只是 ring 不能**生成** RSA 密钥。因此新生成的 CA/叶证书一律 P-256，而历史上由 `gen-cert.sh` 产的 RSA CA
  仍可用于自动重签叶证书（实测：老 RSA CA + 新 P-256 叶证书，链校验通过）。

`scripts/gen-cert.sh` / `scripts/gen-cert.ps1` 仍保留，用于**预置/外部签发**（把证书放到配置路径后
`auto_generate` 可以关掉），不再被发行流程调用。

手机信任步骤（写入 `docs/ops.md`）：

- **iOS**：AirDrop/邮件安装 CA 描述文件 → 设置 → 通用 → 关于本机 → 证书信任设置 → 启用完全信任。
- **Android**：设置 → 安全 → 加密与凭据 → 安装 CA 证书；Chrome 需信任用户 CA。
- 不信任证书时：浏览器会警告；即使选择继续，实时摄像头也可能不可用 → 使用拍照模式。

服务器只监听**一个端口**（单端口模型），管理端 / 手机端 / 证书页 / API 全部按路径区分：

| 路径 | 内容 |
| --- | --- |
| `/` | 管理端 SPA（`web.admin_dir`） |
| `/m/` | 手机端 SPA（`web.mobile_dir`） |
| `/setup`、`/setup/ca.crt`、`/setup/ca.mobileconfig` | 手机安装 CA 的说明页与下载 |
| `/api/v1/**` | 接口 |

协议与端口由"实际是否启用 HTTPS"决定：证书可用时监听 `https_port`（8443，手机实时扫码必须走 HTTPS），
否则退回 `http_port`（8787，手机端自动降级为拍照识别）。同源同端口让 Cookie / CSRF / 摄像头安全上下文
天然一致，不再有"管理端在 8787、手机端在 8443"的跨端口问题；`firewall::web_port()` 是这条规则的唯一实现，
监听、URL、二维码、防火墙放行端口都用它。

- **IPv4 + IPv6 双栈**：默认 `bind = "0.0.0.0"` 与 `bind_ipv6 = "::"`，同一个端口每族各起一个监听。
  某族监听失败（例如系统禁用 IPv6）只告警并继续在另一族上服务；`bind_ipv6 = ""` 可关闭 IPv6。
  只绑回环 IPv4（`bind = "127.0.0.1"`）时，默认的 `::` 会自动收窄为 `::1`，不会把 IPv6 暴露到局域网。

### 12.3 地址发现

`[server].public_host` 为空时，用 `net::detect_local()`（枚举网卡，跳过回环/链路本地/虚拟网卡，私有 IPv4 与
全局 IPv6 优先）拿到两族地址，按 `[server].address_family`（默认 `ipv6`）选主地址；另一族作为次地址。
证书 SAN 始终同时包含 `localhost`、`127.0.0.1`、`::1` 与**两族各一个本机地址**，所以 IPv4/IPv6 的
HTTPS 都能通过校验。

启动时打印两族地址（主地址在前，另一族缩进一行），并打印监听地址：

```
管理端  https://[240e:358:d63f:b00::1]:8443/
        https://192.168.1.23:8443/
手机端  https://[240e:358:d63f:b00::1]:8443/m/
        https://192.168.1.23:8443/m/
手机设置 https://[240e:358:d63f:b00::1]:8443/setup
监听    https 0.0.0.0:8443  [::]:8443（同一端口，按路径区分两套页面）
```

二维码 / `/api/v1/health` 的 `lan_url` 用主地址，即 `address_family` 指定的那一族（默认 IPv6）。
`public_host` 显式指定时只认它（不再自动补本机其他地址），次地址为空。

并用 `qrcode` crate 在终端渲染手机端 URL 的二维码，减少手输。mDNS 依赖 macOS Bonjour 主机名，非保证项。

首次监听 `0.0.0.0` 时 macOS 会弹出“是否允许接受传入网络连接”，必须允许；否则手机无法访问。若管理员更换 Wi-Fi 或 IP 变化，地址与证书都要重新确认。

### 12.4 发行版打包（单文件可执行程序）

`scripts/publish.ps1`（Windows）与 `scripts/publish.sh`（macOS/Linux）产出一个**单文件可执行程序**加一个 zip；目标机器不需要 Node、pnpm、Rust 或 OpenSSL。

直接运行：不带任何子命令启动时默认进入 `serve`（`Cli.command: Option<Command>` + `ServeArgs` 的手写 `Default`
提供 `config.toml`），因此**不需要任何启动参数**。需要显式指定配置时才用
`einsteinium-library[.exe] serve --config <路径>`。

控制台准备（`console::prepare()`，`main` 的第一步，仅 Windows 有实际动作）：双击启动时有**两类**不同的"乱码"。

1. **中文乱码**：程序（`println!` / `tracing`）写的是 UTF-8 字节，而中文 Windows 控制台默认代码页是 936（GBK），
   按 GBK 解释 UTF-8 字节就是乱码。从 PowerShell 7 启动看着正常，是因为 pwsh 自己按 UTF-8 解码后重新渲染。
   → 在**确实连着控制台**时 `SetConsoleOutputCP(65001)`。stdout 被重定向时 `GetConsoleOutputCP()` 返回 0，不做处理。
2. **ESC 序列被当文字打印**：`tracing` 默认给日志加 ANSI 颜色，只有控制台开启
   `ENABLE_VIRTUAL_TERMINAL_PROCESSING` 时才会被解释，否则原样显示成 `←[2m2026-…`，看着也像乱码。
   → 主动 `SetConsoleMode(… | VT)`；**开不起来就让 tracing 关掉 ANSI**（`.with_ansi(false)`），
   宁可没有颜色也不要脏输出。重定向场景同样关掉 ANSI，避免日志文件里混进 ESC 字节。

横幅里会打印一行 `控制台: 代码页 65001（UTF-8）· ANSI 颜色 可用`，只在真有控制台时出现——排障时一眼能确认
"到底切没切、颜色会不会被当文字打印"。如果中文显示成方块（□□□）而不是乱码，那是**字体**缺少 CJK 字形，
不是编码问题：在窗口属性里换成 `Consolas`/`新宋体` 即可。

**不采用 `<activeCodePage>UTF-8</activeCodePage>` 清单**：该清单项影响的是进程 A-API 代码页（`GetACP()`）
与新控制台的初始代码页，而本程序输出的是自己写的字节、代码页由 `SetConsoleOutputCP` 显式切换，走同一条渲染
路径，所以清单不会带来额外效果；它还要求 Windows 10 1903+，并会顺带改变子进程（如 `netsh`）的 A 代码页，
收益为零而变量更多。

两个脚本共用同一套流程与自检标准：前端构建 → `cargo test --workspace` → 组装嵌入根（清空开发机
`proxy_url` / `google_api_key`）→ `cargo build --release -p elib-server` → 打包 zip + SHA256 → 空目录启动自检。

- Windows：`packageName = einsteinium-library-<version>-<arch>`，产物含 `einsteinium-library.exe`；
  因 release exe 带 `requireAdministrator` 清单，非交互自检用同源 debug 构建。
- macOS/Linux：`packageName = einsteinium-library-<version>-<platform>-<arch>`（`macos`/`linux`，`x64`/`arm64`），
  产物含无后缀的 `einsteinium-library`；无 UAC，自检直接运行 release 产物。
- 自检配置使用随机端口、`public_host = "127.0.0.1"`、`bind = "127.0.0.1"`、关闭防火墙写入；
  校验 9 项运行期资源、已有 `config.toml` 不被覆盖、`admin / Changeme_123` 登录、`/`、`/m/`、`/setup`、
  `/api/v1/health` 全部 200。

构建期（`crates/server/build.rs`）把下列内容编进二进制：

| 资源 | 来源 | 说明 |
| --- | --- | --- |
| `config.toml` | 打包脚本生成的发行配置 | 清空开发机的 `proxy_url` 与 `google_api_key`；`public_host` 默认空串 |
| `apps/admin-web/dist/**` | `pnpm build:web` | 管理端静态资源 |
| `apps/mobile-web/dist/**` | `pnpm build:web` | 手机端静态资源 |

**证书不内嵌**：由 12.2 的运行期生成逻辑在首次启动时生成，所以每台机器有自己的私钥，
也不会把打包机的局域网 IP 固化进发布物。

运行期（`crates/server/src/embed.rs`）解析“运行目录”并释放缺失资源：

1. `ELIB_HOME` 环境变量；
2. 当前工作目录已有 `config.toml`（开发/运维就地运行，行为与仓库一致）；
3. 可执行文件所在目录（便携运行）；
4. 程序目录不可写时退回 `%LOCALAPPDATA%\EinsteiniumLibrary`（macOS/Linux 为 `$XDG_DATA_HOME` 或 `~/.local/share`）。

释放规则是**只写缺失文件**：运维改过的配置、前端资源不会被覆盖；要恢复内置版本删除对应文件重启即可。
释放后进程切到运行目录，`config.toml` 里的 `certs/`、`apps/`、`data/` 等相对路径因此无需改动。

首次启动（`users` 表没有可用账号）自动创建初始管理员 `admin / Changeme_123`
（`elib_app::auth::BOOTSTRAP_ADMIN_*`），终端横幅与 WARN 日志都会提示立即改密码；
该逻辑幂等，之后每次启动都不会重复创建。发行包自检会用这个口令走一次真实登录接口。

打包脚本的验收链：前端构建 → `cargo test --workspace` → `cargo build --release`
→ 组装 zip → 在空目录**不带参数**启动程序，校验 `certs/`（运行期生成）、`apps/*/dist`、`data/elib.db`、
已有 `config.toml` 未被覆盖、`admin / Changeme_123` 可登录、HTTPS 可用。任何一步失败即中止并保留现场。

已知限制：发行包自检不覆盖真机安装证书；`auto_generate=false` 时证书完全由运维负责（过期/换 IP 都不会自动处理）。
自检用临时随机端口，因此自检配置里固定 `manage_firewall = false`，避免往本机防火墙写入垃圾规则。

### 12.5 Windows 入站防火墙（仅 Windows）

Windows 默认拦截未放行的入站连接，表现为"本机浏览器能开管理端、手机却一直超时"。因此 `serve` 启动时（`crates/server/src/firewall.rs`）：

| 行为 | 说明 |
| --- | --- |
| 触发条件 | `[server].manage_firewall = true`（默认）。**仅 Windows 编译**；Linux/macOS 的 `ensure` 直接返回 `Unsupported`，不执行任何命令、不产生副作用 |
| 规则 | 固定名 `Einsteinium Library`，`dir=in action=allow protocol=TCP`，`localport` = `http_port`（HTTPS 开启时再 `,https_port`），`profile` = `[server].firewall_profile` |
| 幂等 | 先 `netsh advfirewall firewall show rule name=...`：退出码 0 视为已存在，用 `set rule ... new localport/profile/enable=yes` 刷新（改端口能跟上）；否则 `add rule` |
| 权限 | 写规则需要管理员。**服务本身仍以普通用户运行**，只有"写规则"这一步通过 UAC 提权（见下） |
| 无黑框 | 调用 `netsh` 时加 `CREATE_NO_WINDOW`，双击启动不会闪控制台 |
| 参数传递 | 按 argv 逐个传（不拼命令行字符串），规则名/描述里的空格与引号不会被拆错 |

默认 `firewall_profile = "any"`：Windows 常把陌生 Wi-Fi 标为"公用网络"，只放行专用/域会让手机连不上；只在自己信任的网络里用，或改成 `private,domain` 收窄。

#### 以管理员运行（release 版嵌入 `requireAdministrator` 清单）

写防火墙规则必须管理员。**release 版 exe 由 `crates/server/build.rs` 在链接时嵌入
`/MANIFESTUAC:level='requireAdministrator'`**：双击时 Windows 自己弹出一次 UAC，同意后
**进程从头就是管理员**，`firewall::ensure` 直接调用 `netsh` 即可。

因此这里**没有任何运行期提权逻辑**：不再检测是否提权、不再 `ShellExecuteW(runas)` 重新拉起自己、
也不需要判断"提权子进程是否写成功"（此前基于 `nonce` + 轮询 + 状态比对的那套实现连同 `firewall-apply`
隐藏子命令一起删除，它反复出现"用户点了『是』却报超时"的误报）。

| 行为 | 说明 |
| --- | --- |
| 触发条件 | `[server].manage_firewall = true`（默认）且运行在 Windows |
| 规则 | 固定名 `Einsteinium Library`，`dir=in action=allow protocol=TCP`，`localport` = 单端口（`firewall::web_port`），`profile` = `[server].firewall_profile` |
| 幂等 | 先 `netsh ... show rule name=...`：退出码 0 视为已存在，用 `set rule ... new localport/profile/description/enable=yes` 刷新；否则 `add rule` |
| 跳过 | `<data.dir>/firewall-applied.txt` 记录上次成功应用的 `ports`/`profile`；一致且规则仍在 → 完全不动 `netsh` |
| 失败 | `netsh` 失败（例如 debug 构建没提权、被组策略阻止）只记 WARN + 打印**可直接复制**的命令，不阻断服务启动 |
| 无黑框 | 调用 `netsh` 加 `CREATE_NO_WINDOW`，双击启动不会闪控制台 |
| 参数传递 | 按 argv 逐个传（不拼命令行字符串），规则名/描述里的空格与引号不会被拆错 |

清单只在 **release + MSVC** 上生效：debug 构建（`cargo run`、`cargo test`、打包自检）保持 `asInvoker`，
否则开发与自动化都会被 UAC 卡住；打包自检因此改用同一份源码 + 同一 `ELIB_EMBED_ROOT` 的 debug 版运行。

**绝不解析 `netsh` 输出的字段名**（踩过坑）：输出会随系统语言与控制台代码页本地化——同一台机器上，
PowerShell（CP 936）里是 `Profiles: Domain,Private,Public`，而本程序（控制台已切 UTF-8）里是
`配置文件: 域,专用,公用`。所以只用**退出码**判断规则是否存在。

代价：整个服务进程获得管理员令牌（它监听网络、解析 HTTP、持有数据库）。这是用户明确选择的取舍——
比"运行期二次提权 + 结果校验"简单可靠得多；只想普通用户跑的话把 `manage_firewall` 设为 `false` 并手动放行端口。

`netsh` 选择理由：所有 Windows 版本自带、无需新依赖、无 COM/服务依赖；纯函数（端口选择、`netsh` 参数、profile 规范化、状态匹配、手工命令）都有单测，实际命令只在 Windows 上执行。
## 13. 错误码

| code | HTTP | 场景 |
| --- | --- | --- |
| `AUTH_INVALID_CREDENTIALS` | 401 | 用户名或密码错误（统一文案） |
| `AUTH_SESSION_EXPIRED` | 401 | 会话过期/吊销 |
| `AUTH_FORBIDDEN` | 403 | 角色不足 |
| `AUTH_CSRF_INVALID` | 403 | CSRF token 缺失/不匹配 |
| `AUTH_RATE_LIMITED` | 429 | 登录限流/锁定 |
| `USERNAME_TAKEN` | 409 | 馆员用户名已存在 |
| `USER_NOT_FOUND` | 404 | 账号不存在 |
| `VALIDATION_ERROR` | 422 | 字段校验失败（含 `fields`） |
| `NOT_FOUND` | 404 | 资源不存在 |
| `CONFLICT_VERSION` | 409 | 乐观锁版本冲突 |
| `ISBN_INVALID` | 422 | ISBN 校验失败 |
| `ISBN_ALREADY_EXISTS` | 409 | 该 ISBN 已有书目，应追加副本 |
| `ITEM_CODE_INVALID` | 422 | 馆藏码格式/校验失败 |
| `ITEM_NOT_AVAILABLE` | 409 | 馆藏非 available |
| `ITEM_WITHDRAWN` | 409 | 已注销 |
| `ITEM_LOST` | 409 | 已遗失 |
| `BORROWER_INACTIVE` | 409 | 借阅人停用 |
| `LOAN_LIMIT_REACHED` | 409 | 超过借阅上限 |
| `LOAN_NOT_ACTIVE` | 409 | 借阅已结束 |
| `BOOK_NOT_AVAILABLE` | 409 | 可借/可保留数量为 0 |
| `BOOK_WITHDRAWN` | 409 | 书目已下架 |
| `BOOK_IN_USE` | 409 | 有在借/保留，不能下架 |
| `LAST_COPY` | 409 | 不能把馆藏减到 0，应下架 |
| `NO_AVAILABLE_COPY` | 409 | 借出/保留中的册数不能减少 |
| `RESERVATION_NOT_FOUND` | 404 | 保留记录不存在 |
| `RESERVATION_NOT_ACTIVE` | 409 | 保留已释放 |
| `INVALID_ROLE` | 422 | 旧 role 参数不合法 |
| `INVALID_TAGS` | 422 | 权限标签为空/不合法 |
| `INVALID_BOOK` | 422 | 书目编辑字段不合法 |
| `EXPORT_FAILED` | 500 | 生成 Excel 失败 |
| `RENEW_LIMIT_REACHED` | 409 | 续借次数用尽 |
| `RENEW_OVERDUE` | 409 | 逾期不可续借 |
| `IMPORT_PARSE_FAILED` | 422 | 文件无法解析 |
| `IMPORT_TOO_LARGE` | 413 | 超过大小/行数 |
| `JOB_NOT_RUNNING` | 409 | 任务状态不允许该操作 |
| `INVENTORY_CLOSED` | 409 | 会话已关闭 |
| `METADATA_PROVIDER_UNAVAILABLE` | 503 | 外部书目源不可用 |
| `IDEMPOTENCY_CONFLICT` | 409 | 同 key 不同请求体 |
| `BACKUP_FAILED` | 500 | 备份/校验失败 |
| `INTERNAL_ERROR` | 500 | 未预期错误（不泄露细节） |

## 14. 安全设计

- **认证**：Argon2id；会话 token 仅存哈希；Cookie HttpOnly/SameSite=Lax；TLS 下 Secure；登录轮换 token。
- **CSRF**：会话绑定 token + `X-CSRF-Token` 为主防线；Origin 只比较主机名（大小写不敏感、忽略端口/末尾点，允许回环与配置的局域网主机名），不匹配时拒绝并记录 origin/host 日志。
- **授权**：路由级 `RequireRole` + 用例级断言；默认拒绝。
- **输入**：所有字符串限长；ISBN/馆藏码强校验；上传限制扩展名、MIME、大小、行数；解析库设置上限。
- **输出**：JSON 序列化；导出 CSV 防公式注入；错误不返回 SQL/堆栈。
- **CSP**：`default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self'; frame-ancestors 'none'`。
- **网络**：不开启 CORS；仅监听配置的网卡；不提供公网隧道；README 提醒不要在路由器上做端口映射。
- **数据**：数据库/备份 0600；备份目录 0700；审计 append-only；借阅人手机号不在日志中输出。
- **依赖**：`cargo deny` + `pnpm audit`；锁文件提交；禁止来源不明的 crate/npm 包。

## 15. 性能与容量

| 指标 | 预算（本机，50k 数据） |
| --- | --- |
| 馆藏码精确查 | p95 ≤ 10 ms |
| 书目搜索（`LIKE`） | p95 ≤ 100 ms |
| 书目详情（含副本） | p95 ≤ 30 ms |
| 批量借出 5 册 | p95 ≤ 50 ms |
| 导入 50k 行（解析+入库，不含补全） | ≤ 120 s |
| 启动到可服务 | ≤ 1.5 s |
| 管理端首屏 JS（gzip） | ≤ 800 KB |
| 手机端首屏 JS（gzip） | ≤ 500 KB |
| 数据库体积 | ≤ 300 MB |

措施：

- 所有列表分页；禁止 N+1（详情用 2–3 条聚合查询）。
- SQLite：`journal_mode=WAL`、`synchronous=NORMAL`、`cache_size=-65536`（64 MB）、`temp_store=MEMORY`。
- 导入按 500 行事务批处理；进度更新每 100 行，避免频繁写。
- 搜索 250 ms 防抖；请求取消。
- 路由级代码分割；AntD 按需引入；打印页独立 chunk。
- 基准脚本：`elib-tools seed --books 50000 --items 50000` 生成数据，`docs/perf.md` 记录查询耗时与 `EXPLAIN QUERY PLAN`。

## 16. 可观测性

- 日志：tracing JSON 到 stdout；可选按日文件（`data/logs/`）；字段含 `request_id`、`user_id`、`route`、`latency_ms`。
- 请求 ID：入站 `X-Request-Id` 或生成 UUID；回写响应头；写入审计。
- 健康检查：`/healthz` 执行 `SELECT 1`，返回 `{status, version, db}`。
- 系统信息：`/api/v1/system/info` 返回版本、书目/馆藏/在借数量、最后备份时间、TLS 状态。
- 审计：登录成功/失败、用户管理、书目/馆藏写、借还续、导入、盘点关闭、设置变更、备份。
- 不做指标上报；如需 Prometheus，作为后续可选端点。

## 17. 部署与运维

### 17.1 配置

`config.toml`（启动目录，示例）：

```toml
[server]
bind = "0.0.0.0"
http_port = 8787
https_port = 8443
enable_https = true
cert_path = "certs/elib-cert.pem"
key_path = "certs/elib-key.pem"
ca_path = "certs/elib-ca.crt"
ca_mobileconfig_path = "certs/elib-ca.mobileconfig"
cookie_secure = false

[data]
dir = "data"

[web]
admin_dir = "apps/admin-web/dist"
mobile_dir = "apps/mobile-web/dist"

[metadata]
providers = ["google_books", "open_library", "douban"]
proxy_url = "http://192.168.1.25:7890"
timeout_seconds = 15
cache_ttl_days = 30

[loan]
# 默认值，可在 settings 中覆盖；见第 19 节
member_days = 30
member_max_items = 5
member_renewals = 1
member_renew_days = 14
intern_days = 14
intern_max_items = 3
intern_renewals = 1
intern_renew_days = 7
guest_days = 7
guest_max_items = 1
guest_renewals = 0
guest_renew_days = 0

[backup]
enabled = true
time = "03:00"
keep = 14
```

环境变量可覆盖（`ELIB_SERVER__HTTP_PORT` 等），优先级：CLI > env > 文件 > 默认。

`[loan]` 只是**首次初始化**写入 `settings` 的默认值；运行期以 `settings` 为准，管理员修改后立即生效，不再受配置文件影响。

### 17.2 启动方式

- 开发：`pnpm dev`（后端 + 两个 Vite）。
- 生产：`pnpm build` 产出 `web/admin`、`web/mobile` 与 release 二进制；`elib serve --config config/prod.toml`。
- 静态路由：`/api/*` 与 `/healthz` 不回落；`/m` 重定向到 `/m/`；`/m/*` 返回手机端 `index.html`；其余非文件路径返回管理端 `index.html`。`/m` 的静态资源以 `/m/` 为 base。
- 可选 launchd plist（`scripts/com.einsteinium.library.plist`），登录自启；M10 提供，不强制。
- 首次启动前执行 `elib admin create`。

### 17.3 升级

1. 备份（自动或手动）；
2. 替换二进制与 `web/`；
3. `elib migrate`（或 serve 启动时自动执行，带备份）；
4. 健康检查 + 冒烟：登录、搜索、借还各一次；
5. 迁移失败自动回滚到备份并拒绝启动。

### 17.4 单二进制（延后）

v1 静态资源从磁盘读取，便于调试与热替换。后续可用 `rust-embed` 打包为单二进制 + Tauri 外壳；目录结构不变。

## 18. 测试策略

| 层 | 工具 | 重点 |
| --- | --- | --- |
| 领域 | `cargo test -p elib-domain` | ISBN/馆藏码校验、借阅/续借规则、盘点分类、标签分页 |
| 应用 | fake 端口 + `Clock` | 事务编排、冲突回滚、幂等重放 |
| 基础设施 | 临时 SQLite + 真实迁移 | 查询正确性、并发借出唯一约束、备份恢复 |
| API | axum `oneshot` | 认证、角色、problem+json、分页、上传限制 |
| 前端 | Vitest + RTL + MSW | 扫码解析、表单、三态、打印布局 |
| E2E | Playwright | 登录→建书→借出→归还、导入、盘点、打印预览 |

手工验收清单（每次发版）：

- 真机 iOS/Android：HTTPS 实时扫码、拍照识别、证书不受信时的降级提示；
- 标签打印：校准页、实际不干胶对齐、扫码回读；
- 5 万数据：搜索、借出、导入性能；
- 备份恢复演练。

## 19. 默认业务参数（待业务确认）

| 参数 | member（正式成员） | intern（实习生） | guest（访客） |
| --- | --- | --- | --- |
| 借期（天） | 30 | 14 | 7 |
| 最多在借（册） | 5 | 3 | 1 |
| 可续借次数 | 1 | 1 | 0 |
| 每次续借（天） | 14 | 7 | 0 |

- 到期时间 = 借出当地日期 + 借期，取当地 23:59:59。
- 上限按册数；不计罚款；逾期仅在系统内标红、可导出。
- 参数存 `settings`，管理员可改；已发生的借阅使用快照，不受影响。

## 20. 演进路线

| 方向 | 触发条件 | 迁移路径 |
| --- | --- | --- |
| 读者账号/OPAC | 需要成员自助查借阅 | 新增 `reader` 角色与登录，复用 borrowers 表；流通用例增加“本人操作”授权 |
| 预约/排队 | 热门书等待 | 新增 `reservations` 表与归还时通知；续借检查预约 |
| 罚款 | 需要押金/赔偿 | 新增 `charges`/`payments`，金额分；规则引擎扩展 |
| 统计报表 | 需要月度报告 | 只读查询层 + 物化汇总表；不改核心表 |
| 手机盘点 | 移动扫架 | 复用 inventory API；扫码端加会话模式 |
| 多分馆 | 第二个地点 | `locations` 增加 `branch`；权限按 branch 过滤；考虑 Postgres |
| 数据量 > 50 万 | 性能瓶颈 | 仓储端口不变，切 Postgres；SQLite 保留为开发模式 |
| 桌面壳 | 不想开浏览器 | Tauri 包一层，指向本地端口；API 不变 |
| 元数据质量 | 免费源不足 | 接入付费 Provider 或批量导入表格；端口不变 |

## 21. 风险与对策

| 风险 | 影响 | 对策 |
| --- | --- | --- |
| 5 万 ISBN 免费补全不可行 | 书目大量空白 | 明示配额；优先子集；支持表格/付费源；允许 pending 状态长期存在 |
| ISBN 清单脏数据（重复、错号） | 虚假馆藏 | 强校验 + 去重报告 + 默认一册 + 人工确认 |
| 手机不信任自签证书 | 实时扫码不可用 | 拍照兜底 + 手工输入；提供图文信任指引 |
| 标签纸张/打印机偏移 | 二维码错位 | 校准页 + 可调边距 + 预设；先打样再批量 |
| 中文搜索无分词 | 相关性差 | v1 接受子串匹配；数据量大时启用 FTS5 trigram |
| 单机故障/磁盘损坏 | 数据丢失 | 每日自动备份 + 迁移前备份 + 恢复演练；建议外置盘/NAS 副本 |
| 浏览器差异（iOS Safari） | 扫码兼容问题 | 只用标准 API；降级路径；真机清单 |
| HTTP 明文会话 | 局域网内被嗅探 | 默认推荐 HTTPS；HTTP 仅可信局域网并可关闭；文档明示风险 |
| 范围蔓延 | 延期 | v1 边界写死；新需求进 Backlog，不插入里程碑 |

## 22. 开放问题

见 `HANDOFF.md`「待确认问题」。在确认前，本文第 19 节的默认参数生效；标签默认使用 64×34 mm 3×8 预设。
