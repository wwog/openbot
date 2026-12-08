import type { Meta, StoryObj } from '@storybook/react-vite';
import { HierarchyList } from './index';

const meta = {
  title: 'Components/HierarchyList',
  component: HierarchyList,
  args: {
    activeId: 'a',
    items: [
      { id: 'a', label: '第一层', depth: 0 },
      { id: 'b', label: '第二层', depth: 0 },
      { id: 'c', label: '缩进子项', depth: 1 },
    ],
    onSelect: () => undefined,
  },
} satisfies Meta<typeof HierarchyList>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Default: Story = {};
export const Empty: Story = { args: { items: [], activeId: undefined } };
