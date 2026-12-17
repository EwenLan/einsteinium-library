# 性能压测报告（2026-12-15）

> 后续百万册递增并发结果见 [LOADTEST_MILLION.md](LOADTEST_MILLION.md)。

## 1. 结论

本次用 Go 压测套件对 Linux 服务器 `192.168.1.25` 上的 `elib serve` 做了四组压测，实测发现并修复了两个问题：

1. **SSE 事件广播串流**：`/api/v1/jobs/{id}/events` 订阅到的是全局 Job 广播，未按 `job_id` 过滤。客户端收到其他 Job 的 `succeeded` 后会提前下载自己的产物，表现为导出下载偶发 404。已过滤事件，修复后导出 902 个 Job 全部成功。
2. **读路径鉴权查询竞争**：每个鉴权请求执行 session/user/tags 多次 SQLite 读，读连接池原为 5。提升为可配置的 16 后，读压测 RPS 从 **3,258** 提升到 **6,092**，p95 从 **41.35ms** 降到 **3.52ms**（同一 16 并发、15s）。

写路径仍受 SQLite 单写者限制：8 并发借还约 **475 req/s**，borrow/return p95 约 **24ms**；混合 16 并发下 borrow p95 **52.3ms**，略高于 50ms 预算。后续优先加鉴权缓存、请求级指标和 5 万册基准。

## 2. 环境

```text
Linux fedora 7.3.8-200.fc44.x86_64
6 vCPU
15 GiB RAM（可用约 13 GiB）
elib-server release，systemd user unit `elib.service`
监听 0.0.0.0:8443 + [::]:8443（HTTPS 自签）
数据库：SQLite WAL，单实例，DbActor 单写；测试库 6 本书 × 5 册
```

原始环境信息见 `docs/loadtest/environment.txt`。压测程序与服务器在同一台机器运行，排除了 Wi-Fi/WAN 波动；未做 CPU/内存隔离，结果适合作为相对基线，不等同于 5 万册生产容量结论。

## 3. Go 压测套件

代码：[tools/loadtest/](../tools/loadtest/README.md)，仅使用 Go 标准库，无第三方依赖。

模式：

| mode | 行为 |
| --- | --- |
| `read` | health / ready / books / tags / metrics 混合读 |
| `write` | 借出 + 归还，独立 Idempotency-Key |
| `export` | 提交导出 Job → SSE 等待终态 → 下载产物 |
| `mixed` | 读为主，穿插借还和导出 |

套件记录每个 endpoint 的成功率、RPS、p50/p95/p99/max、错误分类；测试结束后可调用 `journalctl --user -u elib.service` 收集服务端日志。报告不包含密码/token。

复现示例：

```bash
cd tools/loadtest
GOCACHE="$PWD/../../.gocache" go build -o ../../dist/elib-loadtest-linux-amd64 .
# 复制到服务器后：
/tmp/elib-loadtest -base https://127.0.0.1:8443 \
  -user linlib -password 'Changeme_123' \
  -mode read -concurrency 16 -duration 15s -warmup 2s \
  -out /tmp/load-read -journal-unit elib.service
```

## 4. 结果

### 4.1 读压测（16 并发，15s）

| 指标 | 优化前（连接池 5） | 优化后（连接池 16） |
| --- | ---: | ---: |
| 请求数 | 49,335 | 92,130 |
| RPS | 3,257.94 | **6,092.04** |
| 错误 | 0 | 0 |
| p50 | 1.19ms | 0.82ms |
| p95 | 41.35ms | **3.52ms** |
| p99 | 42.88ms | 41.71ms |
| max | 45.20ms | 45.81ms |

优化后按 endpoint：

| endpoint | RPS | p50 | p95 | p99 |
| --- | ---: | ---: | ---: | ---: |
| `/api/v1/health` | 1,218 | 0.29ms | 0.74ms | 40.53ms |
| `/api/v1/ready` | 1,218 | 0.46ms | 1.06ms | 40.87ms |
| `/api/v1/books?limit=20` | 1,218 | 2.26ms | 41.42ms | 42.88ms |
| `/api/v1/tags` | 1,218 | 1.07ms | 2.76ms | 41.55ms |
| `/api/v1/metrics` | 1,218 | 0.90ms | 2.25ms | 41.41ms |

原始数据：`docs/loadtest/read-before-pool/`、`docs/loadtest/read/`。回归测试：`crates/api/src/jobs.rs` 的 SSE job 过滤单测，以及 `tools/loadtest` 的 export 场景。

### 4.2 写压测（8 并发，15s）

| 指标 | 结果 |
| --- | ---: |
| 总请求数（borrow+return） | 7,160 |
| RPS | 474.61 |
| 错误 | 0 |
| p50 | 16.00ms |
| p95 | 23.94ms |
| p99 | 24.13ms |
| borrow RPS | 237.31 |
| return RPS | 237.31 |

数据：`docs/loadtest/write/`。写路径吞吐几乎由 SQLite 单写者饱和决定；连接池从 5 提到 16 对写吞吐基本无变化（属预期）。

### 4.3 导出 Job（8 并发，5s）

