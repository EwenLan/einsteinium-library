# HANDOFF.md — 会话交接与上下文

> 用途：让下一次会话（可能是新的 Agent 或人类开发者）在 5 分钟内恢复上下文。
> 规则：每次会话结束**追加**一条日志；不要删除历史；「当前状态」小节可更新。
> 最后更新：2026-12-28 03:30（Asia/Shanghai）

## 1. 当前状态一句话

**多标签权限馆藏管理已可运行**：一个账号可组合 admin/librarian/book_manager/reader 标签，权限取并集；admin 仅账号管理，librarian 采编/编辑/导出，book_manager 借还/保留/导出，reader 只查询。书目有类型标签、四项馆藏计数、可编辑元数据；桌面 3 秒实时动态、Excel 导出、登录页二维码；MCP 通过 `/mcp` HTTP 提供。馆藏册 `items`、用户编码 `PT-`、无编码 ISBN 借还已实现；馆藏码绑定/二维码标签、位置、盘点、批量导入、审计写入仍未实现。

## 2. 本会话做了什么

### 2.1 需求与文档（第一段）

- 两轮需求访谈，确认部署、扫码、v1 范围、存量数据、元数据、权限、借阅规则与平台。
- 建立 `AGENTS.md`、`DESIGN.md`、`DECISION.md`、`TASKS.md`、`HANDOFF.md`。

### 2.2 初始功能纵切片（第二段）

- 建立 Cargo workspace：`elib-domain` / `elib-app` / `elib-infra` / `elib-api` / `elib-server`。
- 建立 pnpm workspace：`@elib/mobile-web`、`@elib/admin-web`、`@elib/shared`、`@elib/api-client`。
- 实现 ISBN 校验（Rust + TS，规则一致）、SQLite 书目缓存、Provider 链（豆瓣 / Google Books / Open Library）、封面代理。
- 实现 axum API：`/api/v1/health`、`/api/v1/metadata/isbn/{isbn}`、`/api/v1/covers/{isbn}`、problem+json。
- 实现手机端：ZXing 实时扫码、拍照识别、手工输入、加载/空/错误三态、封面与简介展示。
- 实现管理端占位页：健康状态、手机入口、证书指引。
- 实现 HTTPS：本地 CA + 服务器证书脚本、`/setup` 手机安装页、iOS `.mobileconfig` 与 `/setup/ca.crt` 下载。
- 未提交 git；当时未实现认证、OpenAPI、seed、CI、`elib-tools`（认证已在第四段实现）。

### 2.3 第三段：代理 + 扫码录入（2026-12-07）

- 配置改为读取**启动目录**的 `config.toml`；`--config` 可覆盖。
- Provider 优先级改为 Google Books → Open Library → 豆瓣；Google/OL 使用 `[metadata].proxy_url`（当前 `http://192.168.1.25:7890`），豆瓣直连。
- 新增 `books` 表（UUIDv7、ISBN 唯一）、`SqliteBookRepository`、`CatalogService`。
- 新增 `POST /api/v1/books/from-isbn`（新 201 / 已存在 200、幂等）与 `GET /api/v1/books`。
- 手机结果页增加“录入馆藏”，显示“已录入馆藏 / 书目已存在”；管理端增加“最近录入书目”。
- 自定义 inline flash 替代 antd-mobile Toast（React 19 下 Toast 触发 `g is not a function`）。
- 刷新证书以匹配当前 LAN IP 192.168.1.29。

### 2.4 第四段：认证、角色与借还（2026-12-07）

- 新增 `users` / `sessions` / `loans` / `audit_logs` 迁移；`users` 含 admin/librarian 角色与 disabled 状态。
- Argon2id（m=19 MiB, t=2, p=1）+ 随机盐；会话 token 只存 SHA-256；Cookie HttpOnly/SameSite=Lax；CSRF + Origin 校验；登录失败 5 次锁定 15 分钟。
- 新增 `admin create` / `admin reset-password` CLI；管理员在管理端创建/编辑/重置密码/软删除馆员。
- 管理端重写为登录 + 角色视图：管理员「馆员账号 / 图书流通」，馆员仅「图书流通」。
- 馆员书目搜索、借出（30 天）、归还；同一书目 active 借阅唯一，重复借出 409。
- 手机端增加登录/登出，录入接口改为需要会话。
- 管理员/馆员 E2E：管理员登录 → 创建/编辑馆员 → 馆员登录 → 搜索 → 借出 → 归还 → 管理员删除；手机登录 → 录入；全部通过。

### 2.5 第五段：修复“扫码后未入库”（2026-12-09）

- 现场日志：ISBN 查询成功（如 `9781492635123`），但没有任何 `POST /api/v1/books/from-isbn` 请求。
- 根因：早期流程要求扫码后**再点一次“录入馆藏”**，实际使用时被忽略；不是数据库或接口故障。
- 修复：摄像头/拍照识别成功后**自动录入**；手工输入仍保留确认按钮；已存在 ISBN 显示“馆藏中已有此书”，不新增重复记录。
- 自动录入失败时保留结果页与“录入馆藏”重试按钮，并显示失败原因。
- 验证：生成新的 EAN-13（`9787111213826`）→ 拍照识别 → 自动 `POST` 返回 201 → SQLite 出现记录；手工输入仍按确认录入。
- 新增决策：ADR-034。

### 2.6 第六段：修复“跨站请求被拒绝”（2026-12-09）

- 现象：手机扫码自动录入时返回 403 `AUTH_CSRF_INVALID`，提示“跨站请求被拒绝”。
- 根因：Origin 校验做的是大小写敏感的整串比较；手机用 `.local`、大小写混写或代理改写 Host 时会被误判为跨站。
- 修复：只比较主机名（忽略大小写、端口、末尾点），并允许回环地址与配置的局域网主机名；CSRF token 仍是主防线。不匹配时写 warning 日志（含 origin/host）便于排查。
- 验证：`.local` 大小写互换 200；`localhost`/`127.0.0.1` 混用 200；真实跨站 `evil.example` 仍 403；24 个 Rust 测试通过。
- 新增决策：ADR-035。

### 2.7 第七段：馆藏计数、四角色与实时提醒（2026-12-09）

- 新增 `migrations/0004_roles.sql`：重建 `users`，角色扩为 admin/librarian/book_manager/reader。
- 新增 `migrations/0005_holdings_reservations.sql`：
  - `books` 增加 `status/total_copies/borrowed_copies/available_copies/reserved_copies`；
  - 新增 `reservations` 表；
  - 借出/归还、保留/释放触发器维护计数，`INVALID_HOLDINGS` 拒绝负可借；
  - 移除“一本书只能一条 active 借阅”的唯一索引，支持多册。
- 服务端新增 `CanAcquire` / `CanManageLoans` 提取器；账号 API 支持四角色；书目 API 支持 `add_copy`、增藏、下架；借阅 API 支持多册；新增保留 API。
- 手机端：新 ISBN 扫码自动录入；重复 ISBN 显示馆藏/可借/借出/保留四项，确认后才 +1；读者/图书管理员只查询。
- 桌面端：账号管理支持角色；采编/流通页显示计数、增藏/下架、借出/归还/保留/释放；3 秒轮询“实时动态”提示新增书目/馆藏变化。
- 验证：26 Rust 测试、6 TS 测试、typecheck/build；四角色、多册借还、保留/释放、重复 ISBN、桌面实时事件、手机重复确认均通过浏览器/接口验证。
- 新增决策：ADR-036（馆藏计数）、ADR-037（四角色）、ADR-038（3 秒轮询）。

### 2.8 第八段：手机端图书管理员流通（2026-12-09）

- 手机端图书管理员登录后，扫码/手输 ISBN 查询元数据与四项计数。
- 结果卡新增“流通操作”：可借时“借出/保留”，当前借出逐条“归还”，当前保留逐条“释放”。
- 操作后重新拉取书目，计数与借出/保留明细立即刷新；图书管理员无采编/增藏按钮。
- 服务端仍由 `CanManageLoans` 兜底，图书馆员/读者越权 403。
- 验证：手机端 `manager1` 借出→归还→保留→释放，计数从 `2/2/0/0` 依次变化，无 pageerror。

### 2.9 第九段：馆藏 -1 与二次确认（2026-12-09）

- 新增 `DELETE /api/v1/books/{id}/copies`：减少 1 册可借馆藏；只剩 1 册返回 `LAST_COPY`，可借为 0 返回 `NO_AVAILABLE_COPY`。
- 桌面采编表格同时显示“馆藏 +1 / 馆藏 -1”；点击先弹确认框（显示操作后馆藏/可借），确认后才执行；最后一册减册按钮禁用并提示下架。
- 手机重复 ISBN 也改为“馆藏 +1 / 馆藏 -1”，同样二次确认；非法减册显示警告且确认禁用。
- 验证：桌面 +1 取消不改变、确认变 2；-1 确认变 1；最后一册确认禁用。手机 counts 1→2→1，最后一册确认禁用。无 pageerror。

### 2.10 第十段：扫码黑屏修复（2026-12-09）

- 现象：扫描 9787115596024 后扫码页变黑、无结果。服务端日志显示书目查询成功，所以不是元数据/数据库问题。
- 根因：识别回调里先 `callbackControls.stop()` 再触发页面切换；查询/渲染稍慢时停留在已停流的黑色取景框。另：非 ISBN 条码只提示、不退出扫码页，错误提示又不在扫码页渲染。
- 修复：
  - 识别成功不再主动 stop 摄像头，由结果页卸载清理停止；
  - 非 ISBN 立即回到查询首页并显示错误；
  - 摄像头启动显示加载层，8 秒无画面降级；
  - 拍照解码 8 秒超时并在扫码页显示错误；
  - 识别结果查询期间保持取景，不黑屏。
- 验证：真实 ISBN 9787115596024 通过拍照/模拟摄像头识别并显示《概率导论》；非 ISBN EAN 返回首页提示；无 pageerror。

### 2.11 第十一段：扫码附加码 ISBN 提取（2026-12-09）

- 现象：扫描 9787115596024 的图书条码提示“ISBN 长度必须为 10 或 13 位数字”。
- 根因：图书条码常为 EAN-13 + 5 位附加码（价格码），扫码串长度 18；原规范化只接受恰好 10/13 位。
- 修复：TS/Rust 规范化在长串中搜索校验通过的 13 位主 ISBN（978/979），再尝试 10 位；忽略附加码、`ISBN` 文本和前后噪声。
- 验证：`978711559602490000`、`9787115596024 90000` 均归一为 `9787115596024`；后端 from-isbn 返回已有书目；非法长串仍 422。
- 新增决策：ADR-040。

### 2.12 第十二段：二维码误识别修复（2026-12-09）

- 用户提供实拍 HEIC（IMG_3262.HEIC）：书封同时有微信群 QR 和 ISBN EAN-13。
- Vision/ZXing 解码确认：EAN-13=`9787115596024`，QR=`http://weixin.qq.com/q/02t8ygI_BldwC10000M03C`。
- 根因：扫码器同时启用 QR 和 EAN-13，ZXing 先解出 QR URL，再被 ISBN 规范化逻辑拒绝。
- 修复：ISBN 扫描器 hints 只保留 EAN-13；识别回调再用 `containsIsbn` 过滤，QR/URL 不进入 ISBN 流程。
- 验证：同一 HEIC 转 PNG 后，整图与裁切图都识别为《概率导论》，不再出现长度错误；无 pageerror。
- 新增决策：ADR-041。

### 2.13 第十三段：标签权限、导出、二维码、MCP（2026-12-09）

- 新增 `0006_user_tags.sql`：多权限标签，现有 role 回填；admin 仅账号管理。
- 新增 `0007_book_tags.sql`：书目类型标签；`GET /books?tag=` 与 `q` 标签搜索；`PATCH /books/{id}` 编辑。
- 账号 API/UI 支持多标签创建/编辑；纯 admin 只能账号管理；多标签账号权限并集。
- 新增 Excel 导出 `GET /books/export.xlsx`（librarian/book_manager），前端下载按钮；含四项计数与标签。
- 登录页/顶栏显示手机端二维码（`qrcode.react`，目标为 health.lan_url）。
- 新增 `crates/mcp` stdio MCP server：`search_books/get_book/create_book_from_isbn/add_book_copies/update_book/list_tags`；无账号/借还/保留工具。
- 新增 `skills/elib-catalog/SKILL.md` 与 `mcp.example.json`；Harness 可通过 MCP 采编/编辑，但不能越权。
- 验证：多标签账号 API/UI、admin-only 仅账号管理、标签筛选/编辑、Excel 下载、二维码、MCP 初始化/工具列表/搜索/更新、无 pageerror。

### 2.14 第十四段：Google Books 429 诊断（2026-12-10）

- 代理到 `google.com` 200、Open Library 302，说明代理/网络通。
- `books.googleapis.com` 返回 429，body 为 `Quota exceeded ... 'Queries per day' ... consumer 'project_number:624717413613'`，`quota_limit_value: "0"`。
- 代码/配置无 API key；无 key 的匿名请求使用无配额默认项目，无法使用 Books API。直连 Google 20s 超时，代理是必要但不充分条件。
- 已增加可选 `[metadata].google_api_key` / `GOOGLE_BOOKS_API_KEY` 支持；未配置时保持 Google → Open Library → 豆瓣回退。
- 无法在没有用户 key 的情况下验证 Google 正向命中；需要启用 Books API 并创建受限 key。

### 2.15 第十五段：Git 提交与推送纪律（2026-12-10）

- 用户要求：每完成一项工作后及时提交 git 并推送到远端。
- 已写入 `AGENTS.md` 第 15 节：完成工作 → 全量检查 → 只暂存相关文件 → Conventional Commit → `git push origin <当前分支>`。
- 禁止把 `data/`、`certs/`、`.env`、密钥、依赖/构建产物加入提交。
- 本次已将标签权限、导出、二维码、MCP、扫码修复等全部变更提交并推送：`3a7178a feat: add multi-tag permissions, catalog tooling, export, QR and MCP`。

### 2.16 第十六段：正式命名清理（2026-12-10）

