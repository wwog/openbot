import type { Meta, StoryObj } from '@storybook/react-vite';
import { ConversationHeader } from './index';

const meta = {
  title: 'Components/ConversationHeader',
  component: ConversationHeader,
  args: {
    title: 'Code Engineer',
    canBack: true,
    onBack: () => undefined,
  },
} satisfies Meta<typeof ConversationHeader>;

export default meta;
type Story = StoryObj<typeof meta>;

export const WithBack: Story = {};
export const RootLevel: Story = { args: { title: 'Bot', canBack: false } };
