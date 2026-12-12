mod certgen;
mod config;
mod console;
mod embed;
mod firewall;
mod net;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use axum::{
    Router,
    body::Body,
    http::{HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use axum_server::tls_rustls::RustlsConfig;
use clap::{Args, Parser, Subcommand};
use elib_api::ApiState;
use elib_app::{
    AuthService, CatalogService, CoverFetcher, LoanService, MetadataCache, MetadataProvider,
    MetadataService, ReservationService,
};
use elib_infra::{
    Argon2PasswordHasher, CoverService, DoubanProvider, GoogleBooksProvider, OpenLibraryProvider,
    SqliteBookRepository, SqliteLoanRepository, SqliteMetadataCache, SqliteReservationRepository,
    SqliteSessionRepository, SqliteUserRepository, SystemClock,
};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

use crate::config::Config;

#[derive(Parser)]
#[command(name = "elib-server", about = "Einsteinium Library server")]
struct Cli {
    /// 不写子命令时直接启动服务（双击 exe 即可用）。
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// 启动 HTTP/HTTPS 服务（默认子命令）
    Serve(ServeArgs),
    /// 管理员账号维护（首次初始化、重置密码）
    Admin(AdminArgs),
    /// 内部使用：以管理员身份写入防火墙规则（由主进程通过 UAC 调起，不要手工执行）
    #[command(name = "firewall-apply", hide = true)]
    FirewallApply(FirewallApplyArgs),
}

#[derive(Args)]
struct FirewallApplyArgs {
    /// 要放行的 TCP 端口，逗号分隔
    #[arg(long)]
    ports: String,
    /// 生效的网络配置文件（any / private,domain …）
    #[arg(long, default_value = "any")]
    profile: String,
    /// 一次性标记：写进规则描述，供未提权的父进程确认本次写入成功
    #[arg(long)]
    nonce: String,
}

#[derive(Args)]
struct AdminArgs {
    /// TOML 配置路径（默认为当前启动目录下的 config.toml）
    #[arg(long, default_value = "config.toml")]
    config: PathBuf,
    #[command(subcommand)]
    command: AdminCommand,
}

#[derive(Subcommand)]
enum AdminCommand {
    /// 创建管理员账号
    Create {
        #[arg(long)]
        username: String,
        #[arg(long)]
        display_name: String,
        /// 仅用于自动化；不传则交互式输入
        #[arg(long)]
        password: Option<String>,
    },
    /// 重置账号密码（会吊销该账号全部会话）
    ResetPassword {
        #[arg(long)]
        username: String,
        #[arg(long)]
        password: Option<String>,
    },
}

#[derive(Args)]
struct ServeArgs {
    /// TOML 配置路径（默认为当前启动目录下的 config.toml）
    #[arg(long, default_value = "config.toml")]
    config: PathBuf,
}

impl Default for ServeArgs {
    fn default() -> Self {
        // 注意：不能用 derive(Default)——那会把 config 置为空路径，
        // 双击（不带任何参数）启动时会解析成“运行目录”本身而读配置失败。
        Self {
            config: PathBuf::from("config.toml"),
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // 必须在任何输出之前：双击启动时控制台默认是 GBK(936)，而程序写 UTF-8 → 乱码；
    // 同时决定日志是否带 ANSI 颜色（控制台不支持 VT 转义时关掉，避免把 `ESC[33m` 当文字打印）。
    let ansi = console::prepare().ansi;

    tracing_subscriber::fmt()
        .with_ansi(ansi)
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("info,elib_server=debug,elib_api=debug")),
        )
        .init();

    // 先解析 CLI：`--help` / `--version` 由 clap 直接结束，不应该顺手往当前目录释放资源。
    let cli = Cli::parse();

    match cli
        .command
        .unwrap_or_else(|| Command::Serve(ServeArgs::default()))
    {
        // 提权子进程只写防火墙规则：不释放资源、不读配置、不建库。
        Command::FirewallApply(args) => {
            firewall::apply(&args.ports, &args.profile, &args.nonce)?;
            Ok(())
        }
        Command::Serve(args) => {
            // 发行版：首次运行把内置的 config.toml / 前端静态资源释放到运行目录，
            // 之后所有相对路径都以该目录为基准（开发时就是仓库根，行为不变）。
            let home = embed::prepare().context("准备运行目录失败")?;
            embed::report(&home);
            serve(args, &home).await
        }
        Command::Admin(args) => {
            let home = embed::prepare().context("准备运行目录失败")?;
            embed::report(&home);
            admin(args).await
        }
    }
}

async fn serve(args: ServeArgs, home: &embed::RuntimeHome) -> anyhow::Result<()> {
    let config_path = resolve_config_path(&args.config);
    let config = Config::load(&config_path)?;
    log_firewall_outcome(firewall::ensure(&config));
    let pool = open_pool(&config).await?;

    let timeout = Duration::from_secs(config.metadata.timeout_seconds);
    let direct_client = build_http_client(None, timeout)?;
    let proxied_client = build_http_client(config.metadata.proxy_url.as_deref(), timeout)?;

    let proxy_configured = config
        .metadata
        .proxy_url
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty());
    if proxy_configured {
        tracing::info!(
            proxy = %mask_proxy_url(config.metadata.proxy_url.as_deref().unwrap_or_default()),
            "Google Books / Open Library 将通过代理访问"
        );
    } else {
        tracing::warn!("未配置 proxy_url，Google Books / Open Library 将直连");
    }

    let mut providers: Vec<Arc<dyn MetadataProvider>> = Vec::new();
    for name in &config.metadata.providers {
        let provider: Arc<dyn MetadataProvider> = match name.as_str() {
            "douban" => Arc::new(DoubanProvider::new(direct_client.clone())),
            "google_books" => Arc::new(GoogleBooksProvider::new(
                proxied_client.clone(),
                config
                    .metadata
                    .google_api_key
                    .clone()
                    .or_else(|| std::env::var("GOOGLE_BOOKS_API_KEY").ok()),
            )),
            "open_library" => Arc::new(OpenLibraryProvider::new(proxied_client.clone())),
            other => anyhow::bail!("未知的书目源: {other}"),
        };
        providers.push(provider);
    }
    if providers.is_empty() {
        anyhow::bail!("[metadata].providers 为空");
    }

    let cache: Arc<dyn MetadataCache> = Arc::new(SqliteMetadataCache::new(pool.clone()));
    let service = Arc::new(MetadataService::new(
        providers,
        cache,
        Arc::new(SystemClock),
        chrono::Duration::days(config.metadata.cache_ttl_days),
    ));
    let covers: Arc<dyn CoverFetcher> = Arc::new(CoverService::new(direct_client, proxied_client));
    let book_repository = Arc::new(SqliteBookRepository::new(pool.clone()));
    let catalog = Arc::new(CatalogService::new(
        service.clone(),
        book_repository.clone(),
        Arc::new(SystemClock),
    ));
    let loan_repository = Arc::new(SqliteLoanRepository::new(pool.clone()));
    let book_repository_for_loans = book_repository.clone();
    let loans = Arc::new(LoanService::new(
        loan_repository,
        book_repository,
        Arc::new(SystemClock),
    ));
    let reservation_repository = Arc::new(SqliteReservationRepository::new(pool.clone()));
    let reservations = Arc::new(ReservationService::new(
        reservation_repository,
        book_repository_for_loans,
        Arc::new(SystemClock),
    ));
    let auth = build_auth_service(&pool);
    let bootstrapped = embed::bootstrap_admin_if_needed(&auth).await?;

    // TLS：证书缺失时按 config 生成，访问地址（public_host/探测 IP）变化时用原 CA 重签。
    let tls = certgen::prepare(&config)?;
    if let Some(note) = &tls.note {
        tracing::info!(%note, "TLS 证书状态");
    }
    let https_enabled = tls.https_enabled;
    if !https_enabled && config.server.enable_https {
        tracing::warn!("HTTPS 未启用：TLS 证书不可用；手机实时扫码需要 HTTPS");
    }
    let cert_path = PathBuf::from(&config.server.cert_path);
    let key_path = PathBuf::from(&config.server.key_path);

    // 监听地址：主地址 + 可选的 IPv6 地址（默认双栈）。
    let bind_ips = net::bind_addresses(&config.server.bind, &config.server.bind_ipv6)?;
    let public_host = tls.host.clone();
    let mobile_url = if https_enabled {
        format!("https://{public_host}:{}/m/", config.server.https_port)
    } else {
        format!("http://{public_host}:{}/m/", config.server.http_port)
    };

    let state = Arc::new(ApiState {
        metadata: service,
        catalog,
        auth,
        loans,
        reservations,
        covers,
        version: env!("CARGO_PKG_VERSION"),
        lan_url: mobile_url.clone(),
        https_enabled,
        proxy_configured,
        cookie_secure: config.server.cookie_secure,
    });

    let app = build_router(&config, state);

    // 先为每个地址绑定 HTTP 端口：主地址失败直接退出，附加地址失败只告警（例如系统没有 IPv6）。
    let mut http_listeners = Vec::new();
    for (index, ip) in bind_ips.iter().enumerate() {
        let addr = SocketAddr::new(*ip, config.server.http_port);
        match std::net::TcpListener::bind(addr) {
            Ok(listener) => {
                listener
                    .set_nonblocking(true)
                    .with_context(|| format!("设置 {addr} 非阻塞失败"))?;
                http_listeners.push((addr, listener));
            }
            Err(error) if index == 0 => {
                return Err(error).with_context(|| format!("监听 HTTP {addr} 失败"));
            }
            Err(error) => {
                tracing::warn!(%addr, %error, "附加地址监听 HTTP 失败，已跳过（服务继续在其它地址上运行）");
            }
        }
    }

    let mut https_listeners = Vec::new();
    let mut tls_config = None;
    if https_enabled {
        let tls = RustlsConfig::from_pem_file(&cert_path, &key_path)
            .await
            .with_context(|| {
                format!(
                    "加载 TLS 证书失败: {} / {}",
                    cert_path.display(),
                    key_path.display()
                )
            })?;
        for (index, ip) in bind_ips.iter().enumerate() {
            let addr = SocketAddr::new(*ip, config.server.https_port);
            match std::net::TcpListener::bind(addr) {
                Ok(listener) => {
                    listener
                        .set_nonblocking(true)
                        .with_context(|| format!("设置 {addr} 非阻塞失败"))?;
                    https_listeners.push((addr, listener));
                }
                Err(error) if index == 0 => {
                    return Err(error).with_context(|| format!("监听 HTTPS {addr} 失败"));
                }
                Err(error) => {
                    tracing::warn!(%addr, %error, "附加地址监听 HTTPS 失败，已跳过");
                }
            }
        }
        tls_config = Some(tls);
    }

    print_banner(
        &config,
        https_enabled,
        home,
        bootstrapped,
        &tls,
        &http_listeners,
        &https_listeners,
    );

    // 每个地址一个监听任务；任一端口被占用/出错都只记录，不影响其它地址。
    let mut tasks = Vec::new();
    for (addr, listener) in http_listeners {
        let app = app.clone();
        let listener = tokio::net::TcpListener::from_std(listener)
            .with_context(|| format!("接管 HTTP {addr} 失败"))?;
        tracing::info!(%addr, "HTTP 监听");
        tasks.push(tokio::spawn(async move {
            if let Err(error) = axum::serve(listener, app).await {
                tracing::error!(%addr, %error, "HTTP 服务退出");
            }
        }));
    }
    if let Some(tls_config) = tls_config {
        for (addr, listener) in https_listeners {
            tracing::info!(%addr, "HTTPS 监听");
            let app = app.clone();
            let tls_config = tls_config.clone();
            tasks.push(tokio::spawn(async move {
                match axum_server::from_tcp_rustls(listener, tls_config) {
                    Ok(server) => {
                        if let Err(error) = server.serve(app.into_make_service()).await {
                            tracing::error!(%addr, %error, "HTTPS 服务退出");
                        }
                    }
                    Err(error) => tracing::error!(%addr, %error, "HTTPS 服务创建失败"),
                }
            }));
        }
    }

    for task in tasks {
        let _ = task.await;
    }

    Ok(())
}

fn build_router(config: &Config, state: Arc<ApiState>) -> Router {
    let admin_dir = PathBuf::from(&config.web.admin_dir);
    let mobile_dir = PathBuf::from(&config.web.mobile_dir);
    let admin_index = admin_dir.join("index.html");
    let mobile_index = mobile_dir.join("index.html");

    if !admin_index.exists() {
        tracing::warn!(path = %admin_index.display(), "管理端 dist 不存在，请先运行 pnpm build:web");
    }
    if !mobile_index.exists() {
        tracing::warn!(path = %mobile_index.display(), "手机端 dist 不存在，请先运行 pnpm build:web");
    }

    let mobile_service = ServeDir::new(&mobile_dir).fallback(ServeFile::new(&mobile_index));
    let admin_service = ServeDir::new(&admin_dir).fallback(ServeFile::new(admin_index));

    let setup_html = Arc::new(build_setup_html(&state));
    let setup_route = {
        let html = setup_html.clone();
        get(move || {
            let html = html.clone();
            async move { Html((*html).clone()) }
        })
    };

    let ca_path = PathBuf::from(&config.server.ca_path);
    let ca_route = get(move || {
        let path = ca_path.clone();
        async move {
            download_file(
                path,
                "application/x-x509-ca-cert",
                "einsteinium-library-ca.crt",
            )
            .await
        }
    });

    let mobileconfig_path = PathBuf::from(&config.server.ca_mobileconfig_path);
    let mobileconfig_route = get(move || {
        let path = mobileconfig_path.clone();
        async move {
            download_file(
                path,
                "application/x-apple-aspen-config",
                "einsteinium-library-ca.mobileconfig",
            )
            .await
        }
    });

    elib_api::router(state)
        .merge(
            Router::new()
                .route("/setup", setup_route)
                .route("/setup/ca.crt", ca_route)
                .route("/setup/ca.mobileconfig", mobileconfig_route)
                .nest_service("/m", mobile_service)
                .fallback_service(admin_service),
        )
        .layer(TraceLayer::new_for_http())
}

async fn download_file(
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

fn build_setup_html(state: &ApiState) -> String {
    let cert_hint = if state.https_enabled {
        r#"<p class="ok">HTTPS 已启用。先安装证书，再用手机打开 HTTPS 地址。</p>"#
    } else {
        r#"<p class="warn">HTTPS 未启用：手机只能使用拍照识别/手工输入。检查 config.toml 的 [tls] 配置（auto_generate / 证书路径）或删除 certs/ 目录后重启服务。</p>"#
    };

    format!(
        r#"<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>Einsteinium Library · 手机扫码设置</title>
<style>
  body {{ font-family: -apple-system, BlinkMacSystemFont, "PingFang SC", sans-serif; margin: 0; background: #f5f3ee; color: #1f2328; }}
  main {{ max-width: 680px; margin: 0 auto; padding: 28px 20px 48px; }}
  h1 {{ font-size: 24px; margin: 0 0 8px; }}
  p, li {{ line-height: 1.7; }}
  .card {{ background: #fff; border-radius: 16px; padding: 20px; box-shadow: 0 8px 30px rgba(31,35,40,.08); margin: 18px 0; }}
  .url {{ font-family: ui-monospace, SFMono-Regular, Menlo, monospace; background: #f0ede6; padding: 10px 12px; border-radius: 10px; word-break: break-all; }}
  .ok {{ color: #17663a; }}
  .warn {{ color: #8a4b00; }}
  code {{ background: #f0ede6; padding: 2px 6px; border-radius: 6px; }}
  a.button {{ display: inline-block; background: #1f6f5c; color: #fff; text-decoration: none; padding: 12px 18px; border-radius: 999px; font-weight: 600; margin: 4px 6px 4px 0; }}
  a.button.secondary {{ background: #fff; color: #1f6f5c; border: 1px solid #1f6f5c; }}
</style>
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
    <p class="url">{}</p>
    <p>若无法安装证书，仍可打开该地址并使用“拍照识别”或手工输入 ISBN。</p>
  </div>
  <div class="card">
    <h2>3. 验证</h2>
    <p>扫描一本书背面的 ISBN 条码（EAN-13），应显示书名、作者、出版社与封面。首次查询会请求外部书目源，之后走本地缓存。</p>
  </div>
</main>
</body>
</html>"#,
        state.lan_url
    )
}

async fn open_pool(config: &Config) -> anyhow::Result<sqlx::SqlitePool> {
    let data_dir = PathBuf::from(&config.data.dir);
    std::fs::create_dir_all(&data_dir)
        .with_context(|| format!("创建数据目录 {} 失败", data_dir.display()))?;

    let database_path = data_dir.join("elib.db");
    let connect_options = SqliteConnectOptions::new()
        .filename(&database_path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));

    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(connect_options)
        .await
        .context("连接 SQLite 失败")?;

    sqlx::migrate!("../../migrations")
        .run(&pool)
        .await
        .context("执行数据库迁移失败")?;

    Ok(pool)
}

fn build_auth_service(pool: &sqlx::SqlitePool) -> Arc<AuthService> {
    Arc::new(AuthService::new(
        Arc::new(SqliteUserRepository::new(pool.clone())),
        Arc::new(SqliteSessionRepository::new(pool.clone())),
        Arc::new(Argon2PasswordHasher::new()),
        Arc::new(SystemClock),
    ))
}

async fn admin(args: AdminArgs) -> anyhow::Result<()> {
    let config = Config::load(&resolve_config_path(&args.config))?;
    let pool = open_pool(&config).await?;
    let auth = build_auth_service(&pool);

    match args.command {
        AdminCommand::Create {
            username,
            display_name,
            password,
        } => {
            let password = match password {
                Some(value) => value,
                None => read_password_twice()?,
            };
            let user = auth
                .create_admin(&username, &display_name, &password)
                .await
                .map_err(|error| anyhow::anyhow!("创建管理员失败: {error}"))?;
            println!("管理员已创建: {} ({})", user.username, user.display_name);
        }
        AdminCommand::ResetPassword { username, password } => {
            let password = match password {
                Some(value) => value,
                None => read_password_twice()?,
            };
            let user = auth
                .reset_password_for_username(&username, &password)
                .await
                .map_err(|error| anyhow::anyhow!("重置密码失败: {error}"))?;
            println!("密码已重置并吊销会话: {}", user.username);
        }
    }
    Ok(())
}

fn read_password_twice() -> anyhow::Result<String> {
    let first = rpassword::prompt_password("新密码: ").context("读取密码失败")?;
    let second = rpassword::prompt_password("再次输入: ").context("读取密码失败")?;
    if first != second {
        anyhow::bail!("两次输入的密码不一致");
    }
    Ok(first)
}

fn resolve_config_path(path: &std::path::Path) -> PathBuf {
    if path.exists() {
        return path.to_path_buf();
    }
    if !path.is_absolute()
        && let Ok(executable) = std::env::current_exe()
        && let Some(directory) = executable.parent()
    {
        let candidate = directory.join(path);
        if candidate.exists() {
            return candidate;
        }
    }
    path.to_path_buf()
}

fn build_http_client(
    proxy_url: Option<&str>,
    timeout: Duration,
) -> anyhow::Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .timeout(timeout)
        .user_agent("einsteinium-library/0.2");

    if let Some(raw) = proxy_url.map(str::trim).filter(|value| !value.is_empty()) {
        let proxy = reqwest::Proxy::all(raw)
            .with_context(|| format!("代理地址无效: {}", mask_proxy_url(raw)))?;
        builder = builder.proxy(proxy);
    }

    builder.build().context("创建 HTTP 客户端失败")
}

fn mask_proxy_url(raw: &str) -> String {
    let Ok(url) = reqwest::Url::parse(raw) else {
        return "<invalid>".to_string();
    };
    let host = url.host_str().unwrap_or("<unknown>");
    match url.port() {
        Some(port) => format!("{}://{host}:{port}", url.scheme()),
        None => format!("{}://{host}", url.scheme()),
    }
}

/// 打印防火墙规则处理结果（仅 Windows 会产生 Ensured/Failed）。
fn log_firewall_outcome(outcome: firewall::FirewallOutcome) {
    match outcome {
        firewall::FirewallOutcome::Disabled => {
            tracing::debug!("已关闭 Windows 防火墙规则管理（[server].manage_firewall = false）");
        }
        firewall::FirewallOutcome::Unsupported => {
            tracing::debug!("非 Windows 平台，跳过防火墙入站规则");
        }
        firewall::FirewallOutcome::Ensured {
            ports,
            profile,
            updated,
            elevated,
        } => {
            tracing::info!(
                rule = firewall::RULE_NAME,
                %ports,
                %profile,
                updated,
                elevated,
                "Windows 入站防火墙规则已就绪"
            );
        }
        firewall::FirewallOutcome::Failed { reason, hint } => {
            tracing::warn!(
                %reason,
                %hint,
                "未能写入 Windows 入站防火墙规则；若手机无法访问，请按提示以管理员身份运行一次"
            );
        }
        firewall::FirewallOutcome::RequestedElevation { ports, profile } => {
            tracing::info!(
                rule = firewall::RULE_NAME,
                %ports,
                %profile,
                "已请求 UAC 授权写防火墙规则；请在弹窗中确认，结果会随后写入日志"
            );
        }
        firewall::FirewallOutcome::AlreadyApplied { ports, profile } => {
            tracing::debug!(
                rule = firewall::RULE_NAME,
                %ports,
                %profile,
                "防火墙规则已是最新（端口/profile 未变），本次不做改动"
            );
        }
    }
}

fn print_banner(
    config: &Config,
    https_enabled: bool,
    home: &embed::RuntimeHome,
    bootstrapped: bool,
    tls: &certgen::TlsOutcome,
    http_listeners: &[(SocketAddr, std::net::TcpListener)],
    https_listeners: &[(SocketAddr, std::net::TcpListener)],
) {
    // 管理端与手机端用同一个主地址（public_host 或 address_family 选出的那一族）；
    // 另一族（通常是 IPv4/IPv6 中的另一个）也打印出来，方便按网络情况挑一个能通的。
    let scheme = if https_enabled { "https" } else { "http" };
    let web_port = if https_enabled {
        config.server.https_port
    } else {
        config.server.http_port
    };
    let secondary = tls.secondary_host.as_deref();
    let admin_urls = (
        format!("http://{}:{}/", tls.host, config.server.http_port),
        secondary.map(|host| format!("http://{host}:{}/", config.server.http_port)),
    );
    let mobile_urls = (
        format!("{scheme}://{}:{web_port}/m/", tls.host),
        secondary.map(|host| format!("{scheme}://{host}:{web_port}/m/")),
    );
    let setup_urls = (
        format!("http://{}:{}/setup", tls.host, config.server.http_port),
        secondary.map(|host| format!("http://{host}:{}/setup", config.server.http_port)),
    );

    println!();
    println!("  Einsteinium Library · 馆藏管理与扫码采编");
    println!("  ------------------------------------------------");
    println!("  管理端:   {}", admin_urls.0);
    print_extra_url(admin_urls.1.as_deref());
    println!("  手机端:   {}", mobile_urls.0);
    print_extra_url(mobile_urls.1.as_deref());
    println!("  手机设置: {}", setup_urls.0);
    print_extra_url(setup_urls.1.as_deref());
    let listening = |listeners: &[(SocketAddr, std::net::TcpListener)]| {
        listeners
            .iter()
            .map(|(addr, _)| addr.to_string())
            .collect::<Vec<_>>()
            .join("  ")
    };
    println!("  监听:     HTTP {}", listening(http_listeners));
    if https_enabled {
        println!("            HTTPS {}", listening(https_listeners));
    }
    // 只在真的有控制台时提示：方便用户/支持人员确认"编码到底切没切、颜色会不会被当文字打印"。
    let console_state = console::state();
    if console_state.code_page != 0 {
        println!(
            "  控制台:   代码页 {}（UTF-8）· ANSI 颜色 {}",
            console_state.code_page,
            if console_state.ansi {
                "可用"
            } else {
                "已关闭（控制台不支持 VT 转义）"
            }
        );
    }
    println!(
        "  HTTPS:    {}",
        if https_enabled {
            "已启用"
        } else {
            "未启用（仅拍照/手输）"
        }
    );
    println!("  运行目录: {}", home.dir.display());
    if home.used_fallback {
        println!("            （程序目录不可写，已改用用户数据目录；可用 ELIB_HOME 指定）");
    }
    if tls.generated {
        println!(
            "  证书:     已按当前地址 {} 生成{}",
            tls.host,
            if tls.new_ca {
                "（新建 CA，手机需安装描述文件）"
            } else {
                "（沿用原 CA）"
            }
        );
    }
    if bootstrapped {
        println!(
            "  初始账号: {} / {}（请立即修改密码）",
            elib_app::BOOTSTRAP_ADMIN_USERNAME,
            elib_app::BOOTSTRAP_ADMIN_PASSWORD
        );
    }
    println!("  提示:     手机与电脑需在同一 Wi-Fi；首次查询需能访问书目源。");
    println!();
}

/// 打印"另一族地址"那一行（与上一行的标签缩进对齐）。
fn print_extra_url(url: Option<&str>) {
    if let Some(url) = url {
        println!("            {url}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 独立临时库 + 真实迁移：验证“空库自动建号、之后幂等、初始口令可登录”。
    async fn temp_pool() -> anyhow::Result<(sqlx::SqlitePool, PathBuf)> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or_default();
        // 测试目录放在 target/ 下：不同环境（含沙箱）对系统临时目录的权限不一致。
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/elib-test-tmp")
            .join(format!("bootstrap-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let options = SqliteConnectOptions::new()
            .filename(dir.join("elib.db"))
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(2)
            .connect_with(options)
            .await?;
        sqlx::migrate!("../../migrations").run(&pool).await?;
        Ok((pool, dir))
    }

    #[tokio::test]
    async fn bootstrap_admin_only_runs_on_empty_database() {
        let (pool, dir) = temp_pool().await.expect("准备测试库失败");
        let auth = build_auth_service(&pool);

        let created = auth.bootstrap_admin().await.expect("空库应创建初始管理员");
        assert!(created.is_some(), "空库首次启动必须创建管理员");

        let again = auth.bootstrap_admin().await.expect("重复调用不应报错");
        assert!(again.is_none(), "已有账号时不得重复创建");

        let outcome = auth
            .login(
                elib_app::BOOTSTRAP_ADMIN_USERNAME,
                elib_app::BOOTSTRAP_ADMIN_PASSWORD,
            )
            .await
            .expect("初始口令必须能登录");
        assert!(
            outcome
                .context
                .user
                .tags
                .contains(&elib_domain::Role::Admin)
        );

        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
