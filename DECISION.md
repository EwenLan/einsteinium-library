# DECISION.md — 架构与产品决策记录（ADR）

> 采用 ADR 格式：每条决策记录背景、决策、后果与被否方案。
> 状态：`Proposed` / `Accepted` / `Superseded` / `Deprecated`。
> 新增决策必须编号递增；修改已接受决策时新建一条并标记取代关系，不直接改写历史。

## 索引

| 编号 | 决策 | 状态 |
| --- | --- | --- |
| ADR-001 | 单机自包含部署，手机经局域网访问 | Accepted |
| ADR-002 | macOS 优先，代码保持跨平台 | Accepted |
| ADR-003 | SQLite 作为唯一数据库 | Accepted |
| ADR-004 | Rust workspace 分层 + pnpm monorepo | Accepted |
| ADR-005 | axum + sqlx + utoipa 技术组合 | Accepted |
| ADR-006 | 服务端不透明会话 + HttpOnly Cookie（不用 JWT） | Accepted |
| ADR-007 | 馆藏码与二维码格式（MOD 97-10 校验） | Accepted |
| ADR-008 | ISBN 负责书目识别，馆藏码负责流通 | Accepted |
| ADR-009 | 手机实时扫码走 HTTPS，HTTP 拍照兜底 | Accepted |
| ADR-010 | 标签由浏览器打印，服务端不生成 PDF | Accepted |
| ADR-011 | 书目元数据 Provider 可插拔 + 缓存 + 异步补全 | Accepted |
| ADR-012 | v1 借阅人由馆员代管，读者账号延后 | Accepted |
| ADR-013 | 三角色权限模型 | Accepted |
| ADR-014 | 盘点用会话快照对账，不自动改馆藏状态 | Accepted |
| ADR-015 | 审计与业务写同事务，append-only | Accepted |
| ADR-016 | 业务数据软删除，禁止物理删除 | Accepted |
| ADR-017 | 时间存 UTC，业务日按 Asia/Shanghai | Accepted |
| ADR-018 | UUIDv7 主键 + 独立业务序号 | Accepted |
| ADR-019 | OpenAPI 契约优先，生成 TypeScript 客户端 | Accepted |
| ADR-020 | TanStack Query 管理服务端状态，不引入全局 store | Accepted |
| ADR-021 | 导入默认“每个 ISBN 一册 + 合并”，重复行只报告 | Accepted |
| ADR-022 | 写接口支持 Idempotency-Key | Accepted |
| ADR-023 | 手机端 v1 范围：查书/借还/扫码建书；盘点延后 | Accepted |
| ADR-024 | v1 静态资源磁盘托管，单二进制/Tauri 延后 | Accepted |
| ADR-025 | 逾期为派生状态，不落库 | Accepted |
| ADR-026 | 本地阶段用豆瓣移动端接口作为最后回退书目源 | Accepted（仅内部试用） |
| ADR-027 | 当前前端/工具链版本：React 19 + Ant Design 6 + Vite 7 | Accepted |
| ADR-028 | 早期版本不实现认证，仅限可信局域网 | Superseded by ADR-031 |
| ADR-029 | Google Books / Open Library 通过配置的 HTTP 代理访问 | Accepted |
| ADR-030 | 扫码录入先落书目表，ISBN 唯一且幂等 | Accepted |
| ADR-031 | Argon2id + 服务端会话 + CSRF 的认证方案 | Accepted |
| ADR-032 | 本轮借阅直接落在书目（单册），副本延后 | Superseded by 036 |
| ADR-033 | 管理员通过 CLI 初始化/重置，不开放公开注册 | Accepted |
| ADR-034 | 扫码即录入，手工输入保留确认 | Accepted |
| ADR-035 | Origin 校验按主机名宽松匹配，CSRF 为主防线 | Accepted |
| ADR-036 | 书目馆藏计数 + 重复 ISBN 确认增藏 | Accepted |
| ADR-037 | 四角色权限矩阵：admin/librarian/book_manager/reader | Superseded by 042 |
| ADR-038 | 桌面实时提醒采用 3 秒轮询 | Accepted |
| ADR-039 | 扫码识别后不在回调中停流，非 ISBN 回首页 | Accepted |
| ADR-040 | 从 EAN 附加码扫描串提取主 ISBN | Accepted |
| ADR-041 | ISBN 扫描器只识别 EAN-13，排除书旁二维码 | Accepted |
| ADR-042 | 多权限标签体系，admin 仅账号管理 | Accepted |
| ADR-043 | 书目类型标签、标签搜索与图书馆员编辑书目 | Accepted |
| ADR-044 | 服务端 Rust 生成全量 Excel | Accepted |
| ADR-045 | 登录页/顶栏显示手机端二维码 | Accepted |
| ADR-046 | 受限书目 MCP server + Harness SKILL | Accepted |
| ADR-047 | Google Books 使用项目 API key，无 key 不保证配额 | Accepted |
| ADR-055 | 单程序固定线程运行时 + 持久化 Job + Agent/FSM | Superseded by 061（持久化部分） |
| ADR-056 | SQLite 访问集中到 elib-db，其他 crate 禁止 sqlx | Accepted |
| ADR-057 | 统一 Agent 抽象，Immediate/Durable 两种执行模式 | Proposed |
| ADR-058 | 数据库是平台持有的 DbService actor，不是逐条 SQL 的 Job | Accepted |
| ADR-059 | Job 状态用 SSE 主动推送，MCP 转 progress notification | Accepted |
| ADR-060 | command_idempotency 先 SQLite 同事务，后内存缓存 | Accepted（明确拒绝 command write-behind） |
| ADR-061 | 当前版本 Job 状态使用内存 JobScheduler，重启丢任务 | Accepted |

---

## ADR-001 单机自包含部署，手机经局域网访问

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：小型工作室，约 5 万册；管理员在 Mac 上工作；手机需要调用摄像头扫码。用户明确不需要公网访问。
- **决策**：Rust 后端作为单进程运行在管理员 Mac 上，同时提供 API、管理端静态资源与手机端静态资源；手机通过同一 Wi-Fi 访问 Mac 的局域网 IP。数据落本地 SQLite，不接受外部数据库服务。
- **后果**：
  - 部署极简：启动一个进程即可用；备份就是复制数据库文件。
  - 可用性受单机影响；需要每日自动备份。
  - 手机访问依赖局域网与 Mac 防火墙设置；需打印局域网 URL 与二维码。
  - 并发上限低（1–3 用户），正好匹配 SQLite 单写者模型。
- **被否方案**：
  - 局域网常开服务器：多一台机器要维护，工作室规模不需要。
  - 公网部署：引入域名、证书、鉴权与攻击面，超出需求。
  - 纯本地桌面应用（无手机访问）：无法满足扫码需求。

## ADR-002 macOS 优先，代码保持跨平台

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：开发机与使用机均为 macOS；Windows 需求未确认。
- **决策**：先保证 macOS 14+ 可用；Rust/TS 代码不使用 macOS 专有 API；路径用 `directories` 类库抽象；CI 同时跑 Ubuntu 与 macOS，避免无意中写死平台。
- **后果**：Windows 支持成本主要是打包、开机自启与路径验证；核心逻辑无需重写。
- **被否方案**：一开始就做双平台安装包，收益低、验证成本高。

## ADR-003 SQLite 作为唯一数据库

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：单机、5 万册、1–3 并发、写入低；运维者不是 DBA。
- **决策**：使用 bundled SQLite（≥ 3.40），WAL 模式，sqlx 迁移；不引入 Postgres/MySQL。数据访问通过仓储端口隔离，保留未来切换能力。
- **后果**：
  - 零安装、单文件备份、事务可靠。
  - 单写者：写事务必须短；批量导入分批提交。
  - 全文检索能力有限：先用 `LIKE`，必要时加 FTS5 trigram。
  - 未来数据量或并发显著增长时，通过 `elib-app` 端口切换 Postgres。
- **被否方案**：
  - Postgres：需要常驻服务、安装与升级，单人运维负担大。
  - 嵌入式 KV（如 sled）：缺少 SQL 聚合、事务与迁移生态。
  - DuckDB：分析型，OLTP 并发写不适用。

## ADR-004 Rust workspace 分层 + pnpm monorepo

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：需要“工程级、可迭代”，同时避免过度设计。
- **决策**：
  - Cargo workspace：`elib-domain`、`elib-app`、`elib-infra`、`elib-api`、`elib-server`、`elib-tools`。
  - pnpm workspace：`apps/admin-web`、`apps/mobile-web`、`packages/api-client`、`packages/shared`、`packages/config`。
  - 依赖方向由 `AGENTS.md` 强制：domain 不依赖 I/O，api 不写 SQL。
- **后果**：编译单元清晰，测试可替换适配器；代价是初期样板代码略多。
- **被否方案**：
  - 单 crate：早期快，后期认证、导入、盘点混在一起难以测试。
  - 微服务：单机场景纯属负担。

## ADR-005 axum + sqlx + utoipa 技术组合

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：需要类型安全、异步、OpenAPI 与 SQLite 支持；团队（Agent）熟悉 Tokio 生态。
- **决策**：axum 0.8 + tokio；sqlx 0.9（runtime-tokio, sqlite, migrate, chrono/time）；utoipa 生成 OpenAPI 3；rustls 提供 TLS；tracing 日志。
- **后果**：
  - 生态成熟、编译期 SQL 检查（配合 `.sqlx` 离线数据）。
  - sqlx 的 SQLite 驱动对 `BEGIN IMMEDIATE` 需显式执行，事务封装要写清楚。
  - utoipa 需要每个 DTO 派生 `ToSchema`，属于可接受成本。
- **被否方案**：Diesel（同步、迁移体验不同）、SeaORM（抽象层厚、复杂查询受限）、actix-web（生态割裂）。

## ADR-006 服务端不透明会话 + HttpOnly Cookie（不用 JWT）

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：单机、少量账号；需要即时吊销、简单实现、抗 XSS 窃取。
- **决策**：
  - 登录后生成 32 字节随机 token，数据库只存 SHA-256；Cookie `HttpOnly` + `SameSite=Lax`，TLS 下 `Secure`。
  - 会话 12 小时滑动、7 天绝对上限；改密/停用即吊销。
  - CSRF：会话绑定 token，写请求带 `X-CSRF-Token` 并校验 Origin。
- **后果**：需要额外的 CSRF 处理与 sessions 清理任务；换来可吊销、无需前端存 token。
- **被否方案**：
  - JWT：无法即时吊销，需维护黑名单；前端存储增加 XSS 风险。
  - Basic Auth：无法登出与细粒度会话管理。

## ADR-007 馆藏码与二维码格式（MOD 97-10 校验）

