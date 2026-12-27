# TASKS.md — 任务与里程碑

> 更新：2026-12-07 · 维护规则见 `AGENTS.md` 第 15 节。
> 状态：`TODO` / `DOING` / `DONE` / `BLOCKED`
> 规模：S（≤ 半天）/ M（1–2 天）/ L（3–5 天，建议拆分）

## 图例与原则

- 每个任务必须有**可验证的验收标准**，不以“写完代码”作为完成。
- 一个会话只推进一个里程碑内的 1–3 个任务；跨里程碑依赖见各节「依赖」。
- 未确认的产品问题不阻塞工程骨架；采用 `DESIGN.md` 默认值，确认后改配置/迁移。
- 新需求默认进 Backlog，不插入当前里程碑。

## 当前建议

**当前版本已打通“扫码/录入 + 登录/角色 + 借出/归还”；下一步：真机扫码验证 + 管理员/馆员流程验收，然后补齐 M1（tools / OpenAPI / seed / CI）与审计、副本等 v1 缺口。** M1 仍未完成。

---

## M0 需求与文档基线

| ID | 任务 | 验收标准 | 规模 | 状态 |
| --- | --- | --- | --- | --- |
| M0-01 | 两轮需求访谈，确认部署、扫码、范围、数据、权限、规则、平台 | 关键问题有明确答案；待确认项进入 HANDOFF | S | DONE |
| M0-02 | 编写 `AGENTS.md` | 分层、命令、测试、安全、DoD 可执行；当前状态随实现更新 | M | DONE |
| M0-03 | 编写 `DESIGN.md` | 含架构、数据模型、权限、流程、算法、API、前端、HTTPS、性能、风险 | L | DONE |
| M0-04 | 编写 `DECISION.md` | ≥ 20 条 ADR，含背景/决策/后果/被否方案 | M | DONE |
| M0-05 | 编写 `TASKS.md` | 里程碑可追踪，验收标准明确，Backlog 完整 | M | DONE |
| M0-06 | 编写 `HANDOFF.md` | 会话上下文、待确认问题、接续步骤完整 | S | DONE |

**M0 出口**：五份文档互相引用一致；未虚构已实现功能。


---

## 初始功能纵切片（2026-12-07，先于 M1 完成）

**目标**：验证“手机扫 ISBN → 后端取书目 → 展示书名/作者/封面”的可行性，不实现业务。

