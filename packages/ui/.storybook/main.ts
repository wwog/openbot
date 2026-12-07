// 本文件只负责 Storybook 的 story 发现和插件装配。
// 不负责全局样式与全局参数（见 preview.ts），也不负责组件实现。
import { defineMain } from '@storybook/react-vite/node';

export default defineMain({
  framework: '@storybook/react-vite',
  stories: ['../src/**/*.stories.@(ts|tsx)'],
  addons: ['@storybook/addon-docs', '@storybook/addon-a11y'],
});
