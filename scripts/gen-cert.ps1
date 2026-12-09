#Requires -Version 7.0
<#
.SYNOPSIS
    生成本地演示用 CA 与服务器证书（Windows / PowerShell 版，等价于 scripts/gen-cert.sh）。

.DESCRIPTION
    逻辑与 scripts/gen-cert.sh 一致：
      1. 首次运行生成自签 CA（certs/demo-ca.crt + certs/demo-ca.key，10 年），之后复用；
      2. 每次运行都用当前局域网 IPv4 重新签发服务器证书
         （certs/demo-cert.pem + certs/demo-key.pem，825 天），
         SAN 包含 localhost、127.0.0.1、<主机名>.local、当前局域网 IPv4；
      3. 私钥只允许当前用户读取（等效 chmod 600），证书可读（644）；
      4. 用刚生成的 CA 校验服务器证书（等效 openssl verify）；
      5. 生成 iOS 一键安装描述文件 certs/demo-ca.mobileconfig（CA 证书 DER + Base64）。

    与 .sh 的区别：.sh 依赖 openssl 命令行；本脚本只用 .NET 自带的加密库（RSA + X509），
    Windows 默认环境无需安装 OpenSSL。产出的证书文件名、格式、SAN/EKU/有效期与 .sh 一致，
    config.toml 与 elib-server 无需改动（.sh 的 demo.csr / demo-ca.srl 只是 openssl 中间文件，
    进程内签发不需要，故不生成）。

.PARAMETER LanIp
    手动指定写入 SAN 的局域网 IPv4。不传则自动探测（优先“有默认网关的私有网卡”）。
    手机通过 https://<该 IP>:8443/m/ 访问，因此这里必须是手机能路由到的地址。

.PARAMETER ForceNewCa
    强制重建 CA。注意：已安装并信任旧 CA 的手机需要重新安装描述文件。

.EXAMPLE
    pwsh -File scripts/gen-cert.ps1

.EXAMPLE
    pwsh -File scripts/gen-cert.ps1 -LanIp 192.168.1.29

.EXAMPLE
    pwsh -File scripts/gen-cert.ps1 -ForceNewCa
