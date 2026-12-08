// 渲染层用仓库既有 Vite 8 构建；Rspack 的 web target 在本机文件代理下不可用。
// base 为相对路径，保证 Electron 以 file:// 加载打包产物时资源可解析。

import { resolve } from 'node:path';
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

export default defineConfig({
  root: resolve(__dirname, '../../packages/app'),
  plugins: [react()],
  base: './',
  build: {
    outDir: resolve(__dirname, 'app/renderer'),
    emptyOutDir: true,
    target: 'es2022',
  },
  server: { port: 3000 },
});