- **状态**：Superseded by ADR-064
- **日期**：2026-12-06
- **背景**：需要给 5 万册贴唯一标签；扫码与手工输入都要能容错；未来格式可能演进。
- **决策**：
  - 馆藏码：`EIN-` + 8 位序号 + `-` + 2 位 MOD 97-10 校验位（示例 `EIN-00000001-95`）。
  - 二维码 payload：`ELIB1:I:` + 10 位数字。
  - 解析兼容带/不带分隔符；前缀含版本号，未来 `ELIB2` 可与旧标签共存。
- **后果**：
  - 手工输入错误可被校验位拦截；标签可用普通二维码纸打印。
  - 序号只增不复用；数据库需 `sequences` 表。
  - 码长比纯序号长，但仍在二维码低密度区，打印尺寸不受影响。
- **被否方案**：
  - 直接用 ISBN：同 ISBN 多册无法区分。
  - 纯序号无校验：错一位就借错书。
  - QR 里放 URL：离线/换机后不可用，且暴露内网地址。
  - Code 128 条形码：信息密度低，标签更宽；二维码可同时承载文本。

## ADR-008 ISBN 负责书目识别，馆藏码负责流通

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：用户明确“扫 ISBN 用于信息录入和搜索，自编二维码用于借阅管理”；存量数据只有 ISBN 列表。
- **决策**：
  - 扫 EAN-13/ISBN：查书目、建书目、按 ISBN 搜索。
  - 扫自编二维码：定位到具体馆藏，执行借还、盘点。
  - 两者在 `/scan/resolve` 中按格式与 payload 前缀区分。
- **后果**：录入与流通的扫码语义清晰，不会把“这本书”与“这一册”混用。
- **被否方案**：所有场景都扫 ISBN——无法处理多副本与盘点。

## ADR-009 手机实时扫码走 HTTPS，HTTP 拍照兜底

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：`getUserMedia` 要求安全上下文；手机通过局域网 IP 访问 HTTP 时无法实时取景。
- **决策**：
  - 服务器同时提供 HTTPS（8443，自签证书）与 HTTP（8787，可关闭）。
  - 手机端检测 `window.isSecureContext`：真则实时扫码；假则自动切换拍照识别（`<input capture>`）+ 手工输入，并给出说明。
  - 提供 `scripts/gen-cert.sh` 与 iOS/Android 信任指引。
- **后果**：首次使用需要安装/信任证书，存在摩擦；但保留了无证书也能工作的路径。
- **被否方案**：
  - 只做 HTTP + 拍照：体验差，逐册拍照效率低。
  - 申请公网域名证书：需要公网与域名，违背单机定位。
  - 原生 App：开发与分发成本高。

## ADR-010 标签由浏览器打印，服务端不生成 PDF

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：需要批量打印 A4 不干胶；中文字体嵌入 PDF 会增加依赖与体积；浏览器打印已能满足。
- **决策**：
  - 服务端只提供标签数据（馆藏码、书名、位置、二维码 payload）。
  - 前端用打印 CSS + `qrcode` 生成 SVG，`window.print()` 或“另存为 PDF”。
  - 提供 3 种预设与校准页；单批 ≤ 500 张。
- **后果**：依赖浏览器打印设置（必须 100%、无边距），需要操作指引与校准流程；省去 PDF 库与字体授权问题。
- **被否方案**：
  - 服务端 `printpdf`/`pdfium`：中文字体嵌入复杂，排版调试成本高。
  - 热敏标签机：需要具体型号与指令集，v1 不做。
- **后续**：若浏览器打印无法满足对齐精度，再评估服务端 PDF 或标签机。

## ADR-011 书目元数据 Provider 可插拔 + 缓存 + 异步补全

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：用户希望按 ISBN 自动获取书目；外部源限流、覆盖不均，且 5 万条全量查询耗时极长。
- **决策**：
  - 定义 `MetadataProvider` 端口；v1 实现 Google Books、Open Library，按顺序回退。
  - 查询结果写 `metadata_cache`（正缓存 30 天、未命中 7 天、错误 1 小时）。
  - 批量补全作为后台 Job，并发 2、令牌桶限速、指数退避、可暂停/恢复。
  - 失败不阻塞导入；书目允许 `pending/not_found` 状态长期存在，支持手工补录。
- **后果**：外部依赖故障不影响核心流通；用户需接受补全速度慢，或提供付费源/表格。
- **被否方案**：
  - 同步逐条查询：导入 5 万条会阻塞数小时。
  - 只支持单一源：覆盖率与可用性不足。
  - 抓取电商/豆瓣：不稳定且可能违反服务条款。

## ADR-012 v1 借阅人由馆员代管，读者账号延后

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：用户明确当前版本通过馆员账号完成借阅，界面登记借阅人；读者独立借还属于后续版本。
- **决策**：
  - v1 建 `borrowers` 档案（姓名、类型、联系方式、状态），由馆员维护，**不提供登录**。
  - 借还操作必须由 librarian/admin 执行，记录操作者。
  - 预留 `borrowers.code`（`BRW-`）与未来 `reader` 角色，不实现。
- **后果**：v1 范围可控；读者无法自助查询，需馆员代查。
- **被否方案**：v1 直接做读者端——需要注册、找回密码、隐私与权限设计，范围翻倍。

## ADR-013 三角色权限模型

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：多管理员，需要区分日常操作与系统管理。
- **决策**：`admin`（账号管理 + 全部）/ `librarian`（采编 + 查询）/ `book_manager`（借还/保留 + 查询）/ `reader`（只读）。服务端路由级 + 用例级双重校验。
- **后果**：角色固定三种，暂不支持自定义权限；新增能力需更新矩阵与测试。
- **被否方案**：单一管理员（无法审计到人）、细粒度 RBAC（过度设计）。

## ADR-014 盘点用会话快照对账，不自动改馆藏状态

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：扫架会漏扫、错扫；直接改状态会造成数据污染。
- **决策**：
  - 创建会话时冻结范围内馆藏到 `inventory_expected`。
  - 扫描结果分 `found / misplaced / out_of_scope / unknown / duplicate`。
  - 关闭会话只生成报告与导出，**不自动**改位置或状态；由管理员人工处理。
- **后果**：安全、可复核；需要额外人工步骤。
- **被否方案**：扫描即更新位置——一次漏扫就可能把在架书标成缺失。

## ADR-015 审计与业务写同事务，append-only

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：需要追责与排错；不能出现“操作成功但没日志”。
- **决策**：所有写用例通过 UnitOfWork 在同一事务写 `audit_logs`；数据库触发器禁止 UPDATE/DELETE；审计只增不改，保留期为永久（导出后归档由管理员决定）。
- **后果**：写放大很小；审计表会增长，但 5 万册规模可忽略。审计记录含操作者、动作、实体、请求 ID、IP。
- **被否方案**：异步日志——可能丢日志；应用层只读约束——可被绕过。

## ADR-016 业务数据软删除，禁止物理删除

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：借阅历史与审计需要可追溯；误删代价高。
- **决策**：书目/馆藏/借阅/借阅人/用户一律状态化（`withdrawn`、`inactive`、`disabled`）；不提供 DELETE API。仅 `sessions`、过期 `idempotency_keys` 可清理。
- **后果**：需要处理“已注销”在搜索与统计中的过滤；数据库只增不减。
- **被否方案**：级联删除——破坏历史与审计。

## ADR-017 时间存 UTC，业务日按 Asia/Shanghai

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：借期按“天”计算，用户在中国；跨时区/夏令时问题需避免。
- **决策**：数据库存 RFC 3339 UTC；到期日按 `Asia/Shanghai` 当地日期 + 借期，取当地 23:59:59 转 UTC 存储；展示层转本地。
- **后果**：时区逻辑集中在一处；测试用固定时钟覆盖跨日边界。
- **被否方案**：存本地时间——迁移/跨时区出错；存纯日期——丢失时刻语义。

## ADR-018 UUIDv7 主键 + 独立业务序号

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：需要稳定、不可猜测的内部 ID；馆藏码需要短、可打印、可手输。
- **决策**：所有实体主键用 UUIDv7（TEXT）；馆藏码/借阅人码由 `sequences` 独立分配；二者解耦。
- **后果**：UUID 可排序、索引局部性好；业务码永不复用，即使记录注销。
- **被否方案**：自增整数主键——暴露规模、迁移合并困难；UUIDv4——随机索引性能差。

## ADR-019 OpenAPI 契约优先，生成 TypeScript 客户端

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：前后端由不同会话/Agent 迭代，类型漂移是常见故障。
- **决策**：Rust DTO 派生 `ToSchema`，utoipa 输出 OpenAPI；`pnpm gen:api` 生成 `packages/api-client` 类型；CI 检查生成结果无 diff。
- **后果**：改动 API 必须同步生成客户端；开发多一步，但消除手写 DTO。
- **被否方案**：手写 TS 类型——必然漂移；tRPC——跨语言不可行。

## ADR-020 TanStack Query 管理服务端状态，不引入全局 store

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：两个 SPA，数据以服务端为准；全局状态很少。
- **决策**：TanStack Query 负责缓存/失效/重试；仅会话与 UI 偏好在 React Context；不引入 Redux/Zustand 存业务数据。
- **后果**：减少样板；复杂跨页联动需设计 query key 与失效策略。
- **被否方案**：Redux Toolkit——重复缓存服务端数据；SWR——生态与 devtools 不如 Query。

## ADR-021 导入默认“每个 ISBN 一册 + 合并”，重复行只报告

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：存量清单只有 ISBN 一列，复本数未知；重复行既可能是复本，也可能是脏数据。
- **决策**：
  - 文件内按 ISBN 去重；每个 ISBN 默认建 1 册。
  - 库内已存在则复用书目、追加 1 册；可选 `duplicate_mode=skip_existing` 只建新书目。
  - 重复行计入报告，由管理员用“增加复本”修正；导入前预览会显示“新建 N 条 / 追加 M 册”。
- **后果**：避免把脏数据放大成虚假馆藏；代价是复本数需人工补。
- **被否方案**：重复行即复本——不可靠；全部拒绝重复——导入大量失败。

## ADR-022 写接口支持 Idempotency-Key

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：手机在 Wi-Fi 边缘可能重试；借出/归还重复提交会造成数据错误。
- **决策**：借出、归还、盘点扫描接受 `Idempotency-Key`；服务端持久化 key + 请求哈希 + 响应，24h 内同 key 同体重放首次响应。
- **后果**：多一张表与清理任务；换来弱网安全。
- **被否方案**：只靠前端禁用按钮——刷新/重试仍会重复。

## ADR-023 手机端 v1 范围：查书/借还/扫码建书；盘点延后

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：用户在手机端选择了扫码查书、扫码借出/归还、扫码新增图书；未选盘点。
- **决策**：手机端实现上述三项 + 登录 + 手工输入；盘点 v1 仅在桌面端（扫码枪/键盘），手机盘点进 Backlog。
- **后果**：手机端更轻；盘点仍可用笔记本+扫码枪完成。
- **被否方案**：手机盘点——需要会话管理、离线容忍与更复杂的 UI，v1 不做。

