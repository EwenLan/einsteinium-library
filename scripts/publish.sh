#!/usr/bin/env bash
# 构建并打包 Einsteinium Library 的 macOS / Linux 发行版。
#
# 产物：
#   dist/einsteinium-library-<version>-<platform>-<arch>/einsteinium-library
#   dist/einsteinium-library-<version>-<platform>-<arch>.zip
#   dist/einsteinium-library-<version>-<platform>-<arch>.zip.sha256
#
# 发布版把 config.toml 与两个前端 dist/ 编进单个可执行文件；证书由程序首次启动时
# 自动生成 P-256 CA + 服务器证书。脚本最后会在空目录用发布版可执行文件跑一次自检。

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION=""
SKIP_TESTS=0
SKIP_SMOKE_TEST=0
OUTPUT_DIR=""

if [[ -t 1 ]]; then
    C_RESET=$'\033[0m'
    C_CYAN=$'\033[36m'
    C_GREEN=$'\033[32m'
    C_RED=$'\033[31m'
    C_DIM=$'\033[2m'
else
    C_RESET=""
    C_CYAN=""
    C_GREEN=""
    C_RED=""
    C_DIM=""
fi

usage() {
    cat <<'USAGE'
用法: scripts/publish.sh [选项]

  -v, --version <版本>       写入包名的版本号；默认取 Cargo.toml 的 [workspace.package] version
      --skip-tests           跳过 cargo test --workspace
      --skip-smoke-test      跳过打包后的启动自检
  -o, --output-dir <目录>    产物目录；默认 <仓库>/dist
  -h, --help                 显示帮助

示例:
  ./scripts/publish.sh
  ./scripts/publish.sh --version 0.2.0
  ./scripts/publish.sh --skip-tests --skip-smoke-test
USAGE
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        -v|--version)
            [[ $# -ge 2 ]] || { echo "缺少 --version 的值" >&2; exit 2; }
            VERSION="$2"
            shift 2
            ;;
        --skip-tests)
            SKIP_TESTS=1
            shift
            ;;
        --skip-smoke-test)
            SKIP_SMOKE_TEST=1
            shift
            ;;
        -o|--output-dir)
            [[ $# -ge 2 ]] || { echo "缺少 --output-dir 的值" >&2; exit 2; }
            OUTPUT_DIR="$2"
            shift 2
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        --)
            shift
            ;;
        *)
            echo "未知参数: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

step() { printf '\n%s==> %s%s\n' "$C_CYAN" "$1" "$C_RESET"; }
ok()   { printf '    %s%s%s\n' "$C_GREEN" "$1" "$C_RESET"; }
note() { printf '    %s%s%s\n' "$C_DIM" "$1" "$C_RESET"; }
die()  { printf '\n%s错误: %s%s\n' "$C_RED" "$1" "$C_RESET" >&2; exit 1; }

assert_tool() {
    local name="$1"
    command -v "$name" >/dev/null 2>&1 || die "未找到命令 $name，请先安装并加入 PATH。"
    ok "$name -> $(command -v "$name")"
}

workspace_version() {
    awk '
        /^\[workspace\.package\]/ { found = 1; next }
        found && /^\[/ { exit }
        found && /^[[:space:]]*version[[:space:]]*=/ {
            sub(/^[^"]*"/, "")
            sub(/".*$/, "")
            print
            exit
        }
    ' "$ROOT/Cargo.toml"
}

free_port() {
    node -e '
        const net = require("net");
        const server = net.createServer();
        server.listen(0, "127.0.0.1", () => {
            process.stdout.write(String(server.address().port));
            server.close();
        });
    '
}

sha256_file() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{print $1}'
    else
        die "需要 sha256sum 或 shasum 来计算 SHA256。"
    fi
}

[[ -f "$ROOT/Cargo.toml" ]] || die "看起来不是仓库根目录: $ROOT"
[[ -n "${OUTPUT_DIR:-}" ]] || OUTPUT_DIR="$ROOT/dist"
mkdir -p "$OUTPUT_DIR"
OUTPUT_DIR="$(cd "$OUTPUT_DIR" && pwd)"

[[ -n "$VERSION" ]] || VERSION="$(workspace_version)"
[[ -n "$VERSION" ]] || die "无法从 Cargo.toml 读取 [workspace.package] version"

case "$(uname -s)" in
    Darwin) PLATFORM="macos" ;;
    Linux)  PLATFORM="linux" ;;
    *) die "只支持 macOS 和 Linux；当前系统: $(uname -s)" ;;