| ID | 任务 | 验收标准 | 规模 | 状态 |
| --- | --- | --- | --- | --- |
| D-01 | Cargo workspace（domain/app/infra/api/server）与 pnpm workspace | `cargo check --workspace` 通过；分层依赖成立 | M | DONE |
| D-02 | SQLite 连接、WAL、`metadata_cache` 迁移 | 空库启动自动建表；查询结果可缓存 | S | DONE |
| D-03 | ISBN 领域校验（Rust + TS） | 16 个 Rust 测试、6 个 TS 测试通过；ISBN-10 转 13 | M | DONE |
| D-04 | Provider 链：豆瓣/Google Books/Open Library + 缓存 | 真实 ISBN 返回中英文书目；缓存命中 `cached=true` | L | DONE |
| D-05 | `/api/v1/health`、`/metadata/isbn/{isbn}`、`/covers/{isbn}`、problem+json | 真实请求验证；无效 ISBN 422；封面代理 200 | M | DONE |
| D-06 | 手机端：实时扫码 / 拍照识别 / 手工输入 / 错误三态 | 浏览器中 EAN-13 图片可解码并渲染书目 | L | DONE |
| D-07 | 管理端占位页 + 健康状态 + 手机入口 | `/` 可打开；显示 LAN URL 与 provider | S | DONE |
| D-08 | 自签 CA + 服务器证书 + `/setup` 安装指引 | HTTPS 用 CA 校验通过；手机可下载 CA | M | DONE |
| D-09 | 自动化验证（Rust/TS/浏览器） | 28 个 Rust 测试、9 个 TS 测试、`pnpm typecheck`、Playwright 浏览器链路均通过 | M | DONE |
| D-10 | **真机摄像头实测**（iOS/Android 各一次） | 手机 HTTPS 打开 `/m/`，实时扫码出书目 | S | TODO |
| D-11 | 正式书目源决策（豆瓣是否可用/付费源/表格） | 形成 ADR，替换或确认 当前 Provider | S | TODO |
| D-12 | 根目录 `config.toml` + 代理客户端拆分 | Google/OpenLibrary 走 `proxy_url`；豆瓣直连；健康检查可见 `proxy_configured` | M | DONE |
| D-13 | `books` 表 + 扫码录入 API + 手机自动/手工确认 + 管理端列表 | 扫码自动 201、重复 200、不覆盖；管理端可见 | L | DONE |
| D-14 | Argon2id + 会话 + CSRF + admin/librarian 角色 + 用户管理 API/UI | 管理员创建/编辑/重置密码/删除馆员；馆员登录；越权 403 | L | DONE |
| D-15 | 馆员书目搜索/借出/归还 + 管理端角色视图 | 借出后恢复可借；手机端登录后扫码自动录入 | L | DONE |
| D-16 | 书目馆藏计数 + 触发器 + 保留表 | `total=available+borrowed+reserved`；借出/归还/保留/释放计数一致 | L | DONE |
| D-17 | 四角色分权（admin/librarian/book_manager/reader） | 服务端 403；采编、流通、查询、账号管理按矩阵 | L | DONE |
| D-18 | 手机重复 ISBN 计数确认 | 显示四项计数；确认后才 +1；读者/图书管理员不能增藏 | M | DONE |
| D-19 | 桌面采编/流通实时提醒 | 3 秒轮询；手机新增书目/增藏后显示书名、ISBN、变化量 | M | DONE |
| D-20 | 手机端图书管理员流通 | 扫码/手输 ISBN；借出、归还、保留、释放；操作后计数刷新 | M | DONE |
| D-21 | 馆藏 -1 与 +1/-1 二次确认 | 桌面/手机点 +/- 先弹确认；有借出/保留或只剩 1 册时拒绝 | M | DONE |
| D-22 | 扫码黑屏与非 ISBN 提示修复 | 摄像头启动有加载层；不提前停流；非 ISBN 返回首页错误；拍照超时降级 | M | DONE |
| D-23 | 扫码附加码 ISBN 提取 | `9787115596024 90000` 等长串提取主 ISBN；Rust/TS 一致 | S | DONE |
| D-24 | ISBN 扫描器排除二维码 | 书旁同时有 QR/EAN 时只解 EAN；实际照片验证 | S | DONE |
| D-25 | 多权限标签体系 | `user_tags` 并集；admin 仅账号管理；多标签账号 UI/API | L | DONE |
| D-26 | 全量 Excel 导出 | 图书馆员/图书管理员导出 active 书目；含四项计数/标签 | M | DONE |
| D-27 | 手机端启动二维码 | 登录页/顶栏显示 LAN `/m/` 二维码 | S | DONE |
| D-28 | 书目类型标签 + 编辑/搜索 | `book_tags`；按标签筛选；librarian 编辑题名/简介/标签 | L | DONE |
| D-29 | MCP + Harness SKILL | 6 个书目工具；无账号/借还/保留；`SKILL.md`/示例配置 | L | DONE |
| D-30 | Google Books API key 支持与 429 诊断 | 支持 config/env key；记录 429 quota=0 根因 | S | DONE |

**初始切片出口**：真机扫码成功一次；录入一条书目；书目源方案确认；之后回到 M1 收尾。

---

## M1 工程骨架与基础设施

**目标**：一条命令启动后端 + 两个前端；数据库迁移可跑；API 有健康检查与 OpenAPI；CI 可跑。

| ID | 任务 | 验收标准 | 依赖 | 规模 | 状态 |
| --- | --- | --- | --- | --- | --- |
| M1-01 | 初始化 Cargo workspace 与六个 crate 骨架 | `cargo check --workspace` 通过；依赖方向符合 AGENTS 第 8 节 | — | M | DOING（5/6，缺 tools） |
| M1-02 | 初始化 pnpm workspace、两个 Vite React 应用、共享包 | `pnpm install && pnpm build` 通过；admin 开在 `/`，mobile 开在 `/m` | — | M | DOING（web 已通，release 构建未验） |
| M1-03 | 根命令：`dev` / `build` / `check` / `gen:api` / `check:api` | 命令可执行并写入根 README；`pnpm dev` 同时起三进程 | M1-01, M1-02 | S | DOING（缺 gen/check:api、backup） |
| M1-04 | 配置加载（TOML + env 覆盖）与数据目录 | 缺配置有清晰报错；数据目录 0700；`--config` 生效 | M1-01 | S | DOING（无 env 覆盖、目录权限未设） |
| M1-05 | SQLite 连接、PRAGMA、迁移 0001（全部表与索引） | 空库启动自动迁移；`PRAGMA integrity_check` 通过；外键/WAL 生效 | M1-04 | M | DOING（仅 metadata_cache） |
| M1-06 | 统一错误模型 + problem+json + 请求 ID + 安全响应头 | 4xx/5xx 结构一致；响应含 `request_id`；CSP 等头存在 | M1-01 | M | DOING（缺 request_id/CSP） |
| M1-07 | `/healthz`、`/api/v1/system/info`、OpenAPI 文档（dev） | 健康检查能反映 DB；OpenAPI JSON 可获取；生产关闭 swagger | M1-05, M1-06 | S | DOING（仅 health） |
| M1-08 | `openapi-typescript` 生成 api-client + CI 漂移检查 | `pnpm gen:api` 可重复；生成文件提交；CI 无 diff | M1-07 | M | TODO |
| M1-09 | `elib-tools seed` 生成 5 万书目/馆藏/借阅人 | 一条命令生成；耗时可接受；数据分布可配置 | M1-05 | M | TODO |
| M1-10 | CI：fmt、clippy、test、lint、typecheck、build | GitHub Actions 在 Ubuntu + macOS 通过 | M1-01..M1-08 | M | TODO |
| M1-11 | README 快速开始、`.gitignore` 补全、`config/example.toml` | 新机器按 README 可在 10 分钟内跑起来 | M1-03 | S | DOING（README 已有 当前启动步骤） |