## ADR-024 v1 静态资源磁盘托管，单二进制/Tauri 延后

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：需要快速迭代前端；打包成单二进制会增加构建耦合。
- **决策**：生产环境从 `web/admin`、`web/mobile` 目录读取静态资源；二进制与资源分开发布；Tauri 外壳进 Backlog。
- **后果**：部署需同步复制 `web/`；换来前端可独立替换、调试简单。
- **被否方案**：`rust-embed` 单二进制——每次前端改动都要重编 Rust；Tauri——引入原生壳复杂度。

## ADR-025 逾期为派生状态，不落库

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：逾期随时间自然发生；定时任务改状态会引入漂移与补偿逻辑。
- **决策**：`status='active' AND due_at < now` 即时判定；列表/仪表盘/导出实时计算；不做逾期状态字段。
- **后果**：查询需带时间条件与索引 `(status, due_at)`；逻辑简单且永远准确。
- **被否方案**：定时任务标记 overdue——任务失败即状态错误，且“逾期几天”仍需实时算。


---

## ADR-026 当前阶段用豆瓣移动端接口作为最后回退书目源

- **状态**：Accepted（仅内部试用；生产前必须替换或取得授权）
- **日期**：2026-12-06
- **背景**：当前版本需要验证“扫 ISBN → 拿书目”。直连 Google Books、Open Library 在当前网络不可达；通过代理可访问，但 Google Books 当前返回 429（共享代理配额耗尽），Open Library 覆盖尚可但存在脏数据。豆瓣移动端 `rexxar` 接口对中英文 ISBN 都能返回书名、作者、出版社、年份、页数、价格、简介与封面，且不需要 API key。
- **决策**：
  - Provider 优先级为 **Google Books → Open Library → 豆瓣**（`config.toml` 可调整）。
  - 豆瓣作为最后回退；只按 ISBN 发起 GET，不抓 HTML、不模拟登录、不批量爬取；结果写 SQLite 缓存。
  - 响应与界面标注 `source=douban`，并在 README/HANDOFF 明示“仅内部试用、未获长期授权”。
  - 不把豆瓣用于 5 万条全量补全或任何后台批量任务；生产版本必须切换到有授权/SLA 的书目源。
- **后果**：
  - Google 配额耗尽时仍能拿到书目，当前版本不中断。
  - 接口未公开、可能限流/变更/封禁，且使用条款存在不确定性；不能作为交付依赖。
  - 封面需后端带 `Referer` 代理，已实现内存缓存（100 张，重启清空）。
- **被否方案**：只用 Google Books（当前 429 会中断）；只用 Open Library（中文与数据质量不稳定）；抓豆瓣 HTML（更脆弱且更接近爬虫）。

## ADR-027 当前前端/工具链版本：React 19 + Ant Design 6 + Vite 7

- **状态**：Accepted
- **日期**：2026-12-06
- **背景**：初版文档按 Ant Design 5 规划；实际安装时 Ant Design 6 已稳定，antd-mobile 5.43 的 peer 依赖已声明支持 React 19，Vite 7 为当前稳定线。
- **决策**：当前版本采用 React 19.3、TypeScript 5.9、Vite 7.3、Ant Design 6.7、antd-mobile 5.43、`@zxing/browser` 0.2.1 + `@zxing/library` 0.23.0；后端用 sqlx 0.9、axum 0.8.9、axum-server 0.9（rustls-ring）。
- **后果**：
  - 安装与构建已验证通过；AntD 6 与 5 的 API 有差异，后续管理端按 6 编写。
  - sqlx 0.9 要求 Rust ≥ 1.94，`rust-toolchain.toml` 固定 stable；不再兼容更旧工具链。
  - `AGENTS.md`/`DESIGN.md` 的版本表已同步；升级主版本仍需 ADR。
- **被否方案**：锁 React 18 + AntD 5（需要 React 19 兼容补丁，且旧主版本维护成本更高）。

## ADR-028 早期版本不实现认证，仅限可信局域网

- **状态**：Superseded by ADR-031（认证已实现）
- **日期**：2026-12-06
- **背景**：早期版本的目标是验证扫码、书目查询与录入，没有借阅人/流通数据；账号、会话与权限标签在后续阶段实现。
- **决策**：早期版本不实现认证，仅监听可信局域网；后续由 ADR-031 引入 Argon2id + 服务端会话 + CSRF。当前版本页面与写接口需要登录，公开接口仅限健康检查、ISBN 元数据、封面与静态资源。
- **后果**：
  - 未登录只能查 ISBN 元数据与封面；录入书目、借还、用户管理均需会话。
  - 当前版本管理员由 CLI 创建，不开放公开注册；接入真实借阅数据前仍需补审计、备份与 HTTPS-only 配置。
- **被否方案**：公开注册（局域网内可被抢占管理员）；只监听 localhost（手机无法访问，违背目标）。

## ADR-029 Google Books / Open Library 通过配置的 HTTP 代理访问

- **状态**：Accepted
- **日期**：2026-12-07
- **背景**：工作室网络直连 Google Books / Open Library 不稳定或不可达；用户提供了局域网 HTTP 代理 `http://192.168.1.25:7890`。豆瓣接口不应经过该代理（避免额外依赖与隐私面）。
- **决策**：
  - `config.toml` 增加 `[metadata].proxy_url`；启动时校验 URL，非法则拒绝启动。
  - 服务构建两个 `reqwest::Client`：`direct_client`（豆瓣）与 `proxied_client`（Google Books / Open Library）。
  - 封面代理按域名选择：豆瓣图床走直连 + `Referer`；Google/OpenLibrary 封面走代理。
  - 健康检查只返回 `proxy_configured: bool`，不泄露代理地址/凭据；日志只打印 `scheme://host:port`，不打印 userinfo。
- **后果**：
  - 代理不可达时，Google/OpenLibrary 查询失败，链路自动回退豆瓣；不会导致整体不可用。
  - 代理 URL 支持 `http://user:pass@host:port`，但日志与健康接口不会暴露凭据。
  - 代理只影响服务端出站请求，不影响手机到服务的访问。
- **被否方案**：全局代理（豆瓣无需代理，且会增加故障面）；把代理写死在代码（换网络需重编译）；让浏览器直连外部 API（CORS 与密钥暴露）。

## ADR-030 扫码录入先落书目表，ISBN 唯一且幂等

- **状态**：Accepted
- **日期**：2026-12-07
- **背景**：扫码验证已通过，下一步需要把“查到的书”真正录入馆藏。v1 的完整馆藏包含书目 + 副本，但本轮先落书目层，避免一次性引入副本/位置/状态。
- **决策**：
  - 新增 `books` 表：`id`（UUIDv7）、`isbn13` 唯一、标题/作者/出版社/年份/页数/价格/简介/封面/来源/时间。
  - `POST /api/v1/books/from-isbn` 先按 ISBN 查重：已存在返回 `200 {created:false}`，新录入返回 `201 {created:true}`；并发由唯一约束兜底，冲突时回读已有记录。
  - 元数据来自 Provider 链；不提供手工覆盖字段（后续 M3 再做）。
  - 暂不创建 `items` 副本；录入的是“书目”，不是“某一册”。
- **后果**：
  - 手机扫码结果页可以“录入馆藏”，管理端能看到最近录入。
  - ISBN 重复不会产生重复书目；已存在的记录不会被覆盖。
  - 后续增加副本、位置、状态时，`books` 表可平滑扩展。
- **被否方案**：扫码即自动入库（误扫/误识别会污染书目）；一次到位做完整副本（范围过大）；只存缓存不落库（重启即丢）。

## ADR-031 Argon2id + 服务端会话 + CSRF 的认证方案

- **状态**：Accepted
- **日期**：2026-12-07
- **背景**：管理员管理馆员账号，馆员登录后执行检索/借还；需要主流密码存储与会话安全，且不能引入外部身份服务。
- **决策**：
  - 密码用 Argon2id（m=19456 KiB, t=2, p=1）+ 每用户随机盐，输出 PHC 字符串入库；密码 12–128 字符，禁止与用户名/显示名相同及常见口令。
  - 会话用 64 hex 随机 token，数据库只存 SHA-256；Cookie `HttpOnly` + `SameSite=Lax`，`cookie_secure=true` 时加 `Secure`；12 小时过期。
  - 写请求校验会话绑定的 `X-CSRF-Token` 与 Origin；登录失败按用户名 5 次/15 分钟锁定。
  - 管理员创建的馆员账号可编辑显示名/状态、重置密码；删除为软删除并吊销会话。
- **后果**：
  - 不依赖 JWT，可即时吊销；密码与会话 token 均不可逆存储。
  - 当前版本默认 `cookie_secure=false` 以兼容 HTTP 管理端；只走 HTTPS 时必须改为 true。
  - 登录限流是进程内状态，重启清零；单机场景可接受。
- **被否方案**：JWT（吊销复杂）；bcrypt（Argon2id 更符合当前 OWASP 建议）；公开注册（局域网被抢占风险）。

## ADR-032 本轮借阅直接落在书目（单册），副本延后

- **状态**：Superseded by ADR-036（改为书目多册计数）
- **日期**：2026-12-07
- **背景**：需要尽快让馆员完成“搜索 → 借出 → 归还”，但 `items` 副本、馆藏码、位置尚未实现。
- **决策**：
  - 新增 `loans` 表直接引用 `books.id`，每书目在当前版本中视为一册；借阅人暂存 `borrower_name` 文本。
  - 部分唯一索引 `ux_loans_active_book` 保证同一书目只有一条 active 借阅；重复借出返回 409。
  - 归还写 `returned_at/status/return_operator_id`，书目可借状态由 active 借阅派生。
- **后果**：
  - 快速闭环；但无法表达同 ISBN 多副本、位置与馆藏码。
  - M3 引入 `items` 时需把 loans 的 `book_id` 迁移为 `item_id`（或新增列 + 回填），需单独迁移与 ADR。
- **被否方案**：先做完整副本（范围过大）；借阅不落库（无法归还/统计）；把借阅人做成读者账号（超出本轮）。

## ADR-033 管理员通过 CLI 初始化/重置，不开放公开注册

- **状态**：Accepted
- **日期**：2026-12-07
- **背景**：首次部署需要一个可信管理员；若开放 HTTP 注册，同一局域网内可能被他人抢占。
- **决策**：
  - 提供 `elib-server admin create` 与 `admin reset-password`，在服务器终端执行；密码交互输入，也支持 `--password` 供自动化。
  - 不提供公开注册端点；管理员在管理端创建馆员。
  - 管理员可修改自己的密码；忘记密码由 CLI 重置。
- **后果**：
  - 首次部署需终端操作；换来无公开提权入口。
  - `--password` 会出现在进程参数中，只建议测试/自动化使用，日常用交互输入。
