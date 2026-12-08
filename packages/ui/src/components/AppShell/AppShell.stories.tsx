import type { Meta, StoryObj } from '@storybook/react-vite';
import { AppShell } from './index';

const meta = {
  title: 'Components/AppShell',
  component: AppShell,
  args: {
    compact: false,
    sidebar: <div style={{ padding: 16, border: '2px solid #16181d', borderRadius: 24 }}>Bot</div>,
    children: <div style={{ padding: 16 }}>路由栈</div>,
  },
} satisfies Meta<typeof AppShell>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Desktop: Story = {};
export const Compact: Story = { args: { compact: true } };