- 用户要求：项目已进入正式运行，不再使用旧命名；README 快速开始改用 `pnpm start`。
- 已把旧启动脚本改名为 `pnpm start`；数据库改名为 `data/elib.db`；证书改名为 `certs/elib-*`；服务横幅、CLI about、User-Agent、手机端示例/文案、脚本与文档中的旧命名全部清理。
- 已复制并校验现有业务数据到 `data/elib.db`，重新生成服务器证书与 mobileconfig；`pnpm start`、设置页、登录、书目查询、MCP 查询均验证通过，源码/文档中不再有旧命名。
- 本次变更将提交并推送；后续每项工作按 AGENTS 第 15 节执行。

### 2.17 第十七段：macOS/Linux 发行脚本（2026-12-13）

- 拉取远端 18 个提交（单文件发行、运行期证书、单端口、Windows 打包/防火墙等）后，新增 `scripts/publish.sh`。
- 脚本对齐 `publish.ps1`：前端构建 → `cargo test --workspace` → 组装嵌入根（清空 `proxy_url`/`google_api_key`）→ release 编译 → 打包二进制 + `启动说明.txt` + zip + SHA256 → 空目录 release 自检。
- macOS/Linux 产物命名含平台与架构：`einsteinium-library-<版本>-<macos|linux>-<x64|arm64>.zip`；`package.json` 新增 `package:unix`。
- 自检使用随机端口、`public_host=127.0.0.1`、`bind=127.0.0.1`、关闭防火墙写入；校验 9 项运行期资源、已有 config 不被覆盖、`admin/Changeme_123` 登录、`/`、`/m/`、`/setup`、`/api/v1/health` 均 200。
- 修复远端在非 Windows 上的编译问题：`firewall::ensure` 的 Unix 签名缺少 `https_enabled`，并给 Windows-only 的 console/firewall 代码加 `cfg_attr(not(windows), allow(dead_code))`，使 macOS clippy `-D warnings` 通过。
- 验证：macOS x64 全流程通过，产物 `dist/einsteinium-library-0.1.0-macos-x64.zip`（约 6.9 MB）；zip 内二进制权限 0755，SHA256 见同目录 `.sha256` 文件。
- 尚未在真实 Linux 主机执行；脚本仅使用 POSIX 工具 + `zip`/`curl`/`node`，依赖检查会在启动时明确报错。

### 2.18 第十八段：代码质量门禁与结构整改（2026-12-13）

- 用户要求把 7 条坏味道约束写入 `AGENTS.md` 并立即整改；已新增第 19 节（文件/函数/行宽/参数/魔法数字/圈复杂度/LSP）。
- 后端结构整改：
  - `api/lib.rs` 拆为 `books.rs` / `errors.rs` / `health.rs`；`app/auth.rs` 拆为 types/helpers/tests；`server/main.rs` 拆为 banner/serve/setup；`certgen.rs` 拆为 hosts/mobileconfig/tests；`mcp/main.rs` 拆出 tools。
  - 目前 Rust 源码无 >500 行文件、无 >50 行函数（trait 声明除外）、无 >120 字符行、无 >5 参数函数；`cargo clippy --workspace --all-targets -- -D warnings` 通过，61 个 Rust 测试通过。
  - 修复远端 Unix `firewall::ensure` 签名，并清理 Windows-only 死代码告警。
- 前端：mobile CSS 拆为 `styles/base|scanner|screens.css`；Admin/Mobile 主要页面已补具名常量（轮询/防抖/分页/超时等）。`CatalogPanel.tsx` 与 mobile `App.tsx` 仍超过 500 行、组件函数超过 50 行，已登记为 `TASKS.md` M10-13 的剩余项，下一轮继续拆 hooks/子组件。
- LSP 审计：现有 `MetadataProvider`、`BookRepository`、`UserRepository`、`SessionRepository`、`CoverFetcher`、`PasswordHasher` 与 fake 实现未发现契约不一致；测试 fake 的行为与生产实现一致（找不到返回 `None`，上游错误显式返回错误）。

### 2.19 第十九段：单程序运行时演进方案（2026-12-13）

- 新增 [docs/RUNTIME_ARCHITECTURE.md](docs/RUNTIME_ARCHITECTURE.md)：单程序 `elib`（serve/mcp/admin）、多 crate 模块、固定 tokio 线程/blocking 上限/Agent worker、有界 Job 队列、租约与恢复、SQLite 单写协调、Agent + FSM、迁移阶段与验收。
- 新增 ADR-055（Proposed）：固定线程运行时 + 持久化 Job + Agent/FSM；待拍板默认线程数、采编是否强制异步、jobs 持久化、单写延迟取舍、MCP 过渡期。
- `AGENTS.md` 第 4 节、`DESIGN.md` 3.1.1、`TASKS.md` M11 已同步；当前代码仍是同步 handler 模型，M11 尚未实现，不得在 README 中描述为已可用。

### 2.20 第二十段：SQLite 访问模块 `elib-db`（2026-12-13）

- 新建 `crates/db`（`elib-db`）：`Database` 唯一持有 `SqlitePool`、唯一执行迁移；`DatabaseOptions` 提供异步打开。
- 将 `book_repo`/`user_repo`/`session_repo`/`loan_repo`/`reservation_repo`/`sqlite_cache` 全部迁入 `elib-db`；`elib-infra` 删除 sqlx 依赖与 Repository 导出。
- `elib-server`、`elib-mcp` 改用 `Database::open` 和异步 Repository trait；不再各自 `open_pool`/`sqlx::migrate!`。
- 边界规则写入 `AGENTS.md`：除 `elib-db` 外禁止 `use sqlx`、创建 `SqlitePool`、自行迁移；`DESIGN.md` 模块图、`docs/RUNTIME_ARCHITECTURE.md`、ADR-056、TASKS M10-14 已同步。
- 验证：`cargo check --workspace`、`cargo clippy -D warnings`、61 个 Rust 测试通过；`elib-db` 内 SQL 仓库文件均 ≤500 行。

### 2.21 第二十一段：统一 Agent 平台详细设计（2026-12-13）

- 新增 [docs/AGENT_PLATFORM_DESIGN.md](docs/AGENT_PLATFORM_DESIGN.md)：统一 `AgentPlatform` 持有 JobStore、Scheduler、WorkerPools、FsmEngine、EffectExecutor、Shutdown；业务模块只注册 `AgentDescriptor`（转移表/效果/资源键/超时/重试）和效果处理器，不自建线程/队列/Worker。
- 设计采用显式表驱动注册 + 启动完整性校验（kind 唯一、状态可达、终态无出边、effect 全覆盖）；采用 jobs + job_effects outbox、租约、幂等键；固定 Worker 池 Interactive/Batch/Maintenance。
- `AGENTS.md`、`DESIGN.md`、README docs 表、ADR-055 已加链接；`TASKS.md` M11 仍是 TODO，未实现。
- 需要用户确认：长任务范围、MCP 进程模型、跨进程 DB 语义、注册方式、固定线程默认值、outbox 至少一次语义、采编同步/异步、队列满行为。

### 2.22 第二十二段：短事务 CommandLane（2026-12-13）

- 明确借出/归还/保留不走 Job：它们是短、强一致、需要立即返回业务冲突的本地事务；Job 会增加入队/租约/状态机/outbox/轮询和排队延迟。
- `docs/AGENT_PLATFORM_DESIGN.md` 增加 CommandLane vs AgentLane 的判定标准与对比；ADR-057（Proposed）、TASKS M11-09 同步。
- 统一平台仍共用 DbWriter、审计、超时、取消、指标和停机，不牺牲“统一调度”的边界。

### 2.23 第二十三段：借还保留统一 Agent 抽象（2026-12-13）

- 修正上一版 CommandLane 与 AgentLane 的表述：不再维护两套业务代码；借出/归还/保留也注册为 Agent。
- `AgentDescriptor` 增加 `ExecutionMode::Immediate | Durable`：Immediate 在请求内执行同一 Agent/FSM/effect，不写 jobs/outbox/lease，返回最终结果；Durable 走 jobs/outbox + Worker 池。
- 两种模式共用 AgentCatalog、FsmEngine、EffectExecutor、DbWriter、审计、指标、停机；仍禁止业务模块自建线程/队列。
- ADR-057、`docs/AGENT_PLATFORM_DESIGN.md` 10.1、TASKS M11-09 已同步；主场景延迟与单一业务实现两者兼顾。

### 2.24 第二十四段：确认结论评审与 DbService 修正（2026-12-13）

- 评估 8 条确认：长任务范围、MCP 代理、编译期注册、固定线程、outbox、轮询、503 基本可接受；第 3 条“elib-db 逐条 SQL 走 Agent/Job”判定有严重隐患，改为平台持有 `DbService` actor（生命周期 FSM，不是逐条 SQL Job）。
- 新增 ADR-058；`docs/AGENT_PLATFORM_DESIGN.md` 第 16 节记录风险、DbService 形态、MCP 代理、线程/轮询/503 注意事项；`TASKS.md` M11-10 增加 DbService actor。
- 关键风险：事务跨 Job 不可原子、读请求排队、嵌套调度/死锁、状态与业务写入无法同事务；MCP 独立直连 DB 会形成第二平台。

### 2.25 第二十五段：Job 状态 SSE 主动推送（2026-12-13）

- 用户确认：接受 DbService actor、MCP 作为 elib serve 本地 HTTP 客户端、固定线程允许配置覆盖；询问不轮询的主动方式。
- 新增 `docs/AGENT_PLATFORM_DESIGN.md` 第 17 节：Job SSE（`GET /jobs/{id}/events`）、`job_events` 事务写入、Last-Event-ID 重放、心跳、终态关闭、慢客户端 resync；MCP 将 SSE 转 `notifications/progress`，不轮询。
- 新增 ADR-059（Proposed）、TASKS M11-11；未实现代码。

### 2.26 第二十六段：确认 SSE 与 MCP 等待上限（2026-12-13）

- 用户确认：Job 状态推送采用 SSE；MCP 工具调用最长等待 5 分钟（300 秒）。
- ADR-059 改为 Accepted；`docs/AGENT_PLATFORM_DESIGN.md` 17.6 明确超时返回 `job_id/state/timed_out`，不自动取消 Job，关闭 SSE，后续可重订阅或取消。
- `TASKS.md` M11-11 验收补充 300s 上限；未实现代码。

### 2.27 第二十七段：总体方案复审（2026-12-13）

- 复审发现 5 个高优先级隐患：Immediate 无固定并发闸门、无单实例锁、DbService 缺事务句柄、租约缺 fencing、Immediate 缺幂等。
- 中优先级：Agent 版本、SSE 重放竞态、SSE 隐私/连接限制、MCP service token、Worker panic supervisor、blocking 上限语义、CLI 迁移竞争、写入优先级反转。
- `docs/AGENT_PLATFORM_DESIGN.md` 第 18 节记录风险/方案；TASKS M11-12..15 登记；当前仍是设计阶段，先定 DbService 事务接口与平台骨架，不先写业务 Agent。

### 2.28 第二十八段：H3/H5 落地设计（2026-12-13）

- H1/H2/H4 已确认：独立 Immediate Worker/并发闸门、`data/elib.lock`、lease_version fencing。
- H3 定为 `DbService` **闭包作用域事务**：`write_transaction(|tx| ...)`；事务不能逃逸；Transactional effect 用传入事务，External effect 先外部 I/O 再单独提交效果状态。
- H5 定为强制 `Idempotency-Key` + `command_idempotency` 表：业务写与幂等记录同事务；同 key 同 body 返回首次结果，异 body 409，24h TTL。
- `docs/AGENT_PLATFORM_DESIGN.md` 新增 19/20/21；TASKS M11-12/13/14/16 更新，M11-16 新增。

### 2.29 第二十九段：command_idempotency 两阶段（2026-12-13）

- 用户决定：command_idempotency 先写 SQLite，后期内存缓存 + 异步 DB 写入释放 IO。
- 设计明确：Phase 1 SQLite 同事务；Phase 2 内存缓存必须 **write-through**（先 commit 再写缓存），单实例 singleflight；不允许“先返回后异步落库”的 write-behind。
- 原因：write-behind 有崩溃窗口，会导致借出/归还重复；DbService 异步队列但等待 commit 是安全形态。
- ADR-060、`docs/AGENT_PLATFORM_DESIGN.md` 21、TASKS M11-16/17 已同步。

### 2.30 第三十段：拒绝 command write-behind（2026-12-13）

- 用户提议 command_idempotency 先返回成功、内存缓存管理、异步落 SQLite。
- 评估判定：可用于非关键旁路，但**不能用于借出/归还/保留**；崩溃窗口会丢幂等记录，重试可能重复借出/保留。
- 文档明确：Phase 1 保持 SQLite 同事务；Phase 2 只做 write-through 读缓存；DbService 异步队列必须等待 commit；ADR-060 标注拒绝 command write-behind。
- 若坚持 write-behind，只能降级为 best-effort 去重并接受重复风险，不作为默认实现。

### 2.31 第三十一段：当前版本只做 SQLite 幂等（2026-12-13）

- 用户确认：当前版本先做 SQLite 落库幂等，IO/缓存问题后续解决。
- 当前版本范围固定为 Phase 1：`command_idempotency` 表、强制 Idempotency-Key、业务写与记录同事务、重放/409/TTL；不做内存缓存、不做 write-behind。
- Phase 2 缓存移到 Backlog（M11-17），必须等 Phase 1 正确性验证和 IO 数据后再做。
- ADR-060、`docs/AGENT_PLATFORM_DESIGN.md` 21.6 已同步。

### 2.32 第三十二段：最终运行时基线确认（2026-12-13）

- 用户确认：内存 JobScheduler，SQLite 只管理 Immediate command idempotency；接受重启丢任务；Immediate Agent；闭包事务；MCP service principal；失败响应不缓存；Immediate 固定 2 Worker、Durable 不占用；blocking_threads=8 预创建；低核可覆盖；Durable 队列满不影响 Immediate。
- 已把“持久化 Job/outbox/lease/跨重启 SSE”从当前基线移除：不建 jobs/job_effects/job_events；重启 404 JOB_LOST；SSE 只做进程内短期重放；ADR-061 取代 ADR-055 的持久化部分。
- 已把配置写入 `config.toml` 的 `[runtime]`；当前 MacBook 先按 4/8/2/1/1 运行。
- `docs/AGENT_PLATFORM_DESIGN.md` 第 8/17/19/23 节、`docs/RUNTIME_ARCHITECTURE.md` 顶部说明、TASKS M11-03/05/11/13/15 已同步。
- 仍未实现代码；下一步 M11-01/02 平台骨架，先做内存调度、Immediate/ Durable 隔离、DbTransaction。

