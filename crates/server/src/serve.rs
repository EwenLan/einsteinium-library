use std::convert::Infallible;
use std::future::{Future, Ready, ready};
use std::net::{SocketAddr, TcpListener};
use std::pin::Pin;
use std::task::{Context as TaskContext, Poll};

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::Request;
use axum::response::Response;
use hyper::body::Incoming;
use socket2::{Domain, Protocol, Socket, Type};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tower::Service;

use anyhow::Context;
use axum::Router;
use axum_server::tls_rustls::RustlsConfig;
use elib_agents::build_agents;
use elib_api::ApiState;
use elib_app::{
    AuthService, CatalogService, CoverFetcher, ImmediateCommands, LoanService, MetadataCache,
    MetadataProvider, MetadataService, ReservationService,
};
use elib_db::{
    Database, SqliteBookRepository, SqliteImmediateCommands, SqliteLoanRepository,
    SqliteMetadataCache, SqliteReservationRepository,
};
use elib_infra::{
    CoverService, DoubanProvider, GoogleBooksProvider, OpenLibraryProvider, SystemClock,
};
use elib_jobs::{ImmediateGate, JobService, Readiness};
use elib_runtime::{AgentPlatform, BlockingPool};

use crate::config::Config;
use crate::{
    banner, build_auth_service, build_http_client, build_router, certgen, embed, firewall,
    mask_proxy_url, net, open_db,
};

pub(crate) async fn serve(config: Config, home: &embed::RuntimeHome) -> anyhow::Result<()> {
    let _instance_lock =
        crate::lock::InstanceLock::acquire(&config.data.dir).context("获取单实例锁失败")?;
    tracing::info!(path = %_instance_lock.path().display(), "已获取单实例锁");
    let db = open_db(&config).await?;
    let cleaned = db
        .cleanup_expired_idempotency()
        .await
        .context("清理过期幂等记录失败")?;
    if cleaned > 0 {
        tracing::info!(count = cleaned, "已清理过期幂等记录");
    }
    let (direct_client, proxied_client) = build_clients(&config)?;
    log_proxy(&config);
    let providers = build_providers(&config, &direct_client, &proxied_client)?;
    let services = build_services(&config, &db, providers, direct_client, &proxied_client).await?;
    let jobs = build_jobs(&config, services.catalog.clone(), services.commands.clone()).await?;
    let bootstrapped = services.bootstrapped;
    let tls = certgen::prepare(&config)?;
    log_tls(&config, &tls);

    let https_enabled = tls.https_enabled;
    let web_port = firewall::web_port(&config, https_enabled);
    banner::log_firewall_outcome(firewall::ensure(&config, https_enabled));
    let state = build_state(&config, services, jobs, &tls, web_port);
    let app = build_router(&config, state)?;
    let tls_config = load_tls_config(&config, https_enabled).await?;
    let listeners = bind_listeners(&config, web_port)?;
    banner::print_banner(&banner::BannerContext {
        https_enabled,
        web_port,
        home,
        bootstrapped,
        tls: &tls,
        listeners: &listeners,
    });
    run_servers(app, tls_config, listeners).await
}

fn build_clients(config: &Config) -> anyhow::Result<(reqwest::Client, reqwest::Client)> {
    let timeout = Duration::from_secs(config.metadata.timeout_seconds);
    let direct = build_http_client(None, timeout)?;
    let proxied = build_http_client(config.metadata.proxy_url.as_deref(), timeout)?;
    Ok((direct, proxied))
}

fn log_proxy(config: &Config) {
    let configured = config
        .metadata
        .proxy_url
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty());
    if configured {
        tracing::info!(
            proxy = %mask_proxy_url(config.metadata.proxy_url.as_deref().unwrap_or_default()),
            "Google Books / Open Library 将通过代理访问"
        );
    } else {
        tracing::warn!("未配置 proxy_url，Google Books / Open Library 将直连");
    }
}

fn build_providers(
    config: &Config,
    direct: &reqwest::Client,
    proxied: &reqwest::Client,
) -> anyhow::Result<Vec<Arc<dyn MetadataProvider>>> {
    let mut providers: Vec<Arc<dyn MetadataProvider>> = Vec::new();
    for name in &config.metadata.providers {
        let provider: Arc<dyn MetadataProvider> = match name.as_str() {
            "douban" => Arc::new(DoubanProvider::new(direct.clone())),
            "google_books" => Arc::new(GoogleBooksProvider::new(
                proxied.clone(),
                config
                    .metadata
                    .google_api_key
                    .clone()
                    .or_else(|| std::env::var("GOOGLE_BOOKS_API_KEY").ok()),
            )),
            "open_library" => Arc::new(OpenLibraryProvider::new(proxied.clone())),
            other => anyhow::bail!("未知的书目源: {other}"),
        };
        let guarded: Arc<dyn MetadataProvider> =
            Arc::new(crate::provider_guard::ProtectedProvider::new(
                provider,
                Duration::from_secs(config.metadata.timeout_seconds.max(1)),
            ));
        providers.push(guarded);
    }
    if providers.is_empty() {
        anyhow::bail!("[metadata].providers 为空");
    }
    Ok(providers)
}

