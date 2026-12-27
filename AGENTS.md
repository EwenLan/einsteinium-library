# AGENTS.md — 工程契约与 Agent 协作指南

> 本仓库可能长期由 AI Agent 迭代开发。本文件是**硬性工程契约**：定义技术栈、分层、命令、测试、安全与文档纪律。
> 版本：0.13 · 更新：2026-12-28 · 状态：**馆藏册/用户编码 + 无编码借还 + 标签权限 + 借还/保留 + 导出/MCP 可运行，v1 完整业务未实现**

## 1. 指令优先级

当出现冲突时，按以下顺序执行：

1. 用户当前消息中的明确要求；
2. 本文件（AGENTS.md）；
3. `DESIGN.md`（结构与算法）；
4. `DECISION.md`（已接受的架构决策）；
5. `TASKS.md` / `HANDOFF.md`（当前计划与上下文）。

若用户要求与文档冲突：执行用户要求，但**同一会话内**必须更新相关文档，并在 `HANDOFF.md` 记录变更原因。不得默默偏离。

## 2. 项目一句话

Einsteinium Library：面向小型工作室、约 5 万册藏书的自托管借阅管理系统。Rust 后端单机运行，React + Ant Design 桌面管理端，手机浏览器扫码端（局域网访问），数据落 SQLite。

## 3. 每次会话开始必读

顺序不可省：

1. 本文件；
2. `DESIGN.md` 的「领域模型 / 数据模型 / 算法 / API」章节；
3. `TASKS.md`：找到进行中（DOING）和下一个 TODO；
4. `HANDOFF.md`：最近一次会话日志与待确认问题；
5. `git status` 与 `git log --oneline -10`，确认工作区状态。

如果 `HANDOFF.md` 的「当前状态」与本文件冲突，先修正文档再写代码。

## 4. 当前状态（2026-12-28）

- 已落地**可运行的标签权限馆藏管理系统**：馆藏册 `items`（馆藏码待绑定）、用户编码 `PT-`、无编码借还；Rust 服务 + SQLite（metadata_cache / books / user_tags / book_tags / sessions / loans / reservations）+ 手机扫码采编/流通/查询 + 管理端 + MCP HTTP 端点；`pnpm start` 可启动。
- 已实现：Cargo workspace（domain/app/infra/db/jobs/runtime/agents/api/server/mcp）、启动目录 `config.toml`、Provider 链、SQLite 迁移、ISBN 校验（含附加码/附加二维码过滤）、书目查询/录入、Argon2id、会话/CSRF、**多权限标签**（admin/librarian/book_manager/reader 可组合，admin 仅账号管理）、账号创建/编辑/重置密码/软删除/标签编辑、馆藏计数、扫码采编、重复 ISBN 确认、增/减馆藏二次确认、下架、借出/归还/保留/释放、书目类型标签与按标签搜索、图书馆员编辑书目元数据、Excel 全量导出、桌面 3 秒实时动态、登录页/顶栏手机端二维码、MCP 书目工具 + Harness SKILL、HTTPS 自签 CA。
- **尚未实现**：馆藏码绑定/二维码标签/位置、借阅人档案、批量借还/续借、盘点/标签打印/批量导入、审计日志写入、书目/流通列表仍为 3 秒轮询（导出 Job 已用 SSE）、OpenAPI、seed、CI、`gen:api`/`check:api`/`backup`。
- **容量测试（2026-12-18）**：测试库已扩到 100 万册；Go `-ramp` read 在 16～4096 并发 0 错误，8192 并发出现 5s 客户端超时；写入/导入/导出未在百万册上验收，仍按 M10-01 跟踪。
- **流控（2026-12-18）**：Phase 1/2/3 已实施：并发/速率、登录/MCP/SSE/导出挂起、Provider 熔断、自适应读预算（默认关闭）；99 个 Rust 测试；DB acquire timeout 等见 TASKS M11-22。
- **数据库边界**：所有 SQLite 打开、迁移、连接池与 SQL 仓库都在 `elib-db`；`elib-server`/`elib-mcp`/`elib-api`/`elib-infra` 不再直接依赖 `sqlx` 或创建 `SqlitePool`。
- **运行时演进方向**：单程序 `elib`（serve/mcp/admin）、固定线程与 Worker、内存 JobScheduler、Immediate/Durable Agent + FSM；设计见 `docs/RUNTIME_ARCHITECTURE.md` 与 `docs/AGENT_PLATFORM_DESIGN.md`；当前已有内存 Agent 平台与异步导出 Job/SSE；借还保留已接入 Immediate Agent（统一 AgentPlatform）、SQLite 同事务命令幂等与 Immediate 闸门；启动持有 `data/elib.lock`；MCP 现已由 `elib serve` 的 `/mcp` HTTPS/HTTP 端点提供（Bearer 服务令牌）；不再提供 stdio 或独立 `elib-mcp` 二进制。
- 当前可用命令：`pnpm install`、`pnpm typecheck`、`pnpm build:web`、`pnpm start`、`pnpm cert`（macOS/Linux）、`pnpm cert:win`（Windows）、`pnpm package`（Windows 发行打包）、`pnpm package:unix`（macOS/Linux 发行打包）、`cargo test --workspace`、`cargo run -p elib-server -- admin create ...`、`admin reset-password ...`；Go 压测套件见 `tools/loadtest`。其余命令是目标契约，随 M1+ 落地。
- 严禁在 README、HANDOFF 或提交信息中把未实现功能描述为已可用。

