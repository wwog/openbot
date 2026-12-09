// WorkspaceSidebar 的测试：机器人 tab 只有平铺的 bot，自由会话只在项目 tab。
// 只验证列表构成与「新建会话」的可见性；选中态与回调由 App 编排。

import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import {
  Codroid,
  type AgentBotView,
  type AgentProjectView,
  type AgentSessionView,
} from '@openbot/ui';
import { WorkspaceSidebar, type WorkspaceSidebarProps } from './WorkspaceSidebar';

// jsdom 没有 ResizeObserver，而底部导航的分段控件会量尺寸；这里给个空实现。
class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver ??= ResizeObserverStub as unknown as typeof ResizeObserver;

// 同一套控件会监听系统配色，jsdom 也没有 matchMedia。
globalThis.matchMedia ??= ((query: string) => ({
  matches: false,
  media: query,
  onchange: null,
  addEventListener: () => {},
  removeEventListener: () => {},
  addListener: () => {},
  removeListener: () => {},
  dispatchEvent: () => false,
})) as unknown as typeof globalThis.matchMedia;

const bots: AgentBotView[] = [
  { id: 'bot1', name: 'OpenBot', status: 'online' },
  { id: 'bot2', name: 'Coder', status: 'online' },
];

const projects: AgentProjectView[] = [
  { id: 'p1', botId: '', name: 'openbot', path: '/repo', sessions: [] },
];

const sessions: AgentSessionView[] = [
  { id: 's_bot', botId: 'bot1', projectId: null, title: 'Bot 派发的会话' },
  { id: 's_free', botId: '', projectId: null, title: '自由会话条目' },
  { id: 's_proj', botId: '', projectId: 'p1', title: '项目内会话' },
];

function renderSidebar(overrides: Partial<WorkspaceSidebarProps> = {}) {
  const props: WorkspaceSidebarProps = {
    tab: 'chats',
    bots,
    projects,
    sessions,
    settingsSection: 'appearance',
    onTabChange: vi.fn(),
    onSelectBot: vi.fn(),
    onSelectProject: vi.fn(),
    onSelectSession: vi.fn(),
    onSelectSettings: vi.fn(),
    onNewBot: vi.fn(),
    onNewSession: vi.fn(),
    ...overrides,
  };
  return render(<WorkspaceSidebar {...props} />);
}

describe('WorkspaceSidebar', () => {
  it('lists only bots on the bots tab, without groups or session rows', () => {
    renderSidebar({ tab: 'chats' });

    expect(screen.getAllByRole('treeitem')).toHaveLength(2);
    expect(screen.queryByText('Bot 派发的会话')).toBeNull();
    expect(screen.queryByText('自由会话条目')).toBeNull();
    // 分组标题带拖动把手；平铺后机器人 tab 里一个都不该有。
    expect(screen.queryByTitle(Codroid.t('settings.dragSortHint'))).toBeNull();
  });

  it('hides the new session action on the bots tab', () => {
    renderSidebar({ tab: 'chats' });

    expect(screen.queryByTitle(Codroid.t('sidebar.newSession'))).toBeNull();
  });

  it('offers the new bot action on the bots tab', () => {
    const onNewBot = vi.fn();
    renderSidebar({ tab: 'chats', onNewBot });

    fireEvent.click(screen.getByTitle(Codroid.t('sidebar.newBot')));
    expect(onNewBot).toHaveBeenCalledTimes(1);
    expect(screen.queryByTitle(Codroid.t('sidebar.newSession'))).toBeNull();
  });

  it('shows free sessions under the projects tab', () => {
    renderSidebar({ tab: 'projects' });

    expect(screen.getByText('自由会话条目')).toBeTruthy();
    expect(screen.getByText('项目内会话')).toBeTruthy();
    expect(screen.getByTitle(Codroid.t('sidebar.newSession'))).toBeTruthy();
    expect(screen.queryByText('OpenBot')).toBeNull();
  });
});
