#Requires -Version 7.0
<#
.SYNOPSIS
    构建并打包 Einsteinium Library 的发行版可执行文件（单文件 exe）。

.DESCRIPTION
    发行版把三类资源编进 exe，运行时（首次）释放到“运行目录”，因此交付物只有一个可执行文件：

      1. 前端：`apps/admin-web/dist`、`apps/mobile-web/dist`（先 pnpm build:web）
      2. 配置：发行版专用 `config.toml`（清空开发机的代理与 Google API key）
      3. 证书：本次发行重新生成的 CA + 服务器证书（`scripts/gen-cert.ps1 -ForceNewCa`）

    打包后再做一次真机无关的自检：把 exe 拷到空目录运行，确认资源释放、SQLite 初始化，
    并用 `admin / Changeme_123` 走一次真实登录接口。任何一步失败都立即中止。

.PARAMETER Version
    写入包名的版本号；默认取 `Cargo.toml` 中 `[workspace.package] version`。

.PARAMETER LanIp
    写入证书 SAN 的局域网 IPv4（手机访问用）。不传则由 gen-cert.ps1 自动探测。

.PARAMETER KeepCa
    复用已有 CA（默认每次发行重新生成 CA；换 CA 后手机需重新安装描述文件）。

.PARAMETER SkipTests
    跳过 `cargo test --workspace`（只建议在已经跑过全量检查时使用）。

.PARAMETER SkipSmokeTest
    跳过打包后的启动自检。

.PARAMETER OutputDir
    产物目录，默认 `<仓库>/dist`。

.EXAMPLE
    pwsh -File scripts/publish.ps1

.EXAMPLE
    pwsh -File scripts/publish.ps1 -LanIp 192.168.1.20 -Version 0.2.0

.EXAMPLE
    pwsh -File scripts/publish.ps1 -KeepCa -SkipTests -SkipSmokeTest
#>
[CmdletBinding()]
param(
    [string]$Version,
    [string]$LanIp,
    [switch]$KeepCa,
    [switch]$SkipTests,
    [switch]$SkipSmokeTest,
    [string]$OutputDir
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# ---------------------------------------------------------------------------
# 工具函数
# ---------------------------------------------------------------------------

function Write-Step {
    param([string]$Message)
    Write-Host ''
    Write-Host "==> $Message" -ForegroundColor Cyan
}

function Write-Ok {
    param([string]$Message)
    Write-Host "    $Message" -ForegroundColor Green
}

function Write-Note {
    param([string]$Message)
    Write-Host "    $Message" -ForegroundColor DarkGray
}

function Assert-Tool {
    param([string]$Name)
    if (-not (Get-Command $Name -ErrorAction SilentlyContinue)) {
        throw "未找到命令 $Name，请先安装并加入 PATH。"
    }
}

function Invoke-Native {
    param(
        [string]$FilePath,
        [string[]]$Arguments,
        [string]$Title
    )

    # pnpm 在这类环境里是 .ps1 包装脚本，不会可靠地设置 $LASTEXITCODE，
    # 因此先用 $? 判断失败，再看退出码（并先清零避免读到上一条命令的退出码）。
    $global:LASTEXITCODE = 0
    & $FilePath @Arguments
    $exitCode = $LASTEXITCODE
    if (-not $?) {
        throw "$Title 失败"
    }
    if ($exitCode -ne 0) {
        throw "$Title 失败（exit $exitCode）"
    }
}

function Get-FreeTcpPort {
    $listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
    $listener.Start()
    try {
        return ([System.Net.IPEndPoint]$listener.LocalEndpoint).Port
    } finally {
        $listener.Stop()
    }
}

function Get-WorkspaceVersion {
    param([string]$CargoToml)

    $content = Get-Content -LiteralPath $CargoToml -Raw
    $match = [regex]::Match($content, '(?ms)\[workspace\.package\].*?^\s*version\s*=\s*"(?<version>[^"]+)"')
    if (-not $match.Success) {
        throw "无法从 $CargoToml 读取 [workspace.package] version"
    }
    return $match.Groups['version'].Value
}

# ---------------------------------------------------------------------------
# 路径与版本
# ---------------------------------------------------------------------------

$root = Split-Path -Parent $PSScriptRoot
if (-not (Test-Path (Join-Path $root 'Cargo.toml'))) {
    throw "看起来不是仓库根目录：$root"
}
if (-not $OutputDir) {
    $OutputDir = Join-Path $root 'dist'
}
$OutputDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDir)