- **被否方案**：首启网页注册（抢注风险）；配置文件明文初始密码（泄露风险）。

## ADR-034 扫码即录入，手工输入保留确认

- **状态**：Accepted
- **日期**：2026-12-09
- **背景**：真机使用反馈“扫码之后没有录入数据库”。服务端日志显示书目查询成功，但没有任何 `POST /books/from-isbn` 请求；早期设计要求扫码后额外点“录入馆藏”，该步骤在实际使用中被忽略。
- **决策**：
  - 摄像头/拍照识别成功、元数据查询成功后，前端自动调用 `POST /api/v1/books/from-isbn`，不再要求二次点击。
  - 手工输入（含当前版本 ISBN 按钮）仍保留“录入馆藏”确认，避免误录。
  - 已存在 ISBN 返回 `200 created:false`，UI 显示“馆藏中已有此书”，不新增重复书目。
  - 自动录入失败（网络/鉴权）时保留结果页与“录入馆藏”重试按钮，并提示失败原因。
- **后果**：
  - 扫码即产生书目记录，符合“扫码录入”的直觉；唯一 ISBN 约束保证重复扫描幂等。
  - 误扫会生成书目；当前版本暂未提供书目删除/撤销，后续可加“撤销上次录入”或软删除。
- **被否方案**：继续强制二次确认（实际使用中漏点）；所有查询都自动录入（手工搜索会误录）；扫码后弹窗确认（多一步，移动端打断）。

## ADR-035 Origin 校验按主机名宽松匹配，CSRF 为主防线

- **状态**：Accepted
- **日期**：2026-12-09
- **背景**：手机扫码录入时出现 `AUTH_CSRF_INVALID`“跨站请求被拒绝”。复现发现 Origin 校验对 `Origin` 与 `Host` 做了大小写敏感的整串比较；手机通过 `.local`、大小写混写或代理改写 Host 时会被误判为跨站。
- **决策**：
  - Origin 只比较主机名：忽略大小写、端口、末尾点；回环地址（localhost/127.0.0.1/::1）互通；也接受 `lan_url` 中配置的局域网主机名。
  - 不匹配仍返回 403，并记录 `origin`/`host` 的 warning 日志，便于排查反向代理/自定义域名。
  - CSRF 的主防线仍是会话绑定的 `X-CSRF-Token` + `SameSite=Lax`；Origin 只作纵深防御。
- **后果**：
  - 手机用 IP、`.local`、大小写混写、Vite 开发代理都能正常写入。
  - 同主机不同端口的 Origin 会被放行；但攻击者仍需窃取 CSRF token，风险可接受。
  - 若未来上自定义域名/反向代理且 Host 被改写，需把该域名加入 `lan_url` 或扩展白名单，日志会给出实际 origin/host。
- **被否方案**：继续整串比较（误判手机同源）；完全移除 Origin 校验（失去纵深防御）；硬编码 IP 白名单（换网络即失效）。

## ADR-036 书目馆藏计数 + 重复 ISBN 确认增藏

- **状态**：Accepted
- **日期**：2026-12-09
- **背景**：初期用 ISBN 管书目，但一个书目可能有多册；需要直接看到馆藏/借出/可借/保留数量，并在扫码重复 ISBN 时由馆员确认是否增加馆藏。目标 `items` 副本模型尚未实现。
- **决策**：
  - 在 `books` 增加 `total_copies`、`borrowed_copies`、`available_copies`、`reserved_copies`、`status`；不变量 `total = available + borrowed + reserved`。
  - 借出/归还、保留/释放由 SQLite 触发器维护计数；插入 loan/reservation 时若可借为 0，触发器 `ABORT`，接口返回 409。移除“一本书只能一条 active 借阅”的唯一索引。
  - 新增 `reservations` 表，支持多条 active 保留；保留占用 1 册可借馆藏。
  - 手机扫码新 ISBN 自动录入 1 册；重复 ISBN 显示四项计数，必须点“馆藏 +1/馆藏 -1”并在二次确认后才调整 1 册。
  - 减册只减可借册；有借出/保留导致可借为 0 时拒绝；不能减到 0，最后一册走“下架”。
  - 下架为软删除 `status=withdrawn`，有在借/保留时 409；再次采编可恢复。
- **后果**：
  - 用书目计数表达多册，暂不能区分具体馆藏码/位置；M3 引入 `items` 时需迁移计数来源。
  - 触发器是计数一致性的最后防线；应用层仍做可借检查，错误映射为 `BOOK_NOT_AVAILABLE`。
  - 同一 `borrower_name` 可借多册，暂未做借阅上限。
- **被否方案**：直接在 API 层先查后改（并发下可超借）；仅加字段不维护（计数会漂移）；立即做完整 `items`（范围过大）。

## ADR-037 四角色权限矩阵：admin/librarian/book_manager/reader

- **状态**：Accepted
- **日期**：2026-12-09
- **背景**：需要把系统管理员、图书馆员、图书管理员、读者的职责分开，不能只靠前端隐藏按钮。
- **决策**：
  - `admin`：管理账号；作为运维超级权限也可采编和流通。
  - `librarian`：图书采编（扫码/手工新增、增加馆藏、下架）与查询；不能借出/归还/保留。
  - `book_manager`：借出/归还/保留/释放与查询；不能采编/下架。
  - `reader`：只查询书目与计数；API 不返回借阅人/保留人姓名。
  - 服务端用 `CanAcquire`、`CanManageLoans`、`AdminUser` 提取器强制执行；数据库 `users.role` CHECK 扩为四值。
  - 手机端按角色显示：图书馆员采编/增藏，图书管理员借出/归还/保留/释放，读者只读。
- **后果**：
  - 角色变更需重建 `users` 表（SQLite CHECK 限制）；迁移关闭外键重建后立即恢复，已验证 `foreign_key_check`。
  - 管理员拥有全部权限，便于单账号运维；若未来要求职责分离，可移除 admin 的采编/流通权限。
- **被否方案**：只做前端角色菜单（可绕过）；把 book_manager 合并进 librarian（职责不清）；引入 RBAC 表（本轮过重）。

## ADR-038 桌面实时提醒采用 3 秒轮询

- **状态**：Accepted
- **日期**：2026-12-09
- **背景**：手机端采编后，图书馆员/图书管理员桌面端需要尽快看到新增书目和馆藏变化，并提示新增图书信息。
- **决策**：
  - 采编/流通页每 3 秒轮询 `GET /books`（当前搜索词，最多 100 条）。
  - 前端比较上一轮四项计数，在“实时动态”卡片显示书名、ISBN、变化量和时间；同时刷新表格。
  - 首次加载/主动搜索不提示；自己的操作使用操作结果提示。
- **后果**：
  - 实现简单、无长连接/防火墙问题；延迟最多约 3 秒。
  - 每次轮询最多 100 行；5 万册全量场景后续应替换为 SSE/增量事件。
- **被否方案**：SSE/WebSocket（本轮后端与代理复杂度高）；只靠手动刷新（不满足实时要求）；前端本地计时伪造（不可靠）。

## ADR-039 扫码识别后不在回调中停流，非 ISBN 回首页

- **状态**：Accepted
- **日期**：2026-12-09
- **背景**：扫描 9787115596024 时扫码页黑屏、无结果。服务端已成功查询，问题在前端扫码生命周期：识别回调先停止摄像头，页面切换/查询稍慢时停在已停流的黑屏；扫到非 ISBN 条码时只发提示、不退出扫码页，提示也不在扫码页显示。
- **决策**：
  - 识别成功只触发 `onDetected`，不调用 `controls.stop()`；由结果页切换导致的 Scanner 卸载统一停止摄像头。
  - 非 ISBN/无效条码立即 `setView("home")` 并显示错误，不留在扫码页。
  - 摄像头启动期间显示加载层；8 秒没有 video 尺寸则降级到拍照/手工输入。
  - 拍照解码加 8 秒超时，失败在扫码页显示可见错误。
- **后果**：
  - 识别后短暂保持取景，避免黑屏；查询结果页正常出现。
  - 无效条码需要重新打开扫码页，但错误可见、可手工输入。
  - 真机摄像头启动很慢时会出现降级提示，不会无限黑屏。
- **被否方案**：识别后延时 stop（仍有竞态）；只加 Toast（扫码页不渲染）；完全移除摄像头（违背实时扫码目标）。

## ADR-040 从 EAN 附加码扫描串提取主 ISBN

- **状态**：Accepted
- **日期**：2026-12-09
- **背景**：扫描 9787115596024 的图书条码时提示“ISBN 长度必须为 10 或 13 位数字”。图书条码常为 EAN-13 + 5 位价格附加码，扫码串清洗后 18 位。
- **决策**：
  - 前端 `@elib/shared` 与 Rust `elib-domain` 使用同一规则：先在长串中搜索校验通过的 13 位主 ISBN（必须 978/979），再尝试 10 位；忽略附加码、`ISBN` 文本和前后噪声。
  - 恰好 10/13 位时仍走原严格校验；非法长串仍返回 422。
  - 条形码格式仍只接受 EAN-13/QR 输入。
- **后果**：
  - `9787115596024 90000`/`978711559602490000` 都能正确归一到 `9787115596024`。
  - 搜索窗口可能从 URL/文本中提取 ISBN，但这正是扫码枪/二维码常见载荷；校验位保证不会误接受普通数字。
- **被否方案**：要求用户手工去掉附加码（体验差）；只截取前 13 位（前置噪声会失败）；放宽为任意 13 位（会接受非图书 EAN）。

## ADR-041 ISBN 扫描器只识别 EAN-13，排除书旁二维码

- **状态**：Accepted
- **日期**：2026-12-09
- **背景**：实拍书封同时有微信群二维码和 ISBN EAN-13。扫码器同时启用 QR/EAN-13 时，ZXing 先解出 QR URL，进入 ISBN 规范化后提示“长度必须为 10 或 13 位”。
- **决策**：
  - ISBN 扫描器的 `POSSIBLE_FORMATS` 只保留 `EAN_13`，不再识别 QR。
  - 识别回调再用 `containsIsbn` 过滤，二维码 URL/非图书 EAN 不进入查询/录入流程。
  - 扫码提示明确“不是旁边的二维码”。
- **后果**：
  - 同一画面有 QR + EAN 时只取 EAN 主码；实际 HEIC 原图验证通过。
  - 如果画面只有二维码，不会误录，但也不会查询；用户需对准书背 ISBN 条码。
- **被否方案**：保留 QR 并尝试从 URL 提取 ISBN（不可靠）；只靠规范化报错（用户看到误导性的长度错误）。

## ADR-042 多权限标签体系，admin 仅账号管理

