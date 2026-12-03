use sub_proxy_server::config::AppConfig;
use sub_proxy_server::start_embedded_server;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("info,sub_proxy_server=debug")),
        )
        .init();

    let cfg = AppConfig::from_env();
    tracing::info!(
        bind_addr = %cfg.bind_addr,
        ext_bind_addr = %cfg.ext_bind_addr,
        data_dir = %cfg.data_dir.display(),
        mihomo_bin = %cfg.mihomo_binary.display(),
        lan_ip = %cfg.detected_lan_ip,
        "Starting Porvel Proxy Gateway & Control Plane (Rust)"
    );

    let handle = start_embedded_server(cfg.clone()).await?;

    tracing::info!(
        url = %format!("http://{}", handle.admin_addr),
        creds_file = %cfg.admin_creds_path.display(),
        "Porvel Admin API & Web UI listening"
    );
    tracing::info!(
        ext_addr = %handle.ext_addr,
        docs_url = %format!(
            "http://{}:{}/ext/v1/docs",
            cfg.detected_lan_ip,
            handle.ext_addr.port()
        ),
        "Porvel External Proxy API listening (IP-whitelist protected)"
    );

    shutdown_signal().await;
    handle.shutdown().await?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
