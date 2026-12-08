import type { Meta, StoryObj } from '@storybook/react-vite';
import { MessageBubble } from './index';

const meta = {
  title: 'Components/MessageBubble',
  component: MessageBubble,
  args: {
    message: { id: 'm1', role: 'user', text: '帮我完成一个组件库', time: '19:00' },
  },
} satisfies Meta<typeof MessageBubble>;

export default meta;
type Story = StoryObj<typeof meta>;

export const User: Story = {};
export const Bot: Story = {
  args: { message: { id: 'm2', role: 'bot', text: 'Code Engineer' } },
};
export const Pending: Story = {
  args: { message: { id: 'm3', role: 'user', text: '发送中', time: '19:01', pending: true } },
};