if (-not $Version) {
    $Version = Get-WorkspaceVersion -CargoToml (Join-Path $root 'Cargo.toml')
}

$architecture = switch ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()) {
    'X64' { 'x64' }
    'Arm64' { 'arm64' }
    'X86' { 'x86' }
    default { 'unknown' }
}
$packageName = "einsteinium-library-$Version-$architecture"
$packageDir = Join-Path $OutputDir $packageName
$zipPath = Join-Path $OutputDir "$packageName.zip"

Write-Host '  Einsteinium Library · 发行打包' -ForegroundColor Green
Write-Note "仓库:       $root"
Write-Note "版本:       $Version ($architecture)"
Write-Note "产物目录:   $OutputDir"

# ---------------------------------------------------------------------------
# 1. 前置检查
# ---------------------------------------------------------------------------

Write-Step '检查构建工具链'
foreach ($tool in 'cargo', 'pnpm', 'node') {
    Assert-Tool $tool
    Write-Ok "$tool -> $((Get-Command $tool).Source)"
}

# ---------------------------------------------------------------------------
# 2. 构建前端（会被编进 exe）
# ---------------------------------------------------------------------------

Write-Step '构建前端（admin + mobile）'
# esbuild 会在 %TEMP% 建临时文件再删除；部分 Windows 环境的临时目录 ACL/杀软会拒绝删除，
# 导致 “remove ... Access is denied”。这里把构建临时目录固定到仓库内（.gitignore 已忽略 .tmp/）。
$buildTemp = Join-Path $root '.tmp/build'
New-Item -ItemType Directory -Path $buildTemp -Force | Out-Null
$previousTemp = $env:TEMP
$previousTmp = $env:TMP
$env:TEMP = $buildTemp
$env:TMP = $buildTemp
try {
    Invoke-Native -FilePath 'pnpm' -Arguments @('build:web') -Title 'pnpm build:web'
} finally {
    $env:TEMP = $previousTemp
    $env:TMP = $previousTmp
    Remove-Item -LiteralPath $buildTemp -Recurse -Force -ErrorAction SilentlyContinue
}
$adminIndex = Join-Path $root 'apps/admin-web/dist/index.html'
$mobileIndex = Join-Path $root 'apps/mobile-web/dist/index.html'
foreach ($index in @($adminIndex, $mobileIndex)) {
    if (-not (Test-Path -LiteralPath $index)) {
        throw "前端产物缺失: $index"
    }
    Write-Ok ("{0} ({1:N0} 字节)" -f $index, (Get-Item $index).Length)
}

# ---------------------------------------------------------------------------
# 3. 生成本次发行的证书（会被编进 exe）
# ---------------------------------------------------------------------------

Write-Step '生成本次发行的 TLS 证书'
# 注意：数组 splat 只会按位置传参，'-ForceNewCa' 会被当成位置参数值；
# 这里用哈希表 splat 才能按名称绑定开关参数。
$certParams = @{}
if (-not $KeepCa) {
    $certParams['ForceNewCa'] = $true
}
if ($LanIp) {
    $certParams['LanIp'] = $LanIp
}
& (Join-Path $PSScriptRoot 'gen-cert.ps1') @certParams
$certFiles = 'elib-ca.crt', 'elib-ca.key', 'elib-cert.pem', 'elib-key.pem', 'elib-ca.mobileconfig'
foreach ($name in $certFiles) {
    $path = Join-Path $root "certs/$name"
    if (-not (Test-Path -LiteralPath $path)) {
        throw "证书文件缺失: $path"
    }
}
Write-Ok "证书已就绪（$(($certFiles | ForEach-Object { $_ }) -join ', ')）"

# ---------------------------------------------------------------------------
# 4. 全量测试
# ---------------------------------------------------------------------------

if ($SkipTests) {
    Write-Step '跳过 cargo test（-SkipTests）'
} else {
    Write-Step '运行 cargo test --workspace'
    Invoke-Native -FilePath 'cargo' -Arguments @('test', '--workspace') -Title 'cargo test --workspace'
    Write-Ok '测试通过'
}