## 5. v1 产品边界

### 5.1 必须实现（v1）

| 能力 | 说明 |
| --- | --- |
| 书目与馆藏 | 书目记录 + 每册副本（馆藏码、位置、状态、购入信息） |
| 借阅人档案 | 馆员维护的借阅人（姓名、类型、联系方式），**不登录** |
| 流通 | 借出（支持批量）、归还、续借、逾期标记（查询派生） |
| 盘点 | 桌面端按位置建盘点会话，扫架对账，导出缺失/错架/未知清单 |
| 标签 | A4 不干胶网格标签，浏览器打印或存为 PDF |
| 导入 | ISBN 清单（CSV/XLSX）批量建书目与馆藏，异步任务、错误报告 |
| 书目补全 | 按 ISBN 在线查询（可插拔 Provider）+ 缓存 + 手工补录 |
| 账户 | 多权限标签：admin（仅账号管理）/ librarian / book_manager / reader 可组合 |
| 审计 | 登录、写操作、导入、盘点、备份等关键事件留痕 |
| 设置 | 借阅规则、标签模板、馆名等可配置 |

### 5.2 明确不在 v1（见 TASKS.md Backlog）

读者自助账号与 OPAC、预约/排队、罚款与押金、邮件/短信通知、统计报表模块、手机盘点、热敏标签机、Tauri 桌面壳、多分馆/调拨、MARC 导入导出、封面 OCR、国际化、云同步、离线模式。

## 6. 技术栈