esac

case "$(uname -m)" in
    x86_64|amd64) ARCH="x64" ;;
    arm64|aarch64) ARCH="arm64" ;;
    *) die "不支持的架构: $(uname -m)" ;;
esac

PACKAGE_NAME="einsteinium-library-${VERSION}-${PLATFORM}-${ARCH}"
PACKAGE_DIR="$OUTPUT_DIR/$PACKAGE_NAME"
ZIP_PATH="$OUTPUT_DIR/$PACKAGE_NAME.zip"
STAGE="$OUTPUT_DIR/.embed-root"

printf '  %sEinsteinium Library · 发行打包%s\n' "$C_GREEN" "$C_RESET"
note "仓库:       $ROOT"
note "版本:       $VERSION ($PLATFORM-$ARCH)"
note "产物目录:   $OUTPUT_DIR"

# ---------------------------------------------------------------------------
# 1. 前置检查
# ---------------------------------------------------------------------------
step "检查构建工具链"
for tool in cargo pnpm node zip curl; do
    assert_tool "$tool"
done

# ---------------------------------------------------------------------------
# 2. 构建前端（会被编进可执行文件）
# ---------------------------------------------------------------------------
step "构建前端（admin + mobile）"
BUILD_TMP="$ROOT/.tmp/build"
mkdir -p "$BUILD_TMP"
TMPDIR="$BUILD_TMP" pnpm build:web
rm -rf "$BUILD_TMP"

for index in "$ROOT/apps/admin-web/dist/index.html" "$ROOT/apps/mobile-web/dist/index.html"; do
    [[ -f "$index" ]] || die "前端产物缺失: $index"
    ok "$(basename "$(dirname "$(dirname "$index")")")/dist/index.html ($(wc -c <"$index") 字节)"
done

# ---------------------------------------------------------------------------
# 3. 全量测试
# ---------------------------------------------------------------------------
if [[ "$SKIP_TESTS" -eq 1 ]]; then
    step "跳过 cargo test（--skip-tests）"
else
    step "运行 cargo test --workspace"
    cargo test --workspace
    ok "测试通过"
fi

# ---------------------------------------------------------------------------
# 4. 组装嵌入根并编译 release
# ---------------------------------------------------------------------------
step "编译 release（内嵌 config.toml / 前端资源）"
rm -rf "$STAGE"
mkdir -p "$STAGE/apps/admin-web/dist" "$STAGE/apps/mobile-web/dist"

# 发行版配置：清空开发机的代理与 Google API key，其余保持与仓库配置一致。
sed -E \
    -e 's/^(proxy_url[[:space:]]*=).*/\1 ""/' \
    -e 's/^(google_api_key[[:space:]]*=).*/\1 ""/' \
    "$ROOT/config.toml" >"$STAGE/config.toml"

for app in admin-web mobile-web; do
    cp -R "$ROOT/apps/$app/dist/." "$STAGE/apps/$app/dist/"
done
note "嵌入根: $STAGE"
note "配置: proxy_url 已清空；文件 $(find "$STAGE" -type f | wc -l | tr -d ' ') 个（config + 前端，证书运行期生成）"

ELIB_EMBED_ROOT="$STAGE" cargo build --release -p elib-server
BUILT_BIN="$ROOT/target/release/elib-server"
[[ -x "$BUILT_BIN" ]] || die "找不到编译产物: $BUILT_BIN"
ok "编译完成: $(basename "$BUILT_BIN") ($(du -h "$BUILT_BIN" | awk '{print $1}'))"