#>
[CmdletBinding()]
param(
    [string]$LanIp,
    [switch]$ForceNewCa
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# ---------------------------------------------------------------------------
# 通用工具
# ---------------------------------------------------------------------------

function Write-Ok {
    param([string]$Message)
    Write-Host $Message -ForegroundColor Green
}

function Write-Warn {
    param([string]$Message)
    Write-Host $Message -ForegroundColor Yellow
}

function ConvertTo-PemText {
    # 手写 PEM 而不是用 ExportCertificatePem / ExportPkcs8PrivateKeyPem：
    # 后者的换行随平台变化（Windows 上是 CRLF），这里固定 LF，保证与 .sh 产出逐字节一致。
    param(
        [byte[]]$Der,
        [string]$Label
    )

    $base64 = [Convert]::ToBase64String($Der)
    $builder = [System.Text.StringBuilder]::new()
    [void]$builder.Append("-----BEGIN $Label-----`n")
    for ($offset = 0; $offset -lt $base64.Length; $offset += 64) {
        $length = [Math]::Min(64, $base64.Length - $offset)
        [void]$builder.Append($base64.Substring($offset, $length)).Append("`n")
    }
    [void]$builder.Append("-----END $Label-----`n")
    return $builder.ToString()
}

function Write-TextFileNoBom {
    # 证书/私钥绝不能带 BOM：rustls-pemfile 与 openssl 都会把 BOM 当作非法内容而解析失败。
    param(
        [string]$Path,
        [string]$Text
    )

    $utf8NoBom = [System.Text.UTF8Encoding]::new($false)
    [System.IO.File]::WriteAllText($Path, $Text, $utf8NoBom)
}

function Test-PrivateIpv4 {
    param([string]$Address)

    $octets = $Address.Split('.')
    if ($octets.Count -ne 4) { return $false }
    $first = [int]$octets[0]
    $second = [int]$octets[1]
    if ($first -eq 10) { return $true }
    if ($first -eq 172 -and $second -ge 16 -and $second -le 31) { return $true }
    if ($first -eq 192 -and $second -eq 168) { return $true }
    return $false
}

function Get-LanIPv4 {
    # 对标 .sh 里的 `ipconfig getifaddr en0`：取“主用物理网卡”的 IPv4。
    # Windows 没有等价的单命令，这里按 网关/私有地址/物理网卡 打分择优；
    # 打分失败时返回 $null，由调用方降级（与 .sh 的 `|| true` 相同）。
    $virtualHint = 'virtual|vmware|hyper-v|vethernet|virtualbox|docker|wsl|loopback|tap|tun|wireguard|zerotier|tailscale|vpn|bluetooth'
    $bestAddress = $null
    $bestScore = -1

    foreach ($nic in [System.Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces()) {
        if ($nic.OperationalStatus -ne [System.Net.NetworkInformation.OperationalStatus]::Up) { continue }
        if ($nic.NetworkInterfaceType -eq [System.Net.NetworkInformation.NetworkInterfaceType]::Loopback) { continue }
        if ($nic.NetworkInterfaceType -eq [System.Net.NetworkInformation.NetworkInterfaceType]::Tunnel) { continue }

        $properties = $nic.GetIPProperties()
        $hasGateway = $false
        foreach ($gateway in $properties.GatewayAddresses) {
            if ($null -ne $gateway.Address -and -not $gateway.Address.Equals([System.Net.IPAddress]::Any)) {
                $hasGateway = $true
                break
            }
        }
        $looksVirtual = ("$($nic.Name) $($nic.Description)" -match $virtualHint)

        foreach ($unicast in $properties.UnicastAddresses) {
            if ($unicast.Address.AddressFamily -ne [System.Net.Sockets.AddressFamily]::InterNetwork) { continue }
            $address = $unicast.Address.ToString()
            if ($address.StartsWith('127.') -or $address.StartsWith('169.254.')) { continue }

            $score = 0
            if ($hasGateway) { $score += 100 }
            if (Test-PrivateIpv4 -Address $address) { $score += 50 }
            if (-not $looksVirtual) { $score += 20 }

            if ($null -eq $bestAddress -or $score -gt $bestScore) {
                $bestAddress = $address
                $bestScore = $score
            }
        }
    }

    return $bestAddress
}

function Import-CertificateWithKey {
    # 复用已有 CA 时，从 PEM 读回证书与私钥。
    # Windows 上 CreateFromPemFile 得到的私钥偶尔不可用于签名（keyset 问题），
    # 因此再经 PFX 中转一次，确保 HasPrivateKey 与签名都可用。
    param(
        [string]$CertPath,
        [string]$KeyPath
    )

    $certificate = [System.Security.Cryptography.X509Certificates.X509Certificate2]::CreateFromPemFile($CertPath, $KeyPath)
    if (-not $certificate.HasPrivateKey) {
        throw "无法从 $KeyPath 读取 CA 私钥。"
    }

    try {
        $pfx = $certificate.Export([System.Security.Cryptography.X509Certificates.X509ContentType]::Pfx)
        $flags = [System.Security.Cryptography.X509Certificates.X509KeyStorageFlags]::EphemeralKeySet
        return [System.Security.Cryptography.X509Certificates.X509Certificate2]::new($pfx, $null, $flags)
    } catch {
        return $certificate
    }
}

function New-AuthorityKeyIdentifier {
    # openssl 签发时会自动写入 Authority Key Identifier，.NET 的 Create() 不会，
    # 这里按 RFC 5280 手工编码：SEQUENCE { [0] OCTET STRING keyIdentifier }。
    # 内容很短（2 + 20 字节），无需通用 DER 编码器。
    param([byte[]]$KeyIdentifier)

    $content = [byte[]]::new($KeyIdentifier.Length + 2)
    $content[0] = 0x80
    $content[1] = [byte]$KeyIdentifier.Length
    [Array]::Copy($KeyIdentifier, 0, $content, 2, $KeyIdentifier.Length)

    $der = [byte[]]::new($content.Length + 2)
    $der[0] = 0x30
    $der[1] = [byte]$content.Length
    [Array]::Copy($content, 0, $der, 2, $content.Length)

    return [System.Security.Cryptography.X509Certificates.X509Extension]::new('2.5.29.35', $der, $false)
}

function Get-SubjectKeyIdentifierBytes {
    # 优先用 CA 证书里已有的 SKI 扩展；没有就按 RFC 5280 方法一（公钥 SHA-1）现算。
    param([System.Security.Cryptography.X509Certificates.X509Certificate2]$Certificate)

    foreach ($extension in $Certificate.Extensions) {
        if ($extension.Oid.Value -eq '2.5.29.14') {
            $existing = [System.Security.Cryptography.X509Certificates.X509SubjectKeyIdentifierExtension]::new($extension, $extension.RawData)
            return [Convert]::FromHexString($existing.SubjectKeyIdentifier)
        }
    }

    $computed = [System.Security.Cryptography.X509Certificates.X509SubjectKeyIdentifierExtension]::new($Certificate.PublicKey, $false)
    return [Convert]::FromHexString($computed.SubjectKeyIdentifier)
}

function New-SerialNumber {
    # openssl 用 -CAcreateserial 自增序号；这里改用 16 字节随机数（银行为惯例），
    # 最高位清零保证正数，并排除全零。
    $serial = [byte[]]::new(16)
    $isAllZero = $true
    while ($isAllZero) {
        [System.Security.Cryptography.RandomNumberGenerator]::Fill($serial)
        $serial[0] = $serial[0] -band 0x7F
        $isAllZero = $true
        foreach ($byte in $serial) {
            if ($byte -ne 0) {
                $isAllZero = $false
                break
            }
        }
    }
    return , $serial
}

function Set-PrivateKeyAcl {
    # 等效 chmod 600：断开继承，只给当前用户完全控制。
    param([string]$Path)

    if (-not $IsWindows) {
        & chmod 600 $Path
        if ($LASTEXITCODE -ne 0) { Write-Warn "警告：无法设置 $Path 的权限，请手动确认为 600。" }
        return
    }

    try {
        $identity = [System.Security.Principal.WindowsIdentity]::GetCurrent().Name
        & icacls.exe $Path /inheritance:r /grant:r "$($identity):(F)" 2>&1 | Out-Null
        if ($LASTEXITCODE -ne 0) {
            Write-Warn "警告：icacls 无法收紧 $Path 的权限，请确认其他用户不可读。"
        }
    } catch {
        Write-Warn "警告：无法收紧 $Path 的权限（$($_.Exception.Message)），请确认其他用户不可读。"
    }
}

function Assert-CertificateChain {
    # 等效 `openssl verify -CAfile certs/demo-ca.crt certs/demo-cert.pem`。
    # 只信任本次产出的 CA，且禁止联网下载中间证书（离线可用、不产生外部请求）。
    param(
        [System.Security.Cryptography.X509Certificates.X509Certificate2]$Leaf,
        [System.Security.Cryptography.X509Certificates.X509Certificate2]$Authority
    )

    $chain = [System.Security.Cryptography.X509Certificates.X509Chain]::new()
    $chain.ChainPolicy.TrustMode = [System.Security.Cryptography.X509Certificates.X509ChainTrustMode]::CustomRootTrust
    [void]$chain.ChainPolicy.CustomTrustStore.Add($Authority)
    $chain.ChainPolicy.RevocationMode = [System.Security.Cryptography.X509Certificates.X509RevocationMode]::NoCheck
    $chain.ChainPolicy.DisableCertificateDownloads = $true

    if (-not $chain.Build($Leaf)) {
        $reasons = ($chain.ChainStatus | ForEach-Object { $_.StatusInformation.Trim() }) -join '; '
        throw "证书自检失败：$reasons"
    }
}

# ---------------------------------------------------------------------------
# 路径与目标名
# ---------------------------------------------------------------------------

$root = Split-Path -Parent $PSScriptRoot
$certDir = Join-Path $root 'certs'
if (-not (Test-Path -LiteralPath $certDir)) {
    [void](New-Item -ItemType Directory -Path $certDir -Force)
}

$caKeyPath = Join-Path $certDir 'demo-ca.key'
$caCrtPath = Join-Path $certDir 'demo-ca.crt'
$keyPath = Join-Path $certDir 'demo-key.pem'
$crtPath = Join-Path $certDir 'demo-cert.pem'
$sanConfigPath = Join-Path $certDir 'san.cnf'
$mobileConfigPath = Join-Path $certDir 'demo-ca.mobileconfig'

$hostName = $env:COMPUTERNAME
if ([string]::IsNullOrWhiteSpace($hostName)) {
    $hostName = [System.Environment]::MachineName
}
$hostName = ($hostName -split '\.')[0].ToLowerInvariant()

# ---------------------------------------------------------------------------
# 1. 探测局域网 IPv4
# ---------------------------------------------------------------------------

if ($PSBoundParameters.ContainsKey('LanIp') -and -not [string]::IsNullOrWhiteSpace($LanIp)) {
    $parsed = $null
    if (-not [System.Net.IPAddress]::TryParse($LanIp, [ref]$parsed) -or $parsed.AddressFamily -ne [System.Net.Sockets.AddressFamily]::InterNetwork) {
        throw "-LanIp 不是合法的 IPv4 地址：$LanIp"
    }
    $lanAddress = $parsed.ToString()
    Write-Host "使用手动指定的 LAN IP：$lanAddress" -ForegroundColor Cyan
} else {
    $lanAddress = Get-LanIPv4
    if ($null -eq $lanAddress) {
        Write-Warn '未探测到局域网 IPv4，证书将只含 localhost/127.0.0.1/<主机名>.local。'
    } else {
        Write-Host "探测到 LAN IP：$lanAddress（可用 -LanIp 手动覆盖）" -ForegroundColor Cyan
    }
}

# ---------------------------------------------------------------------------
# 2. 生成 SAN 清单（同时写一份 san.cnf 作为可读记录，与 .sh 保持一致）
# ---------------------------------------------------------------------------

$sanEntries = [System.Collections.Generic.List[object]]::new()
$sanEntries.Add([pscustomobject]@{ Kind = 'DNS'; Value = 'localhost' })
$sanEntries.Add([pscustomobject]@{ Kind = 'IP'; Value = '127.0.0.1' })
$sanEntries.Add([pscustomobject]@{ Kind = 'DNS'; Value = "$hostName.local" })
if ($null -ne $lanAddress) {
    $sanEntries.Add([pscustomobject]@{ Kind = 'IP'; Value = $lanAddress })
}

$sanBuilder = [System.Security.Cryptography.X509Certificates.SubjectAlternativeNameBuilder]::new()
$sanLines = [System.Collections.Generic.List[string]]::new()
$dnsIndex = 0
$ipIndex = 0
foreach ($entry in $sanEntries) {
    if ($entry.Kind -eq 'DNS') {
        $sanBuilder.AddDnsName($entry.Value)
        $dnsIndex++
        $sanLines.Add("DNS.$dnsIndex = $($entry.Value)")
    } else {
        $ipAddress = [System.Net.IPAddress]::Parse($entry.Value)
        $sanBuilder.AddIpAddress($ipAddress)
        $ipIndex++
        $sanLines.Add("IP.$ipIndex = $($entry.Value)")
    }
}

$sanConfig = @(
    '# 由 scripts/gen-cert.ps1 生成，仅作记录：',
    '# 本脚本用 .NET X509 API 直接签发，不读取本文件；同样的内容可用 openssl 复现。',
    'basicConstraints = CA:FALSE',
    'keyUsage = critical, digitalSignature, keyEncipherment',
    'extendedKeyUsage = serverAuth',
    'subjectAltName = @alt_names',
    '',
    '[alt_names]'
) + $sanLines
Write-TextFileNoBom -Path $sanConfigPath -Text (($sanConfig -join "`n") + "`n")

# ---------------------------------------------------------------------------
# 3. 本地 CA：不存在才生成，之后复用（手机只信任一次）
# ---------------------------------------------------------------------------

if ($ForceNewCa) {
    foreach ($path in @($caKeyPath, $caCrtPath)) {
        if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path -Force }
    }
    Write-Warn '已按 -ForceNewCa 删除旧 CA，手机需要重新安装描述文件。'
}

$caIsNew = $false
if (-not (Test-Path -LiteralPath $caKeyPath) -or -not (Test-Path -LiteralPath $caCrtPath)) {
    $caIsNew = $true

    $caRsa = [System.Security.Cryptography.RSA]::Create(2048)
    try {
        $caRequest = [System.Security.Cryptography.X509Certificates.CertificateRequest]::new(
            'CN=Einsteinium Library Demo CA',
            $caRsa,
            [System.Security.Cryptography.HashAlgorithmName]::SHA256,
            [System.Security.Cryptography.RSASignaturePadding]::Pkcs1
        )
        $caRequest.CertificateExtensions.Add(
            [System.Security.Cryptography.X509Certificates.X509BasicConstraintsExtension]::new($true, $true, 0, $true)
        )
        $caRequest.CertificateExtensions.Add(
            [System.Security.Cryptography.X509Certificates.X509KeyUsageExtension]::new(
                [System.Security.Cryptography.X509Certificates.X509KeyUsageFlags]::KeyCertSign -bor
                [System.Security.Cryptography.X509Certificates.X509KeyUsageFlags]::CrlSign,
                $true
            )
        )
        # 有了 SKI，签出的服务器证书才能带正确的 Authority Key Identifier。
        $caRequest.CertificateExtensions.Add(
            [System.Security.Cryptography.X509Certificates.X509SubjectKeyIdentifierExtension]::new($caRequest.PublicKey, $false)
        )

        $caCertificate = $caRequest.CreateSelfSigned(
            [DateTimeOffset]::UtcNow.AddDays(-1),
            [DateTimeOffset]::UtcNow.AddDays(3650)
        )

        Write-TextFileNoBom -Path $caCrtPath -Text (ConvertTo-PemText -Der $caCertificate.Export(
            [System.Security.Cryptography.X509Certificates.X509ContentType]::Cert) -Label 'CERTIFICATE')
        Write-TextFileNoBom -Path $caKeyPath -Text (ConvertTo-PemText -Der $caRsa.ExportPkcs8PrivateKey() -Label 'PRIVATE KEY')
        Write-Ok '已生成新的本地 CA（手机需安装并信任一次）。'
    } finally {
        $caRsa.Dispose()
    }
} else {
    Write-Host "复用已有本地 CA：$caCrtPath"
    $caCertificate = Import-CertificateWithKey -CertPath $caCrtPath -KeyPath $caKeyPath
}

$caPublicCertificate = [System.Security.Cryptography.X509Certificates.X509Certificate2]::new(
    $caCertificate.Export([System.Security.Cryptography.X509Certificates.X509ContentType]::Cert)
)

# ---------------------------------------------------------------------------
# 4. 服务器证书：每次运行都重新签发（IP 变化时重跑脚本即可）
# ---------------------------------------------------------------------------

$leafRsa = [System.Security.Cryptography.RSA]::Create(2048)
try {
    $leafRequest = [System.Security.Cryptography.X509Certificates.CertificateRequest]::new(
        'CN=einsteinium-library-demo',
        $leafRsa,
        [System.Security.Cryptography.HashAlgorithmName]::SHA256,
        [System.Security.Cryptography.RSASignaturePadding]::Pkcs1
    )
    $leafRequest.CertificateExtensions.Add(
        [System.Security.Cryptography.X509Certificates.X509BasicConstraintsExtension]::new($false, $false, 0, $false)
    )
    $leafRequest.CertificateExtensions.Add(
        [System.Security.Cryptography.X509Certificates.X509KeyUsageExtension]::new(
            [System.Security.Cryptography.X509Certificates.X509KeyUsageFlags]::DigitalSignature -bor
            [System.Security.Cryptography.X509Certificates.X509KeyUsageFlags]::KeyEncipherment,
            $true
        )
    )
    $serverAuthOids = [System.Security.Cryptography.OidCollection]::new()
    [void]$serverAuthOids.Add([System.Security.Cryptography.Oid]::new('1.3.6.1.5.5.7.3.1'))
    $leafRequest.CertificateExtensions.Add(
        [System.Security.Cryptography.X509Certificates.X509EnhancedKeyUsageExtension]::new($serverAuthOids, $false)
    )
    $leafRequest.CertificateExtensions.Add($sanBuilder.Build())
    $leafRequest.CertificateExtensions.Add(
        (New-AuthorityKeyIdentifier -KeyIdentifier (Get-SubjectKeyIdentifierBytes -Certificate $caCertificate))
    )

    # 825 天上限来自 Apple 平台对 TLS 服务器证书的有效期限制。
    $leafCertificate = $leafRequest.Create(
        $caCertificate,
        [DateTimeOffset]::UtcNow.AddDays(-1),
        [DateTimeOffset]::UtcNow.AddDays(825),
        (New-SerialNumber)
    )

    Write-TextFileNoBom -Path $crtPath -Text (ConvertTo-PemText -Der $leafCertificate.Export(
        [System.Security.Cryptography.X509Certificates.X509ContentType]::Cert) -Label 'CERTIFICATE')
    Write-TextFileNoBom -Path $keyPath -Text (ConvertTo-PemText -Der $leafRsa.ExportPkcs8PrivateKey() -Label 'PRIVATE KEY')
} finally {
    $leafRsa.Dispose()
}

# .sh 里的 demo.csr / demo-ca.srl 只是 openssl 的中间产物，用完即删；
# 本脚本在进程内直接签发，不需要这两个文件，因此不生成。

# ---------------------------------------------------------------------------
# 5. 权限
# ---------------------------------------------------------------------------

Set-PrivateKeyAcl -Path $caKeyPath
Set-PrivateKeyAcl -Path $keyPath

if (-not $IsWindows) {
    & chmod 644 $caCrtPath $crtPath $sanConfigPath
}

# ---------------------------------------------------------------------------
# 6. 自检证书链
# ---------------------------------------------------------------------------

Assert-CertificateChain -Leaf $leafCertificate -Authority $caPublicCertificate
Write-Ok '证书链自检通过。'

# ---------------------------------------------------------------------------
# 7. iOS 一键安装描述文件（CA 证书 DER 内嵌为 Base64）
# ---------------------------------------------------------------------------

$caDerBase64 = [Convert]::ToBase64String(
    $caPublicCertificate.Export([System.Security.Cryptography.X509Certificates.X509ContentType]::Cert)
)
$profileUuid = [guid]::NewGuid().ToString()
$payloadUuid = [guid]::NewGuid().ToString()

$mobileConfig = @"
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>PayloadContent</key>
  <array>
    <dict>
      <key>PayloadCertificateFileName</key>
      <string>einsteinium-demo-ca.crt</string>
      <key>PayloadContent</key>
      <data>$caDerBase64</data>
      <key>PayloadDescription</key>
      <string>Einsteinium Library 本地演示证书</string>
      <key>PayloadDisplayName</key>
      <string>Einsteinium Demo CA</string>
      <key>PayloadIdentifier</key>
      <string>local.einsteinium.demo.ca.$payloadUuid</string>
      <key>PayloadOrganization</key>
      <string>Einsteinium Library</string>
      <key>PayloadType</key>
      <string>com.apple.security.root</string>
      <key>PayloadUUID</key>
      <string>$payloadUuid</string>
      <key>PayloadVersion</key>
      <integer>1</integer>
    </dict>
  </array>
  <key>PayloadDisplayName</key>
  <string>Einsteinium Library Demo CA</string>
  <key>PayloadIdentifier</key>
  <string>local.einsteinium.demo.profile.$profileUuid</string>
  <key>PayloadOrganization</key>
  <string>Einsteinium Library</string>
  <key>PayloadRemovalDisallowed</key>
  <false/>
  <key>PayloadType</key>
  <string>Configuration</string>
  <key>PayloadUUID</key>
  <string>$profileUuid</string>
  <key>PayloadVersion</key>
  <integer>1</integer>
</dict>
</plist>
"@
Write-TextFileNoBom -Path $mobileConfigPath -Text ($mobileConfig -replace "`r`n", "`n")

if (-not $IsWindows) {
    & chmod 644 $mobileConfigPath
}

# ---------------------------------------------------------------------------
# 8. 输出
# ---------------------------------------------------------------------------

$lanForUrl = if ($null -ne $lanAddress) { $lanAddress } else { '127.0.0.1' }

Write-Ok '证书已生成：'
Write-Host "  CA:     $caCrtPath"
Write-Host "  证书:   $crtPath"
Write-Host "  私钥:   $keyPath"
Write-Host "  iOS 描述文件: $mobileConfigPath"
Write-Host "  SAN:    $(($sanEntries | ForEach-Object { $_.Value }) -join ', ')"
Write-Host "  LAN IP: $(if ($null -ne $lanAddress) { $lanAddress } else { '未检测到' })"
if ($caIsNew) {
    Write-Warn '  本次新建了 CA：手机需要重新安装并信任描述文件。'
}
Write-Host ''
Write-Host "手机设置页（HTTP）: http://${lanForUrl}:8787/setup"
Write-Host "手机扫码页（HTTPS）: https://${lanForUrl}:8443/m/"
Write-Host '手机设置页可下载 iOS 描述文件（mobileconfig）或 CA 证书；安装并信任后打开 HTTPS 扫码页。'
Write-Host '若服务已经在运行，请重启 elib-server 以加载新证书。'