# ---------------------------------------------------------------------------
# 5. 组装嵌入根并编译 release
# ---------------------------------------------------------------------------

Write-Step '编译 release（内嵌 config.toml / certs / 前端资源）'
$stage = Join-Path $OutputDir '.embed-root'
if (Test-Path -LiteralPath $stage) {
    Remove-Item -LiteralPath $stage -Recurse -Force
}
New-Item -ItemType Directory -Path $stage -Force | Out-Null

# 发行版配置：清空开发机的代理与 API key，其余保持与仓库配置一致。
$releaseConfig = (Get-Content -LiteralPath (Join-Path $root 'config.toml') -Raw)
$releaseConfig = $releaseConfig -replace '(?m)^proxy_url\s*=.*$', 'proxy_url = ""'
$releaseConfig = $releaseConfig -replace '(?m)^google_api_key\s*=.*$', 'google_api_key = ""'
[System.IO.File]::WriteAllText(
    (Join-Path $stage 'config.toml'),
    $releaseConfig,
    [System.Text.UTF8Encoding]::new($false)
)

Copy-Item -LiteralPath (Join-Path $root 'certs') -Destination (Join-Path $stage 'certs') -Recurse
foreach ($app in 'admin-web', 'mobile-web') {
    $target = Join-Path $stage "apps/$app/dist"
    New-Item -ItemType Directory -Path $target -Force | Out-Null
    Copy-Item -Path (Join-Path $root "apps/$app/dist/*") -Destination $target -Recurse -Force
}
Write-Note "嵌入根: $stage"
Write-Note ("配置: proxy_url 已清空；文件 {0} 个（certs + 前端）" -f ((Get-ChildItem -LiteralPath $stage -Recurse -File).Count))

$previousEmbedRoot = $env:ELIB_EMBED_ROOT
$env:ELIB_EMBED_ROOT = $stage
try {
    Invoke-Native -FilePath 'cargo' -Arguments @('build', '--release', '-p', 'elib-server') -Title 'cargo build --release'
} finally {
    $env:ELIB_EMBED_ROOT = $previousEmbedRoot
}

$builtExe = Join-Path $root 'target/release/elib-server.exe'
if (-not (Test-Path -LiteralPath $builtExe)) {
    # 非 Windows 平台没有 .exe 后缀。
    $builtExe = Join-Path $root 'target/release/elib-server'
}
if (-not (Test-Path -LiteralPath $builtExe)) {
    throw "找不到编译产物: target/release/elib-server"
}
Write-Ok ("编译完成: {0} ({1:N1} MB)" -f (Split-Path -Leaf $builtExe), ((Get-Item $builtExe).Length / 1MB))

# ---------------------------------------------------------------------------
# 6. 打包
# ---------------------------------------------------------------------------

Write-Step '打包发行目录与 zip'
if (Test-Path -LiteralPath $packageDir) {
    Remove-Item -LiteralPath $packageDir -Recurse -Force
}
New-Item -ItemType Directory -Path $packageDir -Force | Out-Null

$packageExe = Join-Path $packageDir 'einsteinium-library.exe'
Copy-Item -LiteralPath $builtExe -Destination $packageExe -Force

$readmePath = Join-Path $packageDir '启动说明.txt'
$readme = @"
Einsteinium Library $Version ($architecture)
================================================

一、启动
  1. 把本目录（或单个 exe）放到要当服务器的电脑上，双击 einsteinium-library.exe，
     或在命令行执行：einsteinium-library.exe serve
  2. 首次运行会在“运行目录”释放内置资源：
       config.toml
       certs\elib-ca.crt / elib-ca.key / elib-cert.pem / elib-key.pem / elib-ca.mobileconfig
       apps\admin-web\dist\ 与 apps\mobile-web\dist\
       data\elib.db（SQLite，自动创建并迁移）
  3. 终端会打印管理端地址：http://127.0.0.1:8787/

二、首次登录（自动创建，务必立即改密码）
  用户名: admin
  初始密码: Changeme_123
  登录后点右上角账号菜单修改密码；也可以用命令行：
       einsteinium-library.exe admin reset-password --username admin