### 2.33 第三十三段：第一版内存 Agent 平台与异步导出（2026-12-13）

- 新增 `elib-jobs` / `elib-runtime` / `elib-agents`：表驱动 Agent/FSM 契约、内存 JobScheduler、固定 Immediate/Batch/Maintenance Worker、SSE 事件广播。
- `ExportAgent` 接通现有 `CatalogService` 与 `books_to_xlsx`；API 新增 `POST /api/v1/jobs/export`、Job 快照、SSE、产物下载；管理端导出改为提交 Job + SSE + 下载。
- 实测：librarian1 登录 → 提交导出 → `succeeded` count=12 → 下载 Excel 200；SSE snapshot 正常。
- 当前未做：借还保留 Immediate 接入、command_idempotency、MCP 代理、单实例锁、DbService/DbTransaction、blocking 预创建、worker_threads RuntimeBuilder；文档与 TASKS 已标注。
- 验证：69 个 Rust 测试、clippy、typecheck、admin/mobile build 通过。

### 2.34 第三十四段：借还保留 SQLite 命令幂等（2026-12-13）

- 新增 `0008_command_idempotency.sql`、`ImmediateCommands` 端口、`SqliteImmediateCommands` 实现。
- `Database::write_transaction` 闭包事务打通；借出/归还/保留/释放与幂等记录同事务。
- API 四个写接口强制 `Idempotency-Key`；前端自动生成 key；错误码覆盖缺 key/冲突/进行中。
- 实测：同 key 借出返回同一 loan id；loans 仅一行；冲突 409；return/reserve/release 可重放；缺 key 400；馆藏计数恢复。
- 72 个 Rust 测试通过；clippy/typecheck 通过。
- 尚未包成 Immediate Agent、单实例锁/Immediate 闸门、全 Repository 事务化、幂等清理任务、MCP 调用方 key。

### 2.35 第三十五段：单实例锁与 Immediate 闸门（2026-12-13）

- `data/elib.lock` OS 排他锁：serve/admin 启动获取，第二个进程失败退出；锁随进程退出释放，不按 PID 删除。
- `ImmediateGate`：默认 `immediate_max_inflight` 上限；获取许可 250ms 超时返回 503 `COMMAND_BUSY`；借出/归还/保留/释放接入。
- 实测：第二个 serve 立即失败；serve 运行时 admin 也拒绝（需停 serve 做密码维护）；借还链路正常。
- 74 个 Rust 测试通过；TASKS M11-12 更新为“锁/命令幂等/闸门已完成；DbWriter 优先级待补”。

### 2.36 第三十六段：Immediate Agent 收编（2026-12-13）

- `elib-agents` 新增 Borrow/Return/Reserve/Release 四个 Immediate Agent；`build_agents` 接收 `ImmediateCommands`。
- API 借还保留改走 `JobService::execute_immediate`，不再直接调用 commands；错误经 `AgentError::Business` 映射为 `JobClientError::Immediate`。
- 保留 SQLite 同事务幂等、ImmediateGate、单实例锁；实测借出/归还正常。
- `docs/AGENT_PLATFORM_DESIGN.md` 25.3、TASKS M11-09 已更新为 DONE。
- 下一项：DbWriter Immediate > Durable 优先级 / MCP 本地客户端。

### 2.37 第三十七段：Immediate Agent 统一路径验证（2026-12-13）

- 借出/归还/保留/释放已通过 `AgentPlatform::execute_immediate` 执行；API 不再直接调用 `ImmediateCommands`。
- `ImmediateAgent` 包装 `ImmediateCommands`，`AgentError::Business` 映射为 `JobClientError::Immediate`；API 再映射回 404/409/422。
- 手工验证借出/归还；75 个 Rust 测试（新增 Immediate 业务错误映射测试）。
- 下一步：DbWriter 优先级、MCP 本地客户端、blocking 预创建池。

### 2.38 第三十八段：DbWriter 优先级闸门（2026-12-13）

- `Database` 增加单写 `WriteGate`：Immediate > Durable，同一时刻一个写事务；
- Immediate 命令走 `write_transaction_with_priority(Immediate)`；普通写默认 Durable；
- 新增优先级测试：Immediate waiter 越过 Durable waiter；
- 76 个 Rust 测试通过；旧 Repository 直连 pool 的写路径仍待迁移。

### 2.39 第三十九段：Linux 服务器 HTTP/2 Origin 修复（2026-12-13）

- 复现：Linux 192.168.1.25 上 HTTP/2 请求没有 Host 头，`validate_origin` 只读 `Host`，导致 PATCH 用户返回 403“跨站请求被拒绝”。
- 修复：增加 `:authority`/`X-Forwarded-Host` 回退；Host 缺失时只放行回环、私有 IP、`.local` 等局域网来源，CSRF token 仍是主防线。
- 远程验证：`PATCH /api/v1/users/{id}` 带 `Origin: https://192.168.1.25:8443` 返回 200；服务在 `setsid` 下运行。
- 本地 78 个 Rust 测试通过。

### 2.40 第四十段：blocking 线程池预创建（2026-12-13）

- `BlockingPool` 启动时固定创建 `blocking_threads` 个 OS 线程；
- ExportAgent 的 Excel 生成改走 blocking 池；`catch_unwind` 保证单任务 panic 不杀线程；
- 当前 `worker_threads` RuntimeBuilder 仍未接；下一步补。

### 2.41 第四十一段：自定义 RuntimeBuilder（2026-12-13）

- `main` 改为同步入口，按配置创建 Tokio Runtime：`worker_threads` + `max_blocking_threads`；
- 启动日志打印 effective 线程数；不再使用默认 `#[tokio::main]`；
- blocking 预创建池仍独立存在，Excel 导出走固定 8 线程；
- TASKS M11-02 标记 DONE；78 个 Rust 测试通过。

### 2.42 第四十二段：MCP 改为本地 HTTP 客户端（2026-12-14）

- `elib-mcp` 移除 sqlx/DB/Provider 依赖，只保留 stdio JSON-RPC + reqwest；
- 工具通过 `elib serve` API 执行：搜索、按 ID/ISBN 查询、ISBN 采编、增藏、编辑、标签；
- 服务端新增 `[mcp].token` / `ELIB_MCP_TOKEN` 的 Bearer 服务认证；MCP 以 librarian 服务 principal 访问，不能账号/借还；
- 新增 `GET /api/v1/books/{id}` 供 MCP 按 ID 查询；
- 本地实测 MCP initialize/tools/list/search/get/list_tags 正常；78 个 Rust 测试通过。

### 2.43 第四十三段：Linux MCP HTTP 验证（2026-12-14）

- 远程已拉取 MCP HTTP 版本并启动 `ELIB_MCP_TOKEN=remote-mcp-token`（测试令牌，建议轮换）。
- `Authorization: Bearer` 直接访问 `/api/v1/books` 返回 200；`elib-mcp` 的 `list_tags` 工具通过本地 HTTP 返回成功。
- MCP 不再打开 SQLite；服务端与 MCP 必须使用同一个 token。
- 发行包自检通过，SHA256 `c6ac2260f343e0dee8efa6d88ce40dd605307f42985faff47ae9db7b837ed71a`。

### 2.44 第四十四段：运行时收尾（2026-12-14）

- Job 完成 LRU（默认 128）与 artifact 清理；
- 启动清理过期 command_idempotency；
- SSE 连接上限（默认 64），满时 503 SSE_BUSY；
- systemd 用户服务模板与安装说明；
- 79 个 Rust 测试通过；下一步远程更新/systemd 安装。

### 2.45 第四十五段：Linux systemd 与运行时收尾（2026-12-14）

- 远程 192.168.1.25 已安装用户级 `elib.service`，release 二进制运行，`enabled` 且 `Linger=yes`；
- `~/.config/elib.env` 0600 保存 `ELIB_MCP_TOKEN`；`elib-mcp` 通过 systemd 管理的 server 验证 `list_tags` 成功；
- Job 完成 LRU、SSE 连接上限、启动幂等清理已上线；79 个 Rust 测试通过。

### 2.46 第四十六段：Linux IPv6 监听修复（2026-12-15）

- 根因：Linux `net.ipv6.bindv6only=0`，先绑 `0.0.0.0:8443` 后，IPv6 `::` 默认是双栈套接字，与 IPv4 端口冲突，报 `Address already in use`。
- 修复：IPv6 监听使用 `socket2` 创建并显式设置 `IPV6_V6ONLY=1`；IPv4/IPv6 可同时监听同一端口。
- 本地验证：`0.0.0.0:8443` 与 `[::]:8443` 同时 LISTEN，`https://[::1]:8443/api/v1/health` 返回 ok。
- 远程服务器已拉取、release 重建并重启 `elib.service`；`ss` 显示 `0.0.0.0:8443` 与 `[::]:8443` 同时监听，IPv6 健康检查正常。

### 2.47 第四十七段：SSE 重放与 readiness/metrics（2026-12-15）

- SSE 订阅支持 `Last-Event-ID`，每 Job 内存保留 256 条事件；无 replay 时发 snapshot；
- `/api/v1/ready` 检查 DB；`/api/v1/metrics` 返回 queued/running/completed_cached；
- 79 个 Rust 测试通过，clippy 通过。

### 2.48 第四十八段：DbActor 与 Repository 事务化（2026-12-15）

- `Database` 的写路径改为独立 `DbActor` actor：双优先级 mpsc + oneshot，事务在 actor 内执行；
- 删除 `WriteGate`；
- 所有写 Repository（book/user/session/loan/reservation/cache）迁移到 `write_transaction`；
- 78 个 Rust 测试通过，clippy 通过；下一步 MCP progress。

### 2.49 第四十九段：MCP progress notification（2026-12-15）

- MCP tools/call 支持 `_meta.progressToken` / `progressToken`；
- 采编 ISBN 与增藏按步骤发送 `notifications/progress`；
- 保持工具边界，不新增 Job 工具；远程需重建 release；
- 78 个 Rust 测试通过，clippy 通过。

### 2.50 第五十段：Go 压测套件与性能修复（2026-12-15）

- 新增 `tools/loadtest` Go 压测套件，覆盖 read/write/export/mixed，采集 p50/p95/p99、错误分类与 journalctl；
- 发现并修复 SSE 全局广播串流：按 job_id 过滤后导出 902 个 Job 全部成功；临时放大的 completed_job_limit 已恢复 128；
- SQLite 读连接池 5→16（`[data].max_connections` 可配置）：读压测 3258→6092 RPS，p95 41.35→3.52ms；
- 报告：`docs/LOADTEST_REPORT.md`；原始结果：`docs/loadtest/`；
- 服务器已部署最终版本并 systemd active；79 个 Rust 测试通过；5 万册完整基准仍待 M10-01。

### 2.51 第五十一段：百万册递增并发压测（2026-12-18）

- 远程测试库扩到 1,000,000 本（999,994 seed + 6 原有），book_tags 999,994，DB 473MB，integrity_check ok；备份 `/tmp/elib-before-million-clean.db`；
- Go 套件新增 `-ramp` 与 `seedcsv`；16→4096 并发读 0 错误，吞吐约 4.5k RPS；
- 8192 并发出现 16,004 次 `/books` 5s client timeout，服务端 0 个 HTTP 5xx，SQLx 池 slow acquire 16,252 条（最长 3.59s）；
- 报告：`docs/LOADTEST_MILLION.md`；结论是 16～32 并发后饱和，需请求级过载保护、按页加载 active loans、空查询专用路径；
- 服务 active/ready；测试数据保留，seed CSV 已删除。

### 2.52 第五十二段：流控方案设计（2026-12-18）

- 新增 `docs/FLOW_CONTROL_DESIGN.md`：基于百万册 ramp 的饱和点 16～32 并发、64/128 并发延迟曲线和 8192 超时；
- 设计四层准入：IP/全局/路由信号量 → 鉴权 → 业务/DB 预算 → 有界队列；读快速拒绝、命令短等待、导出有界挂起；
- 明确 429/503、Retry-After、路由预算、DB acquire timeout、指标、验收与 Phase 0/1/2/3；
- **尚未实施**；默认建议 read 总在途 64、/books 32、search 8，等待用户确认决策点后先做 Phase 0/1。

### 2.53 第五十三段：流控 Phase 1 实施（2026-12-18）

- 按用户确认：读接口超限快速 429/503；per-IP=64、per-user=64；不设拒绝比例上限；配置修改需重启；
- 实现 `crates/api/src/flow.rs`：global 128、read 父预算 64、路由预算、per-IP、认证后 per-user、1s/1.5s/3s 超时、429/503、Retry-After；
- 认证中间件先认证并注入 AuthContext，AuthUser 复用扩展；HTTP/HTTPS 注入 ConnectInfo 真实对端 IP；
- `[flow]` 配置、`/metrics` 增加 flow 统计；部署后 64 并发 0 错误，128 并发 42,471 个 429 且 health/ready 0 错误；
- 未实施：QPS 令牌桶、DB acquire timeout、Provider 熔断、Job/SSE 用户级限额；86 个 Rust 测试通过。

### 2.54 第五十四段：流控 Phase 2/3（2026-12-18）

- Phase 2：per-IP/per-user QPS 令牌桶（5000/s）、登录 IP 10/min、MCP 8 并发/60/min、SSE 8/16、导出挂起 32/每用户 2；
- Phase 3：Provider 每源 4 并发/5s/连续 5 次失败熔断 30s；自适应读预算实现但默认关闭（`adaptive_enabled=false`）；
- 100 万册 64 并发 18,560 请求 0 错误 p95 41.64ms；128 并发 27,121 个 429，health/ready 0 错误；
- 91 个 Rust 测试通过，clippy 通过；报告流控结果在 `docs/loadtest/flow-phase2/`；
- 尚未实施：DB acquire timeout、ImmediateGate 指标、导出产物 TTL、访问日志。

### 2.55 第五十五段：MCP 改为 HTTPS HTTP 端点（2026-12-28）