- **状态**：Accepted
- **日期**：2026-12-09
- **背景**：单角色无法表达“一个账号同时负责采编和流通”；且系统管理员不应默认拥有业务权限。
- **决策**：
  - 新增 `user_tags(user_id, tag)`，一个账号可多行；权限取并集。
  - `admin` 标签只授予账号管理；`librarian` 采编/编辑/导出/查询；`book_manager` 借还/保留/导出/查询；`reader` 查询。
  - 纯 admin 不能访问 `/books`；手机端只显示“仅账号管理权限”。
  - 账号创建/编辑支持多选标签；修改标签会吊销该账号全部会话。当前登录管理员不能移除自己的 admin 标签。
- **后果**：
  - 权限矩阵从单 role 变为并集，API 提取器改为 `CanQuery`/`CanAcquire`/`CanEditBooks`/`CanManageLoans`/`CanExport`/`AdminUser`。
  - `users.role` 保留为主标签兼容列，权威来源是 `user_tags`。
- **被否方案**：继续单角色（无法组合）；只在前端做多标签（不安全）；admin 默认超级权限（违背职责拆分）。

## ADR-043 书目类型标签、标签搜索与图书馆员编辑书目

- **状态**：Accepted
- **日期**：2026-12-09
- **背景**：需要按“科幻/冒险/数学”等类型检索；图书馆员需要修正题名、简介等元数据。
- **决策**：
  - 新增 `book_tags(book_id, tag)`；`Book.tags` 为字符串数组，随书目返回。
  - `GET /books?tag=` 精确筛选；`q` 同时匹配书名/作者/ISBN/出版社/标签。
  - 新增 `PATCH /books/{id}`（仅 librarian 标签）编辑题名、副题名、作者、出版社、年份、页数、价格、简介、标签。
  - 桌面书目页增加标签列、标签筛选、编辑弹窗；标签可自由输入。
- **后果**：
  - 标签是自由文本，可能出现同义词；后续可加标签字典/合并工具。
  - 编辑不触碰馆藏计数/借阅状态。
- **被否方案**：固定枚举（无法覆盖工作室需求）；把标签塞进摘要字段（无法筛选）。

## ADR-044 服务端 Rust 生成全量 Excel

- **状态**：Accepted
- **日期**：2026-12-09
- **背景**：图书馆员/图书管理员需要导出全部馆藏书目为 Excel。
- **决策**：
  - `elib-app` 使用 `rust_xlsxwriter` 生成 `.xlsx`，API `GET /books/export.xlsx`（librarian/book_manager）。
  - 导出 active 书目，列包含 ISBN、题名、副题名、作者、类型标签、出版信息、四项计数、状态、来源、录入时间。
  - 前端用 fetch 下载 blob，保持会话 Cookie。
- **后果**：
  - 全量导出在内存生成，5 万行需关注内存；后续可流式/后台任务。
  - 导出不包含借阅人姓名（隐私）。
- **被否方案**：前端 SheetJS（大数据/浏览器内存不可控）；CSV（用户明确要 Excel）。

## ADR-045 登录页/顶栏显示手机端二维码

- **状态**：Accepted
- **日期**：2026-12-09
- **背景**：启动后需要让用户用手机快速进入扫码页，而不是手输 URL。
- **决策**：
  - 登录页显示手机端二维码卡片；登录后顶栏「手机端」按钮打开二维码弹窗。
  - 二维码值来自 `GET /health` 的 `lan_url`，由 `qrcode.react` 渲染。
- **后果**：
  - 手机与 Mac 必须同一 Wi-Fi；IP/证书变化时 `lan_url` 重建后二维码自动更新。
  - 不新增后端二维码接口。
- **被否方案**：只在终端打印 ASCII 二维码（不满足“程序界面”）。

## ADR-046 受限书目 MCP server + Harness SKILL

- **状态**：Accepted
- **日期**：2026-12-09
- **背景**：Harness 需要通过 MCP 查询和修改图书信息、执行采编，但不得管理账号或进行借还/保留。
- **决策**：
  - 早期新增 `elib-mcp` 独立 stdio JSON-RPC server，复用 app/infra/SQLite；2026-12-28 已按 ADR-063 改为 `/mcp` HTTP 端点。
  - 只暴露 `search_books`、`get_book`、`create_book_from_isbn`、`add_book_copies`、`update_book`、`list_tags`。
  - 不实现账号/借还/保留工具；MCP 进程是本地可信进程，不暴露网络。
  - 提供 `skills/elib-catalog/SKILL.md` 与 `mcp.example.json`。
- **后果**：
  - Harness 不可能通过工具越权到账号/流通；但仍应保护本地进程与数据库文件权限。
  - MCP 采编依赖外部书目 Provider 和同一 SQLite。
- **被否方案**：复用 HTTP 会话（需要服务账号/CSRF，复杂）；把所有 API 都暴露成 MCP 工具（越权）。

## ADR-047 Google Books 使用项目 API key，无 key 不保证配额

- **状态**：Accepted
- **日期**：2026-12-10
- **背景**：Google Books API 返回 429。实测代理到 Google/Open Library 正常；`books.googleapis.com` 响应 `Quota exceeded ... consumer 'project_number:624717413613'`、`quota_limit_value: "0"`。当前配置无 API key，匿名请求没有可用配额。
- **决策**：
  - Google Books provider 支持可选 API key：`[metadata].google_api_key` 或环境变量 `GOOGLE_BOOKS_API_KEY`；空值按匿名请求处理。
  - 未配置 key 时保留 Google → Open Library → 豆瓣回退，不阻断扫码。
  - 申请 key 时启用 Books API，并限制到 Books API；默认配额有限，5 万册全量补全需评估配额。
- **后果**：
  - 不配置 key 时 Google 仍会 429，但系统可用；配置后才会真正使用 Google。
  - key 不应提交到仓库；环境变量优先用于部署。
- **被否方案**：使用共享代理的匿名配额（配额为 0）；抓取 Google Books 网页（不稳定/不符合 API 使用方式）。

---

## ADR-048 单文件发行包：资源编进 exe、运行时释放、首次启动自动建号

- **状态**：Accepted
- **日期**：2026-12-10
- **背景**：需要把系统交给不装 Rust/Node/OpenSSL 的管理员机器使用。原先必须携带仓库目录、两个前端 `dist`、`config.toml` 与 `certs/`，安装步骤多且容易漏；同时首次部署要手工执行 `admin create`。
- **决策**：
  - `crates/server/build.rs` 从资源根（默认仓库根，`ELIB_EMBED_ROOT` 可覆盖）用 `include_bytes!` 生成资源表，把 `config.toml`、`certs/**`、`apps/*/dist/**` 编进二进制；不引入 `rust-embed` 等新依赖。
  - 运行期（`crates/server/src/embed.rs`）按 `ELIB_HOME` → 工作目录（有 `config.toml`）→ exe 目录 → 用户数据目录 的顺序确定“运行目录”，只释放**缺失**文件，然后 `set_current_dir`，因此 `config.toml` 里的相对路径语义不变。
  - 发行配置由 `scripts/publish.ps1` 从仓库配置生成：清空 `proxy_url` 与 `google_api_key`，避免把开发机代理带进发行包。
  - 首次启动若 `users` 表没有可用账号，自动创建 `admin / Changeme_123`（`elib_app` 中的常量与 `bootstrap_admin`），幂等；终端横幅与 WARN 日志提示立即改密码。
  - `scripts/publish.ps1` 串起 前端构建 → 生成新证书 → 全量测试 → release 编译 → 打包 zip → 空目录自检（释放 + 首建号 + 真实登录）。
- **后果**：
  - 交付物是单文件 exe（约一个 exe + 启动说明），zip 携带 SHA256。
  - 升级替换 exe 即可；已存在的 `config.toml`/`certs`/`data` 不被覆盖，运维改过的配置得以保留。
  - 初始口令是公开的：这属于“局域网首次部署”的便利，**必须**在首次登录后修改；服务启动横幅、WARN 日志与发行说明都写明这一点。
  - 证书的局域网 IP 是打包时的值；换网络后需重新生成证书（见 DESIGN 12.4 已知限制）。
  - 二进制体积增加约 2 MB（前端 dist + 证书）。
- **被否方案**：用 `rust-embed`（功能相同但引入新依赖，且默认行为需要额外开关）；把前端打成独立静态包随 zip 分发（多文件、易丢）；运行时调用 OpenSSL 生证书（Windows 机器未必有 OpenSSL）。

---

## ADR-049 运行期生成 P-256 证书、`public_host` 作为单一事实源、无子命令默认 serve

- **状态**：Accepted
- **日期**：2026-12-10
- **背景**：
  - ADR-048 把证书编进了 exe，导致**同一版本的所有安装共用同一套私钥**，而且 SAN 里是打包机的局域网 IP，换网络/换机器即失效。
  - 手机端只需要局域网 IP（DNS 名在 Android 上解析不可靠），但"证书里的地址"和"二维码给出的地址"原先来自两处独立探测，可能不一致。
  - 发行版双击 exe 时只打印帮助，管理员必须先开命令行敲 `serve`，不符合"交付给非技术管理员"的目标。
- **决策**：
  - 证书改由 `crates/server/src/certgen.rs` 在启动时生成：**P-256 / ECDSA-SHA256**（`rcgen` 0.14 + `ring`，与 rustls 同一加密后端，不引入原生构建依赖）；CA 10 年、服务器证书 825 天；仅 `certs/` 缺失时写文件。
  - `[server].public_host` 是**单一事实源**：空 = 自动探测本机局域网 IPv4；非空则原样使用（容错去掉协议/端口/路径）。它同时决定证书 SAN、`/api/v1/health` 的 `lan_url`、二维码与 `/setup` 页 URL。SAN 固定为 `localhost` + `127.0.0.1` + `public_host`（IP 或 DNS），不再写 `<hostname>.local`。
  - `[tls].auto_generate`（默认 true）与 `[tls].regenerate_on_ip_change`（默认 true）：
    - 生成只针对缺失文件；已存在的外部证书一律不覆盖；
    - 开启重签时，启动过程用原 CA 重签"缺当前地址/已过期/无法解析"的服务器证书，CA 不变 → 手机无需重新安装描述文件；
    - `auto_generate = false` 时完全不探测地址、不生成、不重签，只按路径读外部证书。
  - 新增 `[server].ca_key_path`（默认 `certs/elib-ca.key`）：重签叶证书必须能读到 CA 私钥。
  - CLI 的 `command` 改为 `Option<Command>`，缺省即 `serve`；`ServeArgs` 手写 `Default`（`config.toml`）。因此**双击 exe 不需要任何参数**。
  - 证书不再内嵌（`build.rs` 只嵌 `config.toml` + 两个前端 `dist`），`scripts/publish.ps1` 去掉"生成证书"步骤与 `-LanIp`/`-KeepCa` 参数；自检改为**不带参数**启动并验证证书运行期生成。
