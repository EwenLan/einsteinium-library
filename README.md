# Einsteinium Library

面向小型工作室的自托管图书馆借阅管理系统，目标规模约 5 万册。Rust 后端在管理员 Mac 上单机运行，React + Ant Design 提供桌面管理端，手机浏览器通过局域网扫码完成采编、查询与借还；数据存 SQLite。

> **当前状态（2026-12-28）**：已打通 **标签权限 → 书目采编/类型标签 → 馆藏计数 → 借出/归还/保留 → Excel 导出 → 桌面实时提醒 → MCP 采编** 的纵向链路；新增**内存 Agent 平台 + 异步导出 Job + SSE 状态推送**；借出/归还/保留/释放已包装成 **Immediate Agent**，并加 **SQLite 同事务命令幂等**；启动时持有 `data/elib.lock` 单实例锁，Immediate 写有并发闸门；tokio worker/blocking 线程数与 Excel blocking 池均按配置固定；MCP 已改为 `elib serve` 的 `/mcp` HTTPS 端点（Bearer 服务令牌），采编/增藏工具支持 MCP progress notification；Job 完成记录有 LRU，SSE 有连接上限，启动时清理过期幂等记录；提供 `scripts/systemd/elib.service`；新增 `/api/v1/ready` 与 `/api/v1/metrics`，SSE 支持最近事件重放；所有写 Repository 已经 DbActor 单写事务。馆藏册 `items`、用户编码 `PT-` 与无编码借还已实现；馆藏码 `CP-` 待标签绑定，位置、盘点、标签打印、批量导入、审计与完整 OpenAPI 尚未实现，见 [TASKS.md](TASKS.md)。

## 快速开始

前置：Rust stable（≥ 1.94）、Node ≥ 22、pnpm ≥ 9。

```bash
pnpm install
./scripts/gen-cert.sh      # 生成本地 CA 与 HTTPS 证书

# 首次部署：创建管理员（默认只有 admin 标签，只能管理账号）
cargo run -p elib-server -- admin create --username admin --display-name 管理员

pnpm start                  # 构建两个前端并启动 Rust 服务
```

证书由程序在启动时自动生成（P-256 自签 CA + 服务器证书），因此本地开发不需要先跑脚本；
只有在想用外部 CA 或预置证书时，才用下面的脚本（此时把 `[tls].auto_generate` 设为 `false`）：

```bash
./scripts/gen-cert.sh          # macOS/Linux（OpenSSL）
pnpm cert:win                  # Windows（PowerShell 7+，无需 OpenSSL）
```

已有管理员忘记密码：

```bash
cargo run -p elib-server -- admin reset-password --username admin
```

## 发行版（单文件可执行程序，给不装 Rust/Node 的机器）

Windows（PowerShell 7+）：

```powershell
pnpm package
pwsh -File scripts/publish.ps1 -Version 0.2.0
```

macOS / Linux（需要 `zip`、`curl`、Node）：

```bash
pnpm package:unix
# 等价于：
./scripts/publish.sh --version 0.2.0
```

一条命令完成：构建两个前端 → `cargo test --workspace` → `cargo build --release`
→ 打包 zip（含单文件可执行程序、启动说明、SHA256）
→ 在空目录**不带任何参数**启动程序做自检（资源释放、证书生成、建库、`admin / Changeme_123` 真实登录、HTTPS）。

产物名：

- Windows：`dist/einsteinium-library-<版本>-<架构>.zip`
- macOS / Linux：`dist/einsteinium-library-<版本>-<平台>-<架构>.zip`
  （`macos` / `linux`，架构 `x64` / `arm64`）

发行版的行为：