- 删除 `crates/mcp/src/main.rs` 和 `[[bin]]`，`elib-mcp` 仅作为库；
- `elib serve` 挂载 `POST/GET/DELETE /mcp`，读取 `ELIB_MCP_TOKEN`/`[mcp].token`，Bearer 鉴权；
- `POST /mcp` 支持 JSON-RPC JSON 与 `Accept: text/event-stream` 的 progress SSE；`initialize` 返回 `Mcp-Session-Id`；无 token 返回 503；
- HTTPS 复用 8443 证书；服务端内部工具调用走本机 API，不直接打开 SQLite；
- 远程已验证 `https://192.168.1.25:8443/mcp` 的 initialize、tools/list、tools/call list_tags、SSE、401；stdio 二进制已删除；
- 94 个 Rust 测试通过，clippy 通过；
- 注意：未提交的本地 `config.toml` 改动不是本工作的一部分，也不要提交其中的本地 API key。

### 2.56 第五十六段：馆藏册/用户编码与无编码借还（2026-12-28）

- 采用 ADR-064：28 字符字母表，`CP-XXXXXXXX-CC` 馆藏册码、`PT-XXXXXXXX-CC` 用户码；CSPRNG 随机主体 + MOD 97-10；
- 新增 `items` 表；新增书目、增加馆藏时逐册生成 `items`（`item_code` 为空，待绑定）；`loans.item_id` 关联具体册；`users.user_code` 创建账号时生成；
- 无编码借阅：`POST /api/v1/loans/uncoded`；同一读者同一题名只能持有一册无编码，DB 唯一/事务约束；
- 无编码归还：`POST /api/v1/loans/uncoded/return`；按读者+题名只返回到期日最早的一条 active 借阅；
- 管理端新增 ISBN+读者名流通卡片和确认弹窗；手机端借出/归还无编码确认；管理员用户表显示用户编码；
- 本版本不兼容旧数据库，旧库需删除 `data/elib.db` 重建；不做 `items` 回填；
- 99 个 Rust 测试通过，clippy 通过；pnpm 两个前端 typecheck/build 通过；本地 API E2E 验证新增书目生成空编码馆藏、借阅、重复限制、归还；
- 下一步：馆藏码绑定/二维码标签、`items` 列表与位置、借阅人档案。

## 3. 需求结论（已确认）

| 维度 | 结论 |
| --- | --- |
| 部署 | 单机自包含：Rust 后端跑在管理员 Mac；管理端浏览器开 localhost；手机同一 Wi-Fi 访问 |
| 平台 | macOS 优先（本机 macOS 15.7.9，x86_64）；代码保持跨平台 |
| 前端 | TypeScript + React + Ant Design（桌面）；手机端 antd-mobile |
| 扫码 | ISBN/EAN-13 用于**书目录入与搜索**；自编二维码（馆藏码）用于**借还/盘点/标签** |
| v1 范围 | 书目/馆藏、借阅人档案（馆员代管）、借出/归还/续借、盘点（桌面）、标签打印、ISBN 批量导入、书目补全、三角色账号、审计、设置 |
| v1 不做 | 读者账号/自助、预约、罚款、通知、报表模块、手机盘点、热敏标签机、Tauri、多分馆、MARC、OCR、i18n、离线 |
| 存量数据 | 约 5 万条，**只有 ISBN 一列，复本数未知** |
| 元数据 | 按 ISBN 在线查询；优先级 Google Books → Open Library → 豆瓣；前两者走代理，豆瓣直连 |
| 权限 | 多管理员 + 角色：admin / librarian / book_manager / reader |
| 借阅规则 | 按借阅人类型配置借期与上限；逾期仅系统内提醒/导出，不计罚款 |
| 交付方式 | 桌面网页 + 移动网页；手机实时扫码走 HTTPS，HTTP 下拍照兜底 |
| 标签 | A4 不干胶网格，浏览器打印/存 PDF |

## 4. 关键决策（详见 DECISION.md）

| 主题 | 决策 | ADR |
| --- | --- | --- |
| 数据库 | SQLite（WAL、bundled），不引入外部 DB | 003 |
| 后端 | Rust + axum + sqlx + utoipa（OpenAPI 待实现） | 004/005 |
| 认证 | 服务端会话 + HttpOnly Cookie + CSRF，不用 JWT（已实现） | 006/031 |
| 馆藏码 | `EIN-` + 8 位序号 + 2 位 MOD 97-10 校验；QR `ELIB1:I:` | 007 |
| 扫码分工 | ISBN 管书目，馆藏码管流通 | 008 |
| 手机 | HTTPS 自签实时扫码 + 拍照/手输兜底 | 009 |
| 标签 | 浏览器打印，服务端只出数据 | 010 |
| 补全 | Provider 可插拔 + 缓存 + 异步 Job（未实现 Job） | 011 |
| 借阅人 | v1 馆员代管，读者账号延后 | 012 |
| 盘点 | 会话快照对账，不自动改状态 | 014 |
| 审计 | 同事务、append-only（未实现） | 015 |
| 时间/ID | UTC + Asia/Shanghai；UUIDv7 + 独立业务码（未实现） | 017/018 |
| 契约 | OpenAPI 生成 TS 客户端（当前版本用手写客户端） | 019 |
| 导入 | 每 ISBN 默认 1 册，重复行只报告 | 021 |
| 逾期 | 查询派生，不落库 | 025 |
| **当前书目源** | **豆瓣移动端接口，仅内部试用；生产前替换/授权** | **026** |
| **当前工具链** | **React 19 + AntD 6 + Vite 7 + sqlx 0.9** | **027** |
| **本地安全** | **Argon2id + 会话 + CSRF；仅可信局域网，禁止公网映射** | **028/031** |

## 5. 仓库状态

```text
/Users/ewenlan/Projects/einsteinium-library
├── AGENTS.md  DESIGN.md  DECISION.md  TASKS.md  HANDOFF.md  README.md
├── Cargo.toml  rust-toolchain.toml  package.json  pnpm-workspace.yaml
├── tsconfig.base.json  pnpm-lock.yaml
├── crates/{domain,app,infra,api,server}
├── apps/{mobile-web,admin-web}
├── packages/{shared,api-client}
├── migrations/0001_metadata_cache.sql  0002_books.sql
├── config.toml
├── scripts/gen-cert.sh  scripts/gen-cert.ps1
├── certs/   (gitignored：CA、服务器证书、私钥)
├── data/    (gitignored：elib.db)
└── target/  node_modules/  .cargo-home/  .pnpm-store/  (gitignored)
```

- 分支 `main`，最近提交 `9017ff7 refactor: use pnpm start and production artifact names`；本轮 `gen-cert.ps1` 变更见第 13 节会话日志。
- 服务可能仍在后台运行（8787/8443）；如端口占用，先停止旧进程再 `pnpm start`。
- `certs/` 与 `data/` 是本机生成物，不随仓库分发。

## 6. 本机环境（已核实）

| 项 | 值 |
| --- | --- |
| OS | macOS 15.7.9 (24G830)，x86_64 |
| Rust | 1.94.1；edition 2024；`rust-toolchain.toml` 固定 stable |
| Node / pnpm | v24.14.1 / 11.24.0 |
| 后端依赖 | axum 0.8.9、axum-server 0.9.2（rustls-ring）、sqlx 0.9.1、reqwest 0.13.5（native-tls 出站） |
| 前端依赖 | React 19.3.1、Ant Design 6.7.2、antd-mobile 5.43.0、Vite 7.3.8、TS 5.9.3、ZXing browser 0.2.1 / library 0.23.0 |
| 数据目录 | `data/elib.db`（metadata_cache / books / user_tags / book_tags / users / sessions / loans / reservations / audit_logs） |
| 证书 | `certs/elib-ca.crt`、`certs/elib-cert.pem`、`certs/elib-key.pem` |
| 局域网 IP | 192.168.1.29（生成证书时；变化后需重跑 `./scripts/gen-cert.sh`） |

> 本机 cargo 默认会写 `~/.cargo`，当前沙箱下不可写，因此构建时使用了工作区内 `CARGO_HOME=$PWD/.cargo-home`。普通开发机直接 `cargo` 即可。

> 上表是原始开发机（macOS）记录。`scripts/gen-cert.ps1` 是在 Windows 11 26100 + PowerShell 7.6.10（.NET 9）上编写并验证的，见第 13 节会话日志；Windows 版用 `pwsh -File scripts/gen-cert.ps1` 或 `pnpm cert:win`。

## 7. 本地运行与验证

### 7.1 运行

```bash
pnpm install
./scripts/gen-cert.sh
cargo run -p elib-server -- admin create --username admin --display-name 管理员
pnpm start
```

已有管理员忘记密码：`cargo run -p elib-server -- admin reset-password --username admin`。

> 本机数据库已创建管理员 `admin` 与测试馆员 `librarian1`；初始密码只在本轮交付消息中给出，不在仓库文档中记录。可用上面的 `reset-password` 命令重置。

- 管理端：`http://<本机IP>:8787/`（终端横幅打印的就是本机局域网 IP，与手机端同一地址来源）
- 手机端：`https://192.168.1.29:8443/m/`
- 证书安装：`http://192.168.1.29:8787/setup`（iOS 用 `/setup/ca.mobileconfig`，Android 用 `/setup/ca.crt`；mobileconfig 已用 `plutil -lint` 校验）
- 配置：启动目录 `config.toml`；代理 `http://192.168.1.25:7890`

### 7.2 已验证

- `cargo test --workspace`：**61 passed**（包含上游新增的证书/构建/单端口测试）。
- `pnpm typecheck`：4 个项目通过。
- `pnpm build:web`：mobile 约 216 KB gzip、admin 约 350 KB gzip（有 >500 KB chunk 警告，未拆包）。
- `pnpm check`：fmt、clippy、61 个 Rust 测试、typecheck、9 个 TS 测试全部通过。
- API：
  - `9780131103627` 走代理：Google 429 → Open Library 命中，source=open_library；
  - `9780132350884` / `9787115428028` 回退豆瓣，source=douban；
  - 第二次查询 `cached=true`；
  - `POST /books/from-isbn` 新 ISBN 返回 201，重复返回 200 且不覆盖；
  - `GET /books` 需要登录；未登录 401；
  - 管理员登录 200；馆员创建 201；馆员访问 `/users` 403；
  - 借出 201；重复借出 409；归还 200；归还后可借；
  - 重置密码后旧密码 401、新密码 200；删除后登录 401；数据库密码哈希为 `$argon2id$v=19$m=19456,t=2,p=1...`；
  - 封面代理返回 `image/jpeg`；无效 ISBN 422；HTTPS CA 校验 200。
- 浏览器（Playwright + Chromium，未提交脚本）：
  - 管理员登录 → 创建馆员 librarian2 → 编辑显示名 → 退出；
  - 馆员 librarian2 登录 → 不显示“馆员账号”Tab → 搜索 Clean Code → 借出给“测试读者” → 归还；
  - 管理员登录 → 删除 librarian2 → 列表不再出现；
  - 手机端登录 librarian1 → 手工录入 Python编程 → 退出；
  - 扫描新 EAN-13 → **自动 POST 201** → SQLite 出现记录 → 显示“已录入馆藏”；
  - 全程无 pageerror（初始 `/auth/me` 的 401 会在浏览器网络面板产生一条预期错误）。

### 7.3 未验证

- **没有用真实手机摄像头实测**（当前环境没有手机）。浏览器里的“拍照识别”路径已端到端通过；实时取景使用同一 ZXing 解码器，但 iOS/Android 权限、对焦、浏览器差异必须由你实测。
- 用 Chromium `--use-file-for-fake-video-capture` 尝试模拟摄像头未产生视频帧，因此不能作为实时扫码的证据。
- Google Books 通过代理返回 429（共享配额耗尽），未能验证“Google 命中”的正向路径；Open Library 已通过代理真实验证。
- Open Library 存在脏数据；已加“无作者则拒绝”的质量门槛，但无法保证所有记录干净。

## 8. 已知偏离与限制

1. **豆瓣接口**：未公开、无 SLA、可能限流/变更；仅作为当前回退源，不能直接作为生产源（ADR-026）。
2. **认证已实现，但仍是当前版本**：`cookie_secure=false` 以兼容 HTTP 管理端；只走 HTTPS 时应改 true；登录限流是进程内状态；无审计日志写入、无会话清理任务。
3. **目录未完全按目标**：缺 `elib-tools`、OpenAPI、完整迁移、seed、CI；`api-client` 是手写类型而非生成。
4. **版本前移**：AntD 6、sqlx 0.9、Vite 7；已同步 AGENTS/DECISION。
5. **Google 配额**：共享代理的 Google Books 配额已耗尽（429）；若需要 Google 正向命中，需配置带 API key 的配额或等待配额恢复。
6. **封面缓存**：进程内 `HashMap` 最多 100 张，重启清空；生产应改持久化。
7. **无负缓存**：查不到的书目不会缓存，重复查询会再次请求上游。
8. **HTTPS 证书**：自签 CA，仅本机本地；IP 变化只需重跑证书脚本（复用 CA），重启服务；iOS 需手动信任。
9. **前端包体**：两个 app 都有 >500 KB chunk 警告；后续做路由/依赖拆包。
10. **无 lint 配置**：ESLint/Prettier 尚未接入；当前只做 `tsc` 与 Rust clippy。
11. **借阅/馆藏粒度**：用书目四项计数表达多册；没有 `items` 副本、位置、馆藏码；借阅人/保留人暂存姓名文本。
12. **误扫无法撤销**：扫码即录入后，误扫会生成书目；图书馆员可在桌面端“下架”软删除，有在借/保留时不能下架。
13. **馆藏用计数表达**：没有 `items` 具体副本/馆藏码/位置；同一书目多册无法区分哪一册在借。
14. **实时提醒是轮询**：桌面端每 3 秒拉一次书目，最多 100 条；不是 SSE/WebSocket。
15. **管理员是超级权限**：系统管理员也能采编/流通，便于单账号运维；若要严格职责分离，需移除其业务权限。
16. **删除是软删除**：`users.status=disabled`，用户名仍占用，不能立即复用。
17. **标签是自由文本**：书目标签可能出现同义词；暂无标签字典/合并。
18. **MCP 无鉴权**：本地 stdio 可信进程；不要把 MCP 暴露到网络，数据库文件权限仍需保护。
19. **Excel 全量在内存生成**：5 万行导出需关注内存。
20. **未提交**：所有改动都在工作区，未 commit/push。

## 9. 下一步（按顺序）