| 层 | 选型 | 约束 |
| --- | --- | --- |
| 后端语言 | Rust stable ≥ 1.85，edition 2024 | `rust-toolchain.toml` 固定 |
| Web 框架 | axum 0.8.x + tokio | 不用 actix-web |
| 数据库 | SQLite（bundled）≥ 3.40，WAL | 单机嵌入式，不引入外部 DB |
| 数据访问 | sqlx 0.9（runtime-tokio + sqlite + migrate） | 只用参数绑定；`.sqlx` 离线元数据入库 |
| API 文档 | utoipa + OpenAPI 3 | 路由必须带 schema |
| TLS | rustls（axum-server 或 tokio-rustls） | 自签证书，见 DESIGN 第 12 节 |
| 前端 | React 19 + TypeScript 5.9（strict）+ Vite 7 | 不用 Next.js |
| UI | Ant Design 6（桌面）/ antd-mobile 5（手机） | 不引入第二套设计系统 |
| 服务端状态 | TanStack Query 5 | 不使用 Redux |
| 路由 | React Router | 两个 SPA 独立 |
| 测试 | Rust 内置 + sqlx 临时库；Vitest + Testing Library；Playwright | 见第 13 节 |
| 包管理 | pnpm ≥ 9，Node ≥ 22 | lockfile 必须提交 |
| 扫码 | `@zxing/browser` + `@zxing/library` | ISBN 扫描器只接受 EAN-13（不识别书旁 QR） |
| 导出 | rust_xlsxwriter（服务端） | Excel 全量馆藏；仅 librarian/book_manager 标签 |
| MCP | `elib serve` 的 `/mcp` Streamable HTTP | 只暴露书目查询/采编/编辑/增藏；无账号/借还/保留；Bearer service token |
| 日志 | tracing + tracing-subscriber | JSON 输出，请求 ID |

版本以 lockfile 为准。升级主版本必须单独提交，并附回归说明。

> 实际已验证 React 19.3 + antd-mobile 5.43 可安装、可构建；若后续升级出现 peer 冲突，允许回退到 React 18.3 并在 `DECISION.md` 记录，不得同时安装两个 React 版本。

## 7. 命令契约

根目录必须提供下列命令（当前已落地一部分，见第 4 节；改名必须同步本文件与 README）：

| 目的 | 命令 |
| --- | --- |
| 安装全部依赖 | `pnpm install` |
| 一键开发（后端 + 两个前端） | `pnpm dev` |
| 仅后端（默认读启动目录 `config.toml`） | `cargo run -p elib-server -- serve` |
| 创建管理员 | `cargo run -p elib-server -- admin create --username admin --display-name 管理员` |
| 重置密码 | `cargo run -p elib-server -- admin reset-password --username admin` |
| 前端单测 | `pnpm test` |
| 后端单测 | `cargo test --workspace` |
| 全量检查 | `pnpm check`（fmt + clippy + typecheck + test；lint 待接入） |
| 生成 API 客户端 | `pnpm gen:api` |
| 检查契约漂移 | `pnpm check:api` |
| 生成 5 万种子数据 | `cargo run -p elib-tools --bin seed -- --books 50000` |
| 生成本地 TLS 证书 | `./scripts/gen-cert.sh`（macOS/Linux）或 `pwsh -File scripts/gen-cert.ps1`（Windows，等价产物） |
| 生成发行版（Windows，单文件 exe + zip） | `pnpm package`（等价 `pwsh -File scripts/publish.ps1`；前端 + 测试 + release 编译 + 打包 + 自检） |
| 生成发行版（macOS/Linux，单文件可执行程序 + zip） | `pnpm package:unix`（等价 `bash scripts/publish.sh`；前端 + 测试 + release 编译 + 打包 + 自检） |
| 备份数据库 | `./scripts/backup.sh` |
| 生产构建 | `pnpm build` |
| 编译 MCP 库 | `cargo check -p elib-mcp`（无独立二进制） |
| 运行 MCP | `POST https://<host>:8443/mcp` + `Authorization: Bearer <ELIB_MCP_TOKEN>` |

默认端口：后端只监听**一个**端口——HTTPS 时 `8443`（管理端 `/`、手机端 `/m/`、证书页 `/setup`、API 同源），关闭 HTTPS 时 `8787`；管理端 dev `5173`；手机端 dev `5174`。开发时 Vite 代理 `/api` 到 `8787`。

## 8. 分层与依赖规则

目标依赖方向（箭头表示“可依赖”）：