# ---------------------------------------------------------------------------
# 5. 打包
# ---------------------------------------------------------------------------
step "打包发行目录与 zip"
if [[ -e "$PACKAGE_DIR" ]]; then
    rm -rf "$PACKAGE_DIR" 2>/dev/null || die "无法清理旧发行目录 $PACKAGE_DIR；请先关闭从该目录运行的程序。"
fi
mkdir -p "$PACKAGE_DIR"

PACKAGE_BIN="$PACKAGE_DIR/einsteinium-library"
cp "$BUILT_BIN" "$PACKAGE_BIN"
chmod +x "$PACKAGE_BIN"

README_PATH="$PACKAGE_DIR/启动说明.txt"
cat >"$README_PATH" <<README
Einsteinium Library $VERSION ($PLATFORM-$ARCH)
================================================

一、启动
  1. 把 einsteinium-library 放到要当服务器的机器上，赋予执行权限：
       chmod +x einsteinium-library
     然后直接运行（不需要任何参数）：
       ./einsteinium-library
     命令行等价写法：
       ./einsteinium-library serve
  2. 首次运行会在“运行目录”自动准备：
       config.toml（内置默认值，之后可改）
       certs/ 下的 P-256 自签 CA、服务器证书与 iOS 描述文件
       apps/admin-web/dist/ 与 apps/mobile-web/dist/（内置前端）
       data/elib.db（SQLite，自动创建并迁移）
  3. 浏览器打开终端里打印的管理端地址（终端会同时给 IPv4 与 IPv6 两行）：
       https://<本机IP>:8443/   或   https://[<本机IPv6>]:8443/
     管理端、手机端、证书安装页共用同一个端口，只按路径区分：
       /       管理端
       /m/     手机端扫码页
       /setup  手机安装 CA 证书
     默认二维码按 IPv6 显示；想改成 IPv4 就把 config.toml 里的
     [server].address_family 改成 "ipv4"（两种地址都能访问，证书 SAN 同时包含两族）。

二、首次登录（自动创建，务必立即改密码）
  用户名: admin
  初始密码: Changeme_123
  登录后点右上角账号菜单修改密码；也可以用命令行：
       ./einsteinium-library admin reset-password --username admin

三、手机扫码端（需要 HTTPS）
  1. 手机与服务器连同一个 Wi-Fi。
  2. 手机浏览器打开 https://<局域网IP>:8443/setup
     （自签证书会提示不安全，先选择“继续访问”，装好 CA 后就不再提示）
     - iOS：下载“iOS 安装描述文件”，安装后到 设置 → 通用 → 关于本机 → 证书信任设置 中启用完全信任。
     - Android：下载 CA 证书，在 设置 → 安全 → 加密与凭据 → 安装 CA 证书 中导入。
  3. 再打开 https://<局域网IP>:8443/m/ ，即可实时扫码。
     装不了证书也可以继续用“拍照识别”或手工输入 ISBN。

四、macOS / Linux 注意事项
  - macOS 首次运行可能询问“是否允许接受传入网络连接”，请选择允许；否则手机无法访问。
  - 如果从网络下载后被 macOS 隔离，可执行：
       xattr -dr com.apple.quarantine einsteinium-library
  - 如果放在只读目录、或当前目录不可写，程序会尝试使用用户数据目录：
       \$XDG_DATA_HOME/einsteinium-library 或 ~/.local/share/einsteinium-library
    也可以显式指定：
       ELIB_HOME=/path/to/runtime ./einsteinium-library
  - 本脚本生成的发行版不管理防火墙；Linux 上若手机无法访问，请放行 8443/tcp。

