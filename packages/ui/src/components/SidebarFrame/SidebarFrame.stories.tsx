import type { Meta, StoryObj } from '@storybook/react-vite';
import { SidebarFrame } from './index';

const meta = {
  title: 'Components/SidebarFrame',
  component: SidebarFrame,
  args: {
    title: 'Bot',
    activeTab: 'bot',
    activeId: 'team',
    items: [
      { id: 'team', label: 'Bot 团队', depth: 0 },
      { id: 'design', label: 'UI Design', depth: 0 },
      { id: 'engineer', label: 'Code Engineer', depth: 0 },
      { id: 'tasks', label: '任务', depth: 0 },
      { id: 'sub', label: '子项', depth: 1 },
    ],
    onSelect: () => undefined,
    onTabChange: () => undefined,
  },
} satisfies Meta<typeof SidebarFrame>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Default: Story = {};
export const SessionsTab: Story = { args: { activeTab: 'ses', activeId: 'tasks' } };