**M1 出口**：`pnpm dev` 打开管理端显示占位页；`curl /healthz` 返回 200；`pnpm check` 全绿；CI 通过。

---

## M2 认证、用户与权限

**目标**：多馆员登录、角色生效、会话安全、可审计。

| ID | 任务 | 验收标准 | 依赖 | 规模 | 状态 |
| --- | --- | --- | --- | --- | --- |
| M2-01 | Argon2id 密码哈希 + `admin create` CLI | 密码 ≥ 12 位；PHC 存储；CLI 可创建/重置 | M1-05 | S | DONE |
| M2-02 | 登录/登出/me/改密 API + 会话 Cookie | HttpOnly Cookie；`me` 返回 CSRF；改密吊销全部会话 | M2-01 | M | DONE |
| M2-03 | CSRF + Origin 校验 | 缺失/错误 token 403；跨 Origin 写请求拒绝 | M2-02 | S | DONE |
| M2-04 | 登录限流与锁定 | 连续失败 5 次锁定 15 分钟；返回 429 | M2-02 | S | DONE |
| M2-05 | 权限标签提取器 + 权限矩阵 | 多标签并集；admin 仅账号管理；越权 403 | M2-02 | M | DONE |
| M2-06 | 用户管理 API（列表/新建/编辑/重置密码/删除） | 只有 admin；删除为停用；重置后会话失效 | M2-05 | M | DONE |
| M2-07 | 管理端登录页、角色视图、修改密码 | 未登录显示登录；管理员/馆员视图分离；刷新保持会话 | M2-02 | M | DONE |
| M2-08 | 手机端登录页与登出 | 小屏可用；登录后可扫码/录入 | M2-02 | S | DONE |
| M2-09 | 会话清理任务与登录审计 | 过期会话定期清理；登录/用户/借还写审计 | M2-03 | S | TODO |

**M2 出口（当前）**：admin/librarian/book_manager/reader 登录、角色菜单与越权 403 已通过；还剩审计写入、会话清理与生产 `cookie_secure=true` 收尾。

---

## M3 书目、馆藏与借阅人

**目标**：能建书、加副本、改位置/状态、按 ISBN/关键词/馆藏码查到；借阅人档案可用。

| ID | 任务 | 验收标准 | 依赖 | 规模 | 状态 |
| --- | --- | --- | --- | --- | --- |
| M3-01 | 领域值对象：ISBN、馆藏码、用户编码、借阅人类型 | 单元测试覆盖 CP/PT 校验位、ISBN-10→13、非法输入；无 I/O | M1-01 | M | DOING（CP/PT 校验、用户码生成已完成） |
| M3-02 | 馆藏码/用户码分配器（CSPRNG + MOD 97-10） | 随机、非顺序；唯一约束兜底；注销后不复用 | M3-01 | S | DOING（用户码已生成；馆藏码待绑定标签） |
| M3-03 | 书目仓储：创建/更新（乐观锁）/详情/搜索/分页 | 5 万数据搜索 p95 ≤ 100 ms；版本冲突返回 409 | M1-05 | M | TODO |
| M3-04 | 馆藏仓储：增加副本/改位置/状态/注销/遗失/送修/找回 | 状态迁移受状态机约束；注销/送修需无 active 借阅；写审计 | M3-02 | M | TODO |
| M3-05 | 借阅人仓储与 CRUD API | 姓名搜索、停用、类型校验；停用不影响历史 | M1-05 | S | TODO |
| M3-06 | MetadataProvider 端口 + Google Books/Open Library 适配 | 端口可替换；超时/429 有错误类型；测试不联网 | M3-03 | M | TODO |
| M3-07 | ISBN 查询缓存与 `/metadata/isbn` API | 正/负缓存生效；外部失败返回可理解的降级信息 | M3-06 | M | TODO |
| M3-08 | `/scan/resolve` 统一解析 | 馆藏码/ISBN/未知三类正确；校验位错误被拒 | M3-01, M3-04 | S | TODO |
| M3-09 | 管理端书目列表/详情/新建页 | 搜索防抖、分页、三态；ISBN 预填；副本展示 | M3-03, M3-07 | L | TODO |
| M3-10 | 管理端馆藏列表与借阅人页 | 按位置/状态筛选；编辑位置；借阅人详情含在借 | M3-04, M3-05 | M | TODO |
| M3-11 | 增加副本弹窗与标签数据前置 | 可选数量/位置；生成正确馆藏码；展示可复制列表 | M3-04 | S | TODO |
| M3-12 | 馆藏册表与无编码借还 | 新增/增藏生成 `items`（编码为空）；同读者同题名只能借一册无编码；归还只改最早到期一册；用户码 PT；旧库不兼容 | M3-01 | M | DONE（99 测试；API 与两种前端确认流程） |

