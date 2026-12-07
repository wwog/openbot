# app

OpenBot Web UI 的 React 宿主占位目录。

当前可用的 UI 由 `crates/openbot-gateway/src/ui.html` 直接提供（会话列表、流式对话、
工具审批、会话详情），并由 `openbot-server/tests/ui_browser_e2e.rs` 做真实 Chrome 验证。
后续把该界面迁移到 Vite + React
Base 的样式随包内入口自动注入，无需单独引入 CSS。
