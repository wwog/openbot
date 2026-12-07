//! openbot-supervisord：监督 openbot-server 的外部进程。
//! 只负责进程生命周期、健康检查、drain/restart；业务状态在 server。

use openbot_server::supervisord::{SupervisorConfig, run};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "openbot_supervisord=info".into()),
        )
        .init();
    let config = SupervisorConfig::from_env()?;
    tracing::info!(?config, "openbot-supervisord starting");
    run(config).await?;
    Ok(())
}
