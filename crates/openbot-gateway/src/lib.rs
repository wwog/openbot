//! HTTP/SSE 边缘：鉴权留给部署层，这里只做协议映射与事件流。
//! 不持有业务状态；命令全部转发给 Supervisor/Session actor。
//! 不提供页面：默认 UI 由 packages/app（Electron/Vite）独立提供。

pub mod config_store;
pub mod error;
pub mod models_config;
pub mod routes;
pub mod sse;
pub mod state;

pub use config_store::{AppConfig, ConfigStore};
pub use error::ApiError;
pub use models_config::ModelRegistry;
pub use routes::router;
pub use state::{BotGateway, GatewayState, ServerInfo};
