import type { Meta, StoryObj } from '@storybook/react-vite';
import { SidebarFrame } from './index';

const meta = {
  title: 'Components/SidebarFrame',
  component: SidebarFrame,
  args: {
    title: 'Bot',
    activeTab: 'chats',
    activeId: 'assistant',
    items: [
      { id: 'assistant', label: 'Code Engineer', depth: 0 },
      { id: 'design', label: 'UI Design', depth: 0 },
      { id: 'project-alpha', label: 'Project Alpha', depth: 0 },
      { id: 'session-alpha', label: '重构会话', depth: 1 },
      { id: 'free', label: '自由会话', depth: 0 },
    ],
    onSelect: () => undefined,
    onTabChange: () => undefined,
  },
} satisfies Meta<typeof SidebarFrame>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Default: Story = {};
export const ProjectsTab: Story = {
  args: { activeTab: 'projects', activeId: 'project-alpha' },
};