```
elib-api ──> elib-jobs / elib-app ──> elib-domain
elib-db ──> elib-app / elib-domain
elib-jobs ──> elib-domain（无 I/O）
elib-runtime ──> elib-jobs
elib-agents ──> elib-app / elib-jobs
elib-infra ──> elib-app / elib-domain
elib-server ──> elib-api / elib-db / elib-jobs / elib-runtime / elib-agents / elib-infra
elib-tools ──> 任意（仅工具）
```

硬性规则：

- `elib-domain`：实体、值对象、业务规则、领域错误。**禁止**依赖 axum/sqlx/reqwest/文件系统/时钟。
- `elib-app`：用例（checkout、return、import…）与端口 trait（Repository、Clock、MetadataProvider、UnitOfWork）。不依赖具体实现。
- `elib-db`：唯一允许依赖 `sqlx` 的层；持有 `SqlitePool`、打开数据库、执行迁移，并实现所有 SQLite Repository trait。其他 crate 只能通过异步 Repository trait 或 `Database` 句柄访问数据库。
- `elib-infra`：HTTP 书目 Provider、封面抓取、Argon2、时钟等非数据库适配；禁止引入 `sqlx`。
- `elib-jobs`：Job/FSM/AgentDescriptor/Agent 端口；无 sqlx/axum/文件 I/O，当前 Job 状态只存在内存。
- `elib-runtime`：内存 JobScheduler、固定 Worker、SSE 事件广播；只依赖 jobs/tokio，不依赖具体业务。
- `elib-agents`：业务 Agent 的 descriptor + effect handler；不建线程/队列。
- `elib-api`：HTTP 路由、认证中间件、DTO 映射、OpenAPI。**不写业务规则**，不直接持有 `sqlx` 查询；Job API 只依赖 `elib-jobs::JobService` 端口。
- `elib-server`：配置、启动、静态资源、TLS、CLI、优雅停机，并在组合根注入运行时/Agent。
- 事务边界在 `elib-app`，通过 `UnitOfWork` 执行；禁止在 handler 中拼多个仓储写操作。
- 领域错误用 `thiserror` 定义；公开 API 不返回 `anyhow::Error`。
- 不在 `elib-domain` 中使用 `async`；异步只在 app/jobs/runtime/agents/infra/api。
- 前端 `packages/shared` 只能放纯函数与类型，不得依赖 React 或 DOM。

## 9. 数据规则

- 迁移只前进：`migrations/YYYYMMDDHHMMSS_*.sql`，已应用的迁移**不得修改**。
- 变更采用 expand → migrate → contract；新增 `NOT NULL` 列必须先回填，5 万行回填必须分批（每批 ≤ 500）。
- 软删除：`books` / `items` / `loans` / `borrowers` / `users` 禁止物理删除；用状态字段（`withdrawn`、`inactive`）。`sessions` 与过期 `idempotency_keys` 允许清理。
- 数据库访问边界：除 `elib-db` 外，任何 crate 不得 `use sqlx`、创建 `SqlitePool` 或自行执行迁移；`elib-db` 的 SQL 也不得被 API 层直接调用。
- 所有写操作必须与 `audit_logs` 在同一事务提交（由 UnitOfWork 统一做，避免遗漏；当前尚未写入审计）。
- 馆藏计数不变量：`total_copies = available_copies + borrowed_copies + reserved_copies`，任何操作不得为负；借出/归还/保留/释放由 SQLite 触发器维护，禁止直接改计数绕过。
- 权限是标签并集：`user_tags` 多行；`admin` 标签只授予账号管理，`librarian` 采编/编辑/导出/查询，`book_manager` 借还/保留/导出/查询，`reader` 只查询。不得用前端隐藏代替服务端校验。
- 书目类型标签存 `book_tags`，编辑与搜索都必须走规范化/参数绑定。
- 主键统一 UUIDv7（TEXT，36 字符）；馆藏册/用户编码使用 `CP-`/`PT-` 随机主体 + 校验位的独立业务码，由服务端生成，**永不复用**；馆藏码当前可为空，绑定前不可生成二维码标签。
- 时间统一存 UTC RFC 3339；业务日按 `Asia/Shanghai` 解释（到期日 = 当地 23:59:59）。界面统一按 `Asia/Shanghai` 显示（不随设备时区变化），避免手机与电脑时区不一致造成误读。
- 金额统一整数分（`*_cents`），禁止浮点。
- ISBN 入库前必须规范化与校验；`isbn13` 唯一（允许 NULL）。
- 借出/归还使用 `BEGIN IMMEDIATE`，依赖条件更新 + `rows_affected` 判冲突；SQLite `busy_timeout = 5000`，`foreign_keys = ON`，`synchronous = NORMAL`。
- 列表查询必须分页；禁止把 5 万行加载进内存或一次性渲染。

