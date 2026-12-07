// 本文件只负责 ui 包的 Vite 开发/构建配置：React 转译 + Tailwind 4 插件。
// 不负责 Storybook 专属配置（见 .storybook/）；Storybook 的 Vite builder
// 会自动加载本文件，所以 Tailwind 在 Storybook 里同样生效。
import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import { defineConfig } from 'vite';

export default defineConfig({
  plugins: [react(), tailwindcss()],
});
