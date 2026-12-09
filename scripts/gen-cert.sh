#!/usr/bin/env bash
# 生成本地演示用 CA 与服务器证书。
# 手机首次使用需安装并信任 certs/demo-ca.crt。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CERT_DIR="$ROOT/certs"
mkdir -p "$CERT_DIR"

LAN_IP="$(ipconfig getifaddr en0 2>/dev/null || true)"
if [[ -z "$LAN_IP" ]]; then
  LAN_IP="$(ipconfig getifaddr en1 2>/dev/null || true)"
fi
HOST_NAME="$(scutil --get LocalHostName 2>/dev/null || hostname -s)"

CA_KEY="$CERT_DIR/demo-ca.key"
CA_CRT="$CERT_DIR/demo-ca.crt"
KEY="$CERT_DIR/demo-key.pem"
CSR="$CERT_DIR/demo.csr"
CRT="$CERT_DIR/demo-cert.pem"
EXT="$CERT_DIR/san.cnf"
MOBILE_CONFIG="$CERT_DIR/demo-ca.mobileconfig"

cat >"$EXT" <<EOF
basicConstraints = CA:FALSE
keyUsage = critical, digitalSignature, keyEncipherment
extendedKeyUsage = serverAuth
subjectAltName = @alt_names

[alt_names]
DNS.1 = localhost
IP.1 = 127.0.0.1
DNS.2 = ${HOST_NAME}.local
EOF

if [[ -n "$LAN_IP" ]]; then
  printf 'IP.2 = %s\n' "$LAN_IP" >>"$EXT"
fi

if [[ ! -f "$CA_KEY" || ! -f "$CA_CRT" ]]; then
  openssl req -x509 -newkey rsa:2048 -nodes \
    -keyout "$CA_KEY" -out "$CA_CRT" -days 3650 \
    -subj "/CN=Einsteinium Library Demo CA" \
    -addext "basicConstraints=critical,CA:TRUE" \
    -addext "keyUsage=critical,keyCertSign,cRLSign" >/dev/null 2>&1
  echo "已生成新的本地 CA（手机需安装并信任一次）。"
else
  echo "复用已有本地 CA：$CA_CRT"
fi

openssl req -newkey rsa:2048 -nodes \
  -keyout "$KEY" -out "$CSR" \
  -subj "/CN=einsteinium-library-demo" >/dev/null 2>&1

openssl x509 -req -in "$CSR" -CA "$CA_CRT" -CAkey "$CA_KEY" -CAcreateserial \
  -out "$CRT" -days 825 -extfile "$EXT" >/dev/null 2>&1

rm -f "$CSR" "$CERT_DIR/demo-ca.srl"

chmod 600 "$CA_KEY" "$KEY"
chmod 644 "$CA_CRT" "$CRT"

openssl verify -CAfile "$CA_CRT" "$CRT" >/dev/null

# iOS 一键安装描述文件：把 CA 证书（DER）嵌进 mobileconfig。
CA_DER_B64="$(openssl x509 -in "$CA_CRT" -outform DER | base64 | tr -d '\n')"
PROFILE_UUID="$(uuidgen | tr 'A-Z' 'a-z')"
PAYLOAD_UUID="$(uuidgen | tr 'A-Z' 'a-z')"
cat >"$MOBILE_CONFIG" <<EOF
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
      <data>${CA_DER_B64}</data>
      <key>PayloadDescription</key>
      <string>Einsteinium Library 本地演示证书</string>
      <key>PayloadDisplayName</key>
      <string>Einsteinium Demo CA</string>
      <key>PayloadIdentifier</key>
      <string>local.einsteinium.demo.ca.${PAYLOAD_UUID}</string>
      <key>PayloadOrganization</key>
      <string>Einsteinium Library</string>
      <key>PayloadType</key>
      <string>com.apple.security.root</string>
      <key>PayloadUUID</key>
      <string>${PAYLOAD_UUID}</string>
      <key>PayloadVersion</key>
      <integer>1</integer>
    </dict>
  </array>
  <key>PayloadDisplayName</key>
  <string>Einsteinium Library Demo CA</string>
  <key>PayloadIdentifier</key>
  <string>local.einsteinium.demo.profile.${PROFILE_UUID}</string>
  <key>PayloadOrganization</key>
  <string>Einsteinium Library</string>
  <key>PayloadRemovalDisallowed</key>
  <false/>
  <key>PayloadType</key>
  <string>Configuration</string>
  <key>PayloadUUID</key>
  <string>${PROFILE_UUID}</string>
  <key>PayloadVersion</key>
  <integer>1</integer>
</dict>
</plist>
EOF
chmod 644 "$MOBILE_CONFIG"

echo "证书已生成："
echo "  CA:     $CA_CRT"
echo "  证书:   $CRT"
echo "  私钥:   $KEY"
echo "  iOS 描述文件: $MOBILE_CONFIG"
echo "  LAN IP: ${LAN_IP:-未检测到}"
echo
echo "手机设置页（HTTP）: http://${LAN_IP:-127.0.0.1}:8787/setup"
echo "手机设置页可下载 iOS 描述文件（mobileconfig）或 CA 证书；安装并信任后打开 HTTPS 扫码页。"
echo "若服务已经在运行，请重启 elib-server 以加载新证书。"