五、常用调整（config.toml）
  - 手机该用哪个地址：改 [server].public_host 填局域网 IP；留空 = 自动探测本机 IP。
    它同时决定证书里写入的地址、二维码与 /setup 页里的 URL。
  - 换网络 / IP 变了：只要 [tls].regenerate_on_ip_change = true（默认），
    重启程序会自动用原 CA 重签服务器证书，手机不用重新装证书。
  - 想用外部 CA 签发的证书：[tls].auto_generate = false，并把证书放到
    [server].cert_path / key_path 指定的位置（此时程序不生成、不探测、不重签）。
  - 改端口 / 关 HTTPS / 加代理：直接编辑 config.toml，重启程序。
  - 指定运行目录：设置环境变量 ELIB_HOME=<目录>。

六、升级与恢复
  - 升级：直接替换 einsteinium-library。已存在的 config.toml / certs / data / apps 不会被覆盖。
  - 证书坏了或想换一套：删掉 certs/ 目录后重新启动（会生成新 CA，手机需重新安装描述文件）。
  - 前端资源被改坏：删掉 apps/ 目录后重新启动即可恢复内置版本。

七、数据与备份
  - 数据库：<运行目录>/data/elib.db（另有 -wal / -shm，备份时请一并复制或先停止程序）。
  - 证书私钥（certs/elib-ca.key 等）只应该留在服务器本机；不要随备份外传。
README

packed=()
while IFS= read -r item; do
    packed+=("$item")
done < <(find "$PACKAGE_DIR" -maxdepth 1 -mindepth 1 -exec basename {} \; | sort)
expected=("einsteinium-library" "启动说明.txt")
for item in "${packed[@]}"; do
    found=0
    for allowed in "${expected[@]}"; do
        [[ "$item" == "$allowed" ]] && found=1
    done
    [[ "$found" -eq 1 ]] || die "发行目录里有非预期内容: $item。请清理后重试。"
done

( cd "$PACKAGE_DIR" && zip -q -r "$ZIP_PATH" . )
ZIP_HASH="$(sha256_file "$ZIP_PATH")"
printf '%s  %s\n' "$ZIP_HASH" "$(basename "$ZIP_PATH")" >"$ZIP_PATH.sha256"
ok "$ZIP_PATH ($(du -h "$ZIP_PATH" | awk '{print $1}'))"
ok "SHA256: $ZIP_HASH"

# ---------------------------------------------------------------------------
# 6. 打包自检：空目录运行发布版，验证资源释放 + 首次建号 + 真实登录
# ---------------------------------------------------------------------------
if [[ "$SKIP_SMOKE_TEST" -eq 1 ]]; then
    step "跳过打包自检（--skip-smoke-test）"