1. **四角色验收**：用真实浏览器分别登录 admin/librarian/book_manager/reader，走采编、借还/保留、查询。
2. **真机验证（D-10）**：手机安装证书，打开 `/m/`，测实时扫码与拍照识别；记录机型/系统。
3. **Google 配额（Q2）**：确认是否提供 Google Books API key/独立配额；否则 Google 会持续 429。
4. **M2 收尾**：审计日志写入、会话清理、`cookie_secure=true` 的生产配置；可选：首次登录强制改密。
5. **M3 副本/位置**：把 `loans.book_id` 迁到 `items`，补馆藏码、位置、状态、标签。
6. **M1**：`elib-tools`、OpenAPI + 生成客户端、seed 5 万、CI、request_id/CSP。

## 10. 待确认问题

| # | 问题 | 当前默认 | 影响 |
| --- | --- | --- | --- |
| Q1 | 真机实时扫码是否成功？机型/系统？ | 未测 | D-10 出口 |
| Q2 | 是否提供 Google Books API key/独立配额？ | 暂无，Google 当前 429 | 书目主源可用性 |
| Q2b | 豆瓣能否作为长期源？是否接受付费 API/提供元数据表格？ | 仅内部试用 | 生产书目质量与合规 |
| Q3 | 标签纸规格与打印机型号 | A4 64×34 mm，3×8 | M8 |
| Q4 | 借阅参数（类型、借期、上限、续借） | 正式 30/5/1×14；实习 14/3/1×7；访客 7/1/0 | M4/M9 |
| Q5 | 5 万条 ISBN 清单真实格式 | 单列，复本未知 | M6 |
| Q6 | 手机是否接受安装自签 CA | 接受；否则全程拍照 | M5 |
| Q7 | 数据目录/备份落点 | 当前版本数据在 `data/`；生产建议外置盘/NAS | M9 |
| Q8 | 是否需要开机自启 | 先手动 | M10 |
| Q9 | 馆员人数/角色分配 | 1 admin + 1–2 librarian | M2 |
| Q10 | 中图法/索书号是否需要 | 自由文本 | M3 |
| Q11 | 管理员常用浏览器 | Safari + Chrome | M10 |
| Q12 | 误扫是否需要“撤销上次录入”/书目软删除 | 暂不提供，后续补 | M3 |

## 11. 风险提醒

1. **豆瓣源不可依赖**：随时可能 429/变更；当前版本可用不代表生产可用。
2. **当前版本认证监听 0.0.0.0**：`cookie_secure=false`、限流在进程内；同一 Wi-Fi 下应视为可信网络，不要连公共 Wi-Fi。
3. **证书摩擦**：iOS 安装/信任步骤较多；拍照兜底必须保留。
4. **真机浏览器差异**：iOS Safari 的 `getUserMedia`、自动播放、权限提示与 Chromium 不同，必须真机测。
5. **补全期望**：5 万条全量在线补全不现实，仍按 ADR-011 作为慢任务设计。
6. **数据安全**：当前版本已有 users/loans 等业务数据，但没有备份任务；进入真实数据前必须做备份与恢复演练。

## 12. 恢复会话步骤

1. 读 `AGENTS.md` 第 3、4、8、15 节。
2. 读 `DESIGN.md` 第 5–10 节（领域/数据/流程/算法/API）。
3. 读 `TASKS.md`：初始功能纵切片与 M1 的 DOING 项。
4. 读本文件第 7–10 节。
5. `git status` + `git log --oneline -5`；确认哪些改动未提交。
6. 先跑 `cargo test --workspace` 与 `pnpm typecheck`，再决定是否启动服务。
7. 若用户提出新需求：判断属于当前版本修正、M1 缺口还是 v1 新功能；后者先写 ADR/TASKS。

## 13. 会话日志

### 2026-12-06 · 需求访谈与文档基线

- **目标**：通过提问明确需求，建立五份工程文档。
- **完成**：两轮访谈；五份文档；25 条 ADR；M0–M10 任务与 Backlog。
- **未做**：代码、依赖安装、git 提交。
- **结论**：v1 单机自包含、SQLite、Rust+axum、React+AntD、ISBN 管书目、馆藏码管流通、手机 HTTPS+拍照兜底。
- **下一步**：M1-01 起搭建 workspace。
- **阻塞**：无。

### 2026-12-06 · ISBN 扫码 初始功能纵切片

- **目标**：搭建框架并验证手机扫 ISBN 获取书目信息。
- **完成**：
  - Cargo/pnpm workspace、5 个 Rust crate、2 个 React app、2 个共享 package。
  - ISBN 校验、SQLite 缓存、三 Provider、metadata/cover API、problem+json。
  - 手机端实时扫码/拍照/手输；管理端占位；HTTPS CA 与 `/setup`。
  - 16 个 Rust 测试、9 个 TS 测试；Playwright 浏览器端到端验证（照片识别路径）。
- **未完成**：真机摄像头、认证、OpenAPI、seed、CI、完整迁移、`elib-tools`。
- **新增决策**：ADR-026（豆瓣回退源）、ADR-027（工具链版本）、ADR-028（本地安全边界，后续更新为需登录）。
- **下一步**：真机验证 + 书目源决策；然后补 M1。
- **需要用户确认**：第 10 节 Q1/Q2 优先。

### 2026-12-07 · 代理、根目录配置与扫码录入

- **目标**：读取启动目录 `config.toml`；Provider 优先级 Google → Open Library → 豆瓣；前两者走代理；实现扫码录入书目。
- **完成**：
  - `config.toml` 移至仓库根目录，新增 `proxy_url`；服务默认读取当前目录 `config.toml`。
  - 拆分直连/代理 `reqwest::Client`；Google/OL 走 `http://192.168.1.25:7890`，豆瓣直连；封面按域名选择客户端。
  - 新增 `books` 迁移、`Book` 实体、`SqliteBookRepository`、`CatalogService`。
  - 新增 `POST /api/v1/books/from-isbn`（201/200 幂等）与 `GET /api/v1/books`。
  - 手机端“录入馆藏”与成功/重复状态；管理端“最近录入书目”。
  - 移除 antd-mobile Toast，改用 inline flash（修复 React 19 下 `g is not a function`）。
  - 证书按新 LAN IP 192.168.1.29 重新签发。
- **验证**：17 Rust 测试、6 TS 测试、typecheck、clippy、fmt 通过；代理 Open Library 真实命中；录入新 ISBN 201、重复 200；Playwright 手机录入 + 管理端列表无 console error。
- **未完成**：真机摄像头；Google 429 正向路径；副本/位置；认证；OpenAPI；CI。
- **新增决策**：ADR-029（代理）、ADR-030（书目录入）；ADR-026 更新为“最后回退”。
- **下一步**：真机验证 + Google 配额决策；补 M1 后进 M2。

### 2026-12-07 · 认证、角色与借还

- **目标**：管理员/馆员视图；管理员管理馆员账号；馆员登录、书目查询、借出/归还；密码存储合规。
- **完成**：
  - `users` / `sessions` / `loans` / `audit_logs` 迁移；Argon2id + PHC；会话 token SHA-256；HttpOnly Cookie；CSRF + Origin；登录限流。
  - `admin create` / `admin reset-password` CLI；管理员用户管理 API/UI；软删除 + 会话吊销。
  - 馆员搜索/借出/归还；书目可借状态；重复借出 409。
  - 管理端登录 + 角色视图；手机端登录/登出；录入接口改为鉴权。
- **验证**：22 Rust 测试、6 TS 测试、clippy/fmt/typecheck；管理员/馆员/手机三条 Playwright 流程。
- **未完成**：审计写入、会话清理、副本/位置、真机摄像头、Google 配额。
- **新增决策**：ADR-031（Argon2id/会话/CSRF）、ADR-032（书目单册借阅）、ADR-033（CLI 初始化管理员）。
- **下一步**：用户验收 + M2 收尾 → M3 副本。

### 2026-12-09 · 修复扫码后未入库

- **目标**：定位“手机扫码之后没有录入数据库”。
- **诊断**：服务端日志显示查询成功但无 `POST /books/from-isbn`；早期流程要求二次点击“录入馆藏”，实际漏点。
- **修复**：扫码/拍照成功后自动录入；手工输入保留确认；已存在书目显示“馆藏中已有此书”；失败保留重试。
- **验证**：新 EAN-13 扫码 → 自动 201 → SQLite 记录存在；22 Rust/6 TS 测试与类型检查保持通过。
- **新增决策**：ADR-034。
- **下一步**：真机复核；补“撤销误录入”与 M2 审计收尾。

### 2026-12-09 · 修复 Origin 误判

- **目标**：解决“录入馆藏时提示跨站请求被拒绝”。
- **根因**：Origin 与 Host 整串大小写敏感比较；`.local`/代理/大小写混写会误判。
- **修复**：主机名比较（忽略大小写/端口/末尾点），回环别名与局域网主机名放行；跨站仍拒绝并记录日志。
- **验证**：三种同源写法 200；`evil.example` 403；24 Rust 测试通过。
- **新增决策**：ADR-035。

### 2026-12-09 · 馆藏计数、四角色与桌面实时提醒

- **目标**：记录馆藏/借出/可借/保留数量；重复 ISBN 确认增藏；四角色分权；桌面实时提示采编变化。
- **完成**：
  - 0004 角色迁移、0005 馆藏计数/保留表/触发器；多册借阅；增藏/下架；保留/释放。
  - 四角色提取器与账号 API/UI；图书馆员采编、图书管理员流通、读者只读。
  - 手机重复 ISBN 计数确认；桌面 3 秒轮询实时动态。
- **验证**：26 Rust + 6 TS；管理员建角色账号；馆员采编/增藏；经理多册借还/保留/释放；读者隐藏姓名；手机重复确认；桌面实时事件；无 pageerror。
- **未完成**：审计写入、SSE、items/馆藏码、批量/续借、盘点/标签/导入、真机摄像头。
- **新增决策**：ADR-036/037/038。
- **下一步**：用户验收四角色与计数；补审计/SSE；再进 M3 items。

### 2026-12-09 · 手机端图书管理员流通

- **目标**：图书管理员手机端扫码/手输 ISBN 后可借出、归还、保留。
- **完成**：结果卡增加流通面板；借出/保留填写姓名；当前借出逐条归还；当前保留逐条释放；操作后刷新计数。
- **验证**：`manager1` 手机端完整流程通过；计数 `2/2` → `2/1/1` → `2/2` → `2/1/1` → `2/2`；无 pageerror。
- **未完成**：真机摄像头；批量/续借；items。
- **下一步**：用户真机验收；补审计/SSE。

### 2026-12-09 · 馆藏 -1 与 +/- 二次确认

- **目标**：采编支持馆藏 -1，+1/-1 点击后二次确认。
- **完成**：后端 DELETE copies（可借校验、LAST_COPY/NO_AVAILABLE）；桌面确认弹窗；手机确认面板；最后一册禁用。
- **验证**：桌面/手机 +1、-1、取消、最后一册；API 409 规则；26 Rust/6 TS 通过。
- **下一步**：真机验收；items/馆藏码。

### 2026-12-09 · 扫码黑屏修复

- **目标**：修复扫码后黑屏、无结果。
- **根因**：识别后先停摄像头；非 ISBN 未退出扫码页，错误不可见。
- **修复**：卸载时停流；非 ISBN 回首页；启动加载层/8s 降级；拍照 8s 超时。
- **验证**：9787115596024 拍照/模拟摄像头识别成功；非法 EAN 返回首页提示；无 pageerror。
- **新增决策**：ADR-039。
- **下一步**：真机摄像头复测。

### 2026-12-09 · 扫码附加码 ISBN 提取

- **目标**：修复附带价格码的图书条码提示“ISBN 长度必须为 10 或 13 位”。
- **根因**：EAN-13 + 5 位附加码导致清洗后 18 位。
- **修复**：TS/Rust 从长串中提取校验通过的 978/979 主 ISBN；附加码/噪声忽略。
- **验证**：`978711559602490000`、`9787115596024 90000` → `9787115596024`；后端 from-isbn 200；27 Rust/8 TS 测试通过。
- **新增决策**：ADR-040。

### 2026-12-09 · 二维码误识别修复

- **目标**：修复实拍图书条码提示 ISBN 长度错误。
- **根因**：书旁 QR 被 ZXing 先解码，URL 进入 ISBN 校验。
- **修复**：扫描器只启用 EAN-13；加 `containsIsbn` 过滤。
- **验证**：IMG_3262 原图/裁切图均识别 EAN-13 `9787115596024`，显示《概率导论》；27 Rust/9 TS 通过。
- **新增决策**：ADR-041。

### 2026-12-09 · 标签权限、导出、二维码、MCP

- **目标**：多标签权限；Excel 导出；启动二维码；书目标签/编辑；MCP+Skill。
- **完成**：user_tags/book_tags；多标签 UI/API；admin 仅账号管理；librarian 编辑/导出；manager 导出/流通；标签筛选；QR；elib-mcp + SKILL。
- **验证**：多标签并集、admin-only、标签搜索/编辑、Excel 下载、二维码渲染、MCP tools/search/update；28 Rust/9 TS 通过。
- **未完成**：审计、SSE、items、真机摄像头。
- **新增决策**：ADR-042..046。
- **下一步**：用户验收标签组合/导出/QR/MCP；补审计与 items。

### 2026-12-10 · Windows 证书脚本（scripts/gen-cert.ps1）