## 10. API 规则

- 前缀 `/api/v1`；JSON；字段 `snake_case`。
- 错误响应统一 `application/problem+json`：

```json
{
  "type": "https://einsteinium.local/problems/item-not-available",
  "title": "馆藏当前不可借",
  "status": 409,
  "code": "ITEM_NOT_AVAILABLE",
  "detail": "该馆藏状态为 on_loan",
  "request_id": "..."
}
```

- 错误码集中在 `elib-domain::ErrorCode` 与 `DESIGN.md` 错误码表；新增错误码必须同步。
- 鉴权与授权**只在服务端**判断；前端隐藏按钮只是体验，不是安全边界。
- 分页参数 `page`（1 起）/ `page_size`（默认 20，最大 100），响应含 `total`。
- 借出、归还、盘点扫描等非幂等写接口支持 `Idempotency-Key` 头；同 key 同请求体重放返回首次响应（24h）。
- 每个路由必须有 `#[utoipa::path]` 与请求/响应 schema；`pnpm gen:api` 后客户端代码变更必须一起提交。
- 破坏性变更必须升 `/api/v2` 或提供兼容期，并在 `DECISION.md` 记录。
- 上传限制：单文件 ≤ 20 MB，仅 `.csv` / `.xlsx`；解析行数上限 100,000。
- 认证接口不泄露“用户是否存在”；登录失败统一提示。

## 11. 前端规则

- TypeScript `strict: true`；禁止 `any`、`@ts-ignore`（确需时写 `@ts-expect-error` 并注释原因）。
- 服务端状态统一走 TanStack Query；query key 规范见 DESIGN。禁止在组件里裸 `fetch`，必须用 `packages/api-client`。
- 全局状态只允许“当前会话 + 主题 + 少量 UI 偏好”；业务数据不进全局 store。
- 组件与样式优先用 Ant Design token 与组件；不硬编码颜色/间距（除打印样式）。
- 所有用户可见文案集中到 `src/i18n/zh-CN.ts`，组件内不写死中文（打印模板除外）。
- 每个数据页面必须实现 loading / empty / error 三态；错误给出可操作提示。
- 表格服务端分页；搜索输入 250 ms 防抖；丢弃过期请求结果。
- 采编/流通页用 3 秒轮询实现近实时刷新；新增书目/馆藏变化显示在“实时动态”卡片。后续可替换 SSE，但不得在前端直接写业务计数。
- 登录页和顶栏必须显示手机端二维码；二维码目标来自 `/api/v1/health` 的 `lan_url`。
- MCP/SKILL 只能调用允许的书目工具；不得新增账号/借还/保留工具。
- 路由级懒加载。包体预算：管理端首屏 JS ≤ 800 KB gzip，手机端 ≤ 500 KB；CI 记录体积。
- 禁止 CDN、外部字体、外部统计脚本；必须兼容 CSP `default-src 'self'`。
- 扫码逻辑隔离在 `features/scanner`；必须同时支持：实时扫码（HTTPS）、拍照识别（HTTP 可用）、手工输入。非安全上下文必须自动降级并提示。
- 移动端触控目标 ≥ 44×44 px；扫码页保持屏幕常亮可选；操作成功给出声音/震动反馈（可用则用）。
- 日期使用 dayjs + `zh-cn`；数字与金额使用统一格式化工具。
- 无障碍：表单 label、键盘可达、焦点可见、对比度达标。