**M3 出口**：手工/扫码建书 → 加 3 个副本 → 改位置 → 搜索命中；借阅人可建可停用。

---

## M4 借阅流通

**目标**：借出（单册/批量）、归还、续借、逾期列表全部可用且并发安全。

| ID | 任务 | 验收标准 | 依赖 | 规模 | 状态 |
| --- | --- | --- | --- | --- | --- |
| M4-01 | 借阅规则领域逻辑与参数快照 | 上限/借期/续借按类型；规则变更不影响在借；单测覆盖 | M3-01 | M | TODO |
| M4-02 | 批量借出用例（事务 + 条件更新 + 审计） | 全成功或全回滚；并发两请求只有一单成功；错误指明馆藏码 | M3-04, M4-01 | L | TODO |
| M4-03 | 归还用例（含破损分支；遗失走 mark-lost） | 重复归还不重复扣减；状态正确；审计含逾期天数 | M4-02 | M | TODO |
| M4-04 | 续借用例 | 逾期/次数用尽拒绝；到期日按原 due 延长；边界测试 | M4-03 | S | TODO |
| M4-05 | 借阅查询与逾期筛选 API | 按借阅人/馆藏/状态/逾期筛选；索引生效 | M4-02 | M | TODO |
| M4-06 | 幂等键中间件与表 | 同 key 同体重放；不同体 409；24h 过期 | M2-02 | M | TODO |
| M4-07 | 桌面端流通工作台（借出/归还/续借） | 扫码枪回车即提交；批量借出可删行；失败逐条提示 | M4-02..M4-05 | L | TODO |
| M4-08 | 借阅历史与详情页 | 按借阅人/馆藏双向查看；逾期标红 | M4-05 | M | TODO |
| M4-09 | 并发与回滚集成测试 | 两连接同时借同一册，一成一败；失败无残留 | M4-02 | M | TODO |

**M4 出口**：真实扫码枪完成“扫书→扫/选人→借出→归还”闭环；逾期列表正确。

---

## M5 手机扫码端

**目标**：手机在同一 Wi-Fi 下完成查书、借还、扫码建书；HTTPS 与拍照兜底都可用。

| ID | 任务 | 验收标准 | 依赖 | 规模 | 状态 |
| --- | --- | --- | --- | --- | --- |
| M5-01 | 手机端布局、路由、会话守卫 | 360 px 可用；安全区适配；未登录跳转 | M2-08 | M | TODO |
| M5-02 | 扫码组件（ZXing，QR + EAN-13） | 只接受两种格式；1.5s 去重；权限拒绝有指引 | M3-08 | L | TODO |
| M5-03 | 非安全上下文降级与拍照识别 | HTTP 下自动隐藏实时扫码；拍照解码成功；手工输入兜底 | M5-02 | M | TODO |
| M5-04 | 扫码查书流程 | 扫馆藏码/ISBN 展示书名、状态、位置、在借人；可继续扫 | M5-02 | M | TODO |
| M5-05 | 扫码借出流程 | 先选借阅人，再连续扫多册；批量提交；冲突逐条提示 | M4-02, M5-02 | L | TODO |
| M5-06 | 扫码归还流程 | 扫一册即归还；显示借阅人与逾期天数；重复扫描提示 | M4-03, M5-02 | M | TODO |
| M5-07 | 扫码新增图书（ISBN → 预填 → 建书 + 首册） | 元数据命中预填；未命中可手填；建完可继续扫 | M3-07, M5-02 | L | TODO |
| M5-08 | 证书脚本、信任指引、局域网 URL 二维码 | `gen-cert.sh` 可重复；`gen-cert.ps1` 在 Windows 产出同一套证书；iOS/Android 步骤可照做；终端出二维码 | M1-04 | M | TODO |
| M5-09 | 真机验收清单 | iOS + Android 各完成一次实时扫码、拍照、借还 | M5-04..M5-07 | S | TODO |

**M5 出口**：手机浏览器（HTTPS）扫码借还成功；不装证书时可用拍照完成同样操作。

---

## M6 批量导入与书目补全

**目标**：5 万条 ISBN 清单可预览、导入、暂停/恢复、导出错误；补全作为慢任务运行。