struct RuntimeServices {
    metadata: Arc<MetadataService>,
    catalog: Arc<CatalogService>,
    loans: Arc<LoanService>,
    reservations: Arc<ReservationService>,
    covers: Arc<dyn CoverFetcher>,
    auth: Arc<AuthService>,
    commands: Arc<dyn ImmediateCommands>,
    readiness: Arc<dyn Readiness>,
    bootstrapped: bool,
}

async fn build_services(
    config: &Config,
    db: &Database,
    providers: Vec<Arc<dyn MetadataProvider>>,
    direct_client: reqwest::Client,
    proxied_client: &reqwest::Client,
) -> anyhow::Result<RuntimeServices> {
    let cache: Arc<dyn MetadataCache> = Arc::new(SqliteMetadataCache::new(db.clone()));
    let metadata = Arc::new(MetadataService::new(
        providers,
        cache,
        Arc::new(SystemClock),
        chrono::Duration::days(config.metadata.cache_ttl_days),
    ));
    let covers: Arc<dyn CoverFetcher> =
        Arc::new(CoverService::new(direct_client, proxied_client.clone()));
    let book_repository = Arc::new(SqliteBookRepository::new(db.clone()));
    let catalog = Arc::new(CatalogService::new(
        metadata.clone(),
        book_repository.clone(),
        Arc::new(SystemClock),
    ));
    let loans = Arc::new(LoanService::new(
        Arc::new(SqliteLoanRepository::new(db.clone())),
        book_repository.clone(),
        Arc::new(SystemClock),
    ));
    let reservations = Arc::new(ReservationService::new(
        Arc::new(SqliteReservationRepository::new(db.clone())),
        book_repository,
        Arc::new(SystemClock),
    ));
    let auth = build_auth_service(db);
    let commands: Arc<dyn ImmediateCommands> = Arc::new(SqliteImmediateCommands::new(
        db.clone(),
        Arc::new(SystemClock),
    ));
    let bootstrapped = embed::bootstrap_admin_if_needed(&auth).await?;
    Ok(RuntimeServices {
        metadata,
        catalog,
        loans,
        reservations,
        covers,
        auth,
        commands,
        readiness: Arc::new(db.clone()),
        bootstrapped,
    })
}

fn log_tls(config: &Config, tls: &certgen::TlsOutcome) {
    if let Some(note) = &tls.note {
        tracing::info!(%note, "TLS 证书状态");
    }
    if !tls.https_enabled && config.server.enable_https {
        tracing::warn!("HTTPS 未启用：TLS 证书不可用；手机实时扫码需要 HTTPS");
    }
}

async fn build_jobs(
    config: &Config,
    catalog: Arc<elib_app::CatalogService>,
    commands: Arc<dyn ImmediateCommands>,
) -> anyhow::Result<Arc<dyn JobService>> {
    let blocking =
        BlockingPool::new(config.runtime.blocking_threads).context("创建 blocking 线程池失败")?;
    tracing::info!(workers = blocking.workers(), "blocking 线程池已预创建");
    let agents = build_agents(catalog, commands, blocking);
    let platform = AgentPlatform::start(config.runtime.clone(), agents)
        .await
        .context("启动 Agent 平台失败")?;
    tracing::info!(
        immediate = config.runtime.immediate_workers,
        batch = config.runtime.batch_workers,
        maintenance = config.runtime.maintenance_workers,
        "Agent 平台已启动（内存 JobScheduler）"
    );
    Ok(platform as Arc<dyn JobService>)
}

fn build_state(
    config: &Config,
    services: RuntimeServices,
    jobs: Arc<dyn JobService>,
    tls: &certgen::TlsOutcome,
    web_port: u16,
) -> Arc<ApiState> {
    let scheme = if tls.https_enabled { "https" } else { "http" };
    let mobile_url = format!("{scheme}://{}:{web_port}/m/", tls.host);
    Arc::new(ApiState {
        metadata: services.metadata,
        catalog: services.catalog,
        auth: services.auth,
        loans: services.loans,
        reservations: services.reservations,
        covers: services.covers,
        jobs,
        immediate_gate: Arc::new(ImmediateGate::new(config.runtime.immediate_max_inflight)),
        sse_limiter: elib_api::SseLimiter::new(
            config.runtime.sse_max_connections,
            config.flow.sse_per_user,
            config.flow.sse_per_ip,
        ),
        flow: Arc::new(elib_api::FlowControl::new(config.flow.clone())),
        readiness: services.readiness,
        mcp_token: std::env::var("ELIB_MCP_TOKEN").ok().or_else(|| {
            let value = config.mcp.token.trim().to_string();
            (!value.is_empty()).then_some(value)
        }),
        version: env!("CARGO_PKG_VERSION"),
        lan_url: mobile_url,
        https_enabled: tls.https_enabled,
        proxy_configured: config
            .metadata
            .proxy_url
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty()),
        cookie_secure: config.server.cookie_secure,
    })
}

