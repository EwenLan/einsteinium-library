use uuid::Uuid;

use crate::certgen::CA_CN;

const MOBILE_CONFIG: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN"
  "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>PayloadContent</key>
  <array>
    <dict>
      <key>PayloadCertificateFileName</key>
      <string>einsteinium-library-ca.crt</string>
      <key>PayloadContent</key>
      <data>{encoded}</data>
      <key>PayloadDescription</key>
      <string>Einsteinium Library 本地 CA 证书</string>
      <key>PayloadDisplayName</key>
      <string>{CA_CN}</string>
      <key>PayloadIdentifier</key>
      <string>local.einsteinium.library.ca.{payload}</string>
      <key>PayloadOrganization</key>
      <string>Einsteinium Library</string>
      <key>PayloadType</key>
      <string>com.apple.security.root</string>
      <key>PayloadUUID</key>
      <string>{payload}</string>
      <key>PayloadVersion</key>
      <integer>1</integer>
    </dict>
  </array>
  <key>PayloadDisplayName</key>
  <string>{CA_CN}</string>
  <key>PayloadIdentifier</key>
  <string>local.einsteinium.library.profile.{profile}</string>
  <key>PayloadOrganization</key>
  <string>Einsteinium Library</string>
  <key>PayloadRemovalDisallowed</key>
  <false/>
  <key>PayloadType</key>
  <string>Configuration</string>
  <key>PayloadUUID</key>
  <string>{profile}</string>
  <key>PayloadVersion</key>
  <integer>1</integer>
</dict>
</plist>
"#;

/// iOS 一键安装描述文件：把 CA（DER）嵌成 base64。
pub(super) fn build_mobileconfig(ca_der: &[u8]) -> anyhow::Result<String> {
    let payload = Uuid::new_v4();
    let profile = Uuid::new_v4();
    let encoded = base64_encode(ca_der);
    Ok(MOBILE_CONFIG
        .replace("{encoded}", &encoded)
        .replace("{CA_CN}", CA_CN)
        .replace("{payload}", &payload.to_string())
        .replace("{profile}", &profile.to_string()))
}

pub(super) fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[(triple >> 18) as usize & 0x3f] as char);
        out.push(TABLE[(triple >> 12) as usize & 0x3f] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(triple >> 6) as usize & 0x3f] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[triple as usize & 0x3f] as char
        } else {
            '='
        });
    }
    out
}