| ID | 任务 | 验收标准 | 依赖 | 规模 | 状态 |
| --- | --- | --- | --- | --- | --- |
| M6-01 | CSV/XLSX 解析、ISBN 规范化、预览统计 | 10 万行内不 OOM（上传上限）；无效/重复/已存在计数准确；指纹防重复上传 | M3-01 | M | TODO |
| M6-02 | 导入 Job：分批建书目/馆藏 + 行级结果 | 500 行/事务；单行失败不中断；进度可查 | M6-01 | L | TODO |
| M6-03 | 导入控制：开始/暂停/继续/取消 + 错误 CSV | 暂停后不再写；恢复从游标继续；取消保留已导入数据并说明 | M6-02 | M | TODO |
| M6-04 | 补全 Job + Provider 限流/退避/缓存 | 1 req/s 可配；429 退避；可暂停；无网络不崩 | M3-06 | L | TODO |
| M6-05 | 管理端导入页与任务进度 | 上传→预览→确认→进度→结果；三态与错误可操作 | M6-02 | L | TODO |
| M6-06 | 5 万行导入基准 | 解析+入库 ≤ 120 s（不含补全）；记录 `docs/perf.md` | M6-02 | M | TODO |
| M6-07 | 导入/补全审计 | 批次、数量、操作者、失败原因可追溯 | M6-02 | S | TODO |

**M6 出口**：用真实 5 万 ISBN 清单跑通预览→导入→抽查→错误导出；补全可在后台缓慢推进且可停。

> 注：全量在线补全耗时可能数天，属已知限制（ADR-011）；需用户确认付费源或表格方案。

---

## M7 盘点

**目标**：桌面端按位置建会话、逐架扫码、关闭生成缺失/错架/未知报告。

| ID | 任务 | 验收标准 | 依赖 | 规模 | 状态 |
| --- | --- | --- | --- | --- | --- |
| M7-01 | 盘点会话创建与预期集合快照 | 范围/状态过滤正确；5 万册快照 ≤ 1 s；会话只读前可查 | M3-04 | M | TODO |
| M7-02 | 扫描分类与去重 | found/misplaced/out_of_scope/unknown/duplicate 全对；单测覆盖 | M7-01 | M | TODO |
| M7-03 | 关闭会话、汇总与报告 API | 关闭后拒绝扫描；缺失集合正确；summary 冻结 | M7-02 | M | TODO |
| M7-04 | 盘点执行页（位置选择、扫码输入、实时计数） | 扫码枪连续输入不丢帧；可切换当前位置；可查看最近扫描 | M7-02 | L | TODO |
| M7-05 | 报告页与 CSV 导出 | 缺失/错架/未知可分页查看与导出；导出防公式注入 | M7-03 | M | TODO |
| M7-06 | 盘点集成测试 | 借出/注销/错架场景分类正确；重复扫描不改变结果 | M7-03 | M | TODO |

**M7 出口**：对一个书架完成一次真实盘点，报告能指导人工找书。

---

## M8 标签打印

**目标**：批量生成 A4 标签，打印后扫码可读、位置正确。

| ID | 任务 | 验收标准 | 依赖 | 规模 | 状态 |
| --- | --- | --- | --- | --- | --- |
| M8-01 | 标签数据 API（按筛选/ID，≤ 500） | 只返回必要字段；权限正确；超限提示分批 | M3-04 | S | TODO |
| M8-02 | 标签排版计算与预设（3 种） | 页数/行列/边距计算有单测；A4 210×297 精确 | M8-01 | M | TODO |
| M8-03 | 打印视图 + SVG 二维码 | 二维码 18 mm、纠错 M；打印无导航/阴影；100% 不缩放 | M8-02 | M | TODO |
| M8-04 | 校准页与打印指引 | 可只打第一页；含边框/尺寸标注；指引说明边距与缩放 | M8-03 | S | TODO |
| M8-05 | 标签选择 UI（位置/状态/书目/粘贴码） | 实时预览数量；分批打印；错误提示清楚 | M8-02 | M | TODO |
| M8-06 | 实物打印验收 | 常见 A4 不干胶对齐；手机扫回 10 张全部成功 | M8-03 | S | TODO |

**M8 出口**：打印一页 24 张，贴合纸张，逐张扫码可识别。

---

## M9 审计、设置与运维

**目标**：关键操作可追溯；借阅规则/标签模板可配置；备份可自动执行并可恢复。

