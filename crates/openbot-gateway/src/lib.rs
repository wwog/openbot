//! HTTP/SSE 边缘：鉴权留给部署层，这里只做协议映射与事件流。
//! 不持有业务状态；命令全部转发给 Supervisor/Session actor。

pub mod error;
pub mod routes;
pub mod sse;
pub mod state;
pub mod ui;

pub use error::ApiError;
pub use routes::router;
pub use state::{BotGateway, GatewayState};
