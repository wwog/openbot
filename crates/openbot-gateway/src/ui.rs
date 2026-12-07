//! 最小 Web UI：纯静态 HTML + 原生 EventSource。
//! 只消费 gateway 事件契约；不内嵌业务逻辑。

/// 内嵌 UI；避免额外静态资源目录和部署步骤。
pub const UI_HTML: &str = include_str!("ui.html");