| ID | 任务 | 验收标准 | 依赖 | 规模 | 状态 |
| --- | --- | --- | --- | --- | --- |
| M9-01 | 审计查询/筛选/导出 API + 页面 | 按人/动作/实体/时间筛选；分页；仅 admin | M2-09 | M | TODO |
| M9-02 | 设置模型与 API（借阅规则、标签模板、馆名） | 修改即时生效；校验；变更写审计 | M4-01 | M | TODO |
| M9-03 | 设置页 | 表单分组；保存反馈；恢复默认值需确认 | M9-02 | M | TODO |
| M9-04 | 备份 Job、完整性校验、保留策略 | 每日 03:00；保留 14 份；失败告警（系统信息页） | M1-05 | M | TODO |
| M9-05 | 手动备份与恢复 runbook | `POST /system/backup` 可用；文档含恢复步骤与演练记录 | M9-04 | S | TODO |
| M9-06 | 清理任务（会话/幂等键/日志轮转） | 过期数据被清理；不影响审计 | M2-09 | S | TODO |
| M9-07 | 仪表盘（今日借还、逾期、在架、待补全） | 数字与列表一致；无 N+1；加载 < 300 ms | M4-05 | M | TODO |

**M9 出口**：管理员能查“谁在何时借了哪本书”；备份文件可恢复到新目录并通过健康检查。

---

## M10 加固与发布

**目标**：可交付给非技术管理员长期使用。

| ID | 任务 | 验收标准 | 依赖 | 规模 | 状态 |
| --- | --- | --- | --- | --- | --- |
| M10-01 | 5 万数据性能基准与优化 | 搜索/借出/导入达到预算；记录查询计划 | M6-06 | M | DOING（已扩到 100 万册并完成 read ramp；写/导入/导出未测） |
| M10-02 | 安全自查（OWASP 清单） | CSRF/越权/注入/上传/日志逐项通过；问题修复 | M2..M9 | M | TODO |
| M10-03 | E2E 套件（4 条主流程） | CI 可跑；失败可定位；数据隔离 | M9 | L | TODO |
| M10-04 | 无障碍与响应式检查 | 键盘可完成借还；对比度；移动端 360 px 无横向滚动 | M5 | M | TODO |
| M10-05 | 错误/空状态全面复查 | 每个页面三态齐全；文案可操作 | M3..M9 | S | TODO |
| M10-06 | macOS 部署文档与 launchd（可选） | 按文档可开机自启；日志位置明确 | M9 | S | TODO |
| M10-07 | 发布清单与版本号策略 | 备份→迁移→冒烟→回滚步骤明确；CHANGELOG | M10-02 | S | TODO |
| M10-08 | 备份恢复演练签字 | 真恢复一次；记录耗时与数据校验结果 | M9-05 | S | TODO |
| M10-09 | 单文件发行包 + 运行期证书（`scripts/publish.ps1`、`scripts/publish.sh`） | 一条命令产出单文件可执行程序 + zip（Windows `.exe`，macOS/Linux 无后缀）；**无参数即启动 serve**；空目录释放 config/前端并建库；首次启动自动生成 P-256 CA + 服务器证书 + iOS 描述文件；改 `public_host`/换 IP 重启后自动用原 CA 重签；`auto_generate=false` 时完全交给外部证书；首次启动自动建 `admin`；自检用初始口令真实登录、HTTPS 可用；升级不覆盖已有配置/数据 | M2, M5-08 | M | DONE |
| M10-10 | Windows 入站防火墙规则（启动即管理员） | release exe 由 build.rs 嵌入 `requireAdministrator` 清单，双击时系统弹一次 UAC、进程从头是管理员，`ensure` 直接调 `netsh`（add/set 幂等，只解析退出码）；端口/profile 未变且规则仍在时用 `<data.dir>/firewall-applied.txt` 跳过；失败只 WARN + 可复制命令，不阻断启动；**已删除**运行期提权/nonce/等待校验与 `firewall-apply` 子命令；debug 构建不带清单（开发与打包自检不受影响）；Linux/macOS 不编译该能力 | M10-09 | M | DONE |
| M10-11 | IPv4 + IPv6 双栈监听与地址展示 | 默认同时监听 `0.0.0.0` 与 `::`（HTTP/HTTPS 各两个）；两族地址都能打开管理端/手机端；某族监听失败只告警不阻断；证书 SAN 同时含 IPv4 与 IPv6 及 `::1`；终端打印两族 URL + 监听列表；`address_family`（默认 `ipv6`）决定二维码/主地址；只绑回环时 IPv6 收窄为 `::1` | M10-09 | M | DONE |
| M10-12 | 单端口同源（管理端 / 手机端按路径区分） | 只监听一个端口：/ 管理端、/m/ 手机端、/setup 证书页、/api/v1 接口同源；端口由实际是否启用 HTTPS 决定（firewall::web_port() 单一实现，监听/URL/二维码/防火墙共用）；默认 HTTPS 8443，cookie_secure 默认 true；/setup 提示自签证书先点继续；publish 自检覆盖 4 条路径 | M10-11 | M | DONE |
| M10-13 | 代码质量门禁整改（AGENTS §19） | 后端 Rust 源码已满足文件 ≤500 行、函数 ≤50 行、行宽 ≤120、参数 ≤5；`cargo clippy -D warnings`/61 个 Rust 测试通过。前端剩余：`CatalogPanel.tsx`（约 1105 行/单组件）、`mobile App.tsx`（约 601 行/单组件）待拆分为 hooks + 子组件；前端魔法数字与圈复杂度仍需继续清理。 | M10-12 | L | DOING |
| M10-14 | SQLite 访问模块 `elib-db` | 唯一 pool/迁移入口；全部 SQLite Repository 迁入；server/mcp 共用；infra/api/app 无 sqlx；61 个测试/clippy 通过 | M10-13 | M | DONE |

