# base —— 常态控件（glissé 源码内嵌）

本目录是 [glissé](https://github.com/0kzh/glisse) 1.0.2 的**源码副本**，作为
`@codroid/ui` 的基础件层随 UI 包一起编译，不是独立 npm 包。

- 上游版本：`1.0.2`
- 上游提交：`91ea5e93786588b57c952ba28add1a4192caecc0`（2026-12-01）
- 抄入日期：2026-12-04
- 许可证：MIT，见 `LICENSE`（版权归 Kelvin Zhang）
- 原始快照：`codex_ui/vendor/glisse-1.0.2/`（只读，用于 diff）

## 为什么内嵌而不是依赖 npm 包

1. 玻璃材质依赖 `styles.css` 的内联注入与滤镜管线，构建方式必须由本仓库控制。
2. 按钮、下拉、菜单需要按 Codroid 的令牌与密度微调；改源码可以 review，
   改 `dist` 无法维护。
3. 版本升级时可以逐文件 diff，而不是被 `^1.0.2` 静默带走。

## 构建与消费

没有独立构建步骤：`@codroid/ui` 的 `main` 指向 `src/index.ts`，应用侧的
rsbuild / Storybook 的 Vite 一起编译本目录。

- 入口：`index.ts` 在模块求值时把 `styles.css` 注入 `<head>` 首位，页面样式
  因此仍能覆盖它。
- 唯一补丁：`index.ts` 用 `?raw` 取代上游的 `?inline` 引入样式（rsbuild 的
  `?inline` 返回 CSS Modules 类名映射，拿不到文本）。见文件头 `CODROID-PATCH`。
- 对外导出：`packages/ui/src/index.ts` 以命名空间 `Base` 导出本目录，避免与
  Codroid 自有的 `Button` / `Modal` / `Switch` 等同名组件冲突。

```tsx
import { Base } from '@codroid/ui'
// 或 UI 包内部直接相对引用
import { Button, Select } from '../base'
```

## 修改约定

- 只改本目录源码；不引入 `dist/`，也不新增包级 `package.json`。
- 改过的文件在文件头注明 `CODROID-PATCH`，说明改了什么、为什么。
- 升级上游时：覆盖本目录（保留 `CODROID-PATCH`），跑一次 `pnpm typecheck`。
- 使用规范见 [`docs/style.md`](../../../../../docs/style.md)。
