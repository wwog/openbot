# @openbot/app

OpenBot 的默认 UI（应用层）：React 19 + TypeScript，Apple/macOS 风格，只负责协议交互、Hook 业务逻辑与渲染数据传递。

- 组件层在 `packages/ui`（纯展示组件 + 对应 Story），全部是零状态纯函数，样式由 CSS 变量提供；动画只用 transform/opacity，不引入单体 store 或 JS 逐帧动画。
- 业务逻辑在 `src/hooks`（每个 Hook 有测试），协议交互只在 `src/protocol/server.ts`。
- Electron 外壳在 `apps/desktop`：主进程管理窗口/生命周期，preload 只暴露服务端地址。
- 服务端 `cargo run -p openbot-server` 只提供 HTTP/SSE API，不返回 HTML 页面。

```bash
pnpm install
cargo run -p openbot-server       # 另一个终端：API/SSE，默认 127.0.0.1:8787
pnpm start                        # Electron dev（Vite :3000）
pnpm build                        # 产物 apps/desktop/app/renderer
pnpm check:architecture           # 分层门禁
pnpm test:frontend                # Hook 测试
```

浏览器证据与验收输出见 `docs/verification/2026-12-08.md`。