- **目标**：Windows 上没有 bash / OpenSSL 时也能生成本地 CA 与服务器证书。
- **完成**：
  - 新增 `scripts/gen-cert.ps1`（`#Requires -Version 7.0`），逻辑逐条对齐 `scripts/gen-cert.sh`：复用 CA、每次重签服务器证书、SAN 四项、10 年 CA / 825 天叶证书、收紧私钥、自检、生成 iOS `mobileconfig`。
  - 不依赖 OpenSSL：用 .NET `CertificateRequest` + RSA 生成 CA 与叶证书；PEM 手写拼接（固定 LF、无 BOM），避免 `rustls-pemfile` / openssl 因 BOM 或 CRLF 解析失败。
  - 补齐 .NET `Create()` 不会自动写的 Authority Key Identifier（按 RFC 5280 手工编码 `SEQUENCE { [0] keyIdentifier }`），与 openssl 签发结果对齐。
  - 新增参数：`-LanIp`（覆盖自动探测，探测按“有网关 / 私有地址 / 物理网卡”打分）、`-ForceNewCa`（重建 CA）。
  - 与 .sh 的两处差异：① `elib.csr` / `elib-ca.srl` 是 openssl 中间产物，进程内签发不需要，故不生成（其余文件名、格式一致）；② Windows 用 `icacls` 收紧私钥（等效 0600），自检用 `X509Chain` + 自定义信任根（等效 `openssl verify`）。
  - `package.json` 增加 `cert:win`；AGENTS 第 4/7 节、README 快速开始、DESIGN 12.2 与目录树、TASKS M5-08 同步。
  - 合并 `origin/main`（`9017ff7 refactor: use pnpm start and production artifact names`）后，本脚本同步改为 `elib-ca.*` / `elib-cert.pem` / `elib-key.pem` / `elib-ca.mobileconfig`，CN 改为 `Einsteinium Library CA` 与 `einsteinium-library`，mobileconfig 的标识与显示名同步去掉 “Demo”；与 `config.toml`、`gen-cert.sh` 保持一致。
- **验证**（Windows 11 26100 + PowerShell 7.6.10 / .NET 9）：
  - `X509Chain` 自检通过（2 层）；叶证书 AKI 与 CA 的 SKI 一致；私钥与证书公钥匹配。
  - 扩展与 .sh 对齐：`basicConstraints=CA:FALSE`（非关键）、`keyUsage` critical（digitalSignature+keyEncipherment）、`serverAuth`、SAN = localhost / 127.0.0.1 / `<host>.local` / LAN IPv4。
  - 有效期：CA `now-1d → +3650d`，叶证书 `now-1d → +825d`；序列号 16 字节随机且为正。
  - PEM 无 BOM、无 CRLF、每行 64 字符；`elib-ca.mobileconfig` 内嵌 DER 与 `elib-ca.crt` 逐字节一致，plist 结构与 UUID 合法。
  - 重复运行：CA 及其私钥哈希不变，叶证书序列号与私钥轮换；`-ForceNewCa` 重建 CA；`-LanIp 10.0.0.5` 生效；非法 `-LanIp` 报错并以退出码 1 结束；删除 `certs/` 后在其它工作目录用绝对路径运行也正常。
  - 端到端：用备用端口（18787/18443，临时配置，未改动 `config.toml`）启动 `elib-server`，rustls 正常加载新 PEM；Node/OpenSSL 客户端 `rejectUnauthorized: true` + 我们的 CA 校验通过（TLSv1.3、`authorized: true`、SAN/有效期正确），`GET /api/v1/health` 返回 200，`/setup/ca.crt` 与 `/setup/ca.mobileconfig` 返回的正是新生成的文件。
  - 本机 DSH 沙箱的两点限制（与改动无关）：① 禁止修改文件 ACL，`icacls` 收紧私钥在本机只打印警告（普通用户环境可成功）；② `pnpm check` 的 `pnpm typecheck` / `vitest` 阶段因 Node 无法打开命名管道报 `spawn EPERM`，改为直接跑 `tsc`（4 个工程全部通过）；Rust 侧 fmt、clippy、28 个测试在 `pnpm check` 中全部通过。
  - 注意：`origin/main` 把演示库文件名从 `data/elib-demo.db` 改为 `data/elib.db`。本机已把旧库复制为 `data/elib.db`（旧 `elib-demo.db*` 保留；新二进制刚建出的空库改名为 `data/elib.db.fresh-<时间戳>*`，确认无用后可删）。本机 8787/8443 上的 `elib-server` 已停止并用新构建 + 新证书重启，`/api/v1/health` 200，`/setup/ca.crt` 与 `/setup/ca.mobileconfig` 返回新文件。
  - 因 CA 是重新生成的，手机需要重新安装并信任 `certs/elib-ca.mobileconfig`（或 Android 的 `elib-ca.crt`）。
- **未完成 / 阻塞**：iOS/Android 真机安装信任未验证；`san.cnf` 仅作可读记录（脚本用 .NET API 签发，不读取它）。
- **下一步**：真机按 `/setup` 安装 CA 后复测 HTTPS 扫码；补 `docs/ops.md` 信任指引与终端二维码（M5-08 剩余部分）。
- **需要用户确认**：是否还需要 `backup.ps1` 等其它 .sh 的 Windows 等价脚本。

### 2026-12-10 · 单文件发行包（publish.ps1 + 内置资源释放 + 首次建号）

- **目标**：一条命令构建发行版可执行文件；`config.toml`、前端静态资源与证书编进 exe、运行时释放；程序首次运行自动创建 `admin`（初始密码 `Changeme_123`）。
- **完成**：
  - `crates/server/build.rs`（新增）：用 `include_bytes!` 把 `config.toml`、`certs/**`、`apps/{admin,mobile}-web/dist/**` 生成资源表编进二进制；资源根默认仓库根，`ELIB_EMBED_ROOT` 可覆盖（路径非法时构建直接失败）；跳过 `san.cnf`/`*.csr`/`*.srl`；`rerun-if-changed` 覆盖 4 个来源。
  - `crates/server/src/embed.rs`（新增）：运行目录解析（`ELIB_HOME` → 有 `config.toml` 的工作目录 → exe 目录 → 不可写时 `%LOCALAPPDATA%\EinsteiniumLibrary` 或 `~/.local/share/einsteinium-library`）；**只释放缺失文件**、拒绝 `..`/绝对路径、POSIX 下私钥落盘即 0600；释放后 `set_current_dir` 保证 `config.toml` 相对路径语义不变；`bootstrap_admin_if_needed` 负责首次建号并打印一次性口令提示。
  - `crates/app/src/auth.rs`：新增 `BOOTSTRAP_ADMIN_{USERNAME,DISPLAY_NAME,PASSWORD}` 常量与幂等的 `AuthService::bootstrap_admin()`；补一条“初始口令满足密码策略（≥12 位、不含常见口令）”的单测。
  - `crates/server/src/main.rs`：启动时先 `Cli::parse()` 再 `embed::prepare()/report()`（`--help` / `--version` 不再顺手往当前目录释放资源），`serve` 在迁移后自动建号并把账号写进横幅；横幅新增“运行目录”与（程序目录不可写时的）回退提示；证书缺失提示与 `/setup` 文案改为同时给出 .sh/.ps1。
  - `scripts/publish.ps1`（新增）：前端构建（构建期临时目录固定在 `.tmp/build`，绕开 esbuild 清理 `%TEMP%` 被拒的环境问题）→ `gen-cert.ps1` 重新生成证书（`-KeepCa` 可复用）→ `cargo test --workspace` → 组装嵌入根（发行配置清空 `proxy_url`/`google_api_key`）→ `ELIB_EMBED_ROOT` 下 `cargo build --release` → 打包 exe + `启动说明.txt` + zip + SHA256 → 空目录自检（自定义端口运行、健康检查、`admin/Changeme_123` 真实登录、9 项资源释放、已有 config.toml 未被覆盖、HTTPS 200）。
  - `package.json` 增加 `package`（`pnpm package`）；AGENTS 第 4/7 节、README、DESIGN 12.4、DECISION ADR-048、TASKS M10-09 同步。
- **验证**（Windows 11 26100 + PowerShell 7.6.10；`pnpm package` 全流程两次通过）：
  - 产物：`dist/einsteinium-library-0.1.0-x64/einsteinium-library.exe`（15.5 MB，含内嵌资源）、`dist/einsteinium-library-0.1.0-x64.zip`（6.2 MB）+ `.sha256`。
  - 自检：空目录首次运行释放 9 项（config.toml / 5 个证书文件 / 两个 `dist/index.html` / `data/elib.db`），`admin/Changeme_123` 登录返回 200 且 tags=`admin`，预置的 `config.toml` 端口未被覆盖，HTTPS 健康检查 200。
  - `cargo fmt` / `clippy --all-targets -D warnings` 通过；`cargo test --workspace` **35 passed**（domain 9、app 7、infra 10、api 2、mcp 1、server 6，其中 server 新增 embed 4 条 + 首建号 1 条）。
- **未完成 / 阻塞**：
  - 内嵌证书的 SAN 是**打包时**的局域网 IP；换网络/换机器后手机 HTTPS 会不匹配，需要在服务器机器上重跑证书脚本（仓库脚本依赖 bash+openssl 或 PowerShell 7）——运行时自签能力（如 `rcgen`）尚未实现。
  - 初始口令是公开的：靠横幅/日志/发行说明要求首登改密，尚无“首次登录强制改密”字段。
  - 未做代码签名与自动更新；Windows SmartScreen 会提示未知发布者。
- **新增决策**：ADR-048。
- **下一步**：加 `must_change_password` 标志与首登强制改密；评估把证书生成搬进 Rust（`rcgen`）以支持任意机器首次自签；补 Windows 代码签名。
- **需要用户确认**：是否接受“每次 `pnpm package` 重新生成 CA”（当前默认；`-KeepCa` 可保留）；是否需要首次登录强制改密。

### 2026-12-10 · 运行期证书（P-256）、public_host 单一事实源、无参数双击即用

- **目标**（用户确认后的三点）：
  1. 手机主线用局域网 IP，不引入主机名；`public_host` 作为唯一地址源，空则自动探测；`regenerate_on_ip_change` 默认开；`auto_generate` 默认开，关掉即完全交给外部证书。
  2. 双击 exe（不带任何子命令）必须直接进入 serve，不需要启动参数；需要新选项先确认再进 `config.toml`。
  3. 证书固定用 P-256（优先保证可用性）。
- **完成**：
  - `crates/server/src/certgen.rs`（新增，约 690 行含测试）：`prepare()` 解析 `public_host`（容错去协议/端口/路径）→ 缺失时生成 CA（10 年）+ 服务器证书（825 天）+ iOS `mobileconfig`；用 `rcgen 0.14` + `ring`，**显式 `PKCS_ECDSA_P256_SHA256`**（rcgen+ring 默认是 P-384，已用测试锁定签名/公钥算法 OID）；`regenerate_on_ip_change` 打开时按“必需 SAN 子集”比对现有叶证书，缺当前地址/已过期/无法解析才用**原 CA** 重签；`auto_generate=false` 时零 I/O、不探测；生成失败不 panic（有证书继续用，没有则降级 HTTP）。
  - `crates/server/src/config.rs`：新增 `[server].public_host`、`[server].ca_key_path`、`[tls].auto_generate`、`[tls].regenerate_on_ip_change`，全部带 serde 默认值；补 3 条配置兼容性测试（旧配置无 `[tls]` 仍可解析）。
  - `crates/server/src/main.rs`：`Cli.command` 改为 `Option<Command>`，缺省即 `serve`；`ServeArgs` 手写 `Default`（用 `derive(Default)` 会把 config 变成空路径——实测双击时报“读取配置 <目录> 失败”，已修正）；`serve` 用 `certgen::prepare` 决定 HTTPS、横幅新增“证书: 已按当前地址 … 生成（新建 CA / 沿用原 CA）”；手机 URL/二维码与 `/setup` 全部改用 `public_host`；`/setup` 与证书缺失文案改为指向 `[tls]` 配置。
  - `crates/server/build.rs`：不再内嵌 `certs/**`（证书运行期生成，每台机器独立），只嵌 `config.toml` + 两个前端 `dist`。
  - `config.toml`：新增 `public_host = ""`、`ca_key_path` 与整段 `[tls]`（含注释说明三个开关）。
  - `scripts/publish.ps1`：删掉“生成证书”步骤与 `-LanIp`/`-KeepCa` 参数；自检改为**不带任何参数**启动 exe（即双击场景），并断言运行期生成的 5 个证书文件存在；`启动说明.txt` 重写（双击启动、换 IP 自动重签、外部证书开关、删 certs/ 重置）。
  - 文档：DESIGN 12.2 全面重写、12.4 更新（证书不内嵌、双击即用）、DECISION ADR-049、TASKS M10-09、README 发行版/证书段落。
- **验证**（Windows 11 26100 + PowerShell 7.6.10）：
  - `cargo test --workspace` **46 passed**（server 17 条，新增：P-256/SHA-256 算法锁定、SAN 组合、`public_host` 规范化、首次生成且幂等、换地址只换叶证书（CA 哈希不变）、关闭重签不改文件、`auto_generate=false` 不落盘、mobileconfig 内嵌 DER/UUID 与 base64 边界、配置兼容）。
  - 手工端到端：空目录启动 → 生成 `elib-ca.crt/key`、`elib-cert.pem/key`、`elib-ca.mobileconfig`；Node/OpenSSL 校验 `authorized=true`、TLS1.3、`prime256v1`、SAN=`localhost,127.0.0.1,192.168.1.20`、HTTP 200；把 `public_host` 改成 `10.1.2.3` 重启 → 日志 `missing=ip:10.1.2.3`、叶证书重签、CA 不变、`lan_url` 与 SAN 同步。
  - 无参数启动：释放 7 个内置文件（config + 前端）、自动建号、自动生成证书、横幅打印地址（本机因用户自带发行版占用 8787/8443，改用备用端口验证）。
  - `pnpm package` 全流程通过：release exe 15.9 MB、zip 6.4 MB，自检“不带参数启动 → admin 登录 → 9 项运行期资源 → HTTPS 200（P-256）”；`cargo fmt` / `clippy -D warnings` 通过。
  - **真机/实装验收**：把新 exe 覆盖到用户本机 `C:\Users\ewen_\Softwares\einsteinium-library-0.1.0-x64`（保留 config/certs/data），**双击（无参数）**直接进入 serve；当时机器 IP 已从 192.168.1.20 变成 192.168.1.7，程序自动识别并**用旧 RSA CA 重签了叶证书**（日志 `missing=ip:192.168.1.7`），`lan_url` 同步为 `https://192.168.1.7:8443/m/`，链校验通过、HTTPS 监听正常。这条同时证明了“旧版脚本的 RSA CA 仍可用于重签”（ring 能读 RSA 私钥签名，只是不能生成 RSA 密钥）。
- **未完成 / 阻塞**：
  - 真机（iOS/Android）安装新 CA 后复测实时扫码尚未做。
  - 初始口令仍靠横幅/日志提示改密，没有 `must_change_password` 字段。
