pub mod api;
pub mod auth;
pub mod config;
pub mod connection_collector;
pub mod db;
pub mod diff_engine;
pub mod error;
pub mod fetcher;
pub mod health_checker;
pub mod mihomo;
pub mod models;
pub mod net_acl;
pub mod normalizer;
pub mod port_allocator;
pub mod proxy_groups;
pub mod proxy_pool;
pub mod scheduler;
pub mod sync_service;

pub use crate::api::external::build_external_router;
pub use crate::api::AppState;
use crate::api::build_router;
use crate::auth::AuthManager;
use crate::config::AppConfig;
use crate::connection_collector::ConnectionCollector;
use crate::db::connection_logs::ConnectionLogStore;
use crate::db::Database;
use crate::health_checker::HealthChecker;
use crate::mihomo::manager::MihomoManager;
use crate::proxy_pool::ProxyPoolService;
use crate::scheduler::start_scheduler_with_tick;
use crate::sync_service::SyncService;
use axum::Router;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::net::TcpListener;

pub struct EmbeddedServerHandle {
    pub admin_addr: SocketAddr,
    pub ext_addr: SocketAddr,
    pub state: AppState,
    shutdown_tx: tokio::sync::watch::Sender<bool>,
    join_handle: tokio::task::JoinHandle<anyhow::Result<()>>,
    scheduler_handle: tokio::task::JoinHandle<()>,
}

impl EmbeddedServerHandle {
    pub async fn shutdown(self) -> anyhow::Result<()> {
        self.scheduler_handle.abort();
        let _ = self.shutdown_tx.send(true);
        let server_res = self.join_handle.await;

        tracing::info!("Flushing buffered connection logs before shutdown...");
        self.state.connection_collector.flush_on_shutdown().await;

        tracing::info!("Shutting down independent Mihomo instance...");
        self.state.mihomo.stop_process();

        match server_res {
            Ok(res) => res,
            Err(err) => Err(anyhow::anyhow!("Embedded server task join error: {}", err)),
        }
    }
}

pub async fn start_embedded_server(mut cfg: AppConfig) -> anyhow::Result<EmbeddedServerHandle> {
    // Fail fast if either Admin port or External API port is already occupied (Q-03)
    let admin_listener = TcpListener::bind(&cfg.bind_addr).await.map_err(|e| {
        anyhow::anyhow!(
            "无法绑定管理端地址 {} (可通过 PORVEL_BIND_ADDR 修改): {}",
            cfg.bind_addr,
            e
        )
    })?;
    let ext_listener = TcpListener::bind(&cfg.ext_bind_addr).await.map_err(|e| {
        anyhow::anyhow!(
            "无法绑定外部 API 地址 {} (可通过 PORVEL_EXT_BIND_ADDR 修改): {}",
            cfg.ext_bind_addr,
            e
        )
    })?;

    let admin_addr = admin_listener.local_addr()?;
    let ext_addr = ext_listener.local_addr()?;
    cfg.bind_addr = admin_addr.to_string();
    cfg.ext_bind_addr = ext_addr.to_string();

    let (admin_router, state) = build_app(cfg, true).await?;
    let ext_router = build_external_router(state.clone());
    let scheduler_handle = start_scheduler_with_tick(
        state.db.clone(),
        state.connection_logs.clone(),
        state.sync_service.clone(),
        state.health_checker.clone(),
        std::time::Duration::from_secs(60),
    );
    state.connection_collector.start();

    let (shutdown_tx, shutdown_rx_admin) = tokio::sync::watch::channel(false);
    let shutdown_rx_ext = shutdown_rx_admin.clone();

    let join_handle = tokio::spawn(async move {
        let admin_fut = async move {
            let mut rx = shutdown_rx_admin;
            axum::serve(admin_listener, admin_router)
                .with_graceful_shutdown(async move {
                    let _ = rx.wait_for(|v| *v).await;
                })
                .await
        };

        let ext_fut = async move {
            let mut rx = shutdown_rx_ext;
            axum::serve(
                ext_listener,
                ext_router.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(async move {
                let _ = rx.wait_for(|v| *v).await;
            })
            .await
        };

        tokio::try_join!(admin_fut, ext_fut)?;
        Ok(())
    });

    Ok(EmbeddedServerHandle {
        admin_addr,
        ext_addr,
        state,
        shutdown_tx,
        join_handle,
        scheduler_handle,
    })
}

pub async fn build_app(cfg: AppConfig, start_mihomo: bool) -> anyhow::Result<(Router, AppState)> {
    cfg.ensure_dirs()?;
    let db = Database::open(&cfg.db_path, &cfg.detected_lan_ip)?;
    if cfg.detected_lan_ip != "127.0.0.1" {
        if let Ok(Some(old_ip)) = db.sync_detected_lan_ip(&cfg.detected_lan_ip) {
            tracing::info!(
                old_lan_ip = %old_ip,
                new_lan_ip = %cfg.detected_lan_ip,
                "Auto-updated LAN IP on startup"
            );
        }
    }
    let connection_logs = ConnectionLogStore::open(&cfg.connection_logs_db_path())?;
    let auth = Arc::new(AuthManager::load_or_init(&cfg)?);
    let mihomo = Arc::new(MihomoManager::new(cfg.clone(), auth.mihomo_secret())?);

    if start_mihomo {
        if let Err(err) = mihomo.ensure_started(&db, &auth).await {
            tracing::warn!(error = %err, "Initial Mihomo startup warning (will retry on first publish)");
        }
    }

    let settings = db.get_settings()?;
    let proxy_pool = Arc::new(ProxyPoolService::new(&settings));
    let sync_service = Arc::new(SyncService::new(db.clone(), auth.clone(), mihomo.clone())?);
    let health_checker = Arc::new(HealthChecker::new(db.clone(), auth.clone()));
    health_checker.attach_proxy_pool(proxy_pool.clone());
    let connection_collector =
        ConnectionCollector::new(db.clone(), mihomo.clone(), connection_logs.clone());

    let state = AppState {
        cfg,
        db,
        connection_logs,
        connection_collector,
        auth,
        mihomo,
        sync_service,
        health_checker,
        proxy_pool,
        group_mutation_lock: Arc::new(tokio::sync::Mutex::new(())),
    };

    let router = build_router(state.clone());
    Ok((router, state))
}