## 12. 安全规则

- 密码哈希 Argon2id（OWASP 参数：m=19456 KiB, t=2, p=1）；禁止明文、可逆加密或快速哈希。
- 会话使用服务端不透明随机 token（64 hex，存 SHA-256），Cookie `HttpOnly` + `SameSite=Lax`；`cookie_secure=true` 时加 `Secure`；登录时创建新会话。
- 除登录接口外，所有非 GET 请求以会话绑定的 `X-CSRF-Token` 为主防线，并校验 `Origin`（按主机名，容错大小写/端口/代理改写；回环与配置的局域网主机名放行）；登录接口豁免 CSRF（尚无会话），但受登录限流保护。
- 登录限流：同一用户名连续失败 5 次锁定 15 分钟（进程内即可，重启清零可接受并记录）。
- 每个接口默认拒绝，显式声明所需标签；标签并集矩阵见 DESIGN。
- SQL 只用绑定参数；禁止字符串拼接 SQL。
- 响应头：CSP、`X-Content-Type-Options: nosniff`、`Referrer-Policy: no-referrer`、`Permissions-Policy: camera=(self)`；TLS 下加 HSTS。
- 审计日志 append-only（触发器拒绝 UPDATE/DELETE）；记录操作者、动作、实体、请求 ID、IP。
- CSV/Excel 导出防公式注入：以 `= + - @` 开头的单元格前置 `'`。
- 密钥、证书、数据库、备份不得提交；数据目录文件权限 0600，目录 0700。
- 依赖新增需说明理由；CI 运行 `cargo deny`（licenses/advisories）与 `pnpm audit --prod` 高危阻断。
- 不引入遥测、不向外发送馆藏/借阅人数据；书目查询只发送 ISBN。

## 13. 测试要求

测试金字塔：

1. **领域单测**（最多）：ISBN 校验、馆藏码校验、借阅规则、续借规则、盘点分类、标签排版计算。
2. **应用层**：用 fake 端口 + 固定时钟测用例与事务边界。
3. **基础设施**：每个测试独立临时 SQLite，跑真实迁移；仓储查询、并发借出（两个连接只有一个成功）。
4. **API**：`tower::ServiceExt::oneshot`，覆盖认证、角色拒绝、problem+json、幂等重放。
5. **前端**：Vitest + Testing Library；扫码 payload 解析、表单校验、标签布局；MSW 模拟 API。
6. **E2E**（Playwright）：登录 → 建书目 → 借出 → 归还；导入 100 行；盘点会话；打印预览 DOM。摄像头路径不做自动化，用手工清单。

约束：

- 测试不得访问真实网络；书目 Provider 用 fake。
- 时间、随机数、ID 生成必须可注入；测试中禁止 `sleep` 等待，用可控时钟或事件。
- 每个 bug 修复必须附回归测试。
- 变更的 domain/app 代码行覆盖率 ≥ 85%；整体覆盖率不得下降。
- 发布前必须跑 5 万种子数据的性能基准，结果写入 `docs/perf.md`。

## 14. 代码风格

Rust：

- `rustfmt` 默认配置；`clippy --all-targets -- -D warnings`。
- 生产代码禁止 `unwrap()` / `expect()` / `panic!()`（启动期配置校验可显式 `expect` 并说明）。
- 错误用 `thiserror`；上下文用 `tracing` 字段，不吞错。
- 命名：类型 `PascalCase`，函数/字段 `snake_case`，常量 `SCREAMING_SNAKE_CASE`。
- 注释解释“为什么”，不复述代码；公共 API 写文档注释。

TypeScript：