- **后果**：
  - 每台机器有自己的 CA 与私钥，私钥不随发布物分发；换 IP 只需重启（自动重签叶证书）。
  - 首次部署多一次"生成 CA"（毫秒级），手机仍需安装一次 `mobileconfig`。
  - 旧版脚本生成的 **RSA** CA 仍可复用：ring 能读 RSA 私钥并签名（只是不能生成 RSA 密钥）。实测老 RSA CA + 新 P-256 叶证书链校验通过；新生成的 CA/叶证书一律 P-256。
  - 依赖增加 `rcgen`、`x509-parser`（均为纯 Rust、permissive 许可），release 二进制增大约 0.5 MB。
  - 证书里不再有 `<hostname>.local`，用主机名访问手机端将不再被证书覆盖（按用户决定：手机主线走 IP）。
- **被否方案**：
  - 继续内嵌证书（共用私钥、IP 固化）。
  - 用 `aws-lc-rs` 生成 RSA/ML-DSA（Windows 构建需 cmake + NASM，与"单文件、构建无额外依赖"冲突；且 ML-DSA 证书当前 iOS/Android 与 rustls 都不接受）。
  - 用主机名 `.local` 作为主地址（Android 解析不可靠）。
  - 每次启动无条件重签（会让已装描述文件的手机频繁失效）。

---

## ADR-050 Windows 启动时自动写入入站防火墙规则（仅 Windows）

- **状态**：Accepted
- **日期**：2026-12-10
- **背景**：发行版在 Windows 上首次运行后，本机 `http://127.0.0.1:8787/` 正常，但手机访问 `https://<IP>:8443/m/` 一直超时——Windows Defender 防火墙默认拦截未放行的入站连接。管理员不知道要去"高级安全 Windows Defender 防火墙"手工建规则，是最容易卡住的安装步骤。
- **决策**：
  - `serve` 启动时（`[server].manage_firewall = true`，默认）确保存在入站规则：名固定 `Einsteinium Library`，`dir=in action=allow protocol=TCP`，`localport` 取 `http_port`（HTTPS 开启时加 `https_port`）。
  - 幂等：先用 `netsh ... show rule name=...` 的**退出码**判断是否存在（不解析本地化文本）；存在则 `set rule ... new localport/profile/enable=yes`（改端口能跟上），否则 `add rule`。
  - 需要管理员权限；非管理员时只打一条 WARN（含 netsh 原文原因）并附可直接复制的命令，**不阻断启动**。
  - 调用 `netsh` 时加 `CREATE_NO_WINDOW`（双击启动不闪黑框），参数按 argv 传以避免引号问题。
  - **仅 Windows 编译**：`firewall.rs` 的 `ensure` 在非 Windows 返回 `Unsupported`，不执行命令；纯函数（端口、参数、profile 规范化、手工命令）跨平台单测。
  - `[server].firewall_profile` 默认 `"any"`：Windows 常把陌生 Wi-Fi 标为"公用网络"，只放行专用/域会导致手机连不上；收窄用 `private,domain`。
- **后果**：
  - 以管理员身份运行一次后，同一台机器后续启动（包括普通双击）都会命中已有规则，不再需要提权；
  - 规则会一直存在，换端口后 `set` 会刷新；卸载程序不会自动删规则（规则名固定，便于手工删除）；
  - `profile=any` 意味着在公用网络上也放行这两个端口；应用本身有登录 + CSRF，且不对外映射，风险可接受，介意就改成 `private,domain`；
  - Linux/macOS 版本不含这段代码，行为与之前完全一致。
- **被否方案**：
  - 用 `New-NetFirewallRule`（PowerShell）：启动更慢、依赖 PowerShell 可用性；
  - 用 `INetFwPolicy2` COM / `windows` crate：需要新增依赖，且仍需管理员；
  - 通过 UAC 自动提权（`runas`）：会在启动时弹权限框，违背"双击即用"；
  - 默认放行程序（`program=` 规则）：exe 移动/升级后规则失效，且范围更大；
  - 默认 `private,domain`：本机实测网络被标为"公用"，会让功能对用户无效。
  - 启动时自动弹 UAC：见 ADR-051（改为"仅在确实需要写规则时，为写规则这一步提权"）。

---

## ADR-051 仅在需要时通过 UAC 提权写防火墙规则（不整体提权服务）

- **状态**：Accepted
- **日期**：2026-12-10
- **背景**：ADR-050 让非管理员启动时只打警告 + 给出命令。实际部署中这一步仍需人手工执行，等于把"手机连不上"留给了用户；而直接让服务以管理员运行（或加 `requireAdministrator` 清单）会扩大攻击面——该进程监听网络、解析 HTTP、持有数据库。
- **决策**：
  - **只提权"写规则"这一件事**：就地 `netsh` 失败后再用 `ShellExecuteW(..., "runas", 当前 exe, "firewall-apply …", SW_HIDE)` 拉起一个隐藏子命令；子进程只执行一次 `netsh`，不释放资源、不读配置、不建库，然后退出。服务主进程始终是普通用户。
  - 已提权（用户自己"以管理员身份运行"）时就地成功，**不弹** UAC。
  - 结果校验用一次性 `nonce`：父进程生成 8 位随机串，子进程写进规则描述，父进程轮询
    `netsh show rule ... verbose` 输出里是否出现该串（字节匹配、与系统语言无关；**必须 verbose**，普通输出不含描述）。
    这样"更新已有规则且端口没变"也能被确认。
  - 用 `<data.dir>/firewall-applied.txt` 记录上次成功应用的端口/profile：规则没变且仍存在时**完全跳过**，
    否则每次启动都会 `set` → 每次都要 UAC。该文件由未提权的父进程写入。
  - 等待窗口 120 秒（间隔 400ms → 3s 退避），超时后若规则内容确实变了（可能是另一个实例写的）也算成功；
    都没有才记 WARN + 给出可复制的 `netsh` 命令，**不阻断服务启动**。
    `[server].firewall_prompt_uac = false` 可完全关闭提权询问。
- **后果**：
  - 首次双击会弹一次 UAC；同意后规则写入、状态文件落盘，**之后启动都命中状态、不再弹窗**。
    只有端口/profile 变化（需要 `set`）或规则被删掉时才会再问一次。
  - 服务仍以普通用户运行，提权窗口里只跑固定 `netsh` 调用，不接受外部输入路径；未提权进程不写任何特权位置。
  - 提权与校验在后台线程完成，用户不在电脑前时 UAC 不会卡住服务启动（只是规则暂时没写进去）。
  - **实测教训**：① `ShellExecuteW(runas)` 在 UAC 弹窗前后就返回（提权由 AppInfo 服务在用户点击后完成），
    所以不能用很短超时判定失败——8 秒窗口会让"用户慢一点"变成假失败，已改为 120 秒 + 内容比对兜底；
    ② `netsh` 输出会随系统语言/控制台代码页本地化（本程序里是中文：`配置文件: 域,专用,公用`），
    因此只用退出码判断"规则是否存在"、只用自己写入的 ASCII `nonce` 判断"是否写入"，**不解析字段名**。
- **被否方案**：
  - `requireAdministrator` 清单 / 整体 `runas` 重启自己：让长期运行、暴露网络的进程带管理员令牌，风险明显更大，也会让每次启动都弹 UAC；
  - 提权子进程把结果写到 `%TEMP%` 或运行目录再由父进程读取：提权进程写用户可控制的路径是本地提权面（junction/symlink 重定向），因此改用 `nonce` + `show rule` 校验；
  - 用 `ShellExecuteExW` 取子进程退出码：需要更复杂的 `SHELLEXECUTEINFO` FFI，且拿不到"到底改没改到规则"的业务语义，`nonce` 方案更直接。

---

---

## ADR-052 同时监听 IPv4/IPv6，二维码可选地址族（默认 IPv6）

- **状态**：Accepted
- **日期**：2026-12-10
- **背景**：原先只绑 `0.0.0.0`，纯 IPv6 网络（或手机优先走 IPv6）访问不到；终端也只打印一个地址，排障时分不清"是 IPv4 不通还是 IPv6 不通"。用户要求同时支持两族监听与访问，且二维码默认用 IPv6。
- **决策**：
  - `[server]` 增加 `bind_ipv6`（默认 `"::"`）：在 `bind`（默认 `0.0.0.0`）之外再监听一个 IPv6 地址，HTTP 与 HTTPS 各起两个监听（同端口）。`bind` 写成 IPv6 时不再追加；`bind_ipv6 = ""` 关闭 IPv6。
  - 附加地址监听失败只告警并继续（例如系统禁用 IPv6）；**主地址失败仍视为启动失败**。
  - 只绑回环 IPv4（`127.0.0.1`）时，默认的 `::` 自动收窄为 `::1`，避免"只想本机用"却暴露 IPv6。
  - 新增 `[server].address_family = "ipv6" | "ipv4"`（默认 `ipv6`）：`public_host` 为空时决定**主地址**——二维码、`/api/v1/health` 的 `lan_url`、终端第一行。另一族作为次地址同时打印。
  - 证书 SAN 始终包含 `localhost`、`127.0.0.1`、`::1` 与两族各一个本机地址，因此两种地址的 HTTPS 都能通过校验（IPv6 用 16 字节 SAN，`inspect_leaf` 同时解析 4/16 字节，避免把 IPv6 当成缺失而反复重签）。
  - 终端打印两族 URL + 监听列表（`0.0.0.0:8787  [::]:8787`），排障时一眼能看出哪族在听。
- **后果**：
  - 手机/电脑在同一网段时，IPv4 与 IPv6 地址都能直接打开管理端与手机端；
  - IPv6 地址可能是隐私地址（会轮换），轮换后 `regenerate_on_ip_change` 会重签叶证书（CA 不变，手机无需重装）；
  - 防火墙规则按端口放行，天然覆盖两族，无需额外规则；
  - 部分系统禁用 IPv6 时只多一条 WARN 日志，行为与之前一致。
- **被否方案**：
  - 只绑 `[::]` 依赖双栈（Windows 默认 `IPV6_V6ONLY=1`，Linux 默认 0），跨平台行为不一致；
  - 用 `bind = "0.0.0.0,::"` 列表语法：需要改配置解析且不利于"IPv6 失败可降级"的语义；
  - 默认 `address_family = "ipv4"`：与用户"初始按 IPv6 显示"的要求冲突。

---

---

## ADR-053 单端口：管理端与手机端同源，只按路径区分

- **状态**：Accepted
- **日期**：2026-12-10
- **背景**：原来同时监听 `8787`（HTTP）与 `8443`（HTTPS），两套页面在两个端口上都可达，用户看到"管理端 8787、手机端 8443"两个地址，容易混；跨端口还带来 Cookie/Origin/二维码各说各话的问题。用户要求"同一 IP、同一端口，用路径区分两套页面"。
- **决策**：
  - 只监听**一个**端口：`/` 管理端、`/m/` 手机端、`/setup` 证书安装、`/api/v1` 接口，全部同源同端口。
  - 端口与协议由**实际是否启用 HTTPS** 决定（`firewall::web_port()` 是唯一实现）：证书可用时监听 `https_port`（8443），否则退回 `http_port`（8787）。用户选择统一用 HTTPS，因为手机实时扫码需要安全上下文，且同源后 Cookie/CSRF 天然一致。
  - `cookie_secure` 默认改为 `true`；`/setup` 页面增加"自签证书先点继续访问"的提示。
  - 防火墙只放行那一个端口（规则随端口变化 `set` 覆盖，不会累积）。