- **新增决策**：ADR-049。
- **下一步**：真机验证；加首登强制改密；Windows 代码签名。
- **需要用户确认**：`ca_key_path` 是新增的配置键（重签叶证书必需），是否接受这个键名；是否需要“首次登录强制改密”。

### 2026-12-10 · Windows 入站防火墙规则（仅 Windows）

- **目标**：解决"本机能开管理端、手机访问 8787/8443 一直超时"的首次部署卡点；该能力只在 Windows 生效，Linux/macOS 不受影响。
- **完成**：
  - `crates/server/src/firewall.rs`（新增）：`serve` 启动时按 `[server].manage_firewall`（默认 true）确保入站规则。规则名固定 `Einsteinium Library`，`dir=in action=allow protocol=TCP`，端口取 `http_port`（HTTPS 开启时加 `https_port`），`profile` 取 `[server].firewall_profile`（默认 `any`）。
  - 幂等：`netsh advfirewall firewall show rule name=...` 的**退出码**判断是否已存在（不解析本地化文本）；已存在 → `set rule ... new localport/profile/enable=yes`（改端口也跟随），不存在 → `add rule`。
  - 需要管理员；非管理员只打一条 WARN（附 netsh 原文原因 + 可直接复制的命令），服务照常启动。调用 `netsh` 加 `CREATE_NO_WINDOW`，双击启动不闪控制台；参数按 argv 传，避免规则名/描述里的空格引号问题。
  - **平台隔离**：整个模块只在 Windows 执行命令；非 Windows 的 `ensure` 返回 `Unsupported` 并只写 debug 日志，不产生任何副作用。纯函数（端口列表、netsh 参数、profile 规范化、手工命令）跨平台单测。
  - `config.toml` 增加 `manage_firewall` / `firewall_profile`（含注释）；`scripts/publish.ps1` 自检配置里强制 `manage_firewall = false`（自检用随机端口，避免往本机写垃圾规则）；`启动说明.txt` 增加"手机连不上先看防火墙"的排障段落。
  - 文档：DESIGN 新增 12.5、DECISION ADR-050、TASKS M10-10、README。
- **验证**（Windows 11 26100）：
  - `netsh` 参数语法实测：`show rule`（不存在 → "No rules match"，退出码 1）、`set rule ... new localport=... profile=... enable=yes`（解析通过，报 "No rules match" 而非语法错误）、`add rule ...`（解析通过，报 "The requested operation requires elevation"）。
  - 非管理员启动：日志 `WARN 未能写入 Windows 入站防火墙规则 … reason=netsh 退出码 1：请求的操作需要提升(作为管理员运行)`，`hint` 里带完整可复制命令；服务继续启动（HTTP 健康检查 200）。
  - `manage_firewall=false`：只打 DEBUG "已关闭 Windows 防火墙规则管理"，未执行 netsh，服务正常。
  - `cargo test --workspace` **52 passed**（server 23：新增防火墙 6 条）；`cargo fmt` / `clippy -D warnings` 通过。
- **未完成 / 阻塞**：
  - 本会话的 shell **没有管理员权限**，因此"规则真的被写入并生效"这条只验证到命令解析与失败提示；需要管理员身份运行一次才能实测（命令已给出，`netsh advfirewall firewall show rule name="Einsteinium Library"` 可复核）。
  - 本机当前网络被 Windows 标为"公用"，所以默认 `profile=any`；若改用 `private,domain` 需要先确认网络位置。
- **新增决策**：ADR-050。
- **下一步**：以管理员身份启动一次（或手工执行日志里的 netsh 命令）后复核 `show rule`；真机验证手机在防火墙放行后能否连上。

### 2026-12-10 · 修复双击启动时控制台中文乱码

- **现象**：双击 `einsteinium-library.exe`，控制台输出的中文是乱码；从 PowerShell 里启动则正常。
- **根因**：程序（`println!` / `tracing`）写的是 UTF-8 字节，而中文 Windows 的控制台默认代码页是 936（GBK），
  直接把字节按 GBK 解释 → 乱码。PowerShell 7 之所以正常，是它把子进程输出按 UTF-8 解码后再渲染，
  与程序本身无关；`chcp` 在两种环境下都显示 936，所以一开始容易误判。
- **修复**：新增 `crates/server/src/console.rs`，`main()` 第一步调用 `console::use_utf8_output()`：
  - 仅 Windows；用 `kernel32` 的 `GetConsoleOutputCP`/`SetConsoleOutputCP`（无新增依赖）；
  - 只在 `当前 CP != 0 && != 65001` 时切换，即**没有控制台（stdout 重定向/管道）时不动**；
  - 非 Windows 为空操作，行为不变；纯函数 `should_switch()` 有单测，避免单测真的改控制台状态。
- **验证**：
  - 在同一个控制台里先用 Win32 把 CP 设为 936 → 运行 exe → 再读 `GetConsoleOutputCP` = **65001**（修复生效）；
  - 单独用 `chcp` 观测会误导：`chcp 65001` 之后 `chcp` 仍可能打印旧值/英文文案，最终以 `GetConsoleOutputCP` 为准；
  - `cargo test --workspace`（server 24）与 `fmt`/`clippy -D warnings` 通过；管道输出（重定向到文件/日志）不受影响。
- **边界**：如果启动在别人已开的终端里，该窗口的代码页也会变成 65001（等价 `chcp 65001`，对现代终端无副作用）。
  若切换后仍显示方块，那是控制台字体缺少 CJK 字形，不是编码问题（README 已写明）。
- **文档**：README 增加乱码/字体说明；DESIGN 12.4 补充控制台编码段落。

### 2026-12-10 · 写防火墙规则时按需申请 UAC（只提权那一步）

- **目标**：写防火墙规则需要管理员，但不想让用户手工开管理员终端；同时**不能让整个服务以管理员运行**。
- **完成**：
  - `firewall::ensure` 改为三段式：① 先就地 `netsh`（用户本来就是管理员时直接成功，**不弹 UAC**）；② 失败且
    `[server].firewall_prompt_uac = true`（默认）时，用 `ShellExecuteW(NULL, "runas", 当前 exe,
    "firewall-apply --ports … --profile … --nonce …", SW_HIDE)` 拉起**只写规则**的提权子进程；
    ③ 服务**立即继续启动**，提权与校验放在后台线程（`ShellExecuteW` 会一直阻塞到用户点 UAC，
    同步等待会导致"用户不在电脑前就永远起不来"，这是比连不上更糟的失败模式）。
  - 新增隐藏子命令 `firewall-apply`（不在 `--help` 展示）：只执行一次 `netsh`，不释放资源、不读配置、不建库。
  - **结果校验**：父进程生成 8 位随机 `nonce` 写进规则描述，后台线程轮询 `netsh show rule` 输出里是否出现该串
    （字节匹配、与系统语言无关）→ 即便"更新已有规则且端口没变"也能确认子进程真的执行了；8 秒未确认则 WARN。
    （不用"提权子进程把结果写到临时文件"的做法：提权进程写用户可控路径是本地提权面。）
  - 用户取消 UAC / 组策略阻止 / 未提权：只记 WARN + 可复制的 `netsh` 命令，服务照常运行（与上一版一致）。
  - `config.toml` 新增 `[server].firewall_prompt_uac = true`；`main` 的 CLI 分发改为
    `firewall-apply` 不经过 `embed::prepare()`（提权子进程不碰运行目录）。
- **验证**：
  - `firewall_prompt_uac = false`：非管理员启动只打 WARN（`netsh 退出码 1：请求的操作需要提升`）+ 命令提示，
    服务健康检查 200；未弹窗。
  - 隐藏子命令未提权直接执行：`Error: netsh 退出码 1：请求的操作需要提升(作为管理员运行)`，退出码 1，不改规则。
  - 纯逻辑单测：`--ports` 解析（含 0/非法/超 8 个）、`add`/`set` 参数都带 nonce、描述里含 nonce、nonce 8 位十六进制且唯一、
    状态文件匹配/读写；`cargo test`（server 28）与 `fmt`/`clippy -D warnings` 通过。
  - 已存在的规则（用户此前以管理员运行创建）实测字段正确：`In / Allow / TCP / 8443,8787 / Domain,Private,Public`。
- **UAC 实机验收（用户点击确认，两轮）**：
  - 第一轮暴露两个 bug：① 校验用 `netsh show rule` **没加 `verbose`**，而规则描述只在 verbose 输出里 → 提权明明成功却报
    "规则未在 8 秒内更新"（假阴性）；② 每次启动都会为新 nonce 调 `set`，而 `set` 需要管理员 → **每次启动都弹 UAC**。
  - 修复：① `show rule name=… verbose`；② 新增 `<data.dir>/firewall-applied.txt` 记录上次成功应用的 `ports`/`profile`，
    规则仍在且配置未变时**直接跳过**（由未提权的父进程写入）。
  - 第二轮（修复后）实测：非管理员启动 → UAC 弹窗 → 用户点「是」→ 日志
    `INFO elib_server::firewall: 已通过 UAC 提权写入 Windows 入站防火墙规则`，状态文件写入 `ports=8443,8787 / profile=any`，
    规则描述出现新 nonce（`cfc7d28a`）；随后**第二次启动**只打 `DEBUG 防火墙规则已是最新（端口/profile 未变），本次不做改动`，
    **未再弹 UAC**，健康检查 200。
  - 结论：本次功能已按预期工作；只有端口/profile 变化或规则被删时才会再次请求提权。
- **未完成 / 阻塞**：无（真机手机连接受防火墙之外的因素影响，未在本次验证）。
- **新增决策**：ADR-051（ADR-050 的"不弹 UAC"被部分取代）。

### 2026-12-10 · 管理端地址改用本机 IP（与手机端一致）

- **需求**：终端横幅里"管理端"地址不要显示 `127.0.0.1`，改用本机 IP，与手机端地址同一个来源。
- **改动**：`print_banner` 的 `admin_url` 从 `http://127.0.0.1:<http_port>/` 改为
  `http://<tls.host>:<http_port>/`，即沿用 `[server].public_host`（未配置时是探测到的局域网 IP）——
  与手机端 URL、`/setup` 页用的是同一个 host，不会出现"证书/二维码用 IP、管理端却给回环地址"的错位。
- **验证**（临时目录、备用端口 30787/30443，`manage_firewall=false`）：
  - 横幅输出 `管理端: http://192.168.1.7:30787/`、`手机端: https://192.168.1.7:30443/m/`、`手机设置: http://192.168.1.7:30787/setup`（同一 IP）；
  - 用横幅里那条管理端地址访问返回 200（484 字节，管理端 SPA）；
  - 通过局域网 IP 走完整会话：`POST /api/v1/auth/login` 200、`GET /api/v1/auth/me` 200、
    带 `Origin: http://192.168.1.7:30787` 与 CSRF 的 `POST /api/v1/auth/logout` 204 —— 同源校验在新地址下正常。
- **文档**：README「启动后」、DESIGN 12.3、`启动说明.txt`、HANDOFF §7.1 同步为 `<本机IP>`。

### 2026-12-10 · IPv4 + IPv6 双栈监听、终端同时打印两族地址、二维码默认 IPv6

- **需求**：程序同时监听 IPv6；管理端与手机端都能用两族地址访问；控制台同时显示 IPv4 与 IPv6；配置文件控制二维码用哪一族，初始按 IPv6。
- **实现**：
  - `crates/server/src/net.rs`（新增）：`AddressFamily`（ipv4/ipv6，默认 ipv6）、`detect_local()`（枚举网卡，跳过回环/链路本地/组播/虚拟网卡；私有 IPv4 与全局单播 IPv6 优先）、`pick_primary()`（按族选主地址 + 另一族作次地址）、`format_host()`（IPv6 加方括号）、`bind_addresses()`（`bind` + `bind_ipv6` → 监听地址列表；`bind` 是 IPv6 时不重复追加；**只绑回环 IPv4 时默认 `::` 收窄为 `::1`**）。
  - `config.rs`：`[server]` 新增 `bind_ipv6`（默认 `"::"`）与 `address_family`（默认 `"ipv6"`），`Config::load` 提前校验地址族。
  - `main.rs`：HTTP/HTTPS 各按地址列表**预绑定**（主地址失败=启动失败，附加地址失败只 WARN），每个地址一个监听任务；`print_banner` 重写为打印两族 URL（主地址一行 + 另一族缩进一行）与 `监听: HTTP 0.0.0.0:8787  [::]:8787` 列表；`lan_url`（二维码/health）用主地址。
  - `certgen.rs`：`resolve_hosts` 按族选主地址、另一族作次地址；SAN 固定含 `localhost`/`127.0.0.1`/`::1` + 两族各一个本机地址；`inspect_leaf` 同时解析 4 字节与 **16 字节** IP SAN（否则 IPv6 会被当成缺失而每次启动重签——这个 bug 被单测抓到了）。
  - `config.toml`：新增 `bind_ipv6`、`address_family`（含注释）。
- **验证**（临时目录、端口 32787/32443、`manage_firewall=false`）：
  - 横幅：管理端/手机端/手机设置各两行（`[240e:...]` 在前、`192.168.1.7` 在次行），`监听: HTTP 0.0.0.0:32787  [::]:32787` / `HTTPS ... 32443`；
  - 两族 HTTP 均 200（`http://192.168.1.7:32787` 与 `http://[240e:...]:32787`）；
  - IPv6 HTTPS 用 Node/OpenSSL 校验：TLS1.3、`authorized=true`、SAN 含 `IP Address=240E:...` 与 `192.168.1.7`；`https://[v6]:32443/` 管理端 200；
  - `address_family="ipv6"` 时 `lan_url=https://[240e:...]:32443/m/`；改成 `ipv4` 重启后变 `https://192.168.1.7:32443/m/`（仍双栈监听）；
  - 单测：`bind_addresses`（双栈/仅 v4/bind 为 v6/回环收窄/非法值）、`pick_primary`、`format_host`、`AddressFamily::parse`、SAN 双族；`cargo test --workspace` **62 passed**，`fmt`/`clippy -D warnings` 干净。
- **未完成 / 阻塞**：真机在纯 IPv6 / 双栈 Wi-Fi 下扫码未验证；IPv6 隐私地址轮换会触发一次叶证书重签（CA 不变，手机无需重装）。
- **新增决策**：ADR-052。

### 2026-12-10 · 修复"UAC 点了『是』仍报规则未更新"

