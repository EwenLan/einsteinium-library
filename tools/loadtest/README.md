# Einsteinium Library Go loadtest

用于对 `elib serve` 做并发压力测试，输出 JSON/文本报告，并可收集 systemd 日志。

## 构建

```bash
cd tools/loadtest
GOCACHE="$PWD/../../.gocache" go build -o ../../dist/elib-loadtest-linux-amd64 .
```

交叉编译 Linux：

```bash
GOOS=linux GOARCH=amd64 GOCACHE="$PWD/../../.gocache" \
  go build -o ../../dist/elib-loadtest-linux-amd64 .
```

## 运行

```bash
./dist/elib-loadtest-linux-amd64 \
  -base https://127.0.0.1:8443 \
  -user linlib -password 'Changeme_123' \
  -mode mixed -concurrency 16 -duration 20s -warmup 2s \
  -out /tmp/elib-loadtest \
  -journal-unit elib.service
```

首次可加 `-seed -seed-count 6 -seed-copies 5` 通过 API 准备测试书目。

## 模式

| mode | 行为 |
| --- | --- |
| `read` | health/ready/books/tags/metrics 混合读 |
| `write` | 借出 + 归还，使用独立 Idempotency-Key |
| `export` | 提交导出 Job，SSE 等待终态，再下载产物 |
| `mixed` | 读为主，穿插借还和导出 |

## 输出

- `report.json`：按 endpoint 的成功率、RPS、p50/p95/p99/max、错误分类；
- `summary.txt`：可读摘要；
- `server.log`：本次执行期间的 `journalctl --user -u <unit>`。

## 注意

- 测试会产生借阅/归还/导出 Job，请只在测试库使用；
- `-insecure` 默认开启，用于自签证书；
- 若不希望收集日志，传 `-journal-unit ""`；
- 报告不包含密码/token。