- **内嵌**：`config.toml`（清空开发机代理/API key）与两个前端 `dist/`；**证书不内嵌**；
- **释放**：首次运行写到“运行目录”（`ELIB_HOME` → 当前目录有 `config.toml` 时用当前目录 →
  可执行文件所在目录 → 不可写时 Windows 用 `%LOCALAPPDATA%\EinsteiniumLibrary`，
  macOS/Linux 用 `$XDG_DATA_HOME/einsteinium-library` 或 `~/.local/share/einsteinium-library`），**只写缺失文件**；
- **直接运行**：不带子命令即进入 `serve`；首次启动自动生成 P-256 CA + 服务器证书 + iOS 描述文件；
- **换 IP 自动重签**：`[tls].regenerate_on_ip_change = true`（默认）时，重启即用原 CA 重签服务器证书，手机无需重装；
- **首次建号**：空库时自动创建管理员 `admin / Changeme_123`，终端会提示立即改密码；
- 升级只需替换可执行文件；删掉 `certs/` 或 `apps/` 再启动即可恢复（证书会重新生成一套 CA）。

Windows 发布版双击会请求 UAC 以便写防火墙规则；macOS/Linux 不做自动防火墙写入，首次监听时
macOS 可能询问“是否允许接受传入网络连接”，需选择允许。

服务默认读取启动目录 `config.toml`：

- Provider：`google_books` → `open_library` → `douban`；
- Google Books / Open Library 走 `[metadata].proxy_url`，豆瓣直连；
- `[server].public_host`：手机访问用的地址（IP 或主机名），留空 = 自动探测本机 IP；
  它同时决定证书 SAN、二维码与 `/setup` 页 URL；
- `[server].bind` / `bind_ipv6`：监听地址。默认 `0.0.0.0` + `::`，即**同时监听 IPv4 与 IPv6**；
  `bind_ipv6 = ""` 可关闭 IPv6；只绑回环 IPv4 时 IPv6 会自动收窄为 `::1`，不会暴露到局域网；
- `[server].address_family`（默认 `ipv6`）：`public_host` 为空时，二维码 / 主地址用哪一族（`ipv4` 或 `ipv6`）。
  两种地址都能访问（证书 SAN 同时包含 IPv4 与 IPv6），这个选项只决定"默认给哪个"；
- `[tls].auto_generate`（默认 `true`）/ `regenerate_on_ip_change`（默认 `true`）：见 [DESIGN.md](DESIGN.md) 12.2；
- **单端口**：管理端 `/`、手机端 `/m/`、证书安装页 `/setup` 与 `/api/v1` 共用同一个端口，只按路径区分。
  `enable_https = true`（默认）时监听 `https_port`（8443）；关掉则监听 `http_port`（手机实时扫码会降级为拍照）；
- `[server].manage_firewall`（默认 `true`，**仅 Windows**）/ `firewall_profile`（默认 `any`）：
  启动时自动写入入站规则，只放行那**一个**端口；写规则需要管理员，而**发布版 exe 自带
  `requireAdministrator` 清单**——双击时 Windows 直接弹 UAC，程序从头就以管理员身份运行（见 DESIGN 12.5）；
- `[server].cookie_secure` 默认 `true`（单端口 HTTPS）；只有把 `enable_https` 关掉才需要改成 `false`；
- 数据库：`data/elib.db`；证书：`certs/elib-ca.crt`、`certs/elib-cert.pem`、`certs/elib-key.pem`。

**Windows 双击启动时会弹一次 UAC**（exe 清单声明需要管理员），同意后程序以管理员身份运行，防火墙规则
（名 `Einsteinium Library`）自动写入；每次启动都会问一次，这是 Windows 对管理员程序的固定行为。
`manage_firewall = false` 则完全不碰系统防火墙，端口由自己放行。

Windows 双击启动时，程序会把控制台的输出代码页切到 UTF-8（65001），所以中文不会再出现乱码；
如果仍显示成方块，那是控制台字体的问题（在窗口属性里换成 `Consolas`/`新宋体` 即可），与编码无关。

启动后，终端会同时打印 IPv4 与 IPv6 两套地址（主地址在前，另一族另起一行）：

