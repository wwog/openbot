//! 模型协议端口：TurnWorker 只依赖这个 trait。
//! 具体 adapter 隐藏 HTTP、鉴权和 provider 类型。
//! stream() 的 Err 只用于 preflight/建流前错误（含建连与 HTTP 状态）；流内错误走 Failed 事件。

use std::pin::Pin;

use async_trait::async_trait;
use futures_util::Stream;
use tokio_util::sync::CancellationToken;

use crate::capabilities::ModelCapabilities;
use crate::error::ModelError;
use crate::event::ModelEvent;
use crate::request::ModelRequest;

/// 规范事件流。
pub type ModelEventStream = Pin<Box<dyn Stream<Item = ModelEvent> + Send>>;

/// 模型协议端口。
#[async_trait]
pub trait ModelProvider: Send + Sync {
    /// 不可变能力声明；构造后不再变化。
    fn capabilities(&self) -> &ModelCapabilities;

    /// 单次请求（adapter 不做隐藏重试）。
    async fn stream(
        &self,
        request: ModelRequest,
        cancel: CancellationToken,
    ) -> Result<ModelEventStream, ModelError>;
}
