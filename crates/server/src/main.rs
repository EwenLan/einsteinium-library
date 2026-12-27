mod banner;
mod certgen;
mod config;
mod console;
mod embed;
mod firewall;
mod lock;
mod net;
mod provider_guard;
mod serve;
mod setup;

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use axum::{Router, response::Html, routing::get};
use clap::{Args, Parser, Subcommand};
use elib_api::ApiState;
use elib_app::AuthService;
use elib_db::{Database, DatabaseOptions};
use elib_db::{SqliteSessionRepository, SqliteUserRepository};
use elib_infra::{Argon2PasswordHasher, SystemClock};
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

fn main() -> anyhow::Result<()> {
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
        Command::Serve(args) => {
            // 发行版：首次运行把内置的 config.toml / 前端静态资源释放到运行目录，
            // 之后所有相对路径都以该目录为基准（开发时就是仓库根，行为不变）。
            let home = embed::prepare().context("准备运行目录失败")?;
            embed::report(&home);
            let config = Config::load(&resolve_config_path(&args.config))?;
            let runtime = build_runtime(&config)?;
            runtime.block_on(serve::serve(config, &home))
        }
        Command::Admin(args) => {
            let home = embed::prepare().context("准备运行目录失败")?;
            embed::report(&home);
            let config = Config::load(&resolve_config_path(&args.config))?;
            let runtime = build_runtime(&config)?;
            runtime.block_on(admin(config, args.command))
        }
    }
}

fn build_runtime(config: &Config) -> anyhow::Result<tokio::runtime::Runtime> {
    config
        .runtime
        .validate()
        .map_err(|error| anyhow::anyhow!(error))?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(config.runtime.worker_threads)
        .max_blocking_threads(config.runtime.blocking_threads)
        .thread_name("elib-worker")
        .enable_all()
        .build()
        .context("创建 tokio Runtime 失败")?;
    tracing::info!(
        worker_threads = config.runtime.worker_threads,
        blocking_threads = config.runtime.blocking_threads,
        "tokio Runtime 已创建"
    );
    Ok(runtime)
}

fn build_router(config: &Config, state: Arc<ApiState>) -> anyhow::Result<Router> {
    let (mobile_service, admin_service) = static_services(config);
    let setup_router = build_setup_routes(config, state.clone());
    let mcp_router = build_mcp_router(config)?;
    let router = elib_api::router(state)
        .merge(mcp_router)
        .merge(
            setup_router
                .nest_service("/m", mobile_service)
                .fallback_service(admin_service),
        )
        .layer(TraceLayer::new_for_http());
    Ok(router)
}

fn build_mcp_router(config: &Config) -> anyhow::Result<Router> {
    let token = std::env::var("ELIB_MCP_TOKEN")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            let value = config.mcp.token.trim().to_string();
            (!value.is_empty()).then_some(value)
        });
    let Some(token) = token else {
        tracing::warn!("未配置 ELIB_MCP_TOKEN / [mcp].token，/mcp 返回 503");
        return Ok(elib_mcp::disabled_router());
    };
    let base_url = mcp_base_url(config);
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(90))
        .user_agent("einsteinium-library-mcp-http/0.2");
    let ca_path = config.mcp.ca_path.trim();
    if !ca_path.is_empty() {
        let pem = fs::read(ca_path).with_context(|| format!("读取 MCP CA 证书 {ca_path} 失败"))?;
        let certificate = reqwest::Certificate::from_pem(&pem)
            .with_context(|| format!("解析 MCP CA 证书 {ca_path} 失败"))?;
        builder = builder.add_root_certificate(certificate);
    } else {
        builder = builder.danger_accept_invalid_certs(true);
    }
    let client = builder.build().context("创建 MCP HTTP 客户端失败")?;
    tracing::info!(%base_url, "MCP HTTP 端点已挂载 /mcp");
    Ok(elib_mcp::router(Arc::new(elib_mcp::McpServer::new(
        client, base_url, token,
    ))))
}

fn mcp_base_url(config: &Config) -> String {
    let configured = config.mcp.base_url.trim();
    if !configured.is_empty() {
        return configured.trim_end_matches('/').to_string();
    }
    let scheme = if config.server.enable_https {
        "https"
    } else {
        "http"
    };
    let port = if config.server.enable_https {
        config.server.https_port
    } else {
        config.server.http_port
    };
    let bind = config.server.bind.as_str();
    let host = match bind {
        "0.0.0.0" => "127.0.0.1",
        "::" => "::1",
        other => other,
    };
    if host.contains(':') {
        format!("{scheme}://[{host}]:{port}")
    } else {
        format!("{scheme}://{host}:{port}")
    }
}