三、手机扫码端（需要 HTTPS）
  1. 手机与电脑连同一个 Wi-Fi。
  2. 手机浏览器打开 http://<局域网IP>:8787/setup
     - iOS：下载“iOS 安装描述文件”，安装后到 设置 → 通用 → 关于本机 → 证书信任设置 中启用完全信任。
     - Android：下载 CA 证书，在 设置 → 安全 → 加密与凭据 → 安装 CA 证书 中导入。
  3. 再打开 https://<局域网IP>:8443/m/ ，即可实时扫码。
     装不了证书也可以继续用“拍照识别”或手工输入 ISBN。

四、常用调整
  - 改端口 / 关 HTTPS / 加代理：编辑运行目录下的 config.toml，重启程序。
  - 指定运行目录：设置环境变量 ELIB_HOME=<目录>。
  - 运行目录不可写（例如放在 Program Files）时，程序自动改用
    %LOCALAPPDATA%\EinsteiniumLibrary，终端会打印实际路径。

五、升级与恢复
  - 升级：直接替换 einsteinium-library.exe。已存在的 config.toml / certs / data 不会被覆盖。
  - 想恢复内置的证书或前端资源：删掉对应的 certs\ 或 apps\ 目录后重新启动。
  - 证书里的局域网 IP 是打包时的值；换网络后手机端 HTTPS 会提示证书不匹配，
    需要在服务器机器上重新生成证书（仓库里的 scripts/gen-cert.ps1 或 gen-cert.sh），
    或用 ELIB_HOME 指向一个用新证书的目录。

六、数据与备份
  - 数据库：<运行目录>\data\elib.db（另有 -wal / -shm，备份时请一并复制或先停止程序）。
  - 证书私钥只应该留在服务器本机；不要随备份外传。
"@
[System.IO.File]::WriteAllText($readmePath, $readme, [System.Text.UTF8Encoding]::new($true))

Compress-Archive -Path (Join-Path $packageDir '*') -DestinationPath $zipPath -Force
$zipHash = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash
[System.IO.File]::WriteAllText(
    "$zipPath.sha256",
    "$zipHash  $([System.IO.Path]::GetFileName($zipPath))`n",
    [System.Text.UTF8Encoding]::new($false)
)
Write-Ok ("{0} ({1:N1} MB)" -f $zipPath, ((Get-Item $zipPath).Length / 1MB))
Write-Ok "SHA256: $zipHash"

# ---------------------------------------------------------------------------
# 7. 打包自检：空目录运行 exe，验证资源释放 + 首次建号 + 真实登录
# ---------------------------------------------------------------------------