| 指标 | 修复前 | 修复后 |
| --- | ---: | ---: |
| 并发 | 4 | 8 |
| 时长 | 10s | 5s |
| Job 数 | 951 | 902 |
| 下载失败 | **21 个 Job**（e2e/download 指标重复计数，总错误记录 42） | **0** |
| 错误率（按 Job） | 约 2.2% | 0% |
| 提交 p50 | 0.52ms | 0.89ms |
| SSE 等待 p50 | 40.73ms | 40.85ms |
| 产物下载 p50 | 0.67ms | 0.85ms |
| 端到端 p50 / p95 | 42.06 / 43.16ms | 42.92 / 82.51ms |

修复后 5s 内完成 902 个导出 Job，其中约 179 Job/s；8 并发下端到端 p95 82.5ms，说明批量 Worker 与内存 LRU 可支撑当前小数据集导出负载。原始数据：`docs/loadtest/export-before-fix/`、`docs/loadtest/export/`。

> 修复后 `config.toml` 的 `completed_job_limit` 保持 128；没有依赖放大缓存掩盖 bug，SSE 修复本身使下载失败归零。

### 4.4 混合压测（16 并发，15s）

| 指标 | 结果 |
| --- | ---: |
| 总请求数 | 28,068 |
| RPS | 1,861.51 |
| 错误 | 0 |
| p50 / p95 / p99 | 0.90 / 43.77 / 50.37ms |
| borrow | 1,330 次，p50 43.47ms，p95 **52.30ms** |
| return | 1,330 次，p50 43.25ms，p95 51.76ms |
| export e2e | 662 个，p50 42.73ms，p95 45.20ms |

数据：`docs/loadtest/mixed/`。混合场景下 borrow p95 略超 50ms 预算，读登录态查询和单写事务排队叠加是主要嫌疑。

## 5. 日志与异常

- `read`/`write` 的 `server.log` 为 `-- No entries --`：服务端目前没有请求级访问日志，测试期间也没有错误；这是可观测性缺口，不代表没有请求。
- `export`/`mixed` 的日志包含 Job 提交记录；SSE 修复后未再出现“下载时产物不存在”警告。
- 修复前日志和报告保留了 21 个 Job 的 `HTTP 404: 任务尚未完成或文件已随重启丢失`（download/e2e 指标各计一次），用于对照。
- 日志采集命令内置在 Go 套件：`journalctl --user -u elib.service --since <start>`。

## 6. 优化方案

### 已完成（P0）

- **SSE 按 Job 过滤**：`elib-api` 的 SSE 流只转发 `event.job_id == id` 的事件；修复导出下载竞态。
- **读连接池配置化**：`[data].max_connections`，默认 16（原 5）；`DbActor` 仍独占写路径。
- **回到 128 LRU**：确认 404 根因不是缓存淘汰后，撤销临时调大的 `completed_job_limit`，避免 5 万册导出产物占用过量内存。

### 下一步（P1）

1. **鉴权缓存**：`AuthService::authenticate` 每请求执行 session + user + tags 多次 DB 读；增加短 TTL（建议 5–30s）会话/用户缓存，并在 logout、改密码、改标签、禁用用户时显式失效。目标：降低读 p99 和混合场景 borrow 排队。
2. **请求级指标**：`/api/v1/metrics` 目前只有 JobStats。增加：
   - HTTP 按路由 latency histogram / 错误计数；
   - DbActor 队列长度、等待时间、事务耗时；
   - SQLite pool 使用量；
   - SSE 连接数、重放命中、事件过滤计数。
3. **访问日志**：对每个请求记录 request_id、method、path、status、latency、actor（脱敏），否则压测日志无法定位 p99。
4. **5 万册基准**：当前只有 6 本书，`books` 查询和导出产物不能代表 5 万册。按 M6-06 生成 5 万种子数据后复跑，重点观察搜索、列表分页、导出 Job 内存与时长。
5. **写路径目标**：混合场景 borrow p95 已接近/超过 50ms。先做鉴权缓存和请求指标，再评估：
   - 缩短 Idempotency 事务内的查询/写入；
   - SQLite `synchronous`/WAL checkpoint 策略；
   - 是否接受单机写吞吐上限。SQLite 单写者不支持靠增加 Worker 提升并发写。
6. **导出保留策略**：LRU 128 是数量上限，建议后续改为“数量 + TTL”双条件；大文件或慢下载客户端不应被新 Job 立即淘汰。

### P2

- 用 `pprof`/`flamegraph` 定位读 p99 约 41ms 的周期性尾部；对比 Go 客户端与 `wrk`/`hey`，区分客户端 HTTP/2 调度和服务端问题；
- 对 5 万册的 `books?limit=20` 检查索引与查询计划；
- 增加前端轮询/管理端压力测试（当前套件只测后端 API）；
- 在 CI 或发布前自动执行短时 smoke loadtest，并设置 p95/错误率门槛。

## 7. 限制

- 未生成 5 万册数据，不满足 AGENTS 的 M10-01 完整容量基准；本次是开发机/服务器上的小数据集回归基线。
- 所有测试数据为临时测试书目，借还均已归还；没有执行破坏性删除。
- 远程服务器上的压测账号 `loadmgr` 为临时 `book_manager`，仅用于本测试；随后应删除或改密。