fn static_services(config: &Config) -> (ServeDir<ServeFile>, ServeDir<ServeFile>) {
    let admin_dir = PathBuf::from(&config.web.admin_dir);
    let mobile_dir = PathBuf::from(&config.web.mobile_dir);
    let admin_index = admin_dir.join("index.html");
    let mobile_index = mobile_dir.join("index.html");
    warn_missing_dist(&admin_index);
    warn_missing_dist(&mobile_index);
    let mobile_service = ServeDir::new(&mobile_dir).fallback(ServeFile::new(&mobile_index));
    let admin_service = ServeDir::new(&admin_dir).fallback(ServeFile::new(admin_index));
    (mobile_service, admin_service)
}

fn warn_missing_dist(index: &std::path::Path) {
    if !index.exists() {
        tracing::warn!(path = %index.display(), "前端 dist 不存在，请先运行 pnpm build:web");
    }
}

fn build_setup_routes(config: &Config, state: Arc<ApiState>) -> Router {
    let setup_route = setup_page_route(&state);
    let ca_route = ca_download_route(config);
    let mobileconfig_route = mobileconfig_download_route(config);
    Router::new()
        .route("/setup", setup_route)
        .route("/setup/ca.crt", ca_route)
        .route("/setup/ca.mobileconfig", mobileconfig_route)
}

fn setup_page_route(state: &ApiState) -> axum::routing::MethodRouter {
    let html = Arc::new(setup::build_setup_html(state));
    get(move || {
        let html = html.clone();
        async move { Html((*html).clone()) }
    })
}

fn ca_download_route(config: &Config) -> axum::routing::MethodRouter {
    let path = PathBuf::from(&config.server.ca_path);
    get(move || {
        let path = path.clone();
        async move {
            setup::download_file(
                path,
                "application/x-x509-ca-cert",
                "einsteinium-library-ca.crt",
            )
            .await
        }
    })
}

fn mobileconfig_download_route(config: &Config) -> axum::routing::MethodRouter {
    let path = PathBuf::from(&config.server.ca_mobileconfig_path);
    get(move || {
        let path = path.clone();
        async move {
            setup::download_file(
                path,
                "application/x-apple-aspen-config",
                "einsteinium-library-ca.mobileconfig",
            )
            .await
        }
    })
}

const DB_BUSY_TIMEOUT_SECONDS: u64 = 5;
async fn open_db(config: &Config) -> anyhow::Result<Database> {
    let path = PathBuf::from(&config.data.dir).join("elib.db");
    Database::open(
        DatabaseOptions::new(path)
            .max_connections(config.data.max_connections)
            .busy_timeout(Duration::from_secs(DB_BUSY_TIMEOUT_SECONDS)),
    )
    .await
    .context("打开数据库失败")
}

fn build_auth_service(db: &Database) -> Arc<AuthService> {
    Arc::new(AuthService::new(
        Arc::new(SqliteUserRepository::new(db.clone())),
        Arc::new(SqliteSessionRepository::new(db.clone())),
        Arc::new(Argon2PasswordHasher::new()),
        Arc::new(SystemClock),
    ))
}

async fn admin(config: Config, command: AdminCommand) -> anyhow::Result<()> {
    let _instance_lock = lock::InstanceLock::acquire(&config.data.dir)
        .context("获取单实例锁失败；请先停止 elib-server serve")?;
    let db = open_db(&config).await?;
    let auth = build_auth_service(&db);

    match command {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// 独立临时库 + 真实迁移：验证“空库自动建号、之后幂等、初始口令可登录”。
    async fn temp_db() -> anyhow::Result<(Database, PathBuf)> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or_default();
        // 测试目录放在 target/ 下：不同环境（含沙箱）对系统临时目录的权限不一致。
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/elib-test-tmp")
            .join(format!("bootstrap-{}-{stamp}", std::process::id()));
        let db =
            Database::open(DatabaseOptions::new(dir.join("elib.db")).max_connections(2)).await?;
        Ok((db, dir))
    }

    #[tokio::test]
    async fn bootstrap_admin_only_runs_on_empty_database() {
        let (db, dir) = temp_db().await.expect("准备测试库失败");
        let auth = build_auth_service(&db);

        let created = auth.bootstrap_admin().await.expect("空库应创建初始管理员");
        assert!(created.is_some(), "空库首次启动必须创建管理员");
        let admin = created.expect("admin");
        let code = admin.user_code.as_deref().expect("管理员应有用户编码");
        assert!(elib_domain::code::is_valid_code(
            elib_domain::code::CodeKind::User,
            code
        ));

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

        db.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
