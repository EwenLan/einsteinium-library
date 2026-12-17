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

递增并发直到出现错误：

```bash
./dist/elib-loadtest-linux-amd64 -ramp \
  -base https://127.0.0.1:8443 -user linlib -password 'Changeme_123' \
  -mode read -concurrency-list 16,32,64,128,256,512 \
  -stage-duration 10s -warmup 1s -timeout 10s \
  -out /tmp/elib-ramp -journal-unit elib.service
```

`-ramp` 每级输出到 `out/stage-<并发>/`，只要该级出现错误就停止，并在 `out/ramp.json` 写入停止级别。

## 模式

| mode | 行为 |
| --- | --- |
| `read` | health/ready/books/tags/metrics 混合读 |
| `write` | 借出 + 归还，使用独立 Idempotency-Key |
| `export` | 提交导出 Job，SSE 等待终态，再下载产物 |
| `mixed` | 读为主，穿插借还和导出 |

## 百万册种子

```bash
cd tools/loadtest
GOCACHE="$PWD/../../.gocache" go build -o ../../dist/elib-seedcsv-linux-amd64 ./seedcsv
# 服务器上（先停服务并备份）：
/tmp/elib-seedcsv-linux-amd64 -count 999994 > /tmp/seed-books.csv
sqlite3 data/elib.db <<'SQL'
PRAGMA synchronous=OFF;
PRAGMA journal_mode=WAL;
PRAGMA cache_size=-200000;
.import --csv /tmp/seed-books.csv books
INSERT OR IGNORE INTO book_tags(book_id, tag)
SELECT id,
       CASE rowid % 8
         WHEN 0 THEN '文学' WHEN 1 THEN '历史' WHEN 2 THEN '科学' WHEN 3 THEN '计算机'
         WHEN 4 THEN '经济' WHEN 5 THEN '艺术' WHEN 6 THEN '哲学' ELSE '其他'
       END
FROM books WHERE source = 'seed';
ANALYZE;
SQL
```

`seedcsv` 只生成 books 表顺序的 CSV（无表头）；生产/测试库导入前必须先停服务和备份。

## 输出

- `report.json`：按 endpoint 的成功率、RPS、p50/p95/p99/max、错误分类；
- `summary.txt`：可读摘要；
- `server.log`：本次执行期间的 `journalctl --user -u <unit>`；
- `ramp.json`（仅 `-ramp`）：各并发级别结果与停止原因。

## 注意

- 测试会产生借阅/归还/导出 Job，请只在测试库使用；
- `-insecure` 默认开启，用于自签证书；
- 若不希望收集日志，传 `-journal-unit ""`；
- 报告不包含密码/token。