```
  管理端:   https://[240e:358:d63f:b00::1]:8443/
            https://192.168.1.7:8443/
  手机端:   https://[240e:358:d63f:b00::1]:8443/m/
            https://192.168.1.7:8443/m/
  手机设置: https://[240e:358:d63f:b00::1]:8443/setup
            https://192.168.1.7:8443/setup
  监听:     https 0.0.0.0:8443  [::]:8443（同一端口，按路径区分两套页面）
```

管理端与手机端同源同端口，Cookie / CSRF / 摄像头安全上下文天然一致：桌面打开 `/` 是管理端，
手机打开 `/m/` 是扫码端，`/setup` 用来装 CA 证书（自签证书首次会提示"不安全"，点继续即可）。

二维码默认用 `address_family` 指定的那一族（默认 IPv6）。手机和电脑在同一 Wi-Fi/网段时，
IPv4 与 IPv6 地址都可以直接打开；如果所在网络没有 IPv6，就用终端里的 IPv4 那行。

登录页和顶栏「手机端」按钮会显示手机端二维码；手机与 Mac 连同一 Wi-Fi 扫码即可打开扫码页。

## 权限标签（一个账号可多个）

一个账号通过 `user_tags` 拥有多个权限标签，权限取并集：

| 标签 | 权限 |
| --- | --- |
| 系统管理员 `admin` | **仅账号管理**：新建/编辑/删除账号、重置密码、修改标签 |
| 图书馆员 `librarian` | 图书采编、增加/减少馆藏、下架、编辑书目信息、Excel 导出、查询 |
| 图书管理员 `book_manager` | 借出、归还、保留、释放保留、Excel 导出、查询 |
| 读者 `reader` | 只查询书目、类型标签与馆藏状态 |

- 一个账号可以同时勾选多个标签，例如 `librarian + book_manager` 同时拥有采编和流通权限。
- 系统管理员标签本身**不包含**查询/采编/借还；需要时额外勾选 `reader`/`librarian`/`book_manager`。
- 纯 `admin` 账号登录桌面端只显示「账号管理」；手机端提示需使用桌面端。
- 修改账号标签会吊销该账号会话，需要重新登录。

## 主要能力

### 书目与类型标签

- 书目字段：题名、副题名、作者、出版社、出版年、页数、价格、简介、封面、类型标签。
- 类型标签如 `科幻`、`冒险`、`数学`、`编程`；图书馆员可在「编辑」中维护。
- 搜索框支持书名/作者/ISBN/出版社/标签；顶部还可按类型标签精确筛选。
- Excel 导出包含类型标签列。

### 采编 / 馆藏

- 新 ISBN 扫码自动录入 1 册。
- 重复 ISBN 先显示馆藏/可借/借出/保留，确认后才 `馆藏 +1` 或 `馆藏 -1`。
- 减册只减可借册；有借出/保留时为 0，不能减到 0（最后一册走下架）。
- 图书馆员可编辑题名、简介、作者、出版社、年份、页数、价格、标签。

### 流通 / 导出 / 实时提醒

- 图书管理员可借出、归还、保留、释放；手机端同样支持。
- 图书馆员和图书管理员可「导出 Excel」，导出全部 active 馆藏书目。
- 桌面采编/流通页每 3 秒轮询，手机新增书目/调整馆藏后显示「实时动态」。

### MCP / Harness Skill

MCP 通过 `elib serve` 的 HTTPS 端点提供：

```text
POST https://<host>:8443/mcp
Authorization: Bearer <ELIB_MCP_TOKEN>
```

不再提供 stdio MCP 或独立的 `elib-mcp` 二进制。端点只暴露：

- `search_books`
- `get_book`
- `create_book_from_isbn`
- `add_book_copies`
- `update_book`
- `list_tags`

