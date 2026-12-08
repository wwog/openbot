// 本文件只负责 Storybook 的全局样式入口和全局渲染参数。
// 不负责单个 story 的渲染逻辑，也不负责组件公共出口（见 src/index.ts）。
import { definePreview } from '@storybook/react-vite';

// 组件层只有一份样式来源；不引用不存在的 Base/storybook.css 脚手架文件。
import '../src/styles.css';

export default definePreview({
  parameters: {
    layout: 'centered',
  },
});
