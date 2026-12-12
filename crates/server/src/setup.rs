use std::path::PathBuf;

use axum::{
    body::Body,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};

use crate::ApiState;

pub(crate) async fn download_file(
    path: PathBuf,
    content_type: &'static str,
    filename: &'static str,
) -> Response {
    match tokio::fs::read(&path).await {
        Ok(bytes) => {
            let mut response = Response::new(Body::from(bytes));
            let headers = response.headers_mut();
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
            let disposition = format!("attachment; filename=\"{filename}\"");
            if let Ok(value) = HeaderValue::from_str(&disposition) {
                headers.insert(header::CONTENT_DISPOSITION, value);
            }
            response
        }
        Err(error) => {
            tracing::warn!(%error, path = %path.display(), "读取证书失败");
            (
                StatusCode::NOT_FOUND,
                "证书不存在：确认 [server].ca_path / [tls].auto_generate 配置后重启服务",
            )
                .into_response()
        }
    }
}

const SETUP_STYLE: &str = r#"<style>
  body {{
    font-family: -apple-system, BlinkMacSystemFont, "PingFang SC", sans-serif;
    margin: 0;
    background: #f5f3ee;
    color: #1f2328;
  }}
  main {{ max-width: 680px; margin: 0 auto; padding: 28px 20px 48px; }}
  h1 {{ font-size: 24px; margin: 0 0 8px; }}
  p, li {{ line-height: 1.7; }}
  .card {{
    background: #fff;
    border-radius: 16px;
    padding: 20px;
    box-shadow: 0 8px 30px rgba(31,35,40,.08);
    margin: 18px 0;
  }}
  .url {{
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    background: #f0ede6;
    padding: 10px 12px;
    border-radius: 10px;
    word-break: break-all;
  }}
  .ok {{ color: #17663a; }}
  .warn {{ color: #8a4b00; }}
  code {{ background: #f0ede6; padding: 2px 6px; border-radius: 6px; }}
  a.button {{
    display: inline-block;
    background: #1f6f5c;
    color: #fff;
    text-decoration: none;
    padding: 12px 18px;
    border-radius: 999px;
    font-weight: 600;
    margin: 4px 6px 4px 0;
  }}
  a.button.secondary {{ background: #fff; color: #1f6f5c; border: 1px solid #1f6f5c; }}
</style>"#;

const SETUP_PAGE: &str = r#"<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>Einsteinium Library · 手机扫码设置</title>
{SETUP_STYLE}
</head>
<body>
<main>
  <h1>手机扫码 · 连接设置</h1>
  <p>这个页面给手机用。装好证书后，手机浏览器才能调用摄像头实时扫描 ISBN。</p>
  <div class="card">
    <h2>1. 安装本地 CA 证书</h2>
    <p><strong>iOS</strong>：优先下载描述文件，安装后再到 设置 → 通用 → 关于本机 → 证书信任设置 中启用完全信任。</p>
    <p><a class="button" href="/setup/ca.mobileconfig">iOS 安装描述文件</a></p>
    <p><strong>Android / 其他</strong>：下载 CA 证书，在 设置 → 安全 → 加密与凭据 → 安装 CA 证书 中导入。</p>
    <p><a class="button secondary" href="/setup/ca.crt">下载 CA 证书</a></p>
  </div>
  <div class="card">
    <h2>2. 打开扫码端</h2>
    {cert_hint}
    <p class="url">{lan_url}</p>
    <p>若无法安装证书，仍可打开该地址并使用“拍照识别”或手工输入 ISBN。</p>
  </div>
  <div class="card">
    <h2>3. 验证</h2>
    <p>扫描一本书背面的 ISBN 条码（EAN-13），应显示书名、作者、出版社与封面。首次查询会请求外部书目源，之后走本地缓存。</p>
  </div>
</main>
</body>
</html>"#;

pub(crate) fn build_setup_html(state: &ApiState) -> String {
    let cert_hint = if state.https_enabled {
        concat!(
            "<p class=\"ok\">HTTPS 已启用，管理端与手机端共用同一个端口（本页就是 ",
            "<code>/setup</code>）。先装证书，再打开下面的地址。</p>",
            "<p class=\"warn\">自签证书在安装前会提示“不安全”：",
            "先选“高级 → 继续访问”，进到本页装好 CA，之后就不再提示。</p>"
        )
    } else {
        concat!(
            "<p class=\"warn\">HTTPS 未启用：手机只能使用拍照识别/手工输入。",
            "检查 config.toml 的 [tls] 配置（auto_generate / 证书路径）",
            "或删除 certs/ 目录后重启服务。</p>"
        )
    };
    SETUP_PAGE
        .replace("{SETUP_STYLE}", SETUP_STYLE)
        .replace("{cert_hint}", cert_hint)
        .replace("{lan_url}", &state.lan_url)
}