- **现象**：用户已在 UAC 窗口里点了确认，日志仍打印
  `WARN … 已请求管理员权限，但规则未在 8 秒内更新（可能被组策略阻止）`。
- **定位过程**：
  - 读规则描述发现 nonce **一直在变**（`cfc7d28a` → `196a211a` → `6aee2a98`），说明提权子进程每次都写成功了；
  - 用一次性 Rust 探针按 `wait_for_nonce` 完全相同的方式 `Command::output()` 抓 `netsh show rule … verbose`，
    能正常看到描述与 nonce → 说明捕获本身没问题；
  - 结论：**`ShellExecuteW(runas)` 不会阻塞到用户点「是」**（现代 Windows 把提权交给 AppInfo 服务，
    弹窗出现前后就返回），8 秒窗口在"用户看一眼弹窗再点"面前太短，父进程提前放弃。
- **修复**：
  - 等待窗口 8s → **120s**，轮询间隔 400ms 起按 1.5 倍放大到 3s（不刷屏、不浪费 CPU）；
  - 超时后加兜底判定：把提权前的规则快照与最终快照比较，若**内容变了但不是我们的 nonce**（`ChangedByOther`，
    多半是另一个实例先写成功）也算成功，避免误报；
  - 把等待/判定逻辑抽成 `wait_for_update(probe, …)`，新增 4 条单测覆盖
    `Confirmed` / `ChangedByOther` / 规则没变超时 / 规则读不到超时（不依赖真实 `netsh` 与 UAC）。
- **同时排掉的坑（重要）**：`netsh` 的输出会随系统语言与控制台代码页本地化——同一台机器上
  PowerShell（CP 936）显示 `Profiles: Domain,Private,Public`，而本程序（`SetConsoleOutputCP(65001)` 之后）
  显示 `配置文件: 域,专用,公用`、`本地端口:`。因此**绝不能解析 netsh 的字段名**：只用退出码判断"规则是否存在"、
  只用自己写进描述的 ASCII nonce 判断"是否写入"。曾短暂加过一个"解析 Profiles/端口文本、规则已覆盖就跳过"的捷径，
  正是被这条打掉，已删除。
- **验证**：
  - 新构建在"无状态文件 + 已有规则"的临时目录里启动：日志只打印
    `INFO 写防火墙规则需要管理员权限，正在请求 UAC 授权（请在弹窗中确认，最多等 2 分钟）`，
    **100 秒内没有出现 WARN**（证明窗口确实不再是 8 秒）；
  - 安装目录（有状态文件）启动：`DEBUG 防火墙规则已是最新（端口/profile 未变），本次不做改动`，无 UAC，健康检查 200；
  - `cargo test`（server 37）+ `fmt`/`clippy -D warnings` 通过。
- **未完成**：本次触发 UAC 时无人点击，因此"慢点击 → 确认成功 → 写状态文件"这条链路仍未完成一次真人验收；
  机制本身已被观测证明（每次提权都在规则描述里留下了 nonce），只差一次点击。
- **下一步**：下次双击任一新目录的 exe 时点一次「是」，应看到 `INFO 已通过 UAC 提权写入 Windows 入站防火墙规则`，
  之后启动不再询问。

### 2026-12-10 · 复核双击乱码：区分"编码"与"ANSI 转义"，并回答 manifest 问题

- **问题**：用户反馈双击启动时控制台仍乱码，并问是否需要给 exe 加 manifest 启用 UTF-8。
- **实测（这台机器）**：
  - 用一个独立 Rust 探针、以 `ShellExecute`（等价资源管理器双击）方式启动到**全新控制台**，测得
    `cp_before=936` → `SetConsoleOutputCP(65001)` 成功 → `cp_after=65001`；同时 `mode_before=0x7`，
    说明新控制台的 `ENABLE_VIRTUAL_TERMINAL_PROCESSING` **本来就是开的**。
  - 用 Win32 读取该控制台的屏幕缓冲（另一进程 `AttachConsole` + `ReadConsoleOutputCharacterW`）：
    中文横幅、中文日志全部正常，缓冲里既没有乱码字符也没有字面 ESC 序列。
  - 重定向到文件时日志里 ESC 字节数为 **0**（tracing 在非终端下不加颜色）。
  - 结论：当前构建在本机的双击窗口里渲染是正常的；用户此前粘贴日志里的 `[2m`/`[33m` 更可能是
    "从终端复制到聊天窗口"时把 ANSI 转义一起复制了（终端里它们是颜色，复制出来是字面量）。
- **仍然加固了两处**（防止在旧控制台/受限终端上出现"ESC 序列当文字"这一类乱码）：
  - 把 `console::use_utf8_output()` 升级为 `console::prepare() -> ConsoleState`：切代码页之外，
    主动 `SetConsoleMode(ENABLE_VIRTUAL_TERMINAL_PROCESSING)`；**开不起来就让 tracing 关掉 ANSI**
    （`.with_ansi(false)`），重定向场景也关；
  - 横幅新增一行 `控制台: 代码页 65001（UTF-8）· ANSI 颜色 可用/已关闭`（仅真有控制台时打印），
    排障时能直接看出状态。
- **关于 manifest**：**不需要** `<activeCodePage>UTF-8</activeCodePage>`。它影响的是进程 A-API 代码页与
  新控制台的初始代码页；本程序写的是自己产生的 UTF-8 字节、代码页由 `SetConsoleOutputCP` 显式切换，
  渲染路径相同，加清单没有额外效果（还要 Windows 10 1903+）。理由已写入 DESIGN 12.4。
- **验证**：`cargo test`（server 38）+ `fmt`/`clippy -D warnings` 通过；重定向日志 0 个 ESC 字节；
  已用 `ShellExecute` 真双击方式启动安装版（横幅应出现上面那行"控制台"状态）。
- **待用户确认**：如果双击窗口里中文是**方块（□□□）**而不是乱码 → 控制台字体缺 CJK 字形（换字体即可）；
  如果仍是乱码 → 请把横幅里 `控制台:` 那行内容与窗口里 `chcp` 的输出发我，再定位。

### 2026-12-10 · 单端口：管理端与手机端同源，只按路径区分

- **需求**：管理端和手机端用同一个 IP、同一个端口监听，通过路径区分两套页面（此前是 8787 HTTP + 8443 HTTPS 两个端口）。
- **决策**：单端口 HTTPS（用户选择）。理由：同一端口只能用一种协议，而手机实时扫码需要安全上下文（`getUserMedia`），
  所以必须选 HTTPS；同源后 Cookie / CSRF / 摄像头上下文天然一致。见 ADR-053。
- **实现**：
  - `firewall::web_port(config, https_enabled)` 作为**唯一**端口来源（监听、URL、二维码 `lan_url`、防火墙放行端口全用它），
    按"实际是否启用 HTTPS"（证书可用）判断，而不是配置里的 `enable_https`——证书缺失退回 HTTP 时不会放行错端口。
  - `serve()`：只按那一个端口在各监听地址上绑定；HTTPS 用 `axum_server::from_tcp_rustls`，HTTP 退化时用 `axum::serve`。
  - 路由不变：`/` 管理端、`/m/` 手机端、`/setup`(+`/setup/ca.crt`/`/setup/ca.mobileconfig`) 证书页、`/api/v1/**`。
  - 横幅重写为单端口三行（管理端 `/`、手机端 `/m/`、手机设置 `/setup`）+ `监听: https 0.0.0.0:8443  [::]:8443（同一端口，按路径区分两套页面）`。
  - `cookie_secure` 默认改为 `true`；`/setup` 页提示"自签证书先点继续访问"。
  - 防火墙只放行一个端口（`set` 覆盖，不累积）；`firewall::ensure` 移到 TLS 准备之后，以便拿到真实端口。
  - 前端 dev 代理改为 `ELIB_DEV_API`（默认 `https://127.0.0.1:8443`，`secure:false`），否则单端口后 dev 会连不上。
- **验证**：
  - 临时目录实跑：只监听一个端口；`https://ip:PORT/` `/m/` `/setup` `/api/v1/health` 全 200；旧的 8787 拒绝连接；
    自带 `Origin: https://ip:PORT` 的写请求 204（同源校验通过）；`lan_url = https://[v6]:PORT/m/`。
  - `pnpm package` 自检改为单端口：启动后依次校验 `/api/v1/health`、`/`、`/m/`、`/setup` 四条路径均 200，通过。
  - 安装版实测：`监听: https 0.0.0.0:8443  [::]:8443`，8787 已关闭，管理端/手机端/证书页 200，登录 200 + 写请求 204。
  - `cargo test --workspace` 62 passed，`fmt`/`clippy -D warnings` 干净；`pnpm build:web` 通过（需把 TEMP 指到 `.tmp/build`，
    否则会撞已知的 esbuild 临时文件权限问题）。
- **注意**：桌面浏览器首次打开 `https://<IP>:8443/` 会遇到自签证书警告，可先用 `/setup` 装一次 CA 消除；手机装完 CA 后全程无警告。
- **文档**：README、DESIGN 12.1/12.2/12.3、ADR-053、TASKS M10-12、AGENTS §7 默认端口、`启动说明.txt`。

### 2026-12-10 · 调整书目列表表格列宽（图书更宽，馆藏与操作更窄）

- **需求**：管理端书目列表的表格里，图书列要更宽；馆藏 / 可借 / 借出 / 保留 与 操作列变窄。
- **改动**（`apps/admin-web`）：
  - 图书列**不设宽度**，让剩余空间全给它；其余列收窄：ISBN 145→132、出版 160→148、类型标签 150→128、
    馆藏 250→176、操作 320→220（只读用户 80 不变）；`scroll.x` 980→1040。
  - 馆藏列表头改为**主动两行**（`馆藏 / 可借` ⏎ `借出 / 保留`），否则窄列会把"保留"从词中间折断。
  - `styles.css` 新增三条窄列规则：`.holdings-cell .ant-tag`（缩内边距、12px、不折词）、`.tag-cell .ant-tag`、
    `.row-actions .ant-btn`（左右 8px、不折词）、`.nowrap`（"2027/1/12 到期"不折断）。
  - 在借 / 保留明细改成**一行一条**（`在借：张三 · 2027/1/12 到期`），窄列里比顿号连写更可读。
- **效果**：图书列从约 105px 变到 **282px**（2.7 倍），馆藏 176、操作 220；一行馆藏标签排成 2×2。
- **验证**：`pnpm --filter @elib/admin-web build` 通过；用 Chrome DevTools Protocol 真登录管理端截图（1474×1054，
  三条真实书目 + 一条借出记录），实测列宽 `图书 282 / ISBN 132 / 出版 148 / 类型 128 / 馆藏 176 / 操作 220`，
  截图存 `dist/ui-shot/book-list-columns.png`（dist 不进仓库）。`cargo test --workspace` 与 `fmt`/`clippy` 未受影响。
- **重新打包**：`pnpm package`（新 CSS/JS 已内嵌），安装目录的 `apps/` 已重新释放（`data`、`certs` 保留）。

### 2026-12-10 · 改为"启动即管理员"：删掉运行期 UAC 提权与结果校验

- **问题**：防火墙日志仍报 `等待 UAC 授权超时：规则未确认写入`。根因是 ADR-051 那套"`ShellExecuteW(runas)`
  拉起提权子进程 + nonce + 轮询"本质在**猜**提权是否发生：`ShellExecuteW(runas)` 在 UAC 弹窗前后就返回，
  真正提权由系统服务在用户点「是」之后完成，用户慢一点就误报。
- **用户决定**：程序启动时直接以管理员权限运行，不再检测/校验 UAC。
- **实现**：
  - `crates/server/build.rs` 在 **release + MSVC** 构建时追加
    `cargo:rustc-link-arg=/MANIFESTUAC:level='requireAdministrator'` 与 `/MANIFEST:EMBED`，
    由链接器直接生成并嵌入 UAC 清单（不需要单独 .manifest 与 mt.exe）。
    注意开关里**不能带空格**：写成 `... uiAccess='false'` 会让 link.exe 把 `uiAccess='false'` 当成输入文件（LNK1181）。
  - `firewall.rs` 大删减：移除 `firewall-apply` 隐藏子命令、nonce、`ShellExecuteW` 提权、等待窗口、
    `ChangedByOther` 兜底、`RequestedElevation`；`ensure` 变成"show（退出码）→ set/add → 成功记状态 / 失败给命令"。
  - `config.rs` 删除 `firewall_prompt_uac`；`config.toml` 同步（旧配置里残留该键会被 serde 忽略）。
  - `publish.ps1` 自检改用**同一份源码 + 同一 `ELIB_EMBED_ROOT` 的 debug 构建**（不带清单），
    否则脚本无法替发布版点 UAC；`启动说明.txt` 增加"双击会弹 UAC，点『是』"。
- **验证**：
  - 打包后的 release exe：非管理员上下文 `CreateProcess` 直接被系统拒绝（`请求的操作需要提升`，ERROR_ELEVATION_REQUIRED 740）；
    用 `Start-Process`（ShellExecute）启动后读进程令牌 = **已提权（管理员）**。
  - 真实写规则：复制一份 exe/config/certs、删掉状态文件后启动（UAC 点「是」），规则描述被重写为
    `Einsteinium Library 局域网 HTTP/HTTPS 访问`（不再带 nonce），`data/firewall-applied.txt` 写入 `ports=8443 / profile=any`，
    日志无任何超时警告。
  - debug 构建（无清单）未提权时：`WARN 未能写入 Windows 入站防火墙规则 … netsh 退出码 1：请求的操作需要提升` +
    可复制命令，服务照常启动。
  - `pnpm package` 自检改用 debug 版后通过（单端口 4 条路径 200、建号、资源释放）。
  - `cargo test --workspace` 62 passed、`fmt`/`clippy -D warnings` 干净。
- **代价（已告知用户）**：整个服务进程持有管理员令牌。不想如此就把 `manage_firewall` 设为 `false` 并自行放行端口。
- **文档**：DESIGN 12.5 重写、ADR-054（取代 ADR-051）、README、TASKS M10-10、HANDOFF。

<!-- 下一次会话请复制以下模板追加：

### YYYY-MM-DD · 会话主题

- **目标**：
- **完成**：
- **未完成 / 阻塞**：
- **新增决策**：ADR-xxx
- **下一步**：
- **需要用户确认**：

-->