**M10 出口**：管理员可在 30 分钟内完成安装、建账号、导入、打印标签、借还、备份。

---

### M11 运行时演进（单程序 / 固定线程 / Agent + FSM）

**目标**：按 [docs/RUNTIME_ARCHITECTURE.md](docs/RUNTIME_ARCHITECTURE.md) 从同步 handler 模型迁移到单程序固定线程运行时。**当前处于设计阶段，尚未实现。**

| ID | 任务 | 验收标准 | 依赖 | 规模 | 状态 |
| --- | --- | --- | --- | --- | --- |
| M11-01 | Job/FSM 契约与新 crate 骨架 | `elib-jobs`、`elib-runtime`、`elib-agents` 编译；FSM 表驱动测试通过；不改现有行为 | M10-13 | L | DONE |
| M11-02 | 固定线程 RuntimeBuilder | 显式 worker_threads/blocking 上限；启动日志与 metrics 可验证；无自动扩缩容 | M11-01 | M | DONE（自定义 Runtime + blocking 预创建） |
| M11-03 | 内存 JobScheduler + 优先级队列 | 内存 job/effect 状态、priority、完成 LRU；重启 `JOB_LOST`；无 jobs 表/lease | M11-02 | L | DONE（完成 LRU 128） |
| M11-04 | 单写协调器 | 所有写经一个有界队列；并发下无 database is locked；读走只读池 | M11-03 | L | DONE（DbActor 双优先级队列） |
| M11-05 | ExportAgent（首个 FSM） | 导出异步 202；可取消；SSE 进度；重启丢失可重提；文件校验 | M11-03/04 | L | DONE（单步 FSM） |
| M11-06 | AcquisitionAgent | 采编 FSM；同 ISBN 资源锁；Provider 失败重试；兼容旧接口 | M11-05 | L | TODO |
| M11-07 | Import/Maintenance Agent | 5 万行分批恢复；备份/清理；取消 | M11-06 | L | TODO |
| M11-08 | 单二进制 `elib` + MCP HTTP | serve/admin 子命令；MCP 通过 `/mcp` HTTP 提供；不再有独立 mcp 二进制 | M11-02 | M | DOING（MCP 已并入 `/mcp`；`elib` 子命令合并仍待做） |
| M11-23 | 移除 stdio MCP / 增加 HTTP 端点 | `/mcp` POST/GET/DELETE；Bearer token；JSON/SSE；工具边界保持；删除 `elib-mcp` bin/main | M11-08 | M | DONE（HTTPS 复用 8443；4 个 HTTP 单测通过） |
| M11-09 | Immediate Agent 模式 | 借出/归还/保留注册为同一 Agent（ExecutionMode::Immediate）；复用 FSM/effect；不持久化 job；p95 不高于当前同步路径预算 | M11-04 | M | DONE（API 已走 AgentPlatform::execute_immediate） |
| M11-10 | DbService actor 与事务句柄 | typed DbCommand/oneshot；单写 lane；读池；事务只在 effect/Command 内；生命周期 FSM；背压/取消 | M11-04 | L | DONE（DbActor + 闭包事务） |
| M11-11 | Job 事件 SSE + MCP progress | 内存事件环形缓冲；SSE 心跳/终态；重启 404；MCP progress；工具最长 300s，超时返回 job_id 不自动取消；无轮询 | M11-03 | L | DOING（HTTP SSE/连接上限已通；MCP 长工具已有 progress；尚无 MCP Job 工具） |
| M11-12 | 运行时加固：单实例锁/Immediate 闸门/命令幂等 | 单实例 `data/elib.lock`；独立 Immediate Worker/最大并发；强制 Idempotency-Key；DbWriter Immediate 优先 | M11-04 | L | DONE（锁/闸门/幂等/actor 优先级） |
| M11-13 | 内存 Job 所有权与并发安全 | Mutex/mpsc claim 唯一；Worker panic 重入队；进程崩溃全部丢失；无 lease/fencing | M11-03 | M | TODO |
| M11-14 | DbTransaction 闭包接口与 Repository 改造 | write_transaction 闭包；Transactional/External effect；Repository 接事务；禁止事务逃逸/外部 I/O | M11-10 | L | DONE（全部写 Repository 已走 actor 事务） |
| M11-15 | MCP service token / SSE ACL | 专用 principal；job 可见性；进程内 Last-Event-ID；重启 404；连接限制 | M11-11 | L | DONE（MCP HTTP/token、SSE ACL/连接上限/Last-Event-ID 已完成） |
| M11-16 | Immediate 命令幂等 Phase 1（SQLite） | command_idempotency 同事务写业务+记录；同 key 重放；409 冲突；TTL；无 write-behind | M11-12 | L | DONE（借出/归还/保留/释放） |
| M11-17 | command_idempotency Phase 2（缓存，后续 Backlog） | 内存 LRU + singleflight；SQLite write-through；先 commit 后写缓存；命中重放；当前版本不做 | M11-16 | M | BACKLOG |
| M11-18 | Go 性能压测套件 | 读/写/导出/混合并发；延迟分位与错误分类；journalctl 日志；报告与优化方案 | M11-15 | M | DONE（`tools/loadtest`；小数据集基线） |
| M11-19 | 百万册递增并发压测 | 1,000,000 册；逐级提高并发；记录错误、延迟、池等待；给出过载保护方案 | M11-18 | M | DONE（16→8192 并发；8192 出现 16,004 次 5s 超时） |
| M11-20 | 流控方案设计 | 分层准入、路由预算、错误语义、配置、指标、分阶段实施 | M11-19 | M | DONE（`docs/FLOW_CONTROL_DESIGN.md`；实施待确认） |
| M11-21 | 流控 Phase 1 实施 | read/global/IP/user 信号量；读快速 429；超时 503；health/ready 旁路；flow 指标 | M11-20 | M | DONE（64 并发 0 错误；128 并发 429；QPS/Provider/Job/SSE 用户限额待补） |
| M11-22 | 流控 Phase 2/3 实施 | QPS/登录/MCP/SSE/导出挂起；Provider 并发/超时/熔断；自适应读预算 | M11-21 | M | DONE（91 测试；adapt 默认关闭；DB acquire timeout 待补） |