async fn load_tls_config(
    config: &Config,
    https_enabled: bool,
) -> anyhow::Result<Option<RustlsConfig>> {
    if !https_enabled {
        return Ok(None);
    }
    let cert_path = PathBuf::from(&config.server.cert_path);
    let key_path = PathBuf::from(&config.server.key_path);
    let tls_config = RustlsConfig::from_pem_file(&cert_path, &key_path)
        .await
        .with_context(|| {
            format!(
                "加载 TLS 证书失败: {} / {}",
                cert_path.display(),
                key_path.display()
            )
        })?;
    Ok(Some(tls_config))
}

fn bind_listener(addr: SocketAddr) -> std::io::Result<TcpListener> {
    let domain = if addr.is_ipv6() {
        Domain::IPV6
    } else {
        Domain::IPV4
    };
    let socket = Socket::new(domain, Type::STREAM, Some(Protocol::TCP))?;
    // Linux 默认 bindv6only=0；显式 V6ONLY 才能与 0.0.0.0 同时监听同端口。
    if addr.is_ipv6() {
        socket.set_only_v6(true)?;
    }
    #[cfg(unix)]
    socket.set_reuse_address(true)?;
    socket.bind(&addr.into())?;
    socket.listen(128)?;
    socket.set_nonblocking(true)?;
    Ok(socket.into())
}

fn bind_listeners(
    config: &Config,
    web_port: u16,
) -> anyhow::Result<Vec<(SocketAddr, std::net::TcpListener)>> {
    let bind_ips = net::bind_addresses(&config.server.bind, &config.server.bind_ipv6)?;
    let mut listeners = Vec::new();
    for (index, ip) in bind_ips.iter().enumerate() {
        let addr = SocketAddr::new(*ip, web_port);
        match bind_listener(addr) {
            Ok(listener) => listeners.push((addr, listener)),
            Err(error) if index == 0 => {
                return Err(error).with_context(|| format!("监听 {addr} 失败"));
            }
            Err(error) => {
                tracing::warn!(
                    %addr,
                    %error,
                    "附加地址监听失败，已跳过（服务继续在其它地址上运行）"
                );
            }
        }
    }
    Ok(listeners)
}

async fn run_servers(
    app: Router,
    tls_config: Option<RustlsConfig>,
    listeners: Vec<(SocketAddr, std::net::TcpListener)>,
) -> anyhow::Result<()> {
    let mut tasks = Vec::new();
    for (addr, listener) in listeners {
        let app = app.clone();
        match &tls_config {
            Some(tls) => tasks.push(spawn_https(addr, listener, tls.clone(), app)),
            None => tasks.push(spawn_http(addr, listener, app)?),
        }
    }
    for task in tasks {
        let _ = task.await;
    }
    Ok(())
}

#[derive(Clone)]
struct PeerMakeService {
    router: Router,
}

impl Service<SocketAddr> for PeerMakeService {
    type Response = PeerService;
    type Error = Infallible;
    type Future = Ready<Result<Self::Response, Self::Error>>;

    fn poll_ready(&mut self, _cx: &mut TaskContext<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, addr: SocketAddr) -> Self::Future {
        ready(Ok(PeerService {
            router: self.router.clone(),
            addr,
        }))
    }
}

#[derive(Clone)]
struct PeerService {
    router: Router,
    addr: SocketAddr,
}

impl Service<Request<Incoming>> for PeerService {
    type Response = Response<Body>;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, _cx: &mut TaskContext<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, mut request: Request<Incoming>) -> Self::Future {
        let mut router = self.router.clone();
        let addr = self.addr;
        Box::pin(async move {
            request.extensions_mut().insert(ConnectInfo(addr));
            router.call(request).await
        })
    }
}

fn spawn_https(
    addr: SocketAddr,
    listener: std::net::TcpListener,
    tls: RustlsConfig,
    app: Router,
) -> tokio::task::JoinHandle<()> {
    tracing::info!(%addr, "HTTPS 监听（管理端 / + 手机端 /m/）");
    tokio::spawn(async move {
        match axum_server::from_tcp_rustls(listener, tls) {
            Ok(server) => {
                if let Err(error) = server.serve(PeerMakeService { router: app }).await {
                    tracing::error!(%addr, %error, "HTTPS 服务退出");
                }
            }
            Err(error) => tracing::error!(%addr, %error, "HTTPS 服务创建失败"),
        }
    })
}

fn spawn_http(
    addr: SocketAddr,
    listener: std::net::TcpListener,
    app: Router,
) -> anyhow::Result<tokio::task::JoinHandle<()>> {
    tracing::info!(%addr, "HTTP 监听（管理端 / + 手机端 /m/）");
    let listener = tokio::net::TcpListener::from_std(listener)
        .with_context(|| format!("接管 HTTP {addr} 失败"))?;
    Ok(tokio::spawn(async move {
        if let Err(error) = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        {
            tracing::error!(%addr, %error, "HTTP 服务退出");
        }
    }))
}