**没有**账号管理、借出、归还、保留工具。客户端配置见 `mcp.example.json`；Skill 见 `skills/elib-catalog/SKILL.md`。

## 已实现

| 模块 | 状态 |
| --- | --- |
| Rust workspace：domain / app / infra / api / server / mcp | ✅ |
| SQLite：books / user_tags / book_tags / users / sessions / loans / reservations | ✅ |
| ISBN-10/13 校验、EAN 附加码提取、扫码器只取 EAN-13 | ✅ |
| Provider 链、代理、缓存、封面 | ✅ |
| 多权限标签 + 服务端 403 | ✅ |
| 账号管理（多标签创建/编辑/重置密码/软删除） | ✅ |
| 馆藏计数 + 触发器；借还/保留/释放 | ✅ |
| 馆藏册 `items`（编码待绑定）+ 用户编码 `PT-` + 无编码借还 | ✅ |
| 书目类型标签、标签搜索、图书馆员编辑书目 | ✅ |
| Excel 全量导出 | ✅ |
| 登录页/顶栏手机端二维码 | ✅ |
| 桌面 3 秒实时动态 | ✅ |
| MCP HTTP `/mcp` + Harness SKILL | ✅ |
| 馆藏码绑定/二维码 token/位置、续借、盘点、标签打印、批量导入、审计写入、OpenAPI | ⬜ |

## 目录

```text
crates/
  domain/       ISBN、书目/馆藏计数/标签、用户标签、借阅、保留模型（无 I/O）
  app/          采编/认证/借阅/保留/Excel 用例 + 端口
  db/           SQLite 打开/迁移/连接池/全部 Repository（唯一 sqlx 层）
  jobs/         Job/FSM/Agent 契约
  runtime/      内存 JobScheduler、Worker 池、SSE 事件
  agents/       ExportAgent 等业务 Agent
  infra/        Provider、封面抓取、Argon2
  api/          axum 路由、标签权限提取器、problem+json
  server/       配置、TLS、静态资源、CLI
  mcp/          只读/采编/编辑的 MCP 工具库（由 server 挂载 /mcp）
apps/
  mobile-web/   手机扫码采编/流通/查询
  admin-web/    桌面账号/采编/流通/导出/二维码
packages/
  shared/       ISBN 校验/附加码提取
  api-client/   类型化 API 客户端
skills/elib-catalog/SKILL.md   Harness Skill
mcp.example.json               MCP 注册示例
migrations/                    sqlx 迁移
scripts/                       证书脚本
config.toml                    启动目录配置
```

## 验证

```bash
cargo test --workspace        # 99 个测试：ISBN/附加码、缓存、Provider、Argon2、标签权限、计数、证书、MCP 工具边界
pnpm typecheck                # 两个 app + 两个 package
pnpm --filter @elib/shared test
```

已验证：多标签并集权限、admin-only 账号仅账号管理、图书采编/编辑/标签搜索、Excel 导出、扫码附加码与二维码过滤、手机端经理借还/保留、桌面实时动态、二维码、MCP 搜索/编辑。真实手机摄像头仍需按上面的步骤实测。

## 重要说明

