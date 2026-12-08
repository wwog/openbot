// 应用层入口：只做协议交互装配与渲染数据传递，不写业务判断、不保留 UI 状态。

import {
  AppShell,
  ConversationHeader,
  RouteStack,
  SidebarFrame,
  type NavItem,
  type RouteFrame,
} from '@openbot/ui';
import { useServerClient } from './hooks/useServerConfig';
import { useCompactWidth, useRouteStack } from './hooks/useRouteStack';
import { useNavSelection } from './hooks/useNavSelection';
import { useBotSession } from './hooks/useBotSession';
import { ChatView } from './views/ChatView';

const NAV_ITEMS: NavItem[] = [
  { id: 'assistant', label: 'Code Engineer', depth: 0 },
  { id: 'design', label: 'UI Design', depth: 0 },
  { id: 'project-alpha', label: 'Project Alpha', depth: 0 },
  { id: 'session-alpha', label: '重构会话', depth: 1 },
  { id: 'free', label: '自由会话', depth: 0 },
];

const NAV_FRAME: RouteFrame = { id: 'nav', title: 'OpenBot', kind: 'nav' };
const INITIAL_CHAT: RouteFrame = { id: 'chat', title: 'Code Engineer', kind: 'chat' };

// 首个切片使用固定会话；会话选择属于后续路由切片。
const SESSION_ID = 'ui_default';

export function App() {
  const compact = useCompactWidth();
  const nav = useNavSelection(NAV_ITEMS);
  const stack = useRouteStack({ compact, navFrame: NAV_FRAME, initialChat: INITIAL_CHAT });
  const client = useServerClient();
  const session = useBotSession(client, SESSION_ID);

  const sidebar = (
    <SidebarFrame
      title="OpenBot"
      items={NAV_ITEMS}
      activeId={nav.activeId}
      activeTab={nav.activeTab}
      onSelect={(id) => {
        const item = nav.select(id);
        stack.push({
          id: `detail_${id}`,
          title: item?.label ?? id,
          kind: 'detail',
        });
      }}
      onTabChange={nav.changeTab}
    />
  );

  const navProps = {
    title: 'OpenBot',
    items: NAV_ITEMS,
    activeId: nav.activeId,
    activeTab: nav.activeTab,
    onSelect: nav.select,
    onTabChange: nav.changeTab,
  };

  return (
    <div className="ob-root">
      <AppShell compact={compact} sidebar={sidebar}>
        <ConversationHeader
          title={stack.frames.at(-1)?.title ?? 'Bot'}
          canBack={stack.canBack}
          onBack={stack.pop}
        />
        <RouteStack
          frames={stack.frames}
          renderFrame={(frame) => (
            <ChatView
              frame={frame}
              navProps={navProps}
              messages={session.messages}
              draft={session.draft}
              sending={session.sending}
              connected={session.connected}
              error={session.error}
              onDraftChange={session.setDraft}
              onSend={session.send}
              onCancel={session.cancel}
            />
          )}
        />
      </AppShell>
    </div>
  );
}
