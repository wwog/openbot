// 预加载构建：与窗口生命周期同层，单独产物供 webPreferences.preload 使用。

import { resolve } from 'node:path';
import { defineConfig } from '@rsbuild/core';

export default defineConfig({
  source: { entry: { index: resolve(__dirname, 'preload/index.ts') } },
  output: {
    target: 'node',
    module: false,
    externals: ['electron'],
    cleanDistPath: true,
    distPath: { root: resolve(__dirname, 'app/preload') },
  },
});
