import type { Meta, StoryObj } from '@storybook/react-vite';
import { Composer } from './index';

const meta = {
  title: 'Components/Composer',
  component: Composer,
  args: {
    value: '',
    onChange: () => undefined,
    onSubmit: () => undefined,
  },
} satisfies Meta<typeof Composer>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Empty: Story = {};
export const Typing: Story = { args: { value: '帮我完成一个组件库' } };
export const Disabled: Story = { args: { value: '', disabled: true } };
