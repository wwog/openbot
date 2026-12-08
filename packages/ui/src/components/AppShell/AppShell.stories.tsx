import type { Meta, StoryObj } from '@storybook/react-vite';
import { AppShell } from './index';

const meta = {
  title: 'Components/AppShell',
  component: AppShell,
  args: {
    compact: false,
    sidebar: <div style={{ padding: 16, fontSize: 20, fontWeight: 600 }}>OpenBot</div>,
    children: <div style={{ padding: 16, color: '#6e6e73' }}>路由栈</div>,
  },
} satisfies Meta<typeof AppShell>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Desktop: Story = {};
export const Compact: Story = { args: { compact: true } };