- 豆瓣接口仅作为当前回退源，生产需替换为授权书目源（ADR-026）。
- **Google Books 当前 429 的原因**：代理能正常访问 Google（`google.com` 200），但 `books.googleapis.com` 返回 `RESOURCE_EXHAUSTED`/429，响应明确写着 `Quota exceeded ... 'Queries per day' ... consumer 'project_number:624717413613'`，且 `quota_limit_value: "0"`。代码和配置中没有 API key；匿名/无项目配额的请求会落到一个默认项目上，无法使用 Books API 配额。直连 Google 在当前网络会超时，所以代理本身不是根因。
- **解决方式**：在 Google Cloud 创建项目 → 启用 Books API → 创建 API key（限制到 Books API）→ 配置 `[metadata].google_api_key`，或设置环境变量 `GOOGLE_BOOKS_API_KEY`。Books API 默认配额有限，5 万册全量补全仍需配额评估/批量策略。
- 在拿到 key 前，系统按 Google → Open Library → 豆瓣回退；目前实际以 Open Library/豆瓣为主。
- 馆藏按册记录在 `items`；当前新册的 `item_code` 为空，待制作二维码标签后绑定；用户账号创建时生成 `PT-XXXXXXXX-CC` 编码。
- 本版本不兼容旧数据库：旧库没有馆藏册与用户编码，需删除 `data/elib.db` 后重建。
- 实时刷新是 3 秒轮询，不是 SSE/WebSocket。
- MCP 是 `/mcp` HTTP 端点，必须使用 Bearer token；它没有账号/借还/保留工具。
- 服务监听 `0.0.0.0` 仅为手机访问；只用于可信局域网，禁止映射到公网。
- 证书、数据库、`node_modules`、`target` 均不提交；数据在 `data/`，证书在 `certs/`。

## 性能压测

仓库提供 Go 压测套件 [`tools/loadtest`](tools/loadtest/README.md)，覆盖读、借还、导出 Job/SSE、混合场景，输出 RPS、p50/p95/p99、错误分类，并可调用 `journalctl` 收集服务端日志。

```bash
cd tools/loadtest
GOCACHE="$PWD/../../.gocache" GOOS=linux GOARCH=amd64 go build   -o ../../dist/elib-loadtest-linux-amd64 .
```

测试结果与优化方案见 [docs/LOADTEST_REPORT.md](docs/LOADTEST_REPORT.md)；百万册递增并发结果见 [docs/LOADTEST_MILLION.md](docs/LOADTEST_MILLION.md)。当前服务器已扩充到 100 万册并实测到 8192 并发下的 5s 超时；写/导入/导出容量仍需按 M10-01 补充。流控 Phase 1/2/3 已实施：读接口快速 429/503、per-IP/per-user 64、QPS/登录/MCP/SSE/导出限制、Provider 熔断；详见 [docs/FLOW_CONTROL_DESIGN.md](docs/FLOW_CONTROL_DESIGN.md)。

## 文档

| 文件 | 内容 |
| --- | --- |
| [AGENTS.md](AGENTS.md) | 工程契约：技术栈、分层、命令、测试、安全、DoD |
| [DESIGN.md](DESIGN.md) | 系统结构、标签数据模型/权限、流程、API、HTTPS、性能 |
| [DECISION.md](DECISION.md) | ADR（标签权限、书目标签、导出、二维码、MCP） |
| [TASKS.md](TASKS.md) | M0–M10、初始功能纵切片、Backlog |
| [HANDOFF.md](HANDOFF.md) | 会话上下文、验证记录、下一步、待确认问题 |
| [docs/RUNTIME_ARCHITECTURE.md](docs/RUNTIME_ARCHITECTURE.md) | 单程序/固定线程/多 Worker/Agent+FSM 演进方案 |
| [docs/AGENT_PLATFORM_DESIGN.md](docs/AGENT_PLATFORM_DESIGN.md) | 统一 Agent 平台、表驱动 FSM、Worker 调度与 outbox 详细设计 |
| [docs/LOADTEST_REPORT.md](docs/LOADTEST_REPORT.md) | Go 压测套件结果、根因分析与优化方案 |
| [docs/LOADTEST_MILLION.md](docs/LOADTEST_MILLION.md) | 百万册递增并发压测与过载分析 |
| [docs/FLOW_CONTROL_DESIGN.md](docs/FLOW_CONTROL_DESIGN.md) | 流控方案设计：分层准入、错误语义、配置与实施计划 |
| [skills/elib-catalog/SKILL.md](skills/elib-catalog/SKILL.md) | Harness MCP Skill |
| [mcp.example.json](mcp.example.json) | MCP 注册示例 |