$smokeFailure = $null
if ($SkipSmokeTest) {
    Write-Step '跳过打包自检（-SkipSmokeTest）'
} else {
    Write-Step '打包自检（空目录运行、首次建号、admin 登录）'
    $smokeDir = Join-Path $OutputDir 'smoke-test'
    if (Test-Path -LiteralPath $smokeDir) {
        Remove-Item -LiteralPath $smokeDir -Recurse -Force
    }
    New-Item -ItemType Directory -Path $smokeDir -Force | Out-Null
    $smokeExe = Join-Path $smokeDir 'einsteinium-library.exe'
    Copy-Item -LiteralPath $packageExe -Destination $smokeExe -Force

    $httpPort = Get-FreeTcpPort
    $httpsPort = Get-FreeTcpPort
    while ($httpsPort -eq $httpPort) {
        $httpsPort = Get-FreeTcpPort
    }
    $smokeConfig = (Get-Content -LiteralPath (Join-Path $root 'config.toml') -Raw)
    $smokeConfig = $smokeConfig -replace '(?m)^http_port\s*=.*$', "http_port = $httpPort"
    $smokeConfig = $smokeConfig -replace '(?m)^https_port\s*=.*$', "https_port = $httpsPort"
    [System.IO.File]::WriteAllText(
        (Join-Path $smokeDir 'config.toml'),
        $smokeConfig,
        [System.Text.UTF8Encoding]::new($false)
    )

    $stdoutLog = Join-Path $smokeDir 'server.stdout.log'
    $stderrLog = Join-Path $smokeDir 'server.stderr.log'
    $process = Start-Process -FilePath $smokeExe `
        -ArgumentList @('serve', '--config', 'config.toml') `
        -WorkingDirectory $smokeDir `
        -PassThru -WindowStyle Hidden `
        -RedirectStandardOutput $stdoutLog -RedirectStandardError $stderrLog

    try {
        $deadline = (Get-Date).AddSeconds(45)
        $ready = $false
        while ((Get-Date) -lt $deadline) {
            Start-Sleep -Milliseconds 500
            if ($process.HasExited) { break }
            try {
                $health = Invoke-WebRequest "http://127.0.0.1:$httpPort/api/v1/health" -TimeoutSec 2
                if ($health.StatusCode -eq 200) {
                    $ready = $true
                    break
                }
            } catch {
                # 服务还没起来，继续轮询。
            }
        }
        if (-not $ready) {
            $tail = (Get-Content -LiteralPath $stdoutLog -ErrorAction SilentlyContinue | Select-Object -Last 20) -join "`n"
            throw "服务在 45 秒内没有就绪（端口 $httpPort）。输出：`n$tail"
        }
        Write-Ok "服务已启动: http://127.0.0.1:$httpPort/"

        $loginBody = @{ username = 'admin'; password = 'Changeme_123' } | ConvertTo-Json -Compress
        $login = Invoke-RestMethod -Method Post `
            -Uri "http://127.0.0.1:$httpPort/api/v1/auth/login" `
            -ContentType 'application/json' -Body $loginBody -TimeoutSec 10
        if ($login.user.username -ne 'admin') {
            throw "首次登录返回了非预期用户: $($login.user.username)"
        }
        Write-Ok "admin / Changeme_123 登录成功（tags: $($login.user.tags -join ', ')）"

        $expected = @(
            'config.toml',
            'certs/elib-ca.crt',
            'certs/elib-ca.key',
            'certs/elib-cert.pem',
            'certs/elib-key.pem',
            'certs/elib-ca.mobileconfig',
            'apps/admin-web/dist/index.html',
            'apps/mobile-web/dist/index.html',
            'data/elib.db'
        )
        foreach ($relative in $expected) {
            $path = Join-Path $smokeDir $relative
            if (-not (Test-Path -LiteralPath $path)) {
                throw "缺少释放出来的文件: $relative"
            }
        }
        Write-Ok "内置资源已释放（$($expected.Count) 项）"

        if (-not (Select-String -LiteralPath (Join-Path $smokeDir 'config.toml') -Pattern "http_port = $httpPort" -Quiet)) {
            throw '已存在的 config.toml 被内置配置覆盖了'
        }
        Write-Ok '已存在的 config.toml 未被覆盖'

        $httpsUrl = "https://127.0.0.1:$httpsPort/api/v1/health"
        try {
            $httpsHealth = Invoke-WebRequest $httpsUrl -SkipCertificateCheck -TimeoutSec 5
            Write-Ok "HTTPS 可用: $($httpsHealth.StatusCode)（内嵌证书）"
        } catch {
            Write-Note "HTTPS 检查跳过：$($_.Exception.Message)"
        }
    } catch {
        $smokeFailure = $_.Exception.Message
    } finally {
        if (-not $process.HasExited) {
            Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
            $process.WaitForExit(5000) | Out-Null
        }
    }

    if ($smokeFailure) {
        Write-Host "    自检失败，保留现场: $smokeDir" -ForegroundColor Red
        throw "打包自检失败: $smokeFailure"
    }
    Remove-Item -LiteralPath $smokeDir -Recurse -Force
    Write-Ok '自检通过'
}

Remove-Item -LiteralPath $stage -Recurse -Force

# ---------------------------------------------------------------------------
# 8. 汇总
# ---------------------------------------------------------------------------

Write-Step '发行包已生成'
Write-Host "  可执行文件: $packageExe"
Write-Host "  压缩包:     $zipPath"
Write-Host "  SHA256:     $zipHash"
Write-Host ''
Write-Host '  首次运行会自动创建管理员：admin / Changeme_123（请立即修改）'
Write-Host '  手机端：http://<局域网IP>:8787/setup 安装证书 → https://<局域网IP>:8443/m/'
Write-Host ''