- ESLint + Prettier；组件文件 `PascalCase.tsx`，工具 `camelCase.ts`。
- 函数组件 + hooks；不使用 class 组件；不使用默认导出做工具函数。
- 类型从 `@elib/api-client` 导入，禁止手写重复 DTO。

SQL：关键字大写，表/列 `snake_case`，索引命名 `idx_<table>_<cols>`。

提交：Conventional Commits，scope 取 `domain|app|infra|api|server|web-admin|web-mobile|docs|ci`，例如 `feat(api): add batch checkout`。

## 15. 工作流

### 会话开始

1. 读文档（第 3 节）；
2. `git status` 确认没有未解释的改动；
3. 从 `TASKS.md` 取一个任务，改为 DOING；
4. 若任务跨越决策边界（数据模型、认证、外部依赖、协议），先写 ADR 草稿。

### 实现循环

1. 先写/补测试（至少覆盖失败路径）；
2. 实现最小可用改动，保持分层；
3. 跑快速检查：`cargo test -p <crate>` + `pnpm --filter <app> test`；
4. 更新 API schema 与生成客户端；
5. 更新 `TASKS.md` 状态与验收记录。

### 会话结束（强制）

1. 全量检查通过，或明确记录未通过项与原因；
2. 在 `HANDOFF.md` 追加一条会话日志：做了什么、当前状态、下一步、阻塞与待确认；
3. 有架构决策则写 `DECISION.md`；
4. **每完成一项可交付工作（功能、修复、文档阶段）就必须提交并推送**：
   - 先跑全量检查（`pnpm check`；涉及构建时再跑 `pnpm build:web`/`cargo build`）；
   - 只暂存本次变更相关的文件，禁止把 `data/`、`certs/`、`.env`、密钥、`node_modules/`、`target/`、临时脚本或构建产物加入提交；
   - 使用 Conventional Commits，例如 `feat(api): ...`、`fix(web-mobile): ...`、`docs: ...`；
   - 提交后立即 `git push origin <当前分支>`；推送失败必须明确报告，不得静默跳过；
   - 除非用户明确要求，禁止 `rebase`、`commit --amend`、`push --force` 或改写已推送历史。
5. 不留下临时调试代码、注释掉的代码或未使用的依赖。

## 16. Definition of Done

一个任务只有同时满足以下条件才算 DONE：

- [ ] 验收标准逐条满足，边界与失败路径已处理；
- [ ] 新增/修改逻辑有测试，且全量测试通过；
- [ ] `cargo fmt` / `clippy` / ESLint / `tsc` 无告警；
- [ ] 涉及 API 的，OpenAPI 与生成客户端已更新；
- [ ] 涉及写操作的，审计日志已覆盖；
- [ ] 涉及权限的，服务端角色校验与拒绝测试已覆盖；
- [ ] 迁移可在已有 5 万行数据上执行（或明确说明并演练）；
- [ ] 前端三态（loading/empty/error）与移动端降级路径已处理；
- [ ] 文档（TASKS / HANDOFF / DESIGN）已同步；
- [ ] 热点路径性能在预算内（搜索 p95 < 100 ms，借出 p95 < 50 ms，本机）。

## 17. 禁止事项

- 禁止绕过或删除测试、关闭 lint 规则来“通过”；
- 禁止在 `elib-api` 写 SQL 或在 `elib-domain` 引入 I/O；
- 禁止物理删除业务数据；
- 禁止修改已应用的迁移；
- 禁止改动馆藏码/二维码格式而不写 ADR 并升级前缀版本；
- 禁止把权限标签判断只放在前端；
- 禁止提交数据库、备份、证书、`.env`、真实馆藏数据；
- 禁止引入第二套 UI 框架、状态管理库或 HTTP 客户端；
- 禁止在测试中访问外网或依赖执行顺序；
- 禁止用“应该可以”代替实际运行验证。

## 18. 待确认事项