else
    step "打包自检（空目录运行、首次建号、admin 登录）"
    SMOKE_DIR="$OUTPUT_DIR/smoke-test"
    SMOKE_PID=""
    KEEP_SMOKE=1
    cleanup_smoke() {
        if [[ -n "$SMOKE_PID" ]] && kill -0 "$SMOKE_PID" 2>/dev/null; then
            kill "$SMOKE_PID" 2>/dev/null || true
            wait "$SMOKE_PID" 2>/dev/null || true
        fi
        if [[ "$KEEP_SMOKE" -eq 0 ]]; then
            rm -rf "$SMOKE_DIR"
        fi
    }
    trap cleanup_smoke EXIT

    rm -rf "$SMOKE_DIR"
    mkdir -p "$SMOKE_DIR"
    cp "$PACKAGE_BIN" "$SMOKE_DIR/einsteinium-library"
    chmod +x "$SMOKE_DIR/einsteinium-library"

    WEB_PORT="$(free_port)"
    SPARE_PORT="$(free_port)"
    while [[ "$SPARE_PORT" == "$WEB_PORT" ]]; do
        SPARE_PORT="$(free_port)"
    done

    sed -E \
        -e "s/^(https_port[[:space:]]*=).*/\\1 $WEB_PORT/" \
        -e "s/^(http_port[[:space:]]*=).*/\\1 $SPARE_PORT/" \
        -e 's/^(bind[[:space:]]*=).*/\1 "127.0.0.1"/' \
        -e 's/^(bind_ipv6[[:space:]]*=).*/\1 ""/' \
        -e 's/^(public_host[[:space:]]*=).*/\1 "127.0.0.1"/' \
        -e 's/^(address_family[[:space:]]*=).*/\1 "ipv4"/' \
        -e 's/^(manage_firewall[[:space:]]*=).*/\1 false/' \
        "$ROOT/config.toml" >"$SMOKE_DIR/config.toml"

    (
        cd "$SMOKE_DIR"
        exec ./einsteinium-library >server.stdout.log 2>server.stderr.log
    ) &
    SMOKE_PID=$!

    ready=0
    deadline=$((SECONDS + 45))
    while [[ "$SECONDS" -lt "$deadline" ]]; do
        if ! kill -0 "$SMOKE_PID" 2>/dev/null; then
            break
        fi
        if curl -kfsS --max-time 2 "https://127.0.0.1:$WEB_PORT/api/v1/health" >/dev/null 2>&1; then
            ready=1
            break
        fi
        sleep 1
    done

    if [[ "$ready" -ne 1 ]]; then
        KEEP_SMOKE=1
        echo "服务在 45 秒内没有就绪（端口 $WEB_PORT）。" >&2
        echo "--- stdout ---" >&2
        tail -30 "$SMOKE_DIR/server.stdout.log" >&2 2>/dev/null || true
        echo "--- stderr ---" >&2
        tail -30 "$SMOKE_DIR/server.stderr.log" >&2 2>/dev/null || true
        die "打包自检失败；现场保留在 $SMOKE_DIR"
    fi
    ok "服务已启动: https://127.0.0.1:$WEB_PORT/（管理端 / 与手机端 /m/ 同端口）"

    LOGIN_BODY='{"username":"admin","password":"Changeme_123"}'
    LOGIN_JSON="$(curl -kfsS --max-time 10 \
        -H 'Content-Type: application/json' \
        -d "$LOGIN_BODY" \
        "https://127.0.0.1:$WEB_PORT/api/v1/auth/login")"
    printf '%s' "$LOGIN_JSON" | grep -q '"username":"admin"' || die "admin / Changeme_123 登录返回异常"
    ok "admin / Changeme_123 登录成功"

    expected=(
        "config.toml"
        "certs/elib-ca.crt"
        "certs/elib-ca.key"
        "certs/elib-cert.pem"
        "certs/elib-key.pem"
        "certs/elib-ca.mobileconfig"
        "apps/admin-web/dist/index.html"
        "apps/mobile-web/dist/index.html"
        "data/elib.db"
    )
    for relative in "${expected[@]}"; do
        [[ -e "$SMOKE_DIR/$relative" ]] || die "缺少运行期生成 / 释放的文件: $relative"
    done
    ok "运行期资源已就绪（${#expected[@]} 项，含自动生成的证书）"

    grep -q "https_port = $WEB_PORT" "$SMOKE_DIR/config.toml" || die "已存在的 config.toml 被内置配置覆盖了"
    ok "已存在的 config.toml 未被覆盖"

    for path in /api/v1/health / /m/ /setup; do
        code="$(curl -k -sS -o /dev/null -w '%{http_code}' --max-time 5 "https://127.0.0.1:$WEB_PORT$path")"
        [[ "$code" == "200" ]] || die "路径 $path 返回 $code"
    done
    ok "单端口 HTTPS 可用：/、/m/、/setup、/api 全在同一端口"

    KEEP_SMOKE=0
    cleanup_smoke
    trap - EXIT
    ok "自检通过"
fi

rm -rf "$STAGE"

# ---------------------------------------------------------------------------
# 7. 汇总
# ---------------------------------------------------------------------------
step "发行包已生成"
echo "  可执行文件: $PACKAGE_BIN"
echo "  压缩包:     $ZIP_PATH"
echo "  SHA256:     $ZIP_HASH"
echo ""
echo "  首次运行会自动创建管理员：admin / Changeme_123（请立即修改）"
echo "  单端口：https://<局域网IP>:8443/ 管理端，/m/ 手机端，/setup 装证书"
echo ""
