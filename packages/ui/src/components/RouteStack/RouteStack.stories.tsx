import type { Meta, StoryObj } from '@storybook/react-vite';
import { RouteStack } from './index';

const meta = {
  title: 'Components/RouteStack',
  component: RouteStack,
  args: {
    frames: [
      { id: 'root', title: 'Bot', kind: 'nav' },
      { id: 'chat', title: 'Code Engineer', kind: 'chat' },
    ],
    renderFrame: (frame: { title: string }) => <div style={{ padding: 24 }}>{frame.title}</div>,
  },
} satisfies Meta<typeof RouteStack>;

export default meta;
type Story = StoryObj<typeof meta>;

export const TwoLevels: Story = {};
export const SingleLevel: Story = {
  args: {
    frames: [{ id: 'root', title: 'Bot', kind: 'nav' }],
    renderFrame: (frame: { title: string }) => <div style={{ padding: 24 }}>{frame.title}</div>,
  },
};
export const Exiting: Story = {
  args: {
    frames: [
      { id: 'root', title: 'Bot', kind: 'nav' },
      { id: 'chat', title: 'Code Engineer', kind: 'chat', exiting: true },
    ],
    renderFrame: (frame: { title: string }) => <div style={{ padding: 24 }}>{frame.title}</div>,
  },
};