`HANDOFF.md` 的「待确认问题」是产品决策的唯一入口。未确认前采用 `DECISION.md` 中的默认值，不得自行扩大范围。特别是：

- 50,000 条 ISBN 的全量在线补全在免费 API 配额下不可行，方案需用户确认；
- 豆瓣移动端接口仅作为当前回退源，能否作为正式源需用户确认（ADR-026）；
- Google Books 当前通过共享代理返回 429，需确认是否提供 API key/独立配额；
- 标签纸实际规格需按耗材校准；
- 借阅默认参数（借期、上限、续借次数）需业务确认。

## 19. 代码质量与坏味道约束

以下为硬性代码质量门槛，新增与修改代码必须满足；审计旧代码时按同一标准逐步修正。

### 19.1 文件规模

- 单个手写源码文件不超过 **500 行**（不含自动生成文件、迁移 SQL、lockfile、测试 fixture）。
- 超过时按职责拆分为多个模块/文件，禁止仅为压行数把多个无关概念塞进一个文件。
- 拆分的模块必须有清晰边界；Rust 用 `mod`/`pub use`，前端用组件/工具模块。

### 19.2 函数规模

- 单个函数（含方法、组件函数、闭包回调主体）不超过 **50 行**。
- 超过时按“解析 / 校验 / 事务 / 映射 / 渲染”等职责拆成小函数或独立模块。
- 拆分后仍要保持单一职责；禁止用 `#[inline(always)]`、压缩格式等方式规避行数限制。

### 19.3 行宽

- 每行代码不超过 **120 个字符**（按 Unicode 字符计，Tab 按 4 列计）。
- 超长表达式应折行、提取中间变量或封装函数；禁止为缩短行宽而使用无意义缩写。

### 19.4 参数数量

- 单个函数入参不超过 **5 个**（不含 `self`/`&self`）。
- 超过时优先封装参数结构体（如 `CreateBookCommand`）或把相关操作收拢为方法。
- 禁止用 `bool` 参数堆叠表达多个语义；必要时用枚举或结构体。

### 19.5 魔法数字

- 禁止在业务逻辑中直接出现含义不明的数字字面量；应定义为具名常量或配置项。
- 允许例外：`0`、`1`、`-1` 作为索引/步长/初始化值；测试断言中的期望值；协议/算法中已有明确注释的固定值。
- 时间、端口、页大小、上限、重试次数、超时、状态码、列宽、标签尺寸等必须具名。
- 常量命名表达单位与含义，如 `DEFAULT_PAGE_SIZE`、`MAX_COPY_COUNT`、`TOKEN_TTL_HOURS`。

### 19.6 圈复杂度

- 单个函数中 `if` 分支数、循环数、`switch`/`match` 的 `case` 数之和不超过 **6**。
- 超过时拆分为策略函数、查表、提前返回或独立模块；禁止用嵌套三元表达式规避。
- 错误处理分支也应计入；不要为了“看起来短”把逻辑藏进超长闭包。

### 19.7 里氏替换原则（LSP）

- 任何 trait 实现、子类型、mock/fake 必须满足父类型契约：
  - 不要求比父类型更严格的前置条件；
  - 不承诺比父类型更弱的后置条件；
  - 不抛出父类型未声明的异常/错误；
  - 不改变父类型约定的返回值语义（如“找不到返回 `None`”不能改成抛错）。
- 新增实现必须通过父类型契约测试；替换实现时调用方不应需要修改。
- 发现现有实现违反 LSP 时，优先修正接口契约或实现，不得在调用方加特判掩盖。

### 19.8 执行方式

- 修改前先扫描：文件行数、函数行数、行宽、参数数量、魔法数字、复杂度。
- 修改后至少运行 `cargo fmt`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`pnpm typecheck`。
- 无法一次性修正的旧代码，必须在 `TASKS.md`/`HANDOFF.md` 记录剩余项与原因，不得声称已全部满足。
