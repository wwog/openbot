// 主进程构建：输出 CommonJS 到 electron app 目录，electron 保持 external。

import { resolve } from 'node:path';
import { defineConfig } from '@rsbuild/core';

export default defineConfig({
  source: { entry: { index: resolve(__dirname, 'main/index.ts') } },
  output: {
    target: 'node',
    module: false,
    externals: ['electron'],
    cleanDistPath: true,
    distPath: { root: resolve(__dirname, 'app/main') },
  },
});
