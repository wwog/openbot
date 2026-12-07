//! openbot server 入口：加载 .env、配置、组合根，绑定 HTTP/SSE。
//! 不做业务逻辑；drain/自更新由 supervisord（M4）负责。

use openbot_server::compose;
use openbot_server::config::ServerConfig;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "openbot=info,tower_http=info".into()),
        )
        .init();

    let config = ServerConfig::from_env()?;
    let app = compose(&config).await?;
    let listener = tokio::net::TcpListener::bind(config.bind).await?;
    tracing::info!(
        bind = %config.bind,
        workspace = %config.workspace.display(),
        data_dir = %config.data_dir.display(),
        model = %config.model,
        protocol = config.protocol.as_str(),
        agent = %app.default_agent,
        "openbot server started"
    );
    axum::serve(listener, app.router)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("shutdown signal received");
}