- **后果**：
  - 地址只有一套：`https://<IP>:8443/`（管理端）、`/m/`（手机端）、`/setup`（装证书）；终端横幅与二维码都指向它。
  - 桌面首次打开管理端会遇到一次自签证书警告（可先用 `/setup` 装 CA 消除）；手机装完 CA 后全程无警告。
  - 不再有明文 HTTP 入口：把 `enable_https` 关掉才回到 HTTP（此时手机端自动降级为拍照识别）。
  - `http_port` 仍保留在配置里（关闭 HTTPS 时使用），旧配置无需改动即可启动。
- **被否方案**：
  - 保留两个端口但把两套页面都挂两遍（改动最小）：地址仍是两套，问题没解决；
  - 单端口 HTTP（8787）：桌面无证书警告，但手机失去实时扫码，牺牲核心功能；
  - 单端口 HTTPS + 额外保留 8787 仅做 `/setup` 跳转：装证书最顺，但严格说仍是两个监听端口，与需求不符。

---

---

## ADR-054 发布版 exe 以管理员身份运行（清单），删除运行期 UAC 提权与结果校验

- **状态**：Accepted（取代 ADR-051 的"只提权写规则那一步"）
- **日期**：2026-12-10
- **背景**：ADR-051 的做法是"服务以普通用户运行，只在写规则时 `ShellExecuteW(runas)` 拉起提权子进程，再用 nonce + 轮询校验是否写成功"。实测反复出现假失败：`ShellExecuteW(runas)` 在 UAC 弹窗出现前后就返回（真正提权由系统的 AppInfo 服务在用户点「是」之后完成），用户点得慢一点，父进程的等待窗口就过期，日志报"等待 UAC 授权超时：规则未确认写入"——规则其实写进去了。
- **决策**：
  - release 版 exe 由 `crates/server/build.rs` 在链接时嵌入 `/MANIFESTUAC:level='requireAdministrator'`：双击时由 Windows 弹出一次 UAC，**进程从头就是管理员**。
  - 防火墙代码直接调用 `netsh`，**删除**整套运行期提权与校验：`firewall-apply` 隐藏子命令、nonce、轮询等待、`ChangedByOther` 兜底、`firewall_prompt_uac` 配置项全部移除。
  - 仍保留 `<data.dir>/firewall-applied.txt`：端口/profile 没变且规则仍在时跳过 `netsh`（少打扰系统）。
  - 清单只在 **release + MSVC** 生效：debug（`cargo run`、`cargo test`、打包自检）保持 `asInvoker`，否则开发与自动化会被 UAC 卡住；打包自检改为使用同一份源码 + 同一 `ELIB_EMBED_ROOT` 的 debug 版。
- **后果**：
  - 用户只需在启动时点一次 UAC，规则写入必然成功；不再有"点了『是』仍报超时"的误报。
  - 整个服务进程持有管理员令牌（监听网络、解析 HTTP、持有数据库）。这是明确的取舍：换来实现简单、行为确定。不想提权的话把 `manage_firewall` 设为 `false`，自行放行端口。
  - 非管理工作（`admin create` / `reset-password`）也会要求管理员，可接受。
  - 打包自检不再直接验证发布产物本身（改用 debug 版），因为非交互脚本无法替发布版点 UAC；内嵌资源与业务路径同源。
- **被否方案**：
  - 继续用 ADR-051 的运行期提权 + 更长等待：本质是"猜"提权是否发生，仍有误报窗口；
  - 启动时 `ShellExecuteW(runas)` 重新拉起自己：父进程必须先退出让出端口，用户点「否」时程序会静默不启动（没有提示），体验更差；
  - 仅在 `--elevate` 参数下手动提权：用户明确要求"启动即管理员"，不接受额外参数。
## 待决事项

以下问题尚未形成决策，等待用户确认；确认后新增 ADR 并更新 `DESIGN.md`：

1. 标签纸实际规格与打印机型号（当前默认 64×34 mm，3×8）。
2. 借阅默认参数（第 19 节）是否符合实际管理规则。
3. 5 万条书目的补全策略：付费 API、元数据表格，还是只补全子集。
4. 手机是否接受安装自签 CA；若不接受，是否接受全程拍照模式。
5. 是否需要开机自启/菜单栏常驻。
6. 数据目录与备份目标位置（外置盘/NAS）。
7. 豆瓣移动端接口能否作为正式书目源；若不能，采用付费 API、元数据表格还是只补子集。
8. 真机（iOS/Android）实时扫码是否通过，是否需要针对具体浏览器调整扫码参数。
---

## ADR-055 单程序固定线程运行时 + 持久化 Job + Agent/FSM

- **状态**：Proposed（运行时演进方向已确定，参数与迁移批次待拍板）
- **日期**：2026-12-13
- **背景**：
  - 当前 `serve()` 在 handler 内直接执行用例；导入/导出/采编等长任务没有持久化队列、租约、恢复与统一背压。
  - `elib-server` 与 `elib-mcp` 是两个 bin，配置、数据库连接与发布物重复。
  - SQLite 多 worker 直接写会放大锁竞争；需要明确的单写模型。
  - 现有领域状态机只覆盖书目/借阅状态，长流程状态散落在函数内，崩溃后不可恢复。
- **决策**：
  - 单程序 `elib`，子命令 `serve` / `mcp` / `admin`；workspace 多 crate 编译进一个可执行文件。
  - 新增 `elib-jobs`（Job/FSM/Queue 端口）、`elib-runtime`（固定线程/Worker/Scheduler/Shutdown）、`elib-agents`（采编/导出/导入/维护 Agent）；详细接口与表驱动注册见 `docs/AGENT_PLATFORM_DESIGN.md`。
  - 启动时固定 tokio worker 线程、blocking 上限与各 Agent worker 数，运行期不扩缩容。
  - 有界队列 + 优先级 + 租约 + 幂等键 + 指数退避；长任务持久化到 `jobs` 表，崩溃可恢复。
  - SQLite 写路径收敛到单写协调器；读走只读连接池。
  - Agent 无共享可变状态；每次 FSM 转移持久化状态，效果幂等；效果与外部调用分离。
  - API 保留同步兼容层，新增 202 + job id + 轮询/取消接口；MCP 合并为 `elib mcp`。
- **后果**：
  - 长任务可恢复、可取消、可背压；HTTP 请求不再被导入/导出拖住。
  - 交付物收敛为一个 `elib` 二进制；过渡期保留 `elib-mcp` 别名。
  - SQLite 写吞吐受单写协调器限制，需要分批事务与容量监控。
  - 运行时复杂度上升，需要 FSM/租约/恢复测试。
- **被否方案**：
  - 多进程/外部消息队列：与单机自包含目标冲突，运维成本高。
  - 继续在 handler 内直接执行长任务：无法可靠恢复/背压/取消。
  - 动态线程/worker 扩缩容：与“固定线程数”要求冲突，且 SQLite 写竞争不可控。
  - 直接把 SQLite 换成 PostgreSQL：超出当前单机边界。
- **待拍板**：固定线程默认值、采编是否强制异步、jobs 是否持久化、单写延迟取舍、`elib-mcp` 过渡期。
---

## ADR-056 SQLite 访问集中到 elib-db，其他 crate 禁止 sqlx

- **状态**：Accepted
- **日期**：2026-12-13
- **背景**：SQLite 连接、迁移、Repository SQL 原先分散在 `elib-infra`，`elib-server` 与 `elib-mcp` 各自打开连接池、执行迁移；新增 Worker/多进程使用时容易产生连接数、迁移版本和锁竞争不一致。
- **决策**：
  - 新建 `elib-db` crate，唯一持有 `SqlitePool`、唯一执行迁移；
  - 所有 SQLite Repository（book/user/session/loan/reservation/metadata cache）迁入该 crate；
  - `elib-server`/`elib-mcp` 只通过 `Database::open(DatabaseOptions)` 和异步 Repository trait 访问数据库；
  - `elib-infra`、`elib-api`、`elib-app` 禁止依赖 `sqlx`/创建 `SqlitePool`；
  - 未来 JobStore/单写协调器也放入 `elib-db`。
- **后果**：
  - 数据库连接与迁移只有一个入口；MCP 与服务共用同一实现；
  - `elib-infra` 只保留 Provider/封面/Argon2/时钟；
  - 新增数据库能力必须在 `elib-db` 实现，不能从 API server 绕过。
- **被否方案**：各 bin 各自 open/migrate（当前问题）；把 Repository 留在 infra 但只抽 pool（边界不彻底）；引入外部 DB（超出单机目标）。
---

## ADR-057 统一 Agent 抽象，Immediate/Durable 两种执行模式

- **状态**：Proposed
- **日期**：2026-12-13
- **背景**：如果借出/归还/保留走持久化 Job，会多出入队、租约、状态机、outbox 和轮询，降低主场景延迟；如果另写 CommandLane，又会维护两份业务代码。
- **决策**：
  - **所有操作统一注册为 Agent**，业务逻辑、FSM 表、effect handler、资源键、超时只实现一份。
  - `AgentDescriptor` 增加 `ExecutionMode`：
    - `Immediate`：借出/归还/保留、短账号写；请求内执行同一 Agent/FsmEngine，不持久化 job，直接返回最终结果；
    - `Durable`：采编、导出、导入、备份；写 jobs/outbox，固定 Worker 池执行，返回 202 + job id。
  - 两种模式共用 `AgentCatalog`、`FsmEngine`、`EffectExecutor`、DbWriter、审计、指标和停机；不维护第二套业务实现。
- **后果**：
  - 主场景保持同步结果和低延迟，同时没有 Command/Agent 两套代码；
  - Immediate 的 FSM 状态只在内存，不提供跨进程恢复（短事务不需要）；
  - Agent 定义必须声明正确的 mode；长任务误标 Immediate 会阻塞请求，启动/评审要校验。
- **被否方案**：
  - 全部持久化 Job（主场景变慢、202/轮询）；
  - 独立 CommandLane（两份代码、两套测试）；
  - 只保留同步（长任务阻塞、无法恢复）。
---

## ADR-058 数据库是平台持有的 DbService actor，不是逐条 SQL 的 Job