**M11 出口**：固定线程/Worker 可观测；长任务崩溃可恢复；队列有界；单程序三子命令可用。

# Backlog（v1 之外，按优先级）

### P1 — 下一个版本优先

| ID | 需求 | 说明 | 前置 |
| --- | --- | --- | --- |
| B-01 | 读者账号与自助借还 | 成员登录查在借/续借；需 `reader` 角色与授权模型 | ADR-012 |
| B-02 | 预约/排队 | 热门书预约，归还时提示；续借受预约限制 | 流通稳定 |
| B-03 | 统计报表 | 借阅排行、分类分布、月度流通、导出 Excel | 审计/查询层 |
| B-04 | 通知 | 到期前提醒（站内/邮件）；不做短信 | 读者账号 |
| B-05 | 手机盘点 | 复用盘点 API + 手机扫码会话 | M7, M5 |

### P2 — 有明显价值但非必须

| ID | 需求 | 说明 |
| --- | --- | --- |
| B-06 | 罚款/押金/赔偿 | 需要账务与规则引擎，金额精度要求高 |
| B-07 | 热敏标签打印机 | 需具体型号与指令集；A4 打印已可替代 |
| B-08 | Tauri 桌面壳 | 双击启动、自动更新；需签名/公证 |
| B-09 | 多分馆/调拨 | 位置层级、跨馆借还、权限范围 |
| B-10 | MARC / 标准书目导入导出 | 与图书馆生态对接 |
| B-11 | 封面图片上传与展示 | 对象存储或本地文件；需备份策略 |
| B-12 | 中图法/索书号辅助 | 分类树与排架号生成 |
| B-13 | 扫码枪专用优化 | 当前键盘模拟已支持；可加前缀过滤/多枪区分 |
| B-14 | 暗色主题 | AntD token 支持，优先级低 |

### P3 — 暂不计划

| ID | 需求 | 原因 |
| --- | --- | --- |
| B-15 | 公网访问/多租户 | 与单机定位冲突，安全成本高 |
| B-16 | 离线优先/PWA 缓存 | 数据一致性复杂；局域网可用性足够 |
| B-17 | OCR 封面识别 | 准确率与成本不成正比 |
| B-18 | 国际化 | 当前单一中文团队 |
| B-19 | 云同步 | 无云端账号体系 |
| B-20 | 微信小程序 | 与移动 Web 重复 |

---

## 已知风险与待确认（不阻塞 M1）

| 项 | 影响任务 | 处理 |
| --- | --- | --- |
| 标签纸规格未确认 | M8 | 默认 64×34/3×8；确认后改模板 |
| 借阅参数未确认 | M4、M9 | 默认值见 DESIGN 第 19 节；设置可改 |
| 5 万补全策略未确认 | M6 | 先实现可暂停 Job；不承诺全量 |
| 手机证书信任接受度 | M5 | 同时实现拍照兜底 |
| ISBN 清单真实格式 | M6 | 解析兼容单列与多列 |
| 备份目标位置 | M9 | 默认数据目录内；建议外置盘 |
