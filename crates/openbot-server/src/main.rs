//! openbot server 入口：加载 .env、配置、组合根，绑定 HTTP/SSE。
//! 不做业务逻辑；drain/自更新由 supervisord（M4）负责。

use std::sync::Arc;

use openbot_actors::node::remote::{bootstrap_remote, register_remote_node};
use openbot_actors::node::{MemoryEventSink, SupervisorNodeService};
use openbot_actors::supervisor::Drain;
use openbot_core::{NodeId, SystemClock};
use openbot_server::compose;
use openbot_server::config::ServerConfig;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Windows 沙箱助手是自调用入口：必须在配置/日志/运行时初始化前分流。
    #[cfg(target_os = "windows")]
    if let Some(code) =
        openbot_sandbox_win::maybe_run_helper(&std::env::args_os().collect::<Vec<_>>())
    {
        std::process::exit(code);
    }
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "openbot=info,tower_http=info".into()),
        )
        .init();
    tracing::info!("starting openbot server");

    let config = ServerConfig::from_env().map_err(|error| {
        tracing::error!(%error, "server configuration is invalid");
        error
    })?;
    tracing::info!(
        bind = %config.bind,
        workspace = %config.workspace.display(),
        data_dir = %config.data_dir.display(),
        provider = %config.model_provider,
        model = %config.model,
        protocol = config.protocol.as_str(),
        base_url = %config.base_url,
        "server configuration loaded"
    );
    let app = compose(&config).await.map_err(|error| {
        tracing::error!(%error, "failed to compose server");
        error
    })?;
    tracing::info!(agent = %app.default_agent, "server components composed");
    let supervisor = app.supervisor.clone();
    if let Some(listen) = &config.remote_listen {
        let peer_id = bootstrap_remote(listen)?;
        let service = Arc::new(SupervisorNodeService::new(
            supervisor.clone(),
            Arc::new(SystemClock),
            config.remote_lease_ms,
            Arc::new(MemoryEventSink::new()),
            app.log.clone(),
        ));
        register_remote_node(&NodeId::from_string(config.node_id.clone()), service)
            .await
            .map_err(std::io::Error::other)?;
        tracing::info!(%peer_id, node = %config.node_id, "kameo remote node registered");
    }
    let drain_timeout_ms = config.drain_timeout_ms;
    let listener = tokio::net::TcpListener::bind(config.bind)
        .await
        .map_err(|error| {
            tracing::error!(bind = %config.bind, %error, "failed to bind listener");
            error
        })?;
    tracing::info!(
        bind = %config.bind,
        workspace = %config.workspace.display(),
        data_dir = %config.data_dir.display(),
        provider = %config.model_provider,
        model = %config.model,
        protocol = config.protocol.as_str(),
        agent = %app.default_agent,
        "openbot server started"
    );
    axum::serve(listener, app.router)
        .with_graceful_shutdown(async move {
            wait_for_shutdown_signal().await;
            tracing::info!("shutdown signal received; draining");
            match supervisor
                .ask(Drain {
                    deadline_ms: drain_timeout_ms,
                })
                .await
            {
                Ok(ack) => tracing::info!(
                    sessions = ack.sessions,
                    timed_out = ack.timed_out.len(),
                    "drain complete"
                ),
                Err(error) => tracing::error!(%error, "drain failed"),
            }
        })
        .await
        .map_err(|error| -> Box<dyn std::error::Error> {
            tracing::error!(%error, "http server stopped with error");
            Box::new(error)
        })?;
    Ok(())
}

async fn wait_for_shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut terminate = signal(SignalKind::terminate()).expect("SIGTERM handler");
        let mut interrupt = signal(SignalKind::interrupt()).expect("SIGINT handler");
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