- **状态**：Accepted
- **日期**：2026-12-13
- **背景**：用户提出“elib-db 也使用异步状态自动机，收编到调度平台统一调度，Worker 间通信”。如果按字面把每条 SQL 做成 Agent/Job，会破坏事务边界、让读请求排队，并引入嵌套调度/死锁风险。
- **决策**：
  - `DbService` 是 `AgentPlatform` 持有的一等基础设施服务，不是业务 Agent；
  - 使用 typed `DbCommand` + `oneshot` reply 的异步请求/响应；
  - 生命周期可用 FSM：Starting → Migrating → Ready → Draining → Closed；
  - 单条 SQL **不是** Job；事务句柄只在一次 effect/Command 内有效；
  - 读写分离：只读连接池；单写 lane/事务串行；
  - Agent 与 DbService 之间只通过平台定义的 typed 通道，不允许任意 Worker 间直连；
  - 所有 SQL 仍在 `elib-db`，不允许绕过。
- **后果**：
  - 统一平台仍只有一个 DbService/一个写入口；事务原子性可保持；
  - 读请求不被 Job 队列拖慢；Agent 的 effect 可以原子地完成业务写 + job 状态转移；
  - 需要实现 DbCommand 的背压、取消传播、事务句柄和崩溃恢复。
- **被否方案**：
  - 每条 SQL 一个 Job：事务/延迟/死锁不可接受；
  - 各 Agent 直连 pool：违反统一数据库边界；
  - 独立 DB 进程：如果确实需要跨进程，另立 IPC 方案；本期不做。
---

## ADR-059 Job 状态用 SSE 主动推送，MCP 转 progress notification

- **状态**：Accepted
- **日期**：2026-12-13
- **背景**：固定间隔轮询 job 状态会增加 API 负载和状态延迟；WebSocket 对单向状态流过重；MCP 工具调用也不应让 Harness 反复轮询。
- **决策**：
  - 新增 `GET /api/v1/jobs/{id}/events` SSE；
  - 当前版本 Job 状态在内存 `JobScheduler`，事件写入内存环形缓冲，**不写 job_events 表**；
  - SSE 支持进程内 `Last-Event-ID` 短期重放、心跳、终态关闭、慢客户端 resync；
  - 进程重启后旧 Job 返回 404，不承诺跨重启重放；
  - `elib mcp` 通过本地 HTTP SSE 等待 job，转成 MCP `notifications/progress`，终态返回 tool result；
  - MCP 工具调用最长等待 **5 分钟（300 秒）**；超时返回 `{job_id, state, timed_out:true}`，不自动取消 Job，调用方可显式取消；
  - 首版每 Job 一条流；后续可加聚合事件流。
- **后果**：
  - 客户端不再轮询 Job；状态延迟从轮询间隔降到事件延迟；
  - 需要 SSE 连接数限制、代理缓冲配置、内存事件缓冲、慢消费者处理；
  - 重启后 Job 和事件都丢失，客户端需重新提交；
  - 作业可见性必须按用户/标签校验，不能只凭 job_id。
- **被否方案**：固定轮询（延迟/负载）；WebSocket（首版过重）；MCP 长轮询（仍是请求循环）。
---

## ADR-060 command_idempotency 先 SQLite 同事务，后内存缓存

- **状态**：Accepted
- **日期**：2026-12-13
- **背景**：借出/归还/保留需要命令去重；早期用 SQLite 表保证正确性，后期希望用内存缓存和异步 DB 写入降低 IO 压力。
- **决策**：
  - **当前版本只做 Phase 1**：`command_idempotency` 落 SQLite，与业务写同一事务；不做内存缓存/异步 write-behind；
  - **明确拒绝**“先返回成功、后异步落库”的 command write-behind：它无法保证崩溃窗口不重复，不能用于借出/归还/保留；
  - Phase 2（后续 Backlog）：内存缓存已完成响应，采用 **write-through**：先提交 SQLite，再写缓存；
  - 异步 DB 写入只允许“DbService 异步队列 + 等待 commit 后返回”，不允许“先返回、后落库”的 write-behind；
  - 缓存是可选的读加速，不是幂等事实源；
  - 多实例/重启时 SQLite 唯一键仍是最终防线。
- **后果**：
  - Phase 1 每次 Immediate 命令多一次 SQLite 写入，但保证崩溃后重试不重复；
  - Phase 2 降低重复读/查表压力，但不能消除正确性所需的提交；
  - 任何 write-behind 都不得用于借出/归还/保留。
- **被否方案**：先返回成功、后台异步写幂等记录（崩溃窗口导致重复）；只用内存幂等（重启丢失）。
---

## ADR-061 当前版本 Job 状态使用内存 JobScheduler，重启丢任务

- **状态**：Accepted
- **日期**：2026-12-13
- **背景**：当前单机单进程，主场景借出/归还/保留走 Immediate；持久化 Job/outbox/lease 带来额外表、事务和恢复复杂度。用户明确接受重启丢任务。
- **决策**：
  - Job 状态、effect 队列、完成结果 LRU、SSE 事件环形缓冲全部在内存；
  - 不创建 `jobs` / `job_effects` / `job_events` 表；
  - 不实现 lease/fencing、崩溃恢复、跨重启 SSE 重放；
  - 重启后旧 Job 返回 `404 JOB_LOST`，由用户重新提交；
  - 只有 Immediate 的 `command_idempotency` 落 SQLite；
  - 单实例锁仍保留；Durable 任务必须可重入。
- **后果**：
  - 平台实现更轻、无 Job 表 IO；
  - 重启丢任务；导入/导出/采编必须可重新执行；
  - 未来需要持久化时另立 `SqliteJobStore` 适配器与新 ADR，不直接在当前内存模型上“补表”。
- **被否方案**：当前版本完整 jobs/outbox/lease 持久化（复杂/IO）；内存 Job + 异步落库（崩溃窗口）。

## ADR-062 分层流控与快速拒绝（Proposed）

- **状态**：Accepted（2026-12-18，Phase 1 已实施；QPS/Provider/Job/SSE 用户级限额后续）
- **实施备注**：Phase 1/2/3 已落地：`/books` 64、per-user 64、metadata 4/5s、QPS、登录/MCP/SSE、导出挂起 32/每用户 2、Provider 4 并发/5s/5 次失败熔断 30s；自适应读预算默认关闭。DB acquire timeout、ImmediateGate 指标、导出产物 TTL、访问日志尚未实施。
- **背景**：100 万册 read ramp 在 16～4096 并发无错误，吞吐平台约 4.5k RPS；8192 并发时 `/books` 16,004 次 5 秒客户端超时，服务端无 5xx，SQLx 读池出现 16,252 条 slow acquire 警告（最长约 3.59s）。当前只有 ImmediateGate、Job 队列容量和 SSE 连接上限，读路径没有在途准入，DB acquire timeout 过长。
- **决策**：采用四层流控：接入层全局/路由/IP 信号量与令牌桶 → 鉴权 → 业务/DB 预算 → 有界队列。HTTP 读层不排队，拿不到许可快速返回 429/503；Immediate 命令保留 250ms 有界等待；DbActor/Job 队列有界；health/ready 独立预算。建议默认全局 128、read 64、`/books` 32、search 8、command 4、export 挂起 32、SSE 64；DB 读池 acquire timeout 500～750ms。统一 problem+json + Retry-After，补请求级指标和访问日志，分 Phase 0/1/2/3 实施。
- **理由**：避免请求在 SQLite 池内堆积到 5 秒；保护单写者和 HTTP worker；让过载产生可识别的可重试错误，而不是客户端超时。
- **代价**：过载时主动拒绝部分请求；需要校准 per-IP/per-user 限额；需要新增中间件、指标和测试；`flow.enabled=false` 可先观察再拒绝。
- **待确认**：是否接受读接口快速 429/503、per-IP/per-user 默认值、可接受拒绝率、导出挂起 32/每用户 2、是否后续引入自适应限流。
- **相关文档**：`docs/FLOW_CONTROL_DESIGN.md`、`docs/LOADTEST_MILLION.md`。


## ADR-063 MCP 改为 HTTP 端点，移除 stdio 二进制

- **状态**：Accepted
- **日期**：2026-12-28
- **背景**：MCP 原先由独立 `elib-mcp` 二进制通过 stdio 提供，再通过本地 HTTP 调用 `elib serve`；这要求额外启动/打包进程，且无法直接从远程或容器客户端调用。
- **决策**：
  - 删除 `crates/mcp` 的 `[[bin]]` 和 `main.rs`，仅保留库；
  - 在 `elib serve` 上挂载 `POST/GET/DELETE /mcp`；
  - 使用 Streamable HTTP：POST 返回 JSON-RPC JSON；`tools/call` 可按 `Accept: text/event-stream` 返回 SSE progress + final response；GET 返回 405，DELETE 返回 204；
  - 使用 `Authorization: Bearer <ELIB_MCP_TOKEN>`；没有令牌时 `/mcp` 返回 503；
  - 工具仍是原有 6 个书目工具，不暴露账号/借还/保留；
  - HTTPS 直接复用 8443 监听器；客户端配置使用 `https://<host>:8443/mcp`；
  - 服务端内部 MCP 工具调用通过本机 HTTP API，不直接打开 SQLite。
- **后果**：部署/打包少一个二进制；MCP 可远程使用；必须保护 service token，端点暴露面从本机变为局域网；需要 `Mcp-Session-Id` 响应头（当前无状态实现，不强制会话校验）。
- **被否方案**：保留 stdio 作为兼容层（与“移除 stdio”要求冲突）；另起独立 HTTP MCP 进程（重复部署和证书管理）。


## ADR-064 馆藏册/用户编码 v2 与无编码借还

- **状态**：Accepted
- **日期**：2026-12-28
- **背景**：采用 28 字符朗读友好字母表、`CP-XXXXXXXX-CC` 馆藏码和 `PT-XXXXXXXX-CC` 用户码；当前未制作二维码标签，图书馆仍需运营。
- **决策**：
  - 字符表 `0123456789ACDEFHJKMNPQRTVWXY`，8 位随机主体 + 2 位 MOD 97-10 校验，前缀区分馆藏/用户；二维码 `ELIB2` 尚未启用；
  - 新增 `items`（`item_code` 可空，UUIDv7 主键），`loans.item_id` 关联具体馆藏；新增 `users.user_code`；
  - 新书目/增加馆藏时生成 `items` 记录，`item_code` 留空，等待标签绑定；用户创建时生成 `PT-` 码；
  - 借阅/归还可按 ISBN 确认无编码流程：借阅选一册无编码且可借馆藏，同一读者同一题名只能持有一册无编码；归还按读者+题名选到期日最早的一条 active 借阅，只更新一册；
  - 本版本不兼容旧数据库；旧库需删除重建，不做数据回填。
- **后果**：馆藏计数仍保留但由 `items` 逐册支撑；后续绑定编码/二维码 token 是独立步骤；读写路径均通过 Immediate Agent 与 DbActor。
- **被否方案**：自动迁移旧库（明确不需要）；按 ISBN 哈希/序号生成（可推算）；归还一次更新多条借阅。
