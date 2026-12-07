# packages

OpenBot 的前端包，由项目根目录的 pnpm workspace 管理，与 Rust 工作区相互独立。

- `ui/`：共享 React 组件库，Storybook 11 + Tailwind CSS 4。
- `ui/src/stories/base/`：每个 Base 控件一个 story，标题统一为 `Base/<控件名>`。
- `ui/src/stories/views/`：组合视图，`Views/Telegram` 用假数据串起全部 Base 控件。
- `app/`：Web 应用宿主，暂为占位目录。

## 命令（在项目根目录执行）

```bash
pnpm install
pnpm --filter @openbot/ui storybook        # http://localhost:6006
pnpm --filter @openbot/ui build-storybook  # 静态站点输出到 packages/ui/storybook-static
pnpm --filter @openbot/ui typecheck
```
